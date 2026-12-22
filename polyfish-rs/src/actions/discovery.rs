// Modified in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 13, S8): `predict_explorer` on dense per-tile
// arrays; the original stays as `predict_explorer_reference`, the oracle of `tests/explorer_dense.rs`.
// Modified 2026-12-21 (Polytopia-Bot plan 13, S13): each step scores only the tiles it may step to, from fog scores kept
// up to date as tiles are revealed, in place of scoring and spreading over the whole board.
// Modified 2026-12-22 (Polytopia-Bot plan 13, S15): `capital_vision_if_any` says when capital vision explores nothing.
//! Discovery actions

use crate::actions::city::add_population;
use crate::actions::{UndoCallback, chain_undos};
use crate::functions::{get_adjacent_indices, get_capital_city};
use crate::settings::has_skill;
use crate::states::{GameState, PlayerId, UnitState};
use crate::types::{SkillType, StructureType, TerrainType};

/// Discover tiles around a unit or specific tiles
pub fn discover_tiles(
    state: &mut GameState,
    tribe_id: PlayerId,
    unit: Option<&UnitState>,
    tile_indices: Option<Vec<i32>>,
) -> UndoCallback {
    explore(state, tribe_id, unit, tile_indices, true)
}

/// Rules v123 (Polytopia-Bot plan 11, row V7): with Diplomacy, the capital tiles of every tribe the mover has met
/// are explored (the game's capital vision). The game checks it after every action, after the meeting check, and
/// meets nobody through it (a tribe seen this way is met by the next action's check), so this explores without
/// calling `try_discover_other_tribes`.
pub fn capital_vision(state: &mut GameState) -> UndoCallback {
    capital_vision_if_any(state).unwrap_or_else(|| Box::new(|_| {}))
}

/// Polytopia-Bot plan 13, S15: [`capital_vision`], `None` where it explores nothing (and so changes nothing).
pub(crate) fn capital_vision_if_any(state: &mut GameState) -> Option<UndoCallback> {
    if !state.settings._fow {
        return None;
    }
    let pov_id = state.settings.current_player_turn_id;
    let tribe = state.tribes.get(&pov_id)?;
    if tribe.known_players.is_empty()
        || !crate::settings::technology::has_technology(
            &tribe.tech_vanilla,
            crate::types::TechnologyType::Diplomacy,
        )
    {
        return None;
    }
    let mut capitals: Vec<i32> = state
        .tiles
        .iter()
        .filter(|(_, t)| {
            t.capital_of > 0
                && t.capital_of != pov_id
                && tribe.known_players.contains(&t.capital_of)
                && !t.explorers.contains(&pov_id)
        })
        .map(|(idx, _)| *idx)
        .collect();
    if capitals.is_empty() {
        return None;
    }
    capitals.sort_unstable();
    Some(explore(state, pov_id, None, Some(capitals), false))
}

/// Explore `tiles` for `tribe_id`, who need not be the mover, without the meeting check (T3's `economy::discover`).
/// Rules v123 (Polytopia-Bot plan 11, row D3): an embassy explores around the host's capital for its builder, and the
/// builder's capital for a host with Diplomacy.
pub fn explore_for(state: &mut GameState, tribe_id: PlayerId, mut tiles: Vec<i32>) -> UndoCallback {
    if !state.settings._fow || tiles.is_empty() {
        return Box::new(|_| {});
    }
    tiles.sort_unstable();
    tiles.dedup();
    explore(state, tribe_id, None, Some(tiles), false)
}

fn explore(
    state: &mut GameState,
    tribe_id: PlayerId,
    unit: Option<&UnitState>,
    tile_indices: Option<Vec<i32>>,
    meet: bool,
) -> UndoCallback {
    let pov_id = tribe_id;

    // Determine tiles to reveal
    let tiles_to_check = if let Some(indices) = tile_indices {
        indices
    } else if let Some(u) = unit {
        let range = if has_skill(u.unit_type, SkillType::Scout)
            || state
                .tiles
                .get(&u.coords.idx)
                .map(|t| t.terrain_type == TerrainType::Mountain)
                .unwrap_or(false)
        {
            2
        } else {
            1
        };
        let mut adj = get_adjacent_indices(state, u.coords.idx, range);
        adj.push(u.coords.idx);
        adj
    } else {
        Vec::new()
    };

    // Filter to tiles not yet explored by this player — nor already credited
    // earlier in the current simulation line (see `_sim_explored` below).
    let simulating = !state.settings._are_you_sure;
    let newly_discovered: Vec<i32> = tiles_to_check
        .into_iter()
        .filter(|&idx| {
            let unexplored = state
                .tiles
                .get(&idx)
                .map(|t| !t.explorers.contains(&pov_id))
                .unwrap_or(false);
            unexplored
                && !(simulating
                    && state
                        .settings
                        ._sim_explored
                        .get(&pov_id)
                        .map_or(false, |s| s.contains(&idx)))
        })
        .collect();

    if newly_discovered.is_empty() {
        return Box::new(|_| {});
    }

    let mut undos: Vec<UndoCallback> = Vec::new();

    // Update score
    let score_gain = 5 * newly_discovered.len() as i32;
    if let Some(tribe) = state.tribes.get_mut(&pov_id) {
        tribe.score += score_gain;
    }
    undos.push(Box::new(move |s: &mut GameState| {
        if let Some(tribe) = s.tribes.get_mut(&pov_id) {
            tribe.score -= score_gain;
        }
    }));

    if simulating {
        // Exploration score without revelation: the search may know THAT a
        // direction reveals K tiles (fog placement is player-visible), never
        // WHAT is under them — `explorers` stays untouched, so features and
        // legal-move gen keep seeing fog. The shadow set makes the credit
        // once-per-tile per simulation line (unwound by the undo), instead of
        // re-crediting the same frontier every time a sim path re-contacts it.
        let credited = newly_discovered;
        let set = state.settings._sim_explored.entry(pov_id).or_default();
        for &idx in &credited {
            set.insert(idx);
        }
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(set) = s.settings._sim_explored.get_mut(&pov_id) {
                for idx in &credited {
                    set.remove(idx);
                }
            }
        }));
    } else {
        for idx in newly_discovered {
            // Mark explored (permanent, no undo)
            if let Some(tile) = state.tiles.get_mut(&idx) {
                tile.explorers.insert(pov_id);

                // Check if lighthouse
                if state.settings.version >= 114 {
                    if let Some(Some(struct_state)) = state.structures.get(&idx) {
                        if struct_state.structure_type == StructureType::Lighthouse {
                            let capital = get_capital_city(state, pov_id);
                            let city = capital.or_else(|| state.tribes.get(&pov_id)?.cities.first());
                            if let Some(city) = city {
                                let notice = state.settings._verbose.then(|| {
                                    let recipient = if capital.is_some() {
                                        "your capital"
                                    } else if city.name.is_empty() {
                                        "your city"
                                    } else {
                                        &city.name
                                    };
                                    format!("Lighthouse discovered. +1 population in {recipient}.")
                                });
                                undos.push(add_population(state, city.idx, 1));
                                state._messages.extend(notice);
                            }
                        }
                    }
                }
            }
        }
    }

    // Check for other tribes (integrated here or called separately)
    if meet {
        undos.push(crate::actions::try_discover_other_tribes(state));
    }

    chain_undos(undos)
}

use std::collections::HashSet;

/// Predict where an explorer will go and return (path, revealed_tiles)
///
/// Modified in the mlhcorapi/Polyfish fork (Polytopia-Bot plan 13, S8): [`predict_explorer_reference`]'s prediction on
/// dense per-tile arrays, in place of SipHash sets and maps (each of the 12 steps scored every fog tile and cloned its
/// map three times). The same path and the same revealed tiles, these in ascending order: the reference returns them in
/// a set's order, which varies between runs, and every caller is order-insensitive. A board whose tile keys fall
/// outside `0..size²`, or a start outside the board, takes the reference.
///
/// Polytopia-Bot plan 13, S13: a step reads the scores of its allowed neighbours only. The reference's three rounds of
/// spreading give a tile the least of `f + 100·d` over the fog tiles within `d ≤ 3` steps (a king's distance on the
/// board), or 1000 if there is none; `f` is a fog tile's own score, from 110 to 173, so the nearest fog tiles always win
/// and the score is `100·d` plus the least `f` at the nearest distance ([`explorer_score_at`]). Each fog score is read
/// from counts of the hidden tiles (and hidden Lighthouses) around it, kept up to date as the prediction reveals tiles.
pub fn predict_explorer(state: &GameState, start_idx: i32) -> (Vec<i32>, Vec<i32>) {
    let size = state.settings.size;
    let n = if size > 0 {
        size as usize * size as usize
    } else {
        0
    };
    let in_board = |idx: i32| idx >= 0 && (idx as usize) < n;
    if n == 0 || !in_board(start_idx) || state.tiles.iter().any(|(&idx, _)| !in_board(idx)) {
        return predict_explorer_reference(state, start_idx);
    }
    let pov_id = state.settings.current_player_turn_id;
    // The board's tiles, and the player's view (as the reference's `current_visible`).
    let mut present = vec![false; n];
    let mut visible = vec![false; n];
    for (&idx, tile) in state.tiles.iter() {
        present[idx as usize] = true;
        visible[idx as usize] = tile.explorers.contains(&pov_id);
    }
    let mut explored = vec![false; n];
    // Lighthouses count in a fog tile's score from version 114 (as `score_fog_tile`).
    let lighthouse: Vec<bool> = if state.settings.version >= 114 {
        (0..n as i32)
            .map(|i| {
                matches!(state.structures.get(&i), Some(Some(s)) if s.structure_type == StructureType::Lighthouse)
            })
            .collect()
    } else {
        vec![false; n]
    };
    // For each tile, the hidden tiles and hidden Lighthouses within 2 steps of it, itself included.
    let mut fog = FogCounts {
        hidden: vec![0; n],
        lighthouses: vec![0; n],
    };
    for r in 0..n {
        if !visible[r] {
            fog.add(size, r as i32, lighthouse[r], 1);
        }
    }
    let mut path_indices: Vec<i32> = vec![start_idx];
    let mut current_tile = start_idx;
    let mut prev_tile = -1;

    for _ in 0..12 {
        // 1. Neighbors, as `get_allowed_neighbors` with the simulated view.
        let neighbors = allowed_neighbors_dense(state, size, current_tile, &visible);
        if neighbors.is_empty() {
            break; // Poof
        }

        // 2. Their scores, as `calculate_explorer_scores` gives them, and the best one.
        let mut best_score = 10000;
        let mut candidates = Vec::new();

        for &n_idx in &neighbors {
            let mut score = explorer_score_at(size, n_idx, &present, &visible, &fog);

            // Backtracking penalty
            if n_idx == prev_tile {
                score += 1;
            }

            if score < best_score {
                best_score = score;
                candidates.clear();
                candidates.push(n_idx);
            } else if score == best_score {
                candidates.push(n_idx);
            }
        }

        let next_tile = if candidates.is_empty() {
            current_tile
        } else {
            let h = crate::hash::get_hash(state.settings.seed as u32, &[current_tile]);
            let pick = (h as usize) % candidates.len();
            candidates[pick]
        };

        if next_tile == current_tile {
            break;
        }

        prev_tile = current_tile;
        current_tile = next_tile;
        path_indices.push(current_tile);

        // Reveal the tile and its neighbours (range 1).
        for r_idx in crate::functions::adjacent_indices(size, current_tile, 1)
            .chain(std::iter::once(current_tile))
        {
            let r = r_idx as usize;
            if !visible[r] {
                visible[r] = true;
                explored[r] = true;
                fog.add(size, r_idx, lighthouse[r], -1);
            }
        }
    }

    let revealed = (0..n).filter(|&i| explored[i]).map(|i| i as i32).collect();
    (path_indices, revealed)
}

/// Polytopia-Bot plan 13, S13: for each tile, the hidden tiles and the hidden Lighthouses within 2 steps of it (itself
/// included), as `score_fog_tile` counts them.
struct FogCounts {
    hidden: Vec<i32>,
    lighthouses: Vec<i32>,
}

impl FogCounts {
    /// Adds `by` to the counts of every tile within 2 steps of `r`, which is (or stops being) hidden.
    fn add(&mut self, size: i32, r: i32, lighthouse: bool, by: i32) {
        let (x, y) = (r % size, r / size);
        for yy in (y - 2).max(0)..=(y + 2).min(size - 1) {
            for xx in (x - 2).max(0)..=(x + 2).min(size - 1) {
                let j = (yy * size + xx) as usize;
                self.hidden[j] += by;
                if lighthouse {
                    self.lighthouses[j] += by;
                }
            }
        }
    }

    /// The fog tile `j`'s own score (`score_fog_tile`).
    fn score(&self, j: usize) -> i32 {
        fog_tile_score(self.hidden[j], self.lighthouses[j] > 0)
    }
}

/// Polytopia-Bot plan 13, S13: tile `idx`'s score as `calculate_explorer_scores` gives it (read as 1000 where it has
/// none). Its three rounds give the least `f + 100·d` over the fog tiles within `d ≤ 3` steps; since every `f` lies in
/// 110..=173, the fog tiles at the nearest distance always give it.
fn explorer_score_at(size: i32, idx: i32, present: &[bool], visible: &[bool], fog: &FogCounts) -> i32 {
    let (x, y) = (idx % size, idx / size);
    for d in 0..=3 {
        let mut best = i32::MAX;
        for yy in (y - d).max(0)..=(y + d).min(size - 1) {
            let edge_row = (yy - y).abs() == d;
            for xx in (x - d).max(0)..=(x + d).min(size - 1) {
                if !edge_row && (xx - x).abs() != d {
                    continue;
                }
                let j = (yy * size + xx) as usize;
                if present[j] && !visible[j] {
                    best = best.min(fog.score(j));
                }
            }
        }
        if best != i32::MAX {
            return best + 100 * d;
        }
    }
    1000
}

/// `get_allowed_neighbors(state, idx, true, Some(visible))` with the view as a dense array.
fn allowed_neighbors_dense(state: &GameState, size: i32, idx: i32, visible: &[bool]) -> Vec<i32> {
    let pov_id = state.settings.current_player_turn_id;
    let Some(tribe) = state.tribes.get(&pov_id) else {
        return Vec::new();
    };
    crate::functions::adjacent_indices(size, idx, 1)
        .filter(|&n_idx| is_steppable_for_explorer(state, n_idx, tribe, visible[n_idx as usize]))
        .collect()
}

/// The original prediction (the fork's [`predict_explorer`] before plan 13's S8), kept as the oracle of its test.
#[doc(hidden)]
pub fn predict_explorer_reference(state: &GameState, start_idx: i32) -> (Vec<i32>, Vec<i32>) {
    let pov_id = state.settings.current_player_turn_id;
    // Build current visibility from explorers
    let mut current_visible: HashSet<i32> = state
        .tiles
        .iter()
        .filter(|(_, t)| t.explorers.contains(&pov_id))
        .map(|(&idx, _)| idx)
        .collect();
    let mut explored_tiles: HashSet<i32> = HashSet::new();
    let mut path_indices: Vec<i32> = Vec::new();
    let mut current_tile = start_idx;
    let mut prev_tile = -1;

    path_indices.push(current_tile);

    for _ in 0..12 {
        // 1. Calculate scores for all tiles (expensive but deterministic)
        let scores = calculate_explorer_scores(state, &current_visible, pov_id);

        // 2. Identify neighbors and pick the best one
        let neighbors = get_allowed_neighbors(state, current_tile, true, Some(&current_visible));
        if neighbors.is_empty() {
            break; // Poof
        }

        let mut best_score = 10000;
        let mut candidates = Vec::new();

        for &n_idx in &neighbors {
            let mut score = *scores.get(&n_idx).unwrap_or(&1000);

            // Backtracking penalty
            if n_idx == prev_tile {
                score += 1;
            }

            if score < best_score {
                best_score = score;
                candidates.clear();
                candidates.push(n_idx);
            } else if score == best_score {
                candidates.push(n_idx);
            }
        }

        let next_tile = if candidates.is_empty() {
            current_tile
        } else {
            // Deterministic selection using xxhash32 (replaces thread_rng/DefaultHasher)
            let h = crate::hash::get_hash(state.settings.seed as u32, &[current_tile]);

            let pick = (h as usize) % candidates.len();
            candidates[pick]
        };

        if next_tile == current_tile {
            // No progress possible or stuck
            break;
        }

        // Move and reveal
        prev_tile = current_tile;
        current_tile = next_tile;
        path_indices.push(current_tile);

        // Reveal tile and its neighbors (vision range 1 for prediction,
        // mountain reveal happens in discover_tiles action but we predict it here too)
        // Explorer has range 1 (3x3 area)
        let range = 1;

        let mut to_reveal = get_adjacent_indices(state, current_tile, range);
        to_reveal.push(current_tile);

        for r_idx in to_reveal {
            if !current_visible.contains(&r_idx) {
                current_visible.insert(r_idx);
                explored_tiles.insert(r_idx);
            }
        }
    }

    (path_indices, explored_tiles.into_iter().collect())
}

fn calculate_explorer_scores(
    state: &GameState,
    visible: &HashSet<i32>,
    _pov_id: PlayerId,
) -> std::collections::HashMap<i32, i32> {
    let mut scores = std::collections::HashMap::new();

    // 1. Initial scoring for all fog tiles
    // We scan ALL tiles for fog
    for (&idx, _) in &state.tiles {
        if !visible.contains(&idx) {
            scores.insert(idx, score_fog_tile(state, visible, idx));
        }
    }

    // 2. BFS iterations (3 steps)
    for _ in 0..3 {
        let mut next_scores = scores.clone();
        for (&idx, &score) in &scores {
            let adj = get_adjacent_indices(state, idx, 1);
            for n_idx in adj {
                let current_n_score = *next_scores.get(&n_idx).unwrap_or(&1000);
                let new_score = score + 100;
                if new_score < current_n_score {
                    next_scores.insert(n_idx, new_score);
                }
            }
        }
        scores = next_scores;
    }

    scores
}

fn score_fog_tile(state: &GameState, visible: &HashSet<i32>, idx: i32) -> i32 {
    let mut reveal_count = 0;
    let mut has_lighthouse = false;

    // Determine what would be revealed if this tile was uncovered
    // "vision range of the explorer is actually 5 tiles" - wait
    // Actually the wiki says "Scan the area around the explorer for fog tiles
    // to uncover within a movement range of 4 steps"
    // "we actually scan from each fog tile towards the explorer"

    // The 110-173 scoring is based on how many OTHER fog tiles are cleared
    // when THIS fog tile is cleared.
    // Explorers have 5x5 vision (Range 2)
    let adj = get_adjacent_indices(state, idx, 2);
    let mut check_reveal = adj;
    check_reveal.push(idx);

    for r_idx in check_reveal {
        if !visible.contains(&r_idx) {
            reveal_count += 1;
            if state.settings.version >= 114 {
                if let Some(Some(s)) = state.structures.get(&r_idx) {
                    if s.structure_type == StructureType::Lighthouse {
                        has_lighthouse = true;
                    }
                }
            }
        }
    }

    fog_tile_score(reveal_count, has_lighthouse)
}

/// A fog tile's score from what uncovering it would reveal.
fn fog_tile_score(reveal_count: i32, has_lighthouse: bool) -> i32 {
    let reveal_count = reveal_count.clamp(1, 4);

    match (reveal_count, has_lighthouse) {
        (4, true) => 110,
        (3, true) => 120,
        (2, true) => 130,
        (1, true) => 140,
        (4, false) => 143,
        (3, false) => 153,
        (2, false) => 163,
        (1, false) => 173,
        _ => 173, // Should not happen for reveal_count < 1 as we are in a fog tile
    }
}

fn get_allowed_neighbors(
    state: &GameState,
    idx: i32,
    include_unexplored: bool,
    simulated_visible: Option<&HashSet<i32>>,
) -> Vec<i32> {
    let pov_id = state.settings.current_player_turn_id;
    let tribe = match state.tribes.get(&pov_id) {
        Some(t) => t,
        None => return Vec::new(),
    };

    let adj = get_adjacent_indices(state, idx, 1);
    let mut allowed = Vec::new();

    for n_idx in adj {
        // Check visibility using simulation context if provided, otherwise game state
        let is_explored = if let Some(sim_vis) = simulated_visible {
            sim_vis.contains(&n_idx)
        } else {
            state
                .tiles
                .get(&n_idx)
                .map(|t| t.explorers.contains(&pov_id))
                .unwrap_or(false)
        };

        if !include_unexplored && !is_explored {
            continue;
        }

        if is_steppable_for_explorer(state, n_idx, tribe, is_explored) {
            allowed.push(n_idx);
        }
    }

    allowed
}

fn is_steppable_for_explorer(
    state: &GameState,
    idx: i32,
    tribe: &crate::states::TribeState,
    is_explored: bool,
) -> bool {
    use crate::settings::technology::has_technology;
    use crate::types::TechnologyType;

    // Check tile exists
    if state.tiles.get(&idx).is_none() {
        return false;
    }

    // If unexplored, be optimistic - assume it's passable
    // This is for prediction/simulation purposes
    if !is_explored {
        return true;
    }

    // If explored, use FOW-safe terrain access
    let pov_id = state.settings.current_player_turn_id;
    let terrain = crate::fow::get_terrain_at(state, idx, pov_id);

    match terrain {
        TerrainType::None => false,
        TerrainType::Mountain => has_technology(&tribe.tech_vanilla, TechnologyType::Climbing),
        TerrainType::Water => has_technology(&tribe.tech_vanilla, TechnologyType::Sailing),
        TerrainType::Ocean => has_technology(&tribe.tech_vanilla, TechnologyType::Navigation),
        _ => true, // Field, Forest, etc.
    }
}
