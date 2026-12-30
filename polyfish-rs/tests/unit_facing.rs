//! mlhcorapi fork (Polytopia-Bot plan 50): the way every unit faces, and the push that goes by it.
//!
//! The expected facings are written out by hand from the rule (polytopia-sim, T3's engine and polybots-engine agree on
//! it). The last tests walk through random games: every legal action is tried and taken back, and with the setting off
//! no unit ever has a facing.

use polyfish::actions::facing;
use polyfish::actions::units::{infiltrate_city, push_unit, spawn_unit};
use polyfish::functions::get_true_unit_at;
use polyfish::game::Game;
use polyfish::actions::structure::create_structure;
use polyfish::moves::abilities::ExplodeMove;
use polyfish::moves::{AttackMove, RewardMove, StepMove, SummonMove};
use polyfish::states::{CityState, DiplomacyRelationState, GameState, TechnologyState, TileState, TribeState};
use polyfish::types::{
    CityRewardType, MapSize, MapType, StructureType, TechnologyType, TerrainType, TribeType, UnitEffect, UnitType,
};
use polyfish::{Action, Coords, TurnRotation};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

const SIZE: i32 = 11;
const SW: i32 = 0;
const W: i32 = 1;
const NW: i32 = 2;
const N: i32 = 3;
const NE: i32 = 4;
const E: i32 = 5;
const SE: i32 = 6;
const S: i32 = 7;
const NONE: i32 = 8;

fn at(x: i32, y: i32) -> i32 {
    y * SIZE + x
}

/// An 11×11 board of explored fields that keeps the facings. Player 1 (Imperius) has its capital, level 4, at (2, 6) and
/// player 2 (Bardur) at (9, 9). It is player 1's turn.
fn board() -> Game {
    let mut game = Game::new();
    let state = &mut game.state;
    state.settings.size = SIZE;
    state.settings._fow = false;
    state.settings.version = 123;
    state.settings.turn = 5;
    state.settings.current_player_turn_id = 1;
    state.settings.facing = true;
    for idx in 0..SIZE * SIZE {
        let tile = TileState {
            coords: Coords::from_index(idx, SIZE),
            terrain_type: TerrainType::Field,
            explorers: [1, 2].into_iter().collect(),
            ..TileState::default()
        };
        state.tiles.insert(idx, tile);
    }
    for (id, tribe_type, idx) in [(1, TribeType::Imperius, at(2, 6)), (2, TribeType::Bardur, at(9, 9))] {
        let tile = state.tiles.get_mut(&idx).unwrap();
        tile.capital_of = id;
        tile.owner = id;
        tile.ruling_city_coords = Some(tile.coords);
        let city = CityState {
            idx,
            owner: id,
            level: 4,
            production: 5,
            rewards: vec![CityRewardType::Workshop, CityRewardType::Resources, CityRewardType::BorderGrowth],
            ..CityState::default()
        };
        let tribe = TribeState { id, tribe_type, stars: 50, cities: vec![city], ..TribeState::default() };
        state.tribes.insert(id, tribe);
    }
    game.post_load();
    game
}

/// Put a unit on the board, ready to act, facing `direction`.
fn put(game: &mut Game, owner: i32, kind: UnitType, idx: i32, direction: i32) {
    let _ = spawn_unit(&mut game.state, owner, kind, idx, false);
    let unit = game.state.tribes.get_mut(&owner).unwrap().units.last_mut().unwrap();
    unit.moved = false;
    unit.attacked = false;
    unit.direction = direction;
}

/// Give the unit put down last so much health that no hit kills it.
fn hardy(game: &mut Game, owner: i32) {
    game.state.tribes.get_mut(&owner).unwrap().units.last_mut().unwrap().health = 100.0;
}

/// Whether two positions are the same, and where they first differ if not.
fn same(before: &serde_json::Value, after: &serde_json::Value, what: &str) {
    fn first(a: &serde_json::Value, b: &serde_json::Value, path: String) -> String {
        if let (Some(a), Some(b)) = (a.as_object(), b.as_object()) {
            for key in a.keys().chain(b.keys()) {
                let (x, y) = (a.get(key).unwrap_or(&serde_json::Value::Null), b.get(key).unwrap_or(&serde_json::Value::Null));
                if x != y {
                    return first(x, y, format!("{path}.{key}"));
                }
            }
        } else if let (Some(a), Some(b)) = (a.as_array(), b.as_array())
            && a.len() == b.len()
            && let Some(i) = (0..a.len()).find(|&i| a[i] != b[i])
        {
            return first(&a[i], &b[i], format!("{path}[{i}]"));
        }
        format!("{path}: {a} became {b}")
    }
    assert!(before == after, "{what} was not taken back: {}", first(before, after, String::new()));
}

fn faces(state: &GameState, idx: i32) -> i32 {
    get_true_unit_at(state, idx).unwrap_or_else(|| panic!("no unit on {idx}")).direction
}

fn json(state: &GameState) -> serde_json::Value {
    serde_json::to_value(state).unwrap()
}

/// Play an action, look at the result, and take it back: nothing may remain.
fn played(game: &mut Game, action: Action, look: impl Fn(&GameState)) {
    let before = json(&game.state);
    let undo = game.simulate(&action, TurnRotation::SamePlayer).unwrap_or_else(|e| panic!("{action:?}: {e:?}"));
    look(&game.state);
    undo(&mut game.state);
    same(&before, &json(&game.state), &format!("{action:?}"));
}

fn step(from: i32, to: i32) -> Action {
    Action::from_move(&StepMove::new(from, to)).unwrap()
}

fn attack(from: i32, to: i32) -> Action {
    Action::from_move(&AttackMove::new(from, to)).unwrap()
}

fn know(game: &mut Game, player: i32, tech: TechnologyType) {
    let known = TechnologyState { tech_type: tech, discovered: true, discovered_turn: 0 };
    game.state.tribes.get_mut(&player).unwrap().tech_vanilla.push(known);
}

/// The first player's capital grows to level 5: it chooses its reward, a giant, next.
fn earn_a_giant(game: &mut Game) -> Action {
    game.state.tribes.get_mut(&1).unwrap().cities[0].level = 5;
    Action::from_move(&RewardMove::new(at(2, 6), CityRewardType::SuperUnit)).unwrap()
}

fn water(game: &mut Game, tiles: &[i32]) {
    for idx in tiles {
        game.state.tiles.get_mut(idx).unwrap().terrain_type = TerrainType::Water;
    }
}

#[test]
fn a_new_unit_faces_the_middle_of_the_map() {
    // The nearest of the eight directions: from (2, 6), three to the east and one to the south, that is east.
    for ((x, y), expected) in [
        ((2, 6), E),
        ((0, 0), NE),
        ((10, 10), SW),
        ((10, 0), NW),
        ((0, 10), SE),
        ((5, 0), N),
        ((5, 10), S),
        ((10, 5), W),
        ((3, 4), NE),
        ((5, 5), SW),
    ] {
        let mut game = board();
        let _ = spawn_unit(&mut game.state, 1, UnitType::Warrior, at(x, y), false);
        assert_eq!(faces(&game.state, at(x, y)), expected, "({x}, {y})");
    }
    // The start units of a match, which are there before the rule is switched on.
    let mut game = board();
    game.state.settings.facing = false;
    put(&mut game, 1, UnitType::Warrior, at(3, 3), 0);
    put(&mut game, 2, UnitType::Rider, at(9, 8), 0);
    facing::keep(&mut game.state);
    assert!(game.state.settings.facing);
    assert_eq!((faces(&game.state, at(3, 3)), faces(&game.state, at(9, 8))), (NE, SW));
    let mut game = board();
    let train = Action::from_move(&SummonMove::new(at(2, 6), UnitType::Warrior)).unwrap();
    played(&mut game, train, |s| assert_eq!(faces(s, at(2, 6)), E));
}

#[test]
fn a_move_turns_the_unit_along_its_last_step() {
    let mut game = board();
    put(&mut game, 1, UnitType::Rider, at(4, 4), S);
    // Open ground: straight ways.
    for (to, expected) in [(at(4, 5), N), (at(3, 3), SW), (at(6, 6), NE)] {
        played(&mut game, step(at(4, 4), to), |s| assert_eq!(faces(s, to), expected));
    }
    for (x, y) in [(5, 4), (5, 3), (4, 5), (3, 5)] {
        game.state.tiles.get_mut(&at(x, y)).unwrap().terrain_type = TerrainType::Mountain;
    }
    // Only (5, 5) is open towards (5, 6): north-east first, then north. The whole way would also be north, or
    // north-east; the last step alone is north.
    played(&mut game, step(at(4, 4), at(5, 6)), |s| assert_eq!(faces(s, at(5, 6)), N));
    // Towards (4, 6): north-east first, then north-west. The whole way would be north.
    played(&mut game, step(at(4, 4), at(4, 6)), |s| assert_eq!(faces(s, at(4, 6)), NW));
}

#[test]
fn an_attack_turns_both_units_to_each_other() {
    let mut game = board();
    put(&mut game, 1, UnitType::Warrior, at(4, 4), S);
    hardy(&mut game, 1);
    put(&mut game, 1, UnitType::Archer, at(3, 5), S);
    put(&mut game, 2, UnitType::Giant, at(5, 5), N);
    played(&mut game, attack(at(4, 4), at(5, 5)), |s| {
        assert_eq!((faces(s, at(4, 4)), faces(s, at(5, 5))), (NE, SW));
    });
    played(&mut game, attack(at(3, 5), at(5, 5)), |s| {
        assert_eq!((faces(s, at(3, 5)), faces(s, at(5, 5))), (E, W));
    });
    // A winner that takes the tile faces the way it stepped.
    put(&mut game, 1, UnitType::Swordsman, at(7, 2), S);
    put(&mut game, 2, UnitType::Archer, at(6, 3), N);
    game.state.tribes.get_mut(&2).unwrap().units.last_mut().unwrap().health = 1.0;
    played(&mut game, attack(at(7, 2), at(6, 3)), |s| assert_eq!(faces(s, at(6, 3)), NW));
}

#[test]
fn a_splash_turns_its_victims_and_leaves_the_shooter_facing_the_first() {
    let mut game = board();
    put(&mut game, 1, UnitType::Bomber, at(3, 5), S);
    hardy(&mut game, 1);
    water(&mut game, &[at(3, 5)]);
    for (x, y) in [(6, 5), (7, 5), (6, 4), (6, 6)] {
        put(&mut game, 2, UnitType::Giant, at(x, y), N);
    }
    played(&mut game, attack(at(3, 5), at(6, 5)), |s| {
        // West before east, then south before north: (6, 4) comes before (6, 6) and (7, 5).
        assert_eq!(faces(s, at(3, 5)), E);
        for (x, y) in [(6, 5), (7, 5), (6, 4), (6, 6)] {
            assert_eq!(faces(s, at(x, y)), W, "({x}, {y})");
        }
    });
    // The target is due east, but the first victim lies to the north-east.
    let mut game = board();
    put(&mut game, 1, UnitType::Bomber, at(3, 5), S);
    water(&mut game, &[at(3, 5)]);
    put(&mut game, 2, UnitType::Giant, at(5, 5), N);
    put(&mut game, 2, UnitType::Giant, at(6, 4), N);
    put(&mut game, 2, UnitType::Giant, at(4, 6), N);
    played(&mut game, attack(at(3, 5), at(5, 5)), |s| {
        assert_eq!((faces(s, at(3, 5)), faces(s, at(5, 5)), faces(s, at(4, 6))), (NE, W, SW));
    });
}

#[test]
fn a_stomp_turns_its_victims_and_leaves_the_ship_facing_the_first() {
    let mut game = board();
    know(&mut game, 1, TechnologyType::Fishing);
    water(&mut game, &[at(4, 5), at(5, 5)]);
    put(&mut game, 1, UnitType::Juggernaut, at(4, 5), S);
    for (x, y) in [(6, 4), (6, 6), (5, 6)] {
        put(&mut game, 2, UnitType::Giant, at(x, y), N);
    }
    played(&mut game, step(at(4, 5), at(5, 5)), |s| {
        // The first is (5, 6), west of the other two.
        assert_eq!(faces(s, at(5, 5)), N);
        assert_eq!((faces(s, at(6, 4)), faces(s, at(6, 6)), faces(s, at(5, 6))), (NW, SW, S));
    });
}

#[test]
fn boarding_and_landing_turn_a_unit_as_any_move_does() {
    let mut game = board();
    know(&mut game, 1, TechnologyType::Fishing);
    water(&mut game, &[at(5, 5), at(5, 4)]);
    game.state.tiles.get_mut(&at(5, 5)).unwrap().owner = 1;
    let _ = create_structure(&mut game.state, at(5, 5), StructureType::Port, 1);
    put(&mut game, 1, UnitType::Warrior, at(4, 6), N);
    played(&mut game, step(at(4, 6), at(5, 5)), |s| {
        let ship = get_true_unit_at(s, at(5, 5)).unwrap();
        assert_eq!((ship.unit_type, ship.direction), (UnitType::Raft, SE));
    });
    let mut game = board();
    water(&mut game, &[at(5, 5), at(5, 4)]);
    put(&mut game, 1, UnitType::Raft, at(5, 5), N);
    game.state.tribes.get_mut(&1).unwrap().units[0].passenger_type = Some(UnitType::Warrior);
    played(&mut game, step(at(5, 5), at(6, 5)), |s| {
        let landed = get_true_unit_at(s, at(6, 5)).unwrap();
        assert_eq!((landed.unit_type, landed.direction), (UnitType::Warrior, E));
    });
}

#[test]
fn a_tentacle_hit_turns_both_units_to_each_other() {
    let mut game = board();
    put(&mut game, 1, UnitType::Rider, at(4, 4), S);
    hardy(&mut game, 1);
    put(&mut game, 2, UnitType::Jelly, at(7, 5), N);
    let _ = polyfish::actions::tentacles::update_tentacles(&mut game.state);
    played(&mut game, step(at(4, 4), at(6, 4)), |s| {
        assert!(get_true_unit_at(s, at(6, 4)).unwrap().health < 100.0, "it was hit");
        assert_eq!((faces(s, at(6, 4)), faces(s, at(7, 5))), (NE, SW));
    });
}

#[test]
fn an_explosion_leaves_its_victims_without_a_facing() {
    let mut game = board();
    put(&mut game, 1, UnitType::Doomux, at(4, 4), S);
    game.state.tribes.get_mut(&1).unwrap().units[0].created_turn = 4;
    put(&mut game, 2, UnitType::Giant, at(5, 5), N);
    put(&mut game, 2, UnitType::Giant, at(6, 6), N);
    played(&mut game, Action::from_move(&ExplodeMove::new(at(4, 4))).unwrap(), |s| {
        assert_eq!((faces(s, at(5, 5)), faces(s, at(6, 6))), (NONE, N));
    });
}

#[test]
fn a_conversion_turns_both_units() {
    let mut game = board();
    put(&mut game, 1, UnitType::MindBender, at(4, 4), S);
    put(&mut game, 2, UnitType::Warrior, at(3, 5), N);
    played(&mut game, attack(at(4, 4), at(3, 5)), |s| {
        assert_eq!((faces(s, at(4, 4)), faces(s, at(3, 5))), (NW, SE));
        assert_eq!(get_true_unit_at(s, at(3, 5)).unwrap().owner, 1);
    });
}

#[test]
fn a_unit_that_bumps_into_a_hidden_one_turns_to_it() {
    let mut game = board();
    put(&mut game, 1, UnitType::Rider, at(4, 4), S);
    put(&mut game, 2, UnitType::Cloak, at(5, 4), N);
    game.state.tribes.get_mut(&2).unwrap().units[0].effects.insert(UnitEffect::Invisible);
    played(&mut game, step(at(4, 4), at(5, 4)), |s| {
        assert_eq!((faces(s, at(4, 4)), faces(s, at(5, 4))), (E, N));
        assert!(!get_true_unit_at(s, at(5, 4)).unwrap().effects.contains(&UnitEffect::Invisible));
    });
}

#[test]
fn an_infiltration_turns_the_garrison_away_and_the_daggers_to_the_city() {
    let mut game = board();
    put(&mut game, 2, UnitType::Giant, at(9, 9), N);
    put(&mut game, 1, UnitType::Cloak, at(8, 9), S);
    for (x, y) in (8..=10).flat_map(|x| (8..=10).map(move |y| (x, y))) {
        let tile = game.state.tiles.get_mut(&at(x, y)).unwrap();
        tile.owner = 2;
        tile.ruling_city_coords = Some(Coords::from_index(at(9, 9), SIZE));
    }
    let before = json(&game.state);
    let undo = infiltrate_city(&mut game.state, 1, 0, at(9, 9));
    assert_eq!(faces(&game.state, at(9, 9)), SW);
    let size = game.state.settings.size;
    let daggers: Vec<_> = game.state.tribes[&1].units.iter().filter(|u| u.unit_type == UnitType::Dagger).collect();
    assert_eq!(daggers.len(), 4);
    for dagger in daggers {
        let (dx, dy) = (9 - dagger.coords.idx % size, 9 - dagger.coords.idx / size);
        let expected = [(-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1)]
            .iter()
            .position(|&d| d == (dx, dy))
            .unwrap() as i32;
        assert_eq!(dagger.direction, expected, "the Dagger on {}", dagger.coords.idx);
    }
    undo(&mut game.state);
    same(&before, &json(&game.state), "it");
}

#[test]
fn a_giant_pushes_its_own_unit_the_way_it_faces() {
    for (direction, (x, y)) in [
        (SW, (1, 5)),
        (W, (1, 6)),
        (NW, (1, 7)),
        (N, (2, 7)),
        (NE, (3, 7)),
        (E, (3, 6)),
        (SE, (3, 5)),
        (S, (2, 5)),
        (NONE, (1, 5)),
    ] {
        let mut game = board();
        put(&mut game, 1, UnitType::Warrior, at(2, 6), direction);
        let giant = earn_a_giant(&mut game);
        played(&mut game, giant, |s| {
            assert_eq!(get_true_unit_at(s, at(x, y)).unwrap().unit_type, UnitType::Warrior, "{direction}");
            assert_eq!(faces(s, at(x, y)), direction % 8, "a pushed unit faces the way it went");
            assert_eq!(get_true_unit_at(s, at(2, 6)).unwrap().unit_type, UnitType::Giant);
            assert_eq!(faces(s, at(2, 6)), E, "the giant is new");
        });
    }
}

#[test]
fn another_players_unit_goes_the_opposite_way() {
    let mut game = board();
    put(&mut game, 2, UnitType::Warrior, at(5, 5), NE);
    let pushed = push_unit(&mut game.state, at(5, 5)).unwrap();
    assert_eq!(faces(&game.state, at(4, 4)), SW);
    (pushed.undo)(&mut game.state);
    assert_eq!(faces(&game.state, at(5, 5)), NE);
}

#[test]
fn taken_tiles_are_passed_over_left_then_right() {
    let mut game = board();
    put(&mut game, 1, UnitType::Warrior, at(5, 5), N);
    // N, NW, NE, W, E, SW, SE, S.
    for (x, y) in [(5, 6), (4, 6), (6, 6), (4, 5), (6, 5), (4, 4), (6, 4), (5, 4)] {
        let undo = push_unit(&mut game.state, at(5, 5)).unwrap().undo;
        assert!(get_true_unit_at(&game.state, at(x, y)).is_some(), "({x}, {y})");
        undo(&mut game.state);
        game.state.tiles.get_mut(&at(x, y)).unwrap().terrain_type = TerrainType::Mountain;
    }
    // With no tile left it dies, and is no casualty of its player.
    let before = json(&game.state);
    let undo = push_unit(&mut game.state, at(5, 5)).unwrap().undo;
    assert_eq!((game.state.tribes[&1].units.len(), game.state.tribes[&1].casualties), (0, 0));
    undo(&mut game.state);
    same(&before, &json(&game.state), "it");
    game.state.settings.facing = false;
    let _ = push_unit(&mut game.state, at(5, 5)).unwrap().undo;
    assert_eq!((game.state.tribes[&1].units.len(), game.state.tribes[&1].casualties), (0, 1), "the old rule");
}

/// Push the unit on (5, 5), say where it goes (`None`: it dies), and take the push back.
fn pushed_to(game: &mut Game) -> Option<(i32, i32)> {
    let before = json(&game.state);
    let owner = get_true_unit_at(&game.state, at(5, 5)).unwrap().owner;
    let count = game.state.tribes[&owner].units.len();
    let undo = push_unit(&mut game.state, at(5, 5)).unwrap().undo;
    // The one unit of its player that stands where none of them stood.
    let units = &game.state.tribes[&owner].units;
    let to = (units.len() == count).then(|| {
        let there = units.iter().find(|u| u.coords.idx != at(5, 5) && !stood(&before, owner, u.coords.idx)).unwrap();
        (there.coords.x, there.coords.y)
    });
    undo(&mut game.state);
    same(&before, &json(&game.state), "it");
    to
}

/// Whether a unit of the player stood on the tile.
fn stood(before: &serde_json::Value, owner: i32, idx: i32) -> bool {
    let units = before["tribes"][owner.to_string()]["units"].as_array().unwrap();
    units.iter().any(|u| u["coords"]["idx"].as_i64() == Some(idx.into()))
}

fn terrain(game: &mut Game, idx: i32, kind: TerrainType) {
    game.state.tiles.get_mut(&idx).unwrap().terrain_type = kind;
}

#[test]
fn a_ship_at_sea_passes_over_the_first_free_land_tile_only() {
    let mut game = board();
    know(&mut game, 1, TechnologyType::Fishing);
    water(&mut game, &[at(5, 5), at(5, 4)]);
    put(&mut game, 1, UnitType::Raft, at(5, 5), N);
    game.state.tribes.get_mut(&1).unwrap().units[0].passenger_type = Some(UnitType::Warrior);
    // N is kept for last, NW is the next tile: land, and it goes there although (5, 4) is water.
    assert_eq!(pushed_to(&mut game), Some((4, 6)));
    terrain(&mut game, at(4, 6), TerrainType::Water);
    assert_eq!(pushed_to(&mut game), Some((4, 6)));
    // With NW taken too it is NE's turn.
    put(&mut game, 1, UnitType::Warrior, at(4, 6), N);
    assert_eq!(pushed_to(&mut game), Some((6, 6)));
    // A taken tile isn't the one kept for last: with N taken NW is, so NE comes first.
    game.state.tribes.get_mut(&1).unwrap().units[1].coords = Coords::from_index(at(5, 6), SIZE);
    terrain(&mut game, at(4, 6), TerrainType::Field);
    assert_eq!(pushed_to(&mut game), Some((6, 6)));
    // If nothing else is left it lands on the tile kept for last, or dies if it can't land there either.
    game.state.tribes.get_mut(&1).unwrap().units.pop();
    for (x, y) in [(4, 6), (6, 6), (4, 5), (6, 5), (4, 4), (6, 4), (5, 4)] {
        terrain(&mut game, at(x, y), TerrainType::Mountain);
    }
    assert_eq!(pushed_to(&mut game), Some((5, 6)));
    terrain(&mut game, at(5, 6), TerrainType::Mountain);
    assert_eq!(pushed_to(&mut game), None);
}

#[test]
fn a_pushed_ship_needs_the_technology_for_the_ocean() {
    let mut game = board();
    know(&mut game, 1, TechnologyType::Fishing);
    water(&mut game, &[at(5, 5), at(4, 6)]);
    put(&mut game, 1, UnitType::Raft, at(5, 5), N);
    game.state.tribes.get_mut(&1).unwrap().units[0].passenger_type = Some(UnitType::Warrior);
    terrain(&mut game, at(5, 6), TerrainType::Ocean);
    assert_eq!(pushed_to(&mut game), Some((4, 6)));
    know(&mut game, 1, TechnologyType::Sailing);
    assert_eq!(pushed_to(&mut game), Some((5, 6)));
}

#[test]
fn a_pushed_unit_boards_in_a_port_only_with_fishing() {
    let mut game = board();
    water(&mut game, &[at(5, 6)]);
    game.state.tiles.get_mut(&at(5, 6)).unwrap().owner = 1;
    let _ = create_structure(&mut game.state, at(5, 6), StructureType::Port, 1);
    put(&mut game, 1, UnitType::Warrior, at(5, 5), N);
    assert_eq!(pushed_to(&mut game), Some((4, 6)));
    know(&mut game, 1, TechnologyType::Fishing);
    assert_eq!(pushed_to(&mut game), Some((5, 6)));
    let _ = push_unit(&mut game.state, at(5, 5)).unwrap().undo;
    assert_eq!(get_true_unit_at(&game.state, at(5, 6)).unwrap().unit_type, UnitType::Raft);
}

#[test]
fn a_unit_is_pushed_onto_a_bridge_along_it_or_over_a_road() {
    let mut game = board();
    // A bridge on (5, 6) that leads from west to east; the unit stands south of it.
    water(&mut game, &[at(5, 6), at(5, 7)]);
    let _ = create_structure(&mut game.state, at(5, 6), StructureType::Bridge, 1);
    put(&mut game, 1, UnitType::Warrior, at(5, 5), N);
    assert_eq!(polyfish::moves::build::bridge_span(&game.state, at(5, 6)), 2);
    assert_eq!(pushed_to(&mut game), Some((4, 6)), "not from its side");
    // Over a road on (4, 6), which is next to both, it takes two steps of half a move.
    for idx in [at(5, 5), at(4, 6)] {
        game.state.tiles.get_mut(&idx).unwrap().has_road = true;
    }
    assert_eq!(pushed_to(&mut game), Some((5, 6)), "over a road");
    // Not through an enemy's zone of control: that ends the move.
    put(&mut game, 2, UnitType::Warrior, at(3, 7), S);
    assert_eq!(pushed_to(&mut game), Some((4, 6)), "the road is watched");
}

#[test]
fn a_shark_isnt_pushed_onto_land() {
    let mut game = board();
    know(&mut game, 1, TechnologyType::Climbing);
    water(&mut game, &[at(5, 5), at(4, 4)]);
    put(&mut game, 1, UnitType::Shark, at(5, 5), N);
    terrain(&mut game, at(5, 6), TerrainType::Mountain);
    assert_eq!(pushed_to(&mut game), Some((4, 4)));
}

#[test]
fn a_cloak_isnt_pushed_onto_an_opponents_city() {
    let mut game = board();
    let idx = at(5, 6);
    game.state.tiles.get_mut(&idx).unwrap().owner = 2;
    let city = CityState { idx, owner: 2, level: 1, production: 1, ..CityState::default() };
    game.state.tribes.get_mut(&2).unwrap().cities.push(city);
    put(&mut game, 1, UnitType::Warrior, at(5, 5), N);
    assert_eq!(pushed_to(&mut game), Some((5, 6)));
    game.state.tribes.get_mut(&1).unwrap().units.clear();
    put(&mut game, 1, UnitType::Cloak, at(5, 5), N);
    assert_eq!(pushed_to(&mut game), Some((4, 6)));
}

#[test]
fn a_pushed_unit_goes_where_its_player_has_been() {
    let mut game = board();
    put(&mut game, 2, UnitType::Warrior, at(5, 5), S);
    game.state.tiles.get_mut(&at(5, 6)).unwrap().explorers.retain(|&p| p != 2);
    assert_eq!(pushed_to(&mut game), Some((4, 6)));
    // What the other player has explored and researched isn't in a player's view: there its units still go somewhere, a
    // ship on by water.
    game.state.settings._fow = true;
    for ship in [false, true] {
        if ship {
            game.state.tribes.get_mut(&2).unwrap().units.clear();
            know(&mut game, 2, TechnologyType::Fishing);
            water(&mut game, &[at(5, 5), at(4, 6)]);
            put(&mut game, 2, UnitType::Raft, at(5, 5), S);
            game.state.tribes.get_mut(&2).unwrap().units[0].passenger_type = Some(UnitType::Warrior);
        }
        let mut view = polyfish::research::observation(&game, 1);
        assert_eq!(view.state.tiles[&at(5, 5)].explorers.len(), 1);
        assert!(view.state.tribes[&2].tech_vanilla.is_empty());
        let to = if ship { at(4, 6) } else { at(5, 6) };
        let undo = push_unit(&mut view.state, at(5, 5)).unwrap().undo;
        assert!(get_true_unit_at(&view.state, to).is_some());
        undo(&mut view.state);
    }
}

#[test]
fn a_hidden_enemy_comes_into_view_before_it_is_pushed() {
    for (facing, peace, hidden_after) in [(true, false, false), (true, true, true), (false, false, true)] {
        let mut game = board();
        game.state.settings.facing = facing;
        put(&mut game, 2, UnitType::Cloak, at(5, 5), if facing { N } else { 0 });
        game.state.tribes.get_mut(&2).unwrap().units[0].effects.insert(UnitEffect::Invisible);
        if peace {
            for (a, b) in [(1, 2), (2, 1)] {
                let relation = DiplomacyRelationState { state: 1, ..DiplomacyRelationState::default() };
                game.state.tribes.get_mut(&a).unwrap().relations.insert(b, relation);
            }
        }
        let before = json(&game.state);
        let undo = push_unit(&mut game.state, at(5, 5)).unwrap().undo;
        let unit = &game.state.tribes[&2].units[0];
        assert_eq!(unit.effects.contains(&UnitEffect::Invisible), hidden_after, "facing {facing}, peace {peace}");
        assert_ne!(unit.coords.idx, at(5, 5));
        undo(&mut game.state);
        same(&before, &json(&game.state), "it");
    }
}

#[test]
fn a_saved_game_keeps_the_setting_and_the_facings() {
    let mut game = board();
    put(&mut game, 1, UnitType::Warrior, at(2, 6), W);
    let giant = earn_a_giant(&mut game);
    let mut loaded = Game::from_json(&game.to_json().unwrap()).unwrap();
    assert!(loaded.state.settings.facing);
    played(&mut loaded, giant, |s| assert_eq!(faces(s, at(1, 6)), W));
    // A save from before the rule has no such word, and keeps the old one.
    let mut old = json(&game.state);
    old["settings"].as_object_mut().unwrap().remove("facing").unwrap();
    assert!(!serde_json::from_value::<GameState>(old).unwrap().settings.facing);
    game.state.settings.facing = false;
    assert!(json(&game.state)["settings"].get("facing").is_none());
}

/// Walk through a random game. Every few steps each legal action is tried and taken back, one level deeper for some.
fn walk(tribes: [TribeType; 2], map_type: MapType, seed: i64, keep: bool, steps: usize) -> (usize, usize) {
    let settings = polyfish::mapgen::MapGenSettings {
        size: MapSize::Tiny,
        map_type,
        tribes: tribes.to_vec(),
        seed,
        ..Default::default()
    };
    let mut game = Game::new();
    game.state = polyfish::mapgen::generate(settings);
    game.state.settings.max_turns = 30;
    if keep {
        facing::keep(&mut game.state);
    }
    game.post_load();
    for tribe in game.state.tribes.values_mut() {
        tribe.stars = 60;
    }
    let mut rng = StdRng::seed_from_u64(seed as u64);
    let (mut tried, mut turned) = (0, 0);
    for done in 0..steps {
        if game.state.settings._game_over {
            break;
        }
        let legal: Vec<Action> =
            game.legal_moves().iter().map(|m| Action::from_move(m.as_ref()).expect("move identity")).collect();
        if legal.is_empty() {
            break;
        }
        if done % 5 == 0 {
            let before = json(&game.state);
            for action in &legal {
                let undo = game.simulate(action, TurnRotation::SamePlayer).unwrap();
                tried += 1;
                let reply = game.legal_moves();
                if !game.state.settings._game_over && !reply.is_empty() {
                    let second = Action::from_move(reply[rng.random_range(0..reply.len())].as_ref()).unwrap();
                    let between = json(&game.state);
                    let undo = game.simulate(&second, TurnRotation::SamePlayer).unwrap();
                    undo(&mut game.state);
                    same(&between, &json(&game.state), &format!("seed {seed}: {second:?} after {action:?}"));
                }
                undo(&mut game.state);
                same(&before, &json(&game.state), &format!("seed {seed}: {action:?}"));
            }
            let read = Game::from_json(&game.to_json().unwrap()).unwrap();
            for (id, tribe) in &game.state.tribes {
                let facings = |t: &TribeState| t.units.iter().map(|u| u.direction).collect::<Vec<_>>();
                assert_eq!(facings(tribe), facings(&read.state.tribes[id]));
            }
        }
        // End Turn only one time in four, so that turns fill up.
        let mut action = &legal[rng.random_range(0..legal.len())];
        if *action == Action::EndTurn && rng.random_range(0..4) > 0 {
            action = &legal[rng.random_range(0..legal.len())];
        }
        let _ = game.play(action).unwrap();
        for unit in game.state.tribes.values().flat_map(|t| &t.units) {
            assert!((0..=8).contains(&unit.direction));
            turned += (unit.direction != 0) as usize;
        }
    }
    (tried, turned)
}

const PAIRS: [([TribeType; 2], MapType); 6] = [
    ([TribeType::Bardur, TribeType::Bardur], MapType::Drylands),
    ([TribeType::Imperius, TribeType::Kickoo], MapType::Archipelago),
    ([TribeType::Aquarion, TribeType::Vengir], MapType::Lakes),
    ([TribeType::Elyrion, TribeType::Bardur], MapType::Drylands),
    ([TribeType::Polaris, TribeType::Luxidoor], MapType::Continents),
    ([TribeType::Cymanti, TribeType::Bardur], MapType::Drylands),
];

#[test]
fn every_action_is_taken_back() {
    for (tribes, map_type) in PAIRS {
        let (tried, turned) = walk(tribes, map_type, 1, true, 60);
        assert!(tried > 100 && turned > 100, "{tribes:?}: {tried} actions, {turned} facings");
    }
}

#[test]
fn without_the_setting_no_unit_has_a_facing() {
    for (tribes, map_type) in PAIRS {
        assert_eq!(walk(tribes, map_type, 2, false, 60).1, 0, "{tribes:?}");
    }
}

// The same walk through 20 longer games of each pair. On demand:
//   cargo test --release --test unit_facing -- --ignored
#[test]
#[ignore]
fn every_action_is_taken_back_in_long_games() {
    let games: Vec<_> = (10..30).flat_map(|seed| PAIRS.map(|(tribes, map_type)| (tribes, map_type, seed))).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let tried = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            scope.spawn(|| {
                while let Some(&(tribes, map_type, seed)) =
                    games.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let (n, _) = walk(tribes, map_type, seed, true, 400);
                    tried.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                }
            });
        }
    });
    eprintln!("{} actions tried and taken back in {} games", tried.into_inner(), games.len());
}
