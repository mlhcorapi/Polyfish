//! Capital connection logic
//!
//! Modified in the mlhcorapi/Polyfish fork, 2026-12-20 (Polytopia-Bot plan 11, row E5): the game's model, ported from
//! T3's engine (`structures::update_routes`, `reachable`, `connections`). Before, a breadth-first search from the
//! capital followed roads, cities and ports (ports linked to ports within 4 tiles by a water path), every enemy tile
//! blocked, villages did not link, and Cymanti and Polaris had rules of their own.
//!
//! Now:
//! - **Routes.** Every player's route openers (Port: water, ocean and wetland, range 5; Outpost: ice, 5; Mycelium:
//!   field, forest, wetland and ice, 3, also to the player's cities; Bridge: water, 1) are paired, and an A* path
//!   search between two of them marks its tiles as a route. One route flag per tile serves every player. Road, Bridge,
//!   city and route tiles cost 5 in the search, other tiles 10; the search stops at range × 10.
//! - **Reach.** From the capital the connection spreads over the 8 neighbours of each reached tile, between two tiles
//!   that each have a road, a city or village (anyone's) or a route opener, or that are both on a route. Only a tile of
//!   a player you are not at peace with blocks.
//! - **Population.** Each city whose connection changes gains or loses 1 population, and so does the capital, one city
//!   at a time from the highest tile down. A player who no longer holds their capital loses every connection.

use crate::actions::UndoCallback;
use crate::actions::chain_undos;
use crate::actions::city::add_population;
use crate::functions::get_capital_city;
use crate::states::GameState;
use crate::types::{StructureType, TechnologyType, TerrainType};

/// Terrain ids as bits (T3 and Polyfish share them: 1 Water, 2 Ocean, 3 Field, 4 Mountain, 5 Forest, 6 Ice, 7 Wetland).
const fn bits(terrains: &[TerrainType]) -> u16 {
    let mut out = 0u16;
    let mut k = 0;
    while k < terrains.len() {
        out |= 1 << terrains[k] as u16;
        k += 1;
    }
    out
}

const WETLAND: i32 = TerrainType::Wetland as i32;

/// The route data of the structures that open routes: the terrains their routes take, their range, and whether they
/// also link to the player's cities (the Network ability).
fn route_data(kind: StructureType) -> Option<(u16, i32, bool)> {
    use TerrainType::*;
    match kind {
        StructureType::Port => Some((bits(&[Ocean, Water, Wetland]), 5, false)),
        StructureType::Outpost => Some((bits(&[Ice]), 5, false)),
        StructureType::Mycelium => Some((bits(&[Field, Forest, Wetland, Ice]), 3, true)),
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): polytopia-sim's Atoll, a network over water.
        StructureType::Atoll => Some((bits(&[Ocean, Water, Wetland]), 3, true)),
        StructureType::Bridge => Some((bits(&[Water]), 1, false)),
        _ => Option::None,
    }
}

/// The terrains a player's units may enter, as bits (T3's `unlocked_movements`): field, forest, ice and wetland from
/// the start; water with Fishing or Aqua Base; ocean (and so water) with Sailing or Marine Life; mountains with Climbing.
fn unlocked_movements(state: &GameState, player: i32) -> u16 {
    use TerrainType::*;
    let Some(tribe) = state.tribes.get(&player) else {
        return 0;
    };
    let has =
        |t: TechnologyType| crate::settings::technology::has_technology(&tribe.tech_vanilla, t);
    let mut out = bits(&[Field, Forest, Ice, Wetland]);
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): Aquarion's Aqua Base unlocks water and its Marine Life
    // ocean (polytopia-sim's `movement_unlocks`); Free Diving is in no tree any more.
    if has(TechnologyType::Fishing) || has(TechnologyType::AquaBase) {
        out |= bits(&[Water]);
    }
    if has(TechnologyType::Sailing) || has(TechnologyType::MarineLife) {
        out |= bits(&[Ocean]);
    }
    if has(TechnologyType::Climbing) {
        out |= bits(&[Mountain]);
    }
    if out & bits(&[Ocean]) != 0 {
        out |= bits(&[Water]);
    }
    out
}

/// Whether a known technology of the player unlocks the Port (T3's `can player embark`), for its tribe: Cymanti's
/// Fishing unlocks Algae in its place (Rules v123, plan 11 amendment 3), so Cymanti never embarks.
fn can_embark(state: &GameState, player: i32) -> bool {
    state.tribes.get(&player).is_some_and(|tribe| {
        let port = |s: &StructureType| {
            crate::settings::structures::tribe_structure(*s, tribe.tribe_type) == Some(StructureType::Port)
        };
        tribe.tech_vanilla.iter().any(|tech| {
            let settings = crate::settings::technology::technology_setting(tech.tech_type);
            settings.unlocks_structure.iter().any(port) || settings.unlocks_special_structures.iter().any(port)
        })
    })
}

/// The board as flat arrays, read once per update.
struct Board {
    size: i32,
    owner: Vec<i32>,
    structure: Vec<Option<StructureType>>,
    road: Vec<bool>,
    terrain: Vec<i32>,
    wetland: Vec<bool>,
}

impl Board {
    fn read(state: &GameState) -> Board {
        let size = state.settings.size;
        let n = (size * size) as usize;
        let mut board = Board {
            size,
            owner: vec![0; n],
            structure: vec![None; n],
            road: vec![false; n],
            terrain: vec![0; n],
            wetland: vec![false; n],
        };
        for i in 0..n {
            if let Some(tile) = state.tiles.get(&(i as i32)) {
                board.owner[i] = tile.owner;
                board.road[i] = tile.has_road;
                board.terrain[i] = tile.terrain_type as i32;
                board.wetland[i] = tile.is_flooded() || tile.is_algae();
            }
            board.structure[i] = crate::functions::get_structure_type_at(state, i as i32);
        }
        board
    }

    fn n(&self) -> usize {
        self.owner.len()
    }

    fn city(&self, i: usize) -> bool {
        self.structure[i] == Some(StructureType::Village)
    }

    fn route_data(&self, i: usize) -> Option<(u16, i32, bool)> {
        self.structure[i].and_then(route_data)
    }

    /// A road, a city or village (anyone's) or a route opener (T3's `is connectable`).
    fn connectable(&self, i: usize) -> bool {
        self.road[i] || self.city(i) || self.route_data(i).is_some()
    }

    fn water(&self, i: usize) -> bool {
        self.terrain[i] == TerrainType::Water as i32 || self.terrain[i] == TerrainType::Ocean as i32
    }
}

/// T3's `pathfinding::OpenList`: sorted by priority, first in first out among equal priorities.
#[derive(Default)]
struct OpenList {
    items: std::collections::VecDeque<(f32, usize)>,
}

impl OpenList {
    fn push(&mut self, priority: f32, i: usize) {
        let at = self.items.partition_point(|&(p, _)| p <= priority);
        self.items.insert(at, (priority, i));
    }

    fn pop(&mut self) -> Option<usize> {
        self.items.pop_front().map(|(_, i)| i)
    }

    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

fn at_peace(state: &GameState, a: i32, b: i32) -> bool {
    crate::functions::is_at_peace(state, a, b)
}

/// T3's `router_path`: the game's path search between two routers, for `player`, over the terrains in `allowed`.
/// Returns the path's tiles (destination to origin), or `None`.
#[allow(clippy::too_many_arguments)]
fn router_path(
    state: &GameState,
    board: &Board,
    player: i32,
    embark: bool,
    origin: usize,
    dest: usize,
    range: i32,
    allowed: u16,
    route: &[bool],
) -> Option<Vec<usize>> {
    let n = board.n();
    let size = board.size;
    let peace = |o: i32| o > 0 && o != player && at_peace(state, player, o);
    let has = |terrain: i32| (0..16).contains(&terrain) && allowed >> terrain & 1 == 1;
    let explored = |i: usize| {
        state
            .tiles
            .get(&(i as i32))
            .is_some_and(|t| t.explorers.contains(&player))
    };
    // A city of a player at peace is not a destination (T3 also refuses one in a truce cool-down; Polyfish has none)
    let o = board.owner[dest];
    if board.city(dest) && o > 0 && o != player && peace(o) {
        return None;
    }
    let accessible = |tile: usize, from: usize| -> bool {
        let o = board.owner[tile];
        if o != 0 && o != player && !peace(o) {
            return false;
        }
        if !explored(tile) {
            return false;
        }
        if board.structure[tile] == Some(StructureType::Bridge) {
            if !has(board.terrain[tile]) {
                // not straight across the bridge's span
                let dx = (from as i32 % size) - (tile as i32 % size);
                let dy = (from as i32 / size) - (tile as i32 / size);
                match crate::moves::build::bridge_span(state, tile as i32) {
                    1 if dy == 0 => return false,
                    2 if dx == 0 => return false,
                    _ => {}
                }
            }
            return true;
        }
        if board.water(tile) {
            if board.wetland[tile] && has(WETLAND) {
                return true;
            }
            if !board.water(from) && !board.wetland[from] {
                let friendly = o == player || peace(o);
                if !(board.structure[tile] == Some(StructureType::Port) && friendly) || !embark {
                    return false;
                }
            }
        }
        board.city(tile) || has(board.terrain[tile]) || (board.wetland[tile] && has(WETLAND))
    };
    let cost = |tile: usize| {
        if board.road[tile]
            || board.structure[tile] == Some(StructureType::Bridge)
            || board.city(tile)
            || route[tile]
        {
            5
        } else {
            10
        }
    };
    let (tx, ty) = (dest as i32 % size, dest as i32 / size);
    let dist = |i: usize| {
        let (dx, dy) = (tx - i as i32 % size, ty - i as i32 / size);
        ((dy * dy + dx * dx) as f32).sqrt()
    };
    let mut costs = vec![0i32; n];
    let mut came_from = vec![-1i32; n];
    let mut open = OpenList::default();
    let (sx, sy) = (origin as i32 % size, origin as i32 / size);
    open.push(((tx - sx).abs() + (ty - sy).abs()) as f32, origin);
    let max_cost = range * 10;
    let mut found = false;
    for _ in 0..1000 {
        let Some(at) = open.pop() else { break };
        if at == dest {
            found = true;
            break;
        }
        let here = costs[at];
        if here < max_cost {
            let (ax, ay) = (at as i32 % size, at as i32 / size);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let (x, y) = (ax + dx, ay + dy);
                    if (dx == 0 && dy == 0) || x < 0 || y < 0 || x >= size || y >= size {
                        continue;
                    }
                    let next = (y * size + x) as usize;
                    if !accessible(next, at) {
                        continue;
                    }
                    let c = cost(next) + here;
                    let old = costs[next];
                    if old < 1 || c < old {
                        costs[next] = c;
                        came_from[next] = at as i32;
                        open.push(dist(next) + c as f32, next);
                    }
                }
            }
        }
        if open.is_empty() {
            break;
        }
    }
    if !found {
        return None;
    }
    // destination back to the start, both included
    let mut path = vec![dest];
    let mut at = dest;
    for _ in 0..=n {
        match came_from[at] {
            -1 => return None,
            c => at = c as usize,
        }
        path.push(at);
        if at == origin {
            return Some(path);
        }
    }
    None
}

/// T3's `update_routes`: for each player in turn, every pair of its route openers (and, for a Network opener, its
/// cities) within the opener's range is searched, and each path found marks its tiles. Recomputed whenever connections
/// are, from the current board.
fn routes(state: &GameState, board: &Board) -> Vec<bool> {
    let n = board.n();
    let mut route = vec![false; n];
    let mut players: Vec<i32> = state.tribes.keys().copied().collect();
    players.sort_unstable();
    for player in players {
        let routers: Vec<usize> = (0..n)
            .filter(|&i| board.owner[i] == player && board.route_data(i).is_some())
            .collect();
        if routers.is_empty() {
            continue;
        }
        let cities: Vec<usize> = (0..n)
            .filter(|&i| board.owner[i] == player && board.city(i))
            .collect();
        let moves = unlocked_movements(state, player);
        let embark = can_embark(state, player);
        for a in 0..routers.len() {
            let origin = routers[a];
            let (from_routes, range, network) = board.route_data(origin).unwrap();
            let network_targets: &[usize] = if network { &cities } else { &[] };
            for &dest in routers[a + 1..].iter().chain(network_targets) {
                let size = board.size as usize;
                let (ox, oy, dx, dy) = (origin % size, origin / size, dest % size, dest / size);
                if ox.abs_diff(dx).max(oy.abs_diff(dy)) as i32 > range {
                    continue;
                }
                let to_routes = board.route_data(dest).map_or(0, |d| d.0);
                let allowed = if board.city(dest) {
                    from_routes
                } else {
                    from_routes & to_routes & moves
                };
                if allowed == 0 {
                    continue;
                }
                if let Some(path) = router_path(
                    state, board, player, embark, origin, dest, range, allowed, &route,
                ) {
                    for k in path {
                        route[k] = true;
                    }
                }
            }
        }
    }
    route
}

/// T3's `reachable`: the tiles the connection spreads to from `capital` for `owner`.
fn reachable(state: &GameState, board: &Board, route: &[bool], capital: usize) -> Vec<bool> {
    let n = board.n();
    let step = |cur: usize, other: usize| -> bool {
        let (a, b) = (board.owner[cur], board.owner[other]);
        if b != 0 && b != a && a > 0 && !at_peace(state, a, b) {
            return false;
        }
        (board.connectable(cur) && board.connectable(other)) || (route[cur] && route[other])
    };
    let mut reached = vec![false; n];
    reached[capital] = true;
    let mut stack = vec![capital];
    while let Some(x) = stack.pop() {
        for y in crate::functions::adjacent_indices(board.size, x as i32, 1) {
            let y = y as usize;
            if !reached[y] && step(x, y) {
                reached[y] = true;
                stack.push(y);
            }
        }
    }
    reached
}

/// The tile of `tribe_id`'s capital and whether its connection reaches `target` (T3's `structures::reachable`); None
/// while the tribe does not hold its capital.
pub fn capital_reach(state: &GameState, tribe_id: i32, target: i32) -> Option<(i32, bool)> {
    let capital = get_capital_city(state, tribe_id)?.idx;
    let board = Board::read(state);
    let route = routes(state, &board);
    let reached = reachable(state, &board, &route, capital as usize);
    Some((capital, reached.get(target as usize).copied().unwrap_or(false)))
}

/// Update capital connections for a tribe (T3's `structures::connections`): each of its cities other than the
/// capital is connected when the capital's connection reaches it; a change gives or takes 1 population to the city
/// and to the capital.
///
/// Should be called after building roads or ports, and after anything that changes the routes or who owns a tile.
pub fn update_capital_connections(state: &mut GameState, tribe_id: i32) -> UndoCallback {
    if !state.tribes.contains_key(&tribe_id) {
        return Box::new(|_| {});
    }
    let capital = get_capital_city(state, tribe_id).map(|c| c.idx);
    let mut undos: Vec<UndoCallback> = Vec::new();
    // (city tile, flag before) for the undo
    let mut flips: Vec<(i32, bool)> = Vec::new();

    let Some(capital) = capital else {
        // The player no longer holds their capital: every connected city disconnects, -1 to it and the total to the
        // capital's tile, whoever holds it now.
        let mut lost: Vec<i32> = Vec::new();
        if let Some(tribe) = state.tribes.get_mut(&tribe_id) {
            for city in tribe.cities.iter_mut().filter(|c| c.connected_to_capital) {
                city.connected_to_capital = false;
                flips.push((city.idx, true));
                lost.push(city.idx);
            }
        }
        if lost.is_empty() {
            return Box::new(|_| {});
        }
        push_flag_undo(&mut undos, tribe_id, flips);
        lost.sort_unstable();
        for &city in &lost {
            undos.push(add_population(state, city, -1));
        }
        let start = state
            .tiles
            .iter()
            .filter(|(_, t)| t.capital_of == tribe_id)
            .map(|(&i, _)| i)
            .filter(|&i| crate::functions::get_city_at(state, i).is_some())
            .min();
        if let Some(start) = start {
            undos.push(add_population(state, start, -(lost.len() as i32)));
        }
        return chain_undos(undos);
    };

    let board = Board::read(state);
    let route = routes(state, &board);
    let reached = reachable(state, &board, &route, capital as usize);

    let mut changes: Vec<(i32, i32)> = Vec::new();
    if let Some(tribe) = state.tribes.get_mut(&tribe_id) {
        for city in tribe.cities.iter_mut() {
            if city.idx == capital {
                continue;
            }
            let now = reached[city.idx as usize];
            if now != city.connected_to_capital {
                flips.push((city.idx, city.connected_to_capital));
                changes.push((city.idx, if now { 1 } else { -1 }));
                city.connected_to_capital = now;
            }
        }
    }
    if changes.is_empty() {
        return Box::new(|_| {});
    }
    push_flag_undo(&mut undos, tribe_id, flips);
    // One city at a time from the highest tile down: the city's population, then the capital's.
    changes.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    for (city, amount) in changes {
        undos.push(add_population(state, city, amount));
        undos.push(add_population(state, capital, amount));
    }
    chain_undos(undos)
}

fn push_flag_undo(undos: &mut Vec<UndoCallback>, tribe_id: i32, flips: Vec<(i32, bool)>) {
    undos.push(Box::new(move |s| {
        if let Some(t) = s.tribes.get_mut(&tribe_id) {
            for c in t.cities.iter_mut() {
                if let Some(&(_, old_flag)) = flips.iter().find(|(idx, _)| *idx == c.idx) {
                    c.connected_to_capital = old_flag;
                }
            }
        }
    }));
}
