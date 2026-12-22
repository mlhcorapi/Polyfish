// Modified in the mlhcorapi/Polyfish fork, 2026-12-16: play and simulate paths bump counters under the `op-counters` feature.
// Modified 2026-12-17 (Polytopia-Bot plan amendment 14): the counter is a span, timed as self-time when profiling.
// Modified 2026-12-20 (Polytopia-Bot plan 13, S1 and S2): state stamps (fresh on every change made here, restored by no
// undo), `clone_for_mcts` restamps, and the kept-decision module; `new`, `post_load` and `decision` name an unnamed
// state.
// Modified 2026-12-21 (Polytopia-Bot plan 13, S11): the explored check of rules v123 row E5 compares explorer masks
// before counting them (`game/explored.rs`).
// Modified 2026-12-22 (Polytopia-Bot plan 13, S15): `simulate_generated_memo` takes the explored check's answer from a
// kept move's memo when it holds one, skips capital vision and the monument check where the memo knows they change
// nothing, and gives back what the memo did not hold (`game/kept.rs`).
//! Main Game struct
//!
//! This is the primary interface for running the Polytopia simulation.
//! Translated from the TypeScript Game class.

use crate::actions::{
    self, UndoCallback, end_unit_turn, gain_stars, has_effect, start_unit_turn,
    try_discover_other_tribes, update_exploration,
};
use crate::functions::{
    get_adjacent_indices, get_chebyshev_distance, get_pov_tribe, get_total_production, is_game_over,
    sync_scores,
};
use crate::moves::{Move, MoveExecution, generate_legal_moves};
use crate::settings::has_technology;
use crate::states::*;
use crate::types::*;
use std::fs;
use std::path::Path;

mod decision;
mod explored;
mod kept;
pub use decision::{Action, ActionError, Decision, TurnRotation};
pub use kept::{KeptDecision, KeptMove, StateStamp, set_shadow, shadow};
pub(crate) use kept::step_path;
use kept::{MoveAnswers, unless_known_noop};

/// Starting owner ID (first player)
pub const STARTING_OWNER_ID: PlayerId = 1;

/// Diagnostic: how many EndTurn edges MCTS actually simulates (i.e. how often
/// search crosses a turn boundary in-tree). Read/reset by self_play's summary.
pub static SIM_END_TURN_EDGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Tri-state (0 = not yet resolved, 1 = off, 2 = on) so the environment
/// default is read lazily and an explicit `set_adversarial_search` always wins.
static ADVERSARIAL_SEARCH: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether in-tree `EndTurn` hands control to the next player instead of
/// cycling straight back to the mover. Off by default; enable with
/// `POLYFISH_ADVERSARIAL_SEARCH=1` or `set_adversarial_search(true)`.
pub fn adversarial_search() -> bool {
    use std::sync::atomic::Ordering;
    match ADVERSARIAL_SEARCH.load(Ordering::Relaxed) {
        2 => true,
        1 => false,
        _ => {
            let on = std::env::var("POLYFISH_ADVERSARIAL_SEARCH")
                .map(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes" | "on"))
                .unwrap_or(false);
            ADVERSARIAL_SEARCH.store(if on { 2 } else { 1 }, Ordering::Relaxed);
            on
        }
    }
}

/// Override the adversarial-search switch for this process. Set it before any
/// search starts; every backend reads it on each in-tree `EndTurn`.
pub fn set_adversarial_search(on: bool) {
    ADVERSARIAL_SEARCH.store(
        if on { 2 } else { 1 },
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// The main game controller
///
/// Provides the interface for loading game states, playing moves, and managing turns.
#[derive(Debug)]
pub struct Game {
    pub state: GameState,
}

impl Game {
    /// Create a new game with default state
    pub fn new() -> Self {
        let mut state = GameState::default();
        state.initial_seed = state.settings.seed;
        let mut game = Self { state };
        game.restamp(); // a new state gets a name (plan 13)
        game
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut value: serde_json::Value = serde_json::from_str(json)?;
        
        let mut extracted_units = Vec::new();

        // Handle JS map wrapper if it exists (e.g. from raw scraper JSON)
        if let Some(serde_json::Value::Object(mut map)) = value.as_object_mut().and_then(|obj| obj.remove("map")) {
            for key in ["tiles", "structures", "resources"] {
                if let Some(items) = map.remove(key) {
                    let converted = if let Some(arr) = items.as_array() {
                        let mut obj = serde_json::Map::new();
                        for item in arr {
                            let mut item = item.clone();
                            if let Some(item_obj) = item.as_object_mut() {
                                // Extract unit if present
                                if let Some(mut unit_val) = item_obj.remove("unit") {
                                    if let Some(unit_obj) = unit_val.as_object_mut() {
                                        if !unit_obj.contains_key("coords") {
                                            let x = unit_obj.get("x").cloned().unwrap_or(serde_json::json!(0));
                                            let y = unit_obj.get("y").cloned().unwrap_or(serde_json::json!(0));
                                            let idx = unit_obj.get("idx").cloned().unwrap_or(serde_json::json!(0));
                                            unit_obj.insert("coords".to_string(), serde_json::json!({
                                                "x": x,
                                                "y": y,
                                                "idx": idx
                                            }));
                                        }
                                        extracted_units.push(unit_val.clone());
                                    }
                                }

                                // Inject coords if missing
                                if !item_obj.contains_key("coords") {
                                    let x = item_obj.get("x").cloned().unwrap_or(serde_json::json!(0));
                                    let y = item_obj.get("y").cloned().unwrap_or(serde_json::json!(0));
                                    let idx = item_obj.get("idx").cloned().unwrap_or(serde_json::json!(0));
                                    item_obj.insert("coords".to_string(), serde_json::json!({
                                        "x": x,
                                        "y": y,
                                        "idx": idx
                                    }));
                                }
                                if let Some(idx_val) = item_obj.get("idx").and_then(|i| i.as_i64()) {
                                    obj.insert(idx_val.to_string(), item);
                                }
                            }
                        }
                        serde_json::Value::Object(obj)
                    } else {
                        items
                    };
                    if let Some(root_obj) = value.as_object_mut() {
                        root_obj.insert(key.to_string(), converted);
                    }
                }
            }
        }

        // Append extracted units to their respective tribes
        if !extracted_units.is_empty() {
            if let Some(root_obj) = value.as_object_mut() {
                let tribes_val = root_obj.entry("tribes").or_insert_with(|| serde_json::json!({}));
                if let Some(tribes_obj) = tribes_val.as_object_mut() {
                    for unit in extracted_units {
                        if let Some(owner) = unit.get("owner").and_then(|o| o.as_i64()) {
                            let tribe_val = tribes_obj.entry(owner.to_string()).or_insert_with(|| {
                                serde_json::json!({
                                    "id": owner,
                                    "type": 0
                                })
                            });
                            if let Some(tribe_obj) = tribe_val.as_object_mut() {
                                let units_arr = tribe_obj.entry("units").or_insert_with(|| serde_json::json!([]));
                                if let Some(arr) = units_arr.as_array_mut() {
                                    arr.push(unit);
                                }
                            }
                        }
                    }
                }
            }
        }

        let state: GameState = serde_json::from_value(value)?;
        state
            .validate_mapgen_profile()
            .map_err(serde::de::Error::custom)?;
        let mut game = Self { state };
        game.post_load();
        Ok(game)
    }

    /// Load game state from a JSON file
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self, Box<dyn std::error::Error>> {
        let json = fs::read_to_string(path)?;
        let game = Self::from_json(&json)?;
        Ok(game)
    }

    /// Post-load initialization (visibility, coord indices, etc.)
    pub fn post_load(&mut self) {
        let map_size = self.state.settings.size;

        // 1. Compute coord indexes for all tiles
        for (_idx, tile) in self.state.tiles.iter_mut() {
            tile.coords.compute_idx(map_size);
            // if *idx == 147 && tile.owner != 0 {
            //     println!("🐛 Tile 147 is already owned by {}!", tile.owner);
            // }
            if let Some(ref mut rc) = tile.ruling_city_coords {
                rc.compute_idx(map_size);
            }
        }

        // 2. Compute coord indices and scale health for units
        for tribe in self.state.tribes.values_mut() {
            for unit in &mut tribe.units {
                unit.coords.compute_idx(map_size);
                unit.prev_coords.compute_idx(map_size);
                if let Some(ref mut hc) = unit.home_coords {
                    hc.compute_idx(map_size);
                }

                // Set tile unit owner correctly
                if let Some(tile) = self.state.tiles.get_mut(&unit.coords.idx) {
                    tile._unit_owner_id = Some(unit.owner);
                }
            }
            tribe.starting_tile_coords.compute_idx(map_size);
        }

        // 3. Calculate _territory for cities
        let mut territory_updates = Vec::new();
        for tribe in self.state.tribes.values() {
            for city in &tribe.cities {
                let territory = get_adjacent_indices(&self.state, city.idx, 2)
                    .into_iter()
                    .filter(|&idx| {
                        let Some(tile) = self.state.tiles.get(&idx) else {
                            return false;
                        };
                        if tile.owner != city.owner {
                            return false;
                        }
                        if let Some(ruling_city) = tile.ruling_city_coords {
                            return ruling_city.idx == city.idx;
                        }
                        // Older snapshots may only record the tribe owner.
                        tribe
                            .cities
                            .iter()
                            .min_by_key(|candidate| {
                                (get_chebyshev_distance(idx, candidate.idx, map_size), candidate.idx)
                            })
                            .is_some_and(|nearest| nearest.idx == city.idx)
                    })
                    .collect::<Vec<i32>>();
                territory_updates.push((tribe.id, city.idx, territory));
            }
        }

        for (tribe_id, city_idx, territory) in territory_updates {
            if let Some(tribe) = self.state.tribes.get_mut(&tribe_id) {
                if let Some(city) = tribe.cities.iter_mut().find(|c| c.idx == city_idx) {
                    city._territory = territory;
                }
            }
        }

        // 4. Update initial vision for all tribes.
        // Rules v123 (Polytopia-Bot plan 11, row V5): turns no longer re-explore around units and cities, so a loaded
        // game keeps the tiles it had explored. Only a tribe that has explored nothing yet (a new game) gets its
        // starting vision here; before, every load re-explored and could add tiles and score.
        let old_sure = self.state.settings._are_you_sure;
        self.state.settings._are_you_sure = true;
        let ids: Vec<PlayerId> = self
            .state
            .tribes
            .keys()
            .cloned()
            .filter(|id| !self.state.tiles.values().any(|t| t.explorers.contains(id)))
            .collect();
        for id in ids {
            let _ = update_exploration(&mut self.state, id);
        }
        self.state.settings._are_you_sure = old_sure;

        // 5. Update scores (first time)
        sync_scores(&mut self.state);
        // Rules v123 (plan 11, row B9): monuments earned in the loaded position (the game does the same before the
        // first action on an imported state).
        let _ = crate::settings::tasks::remember_monuments(&mut self.state);
        let _ = crate::settlement::record_observation(&mut self.state);

        // 6. A loaded state is a new state: a fresh name (plan 13).
        self.restamp();
    }

    /// Serialize game state to JSON
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.state)
    }

    /// Clone the entire game
    pub fn clone_game(&self) -> Self {
        // Deep clone via serialization
        let json = self.to_json().unwrap_or_default();
        Self::from_json(&json).unwrap_or_else(|_| Self::new())
    }

    /// Clone the entire game and obscure hidden information for MCTS simulations.
    /// Under `adversarial_search()` the opponent takes its turns inside this
    /// obscured state, so it plays a belief-state army: only the units, cities
    /// and tiles `pov_id` can currently see.
    pub fn clone_for_mcts(&self, pov_id: PlayerId) -> Self {
        let mut cloned = self.clone(); // Fast direct clone
        cloned.state.obscure_fog(pov_id);
        cloned.restamp(); // a different state from the original (plan 13)

        // `obscure_fog` blanks tiles but leaves every tribe's `explorers` intact,
        // so an in-tree opponent would generate moves against terrain, owners and
        // resources this state has already erased (e.g. a road on its own city,
        // now reading as neutral). Confine its vision to ours.
        if adversarial_search() && cloned.state.settings._fow {
            for tile in cloned.state.tiles.values_mut() {
                if !tile.explorers.contains(&pov_id) {
                    tile.explorers.clear();
                }
            }
        }
        cloned
    }

    /// Clone just the game state
    pub fn clone_state(&self) -> GameState {
        // Deep clone via serialization
        let json = serde_json::to_string(&self.state).unwrap_or_default();
        serde_json::from_str(&json).unwrap_or_default()
    }

    /// Get all legal moves for the current player
    pub fn legal_moves(&self) -> Vec<Box<dyn Move>> {
        generate_legal_moves(&self.state)
    }

    /// Play a sequence of moves by their indices in the legal moves list
    pub fn play_sequence(&mut self, move_indices: &[usize]) -> Vec<UndoCallback> {
        let mut undos = Vec::new();

        for &idx in move_indices {
            let legal = self.legal_moves();
            if idx < legal.len() {
                if let Some(undo) = self.play_generated(legal[idx].as_ref()) {
                    undos.push(undo);
                }
            }
        }

        undos
    }

    pub(crate) fn play_generated(&mut self, game_move: &dyn Move) -> Option<UndoCallback> {
        #[cfg(feature = "op-counters")]
        let _span = crate::op_counters::span(crate::op_counters::PLAY);
        if self.state.settings._game_over {
            return None;
        }
        self.restamp(); // any change made here gives the state a new name (plan 13)

        self.state.settings._are_you_sure = true;
        let mover = self.state.settings.current_player_turn_id;
        let explored_before = explored::ExploredBefore::take(&self.state); // plan 13, S11

        let undo = if game_move.move_type() == MoveType::EndTurn {
            let end_undo = self.end_turn();
            let old_recent_moves = std::mem::take(&mut self.state.settings._recent_moves);
            let record_turn = self.state.settings.research.is_some();
            if record_turn {
                self.state._history.push(game_move.serialize());
            }
            Box::new(move |s: &mut GameState| {
                if record_turn {
                    s._history.pop();
                }
                end_undo(s);
                s.settings._recent_moves = old_recent_moves;
            }) as UndoCallback
        } else if game_move.move_type() == MoveType::Resign {
            let res = game_move
                .execute(&mut self.state, MoveExecution::INTERNAL)
                .unwrap();
            let move_undo = res.undo;
            let end_undo = self.end_turn();
            let old_recent_moves = std::mem::take(&mut self.state.settings._recent_moves);
            self.state._history.push(game_move.serialize());

            Box::new(move |s: &mut GameState| {
                s._history.pop();
                end_undo(s);
                move_undo(s);
                s.settings._recent_moves = old_recent_moves;
            }) as UndoCallback
        } else {
            let result = game_move.execute(&mut self.state, MoveExecution::INTERNAL);
            if let Err(e) = result {
                eprintln!(
                    "Error executing move [{}]: {}",
                    game_move.describe(&self.state),
                    e
                );
                self.state.settings._are_you_sure = false;
                return None;
            }
            let res = result.unwrap();

            // Try discovering new tribes after the move
            let mut discover_undo: UndoCallback = actions::noop_undo();

            // If FOW is disabled, then preload discoveries
            if self.state.settings._fow {
                discover_undo = try_discover_other_tribes(&mut self.state);
            }
            // Rules v123 (plan 11, row V7): Diplomacy's capital vision, after the meeting check.
            let vision_undo = actions::discovery::capital_vision(&mut self.state);
            // Rules v123 (plan 11, row E5): an action that explored updates the routes and the mover's connections.
            let connect_undo = if explored_before.changed(&self.state) {
                actions::connection::update_capital_connections(&mut self.state, mover)
            } else {
                actions::noop_undo()
            };
            // Rules v123 (plan 11, row B9): every player keeps the monuments it has earned.
            let monuments_undo = crate::settings::tasks::remember_monuments(&mut self.state);

            // Track the move type in recent moves
            self.state
                .settings
                ._recent_moves
                .push(game_move.move_type());

            // Add to history
            self.state._history.push(game_move.serialize());

            // Collect undos
            let move_undo = res.undo;

            Box::new(move |s: &mut GameState| {
                s.settings._recent_moves.pop();
                s._history.pop();
                monuments_undo(s);
                connect_undo(s);
                vision_undo(s);
                discover_undo(s);
                move_undo(s);
            }) as UndoCallback
        };

        // Fog memory: record post-move observations (real moves only).
        let mem_undo = crate::memory::observe_all(&mut self.state);
        let settlement_undo = crate::settlement::record_observation(&mut self.state);

        self.state.settings._are_you_sure = false;

        Some(Box::new(move |s: &mut GameState| {
            settlement_undo(s);
            mem_undo(s);
            undo(s);
            let _ = crate::settlement::record_observation(s);
            s._stamp = StateStamp::fresh(); // an undo is not exact (discoveries stay), so a new name (plan 13)
        }))
    }

    /// Rules v123 (Polytopia-Bot plan 11, row E5): the number of (tile, player) explorations, which the game compares
    /// before and after each action to decide whether routes and the mover's connections are updated.
    fn explored_count(state: &GameState) -> usize {
        state.tiles.values().map(|t| t.explorers.len()).sum()
    }

    /// Simulate a move for MCTS (does NOT set _are_you_sure, preventing exploration)
    ///
    /// This is specifically for MCTS simulations where we don't want to
    /// permanently reveal tiles on the map. `EndTurn` hands control to the next
    /// player under `adversarial_search()`, and skips back to the mover otherwise.
    pub(crate) fn simulate_generated(&mut self, game_move: &dyn Move) -> Option<UndoCallback> {
        self.simulate_generated_with_rotation(game_move, None)
    }

    fn simulate_generated_with_rotation(
        &mut self,
        game_move: &dyn Move,
        rotation: Option<TurnRotation>,
    ) -> Option<UndoCallback> {
        self.simulate_generated_memo(game_move, rotation, &mut MoveAnswers::default())
    }

    /// `simulate_generated_with_rotation`, with a move memo's answers for this move from this state (plan 13, S15):
    /// the explored check (rules v123 row E5) is not made where the memo holds its answer, and capital vision and the
    /// monument check are not made where the memo knows they change nothing; in shadow mode all are made, and
    /// compared. Answers the memo did not hold are left in it. Moves that end the turn or resign make none of these
    /// and leave the answers as they are.
    pub(super) fn simulate_generated_memo(
        &mut self,
        game_move: &dyn Move,
        rotation: Option<TurnRotation>,
        answers: &mut MoveAnswers,
    ) -> Option<UndoCallback> {
        #[cfg(feature = "op-counters")]
        let _span = crate::op_counters::span(crate::op_counters::SIMULATE);
        if self.state.settings._game_over {
            return None;
        }
        // Any change made here gives the state a new name; `simulate_index` and `simulate_kept` then set the path
        // stamp (plan 13).
        self.restamp();

        // NOTE: We deliberately do NOT set _are_you_sure = true here
        // This prevents exploration during MCTS simulations
        let mover = self.state.settings.current_player_turn_id;

        let undo = if game_move.move_type() == MoveType::EndTurn {
            SIM_END_TURN_EDGES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let original_player = self.state.settings.current_player_turn_id;
            let mut undos = Vec::new();

            // End our turn
            undos.push(self.end_turn());
            let old_recent_moves = std::mem::take(&mut self.state.settings._recent_moves);

            // Legacy single-player search: keep ending turns until control is
            // back with the mover, i.e. delete every opponent turn in between.
            let skip_opponents = match rotation {
                Some(mode) => mode == TurnRotation::SamePlayer,
                None => !adversarial_search(),
            };
            if skip_opponents {
                let max_players = 16; // Safety limit to prevent infinite loop
                let mut iterations = 0;
                while self.state.settings.current_player_turn_id != original_player
                    && iterations < max_players
                    && !self.state.settings._game_over
                {
                    undos.push(self.end_turn());
                    iterations += 1;
                }
            }

            // Combine all undos
            Box::new(move |s: &mut GameState| {
                while let Some(undo) = undos.pop() {
                    undo(s);
                }
                s.settings._recent_moves = old_recent_moves;
                s._stamp = StateStamp::fresh(); // plan 13: an undone state gets a new name
            }) as UndoCallback
        } else if game_move.move_type() == MoveType::Resign {
            let res = game_move
                .execute(&mut self.state, MoveExecution::INTERNAL)
                .unwrap();
            let move_undo = res.undo;
            let end_undo = self.end_turn();
            let old_recent_moves = std::mem::take(&mut self.state.settings._recent_moves);

            Box::new(move |s: &mut GameState| {
                end_undo(s);
                move_undo(s);
                s.settings._recent_moves = old_recent_moves;
                s._stamp = StateStamp::fresh(); // plan 13: an undone state gets a new name
            }) as UndoCallback
        } else {
            // Plan 13, S11; S15: the explorers before the move, unless the memo knows the check's answer (in shadow
            // mode, always, to compare).
            let explored_before =
                (answers.explored.is_none() || kept::shadow()).then(|| explored::ExploredBefore::take(&self.state));
            let result = game_move.execute(&mut self.state, MoveExecution::INTERNAL);
            if let Err(e) = result {
                eprintln!("Error executing simulated move: {}", e);
                return None;
            }
            let res = result.unwrap();

            // Try discovering new tribes after the move (won't actually reveal in simulation)
            let discover_undo = try_discover_other_tribes(&mut self.state);
            // Rules v123 (plan 11, row V7): Diplomacy's capital vision (score credit only in a simulation).
            let vision_undo = unless_known_noop(&mut answers.vision, "capital vision", || {
                actions::discovery::capital_vision_if_any(&mut self.state)
            });
            // Rules v123 (plan 11, row E5): an action that explored updates the routes and the mover's connections.
            let checked = explored_before.map(|before| before.changed(&self.state));
            let changed = match answers.explored {
                Some(known) => known,
                None => checked.expect("the check is made when the memo has no answer"),
            };
            if let Some(checked) = checked {
                // In shadow mode, the answer used is compared with the check's.
                assert!(
                    checked == changed,
                    "shadow: the memo's explored check {changed} differs from the check's {checked}"
                );
                answers.explored = Some(checked);
            }
            let connect_undo = if changed {
                actions::connection::update_capital_connections(&mut self.state, mover)
            } else {
                actions::noop_undo()
            };
            // Rules v123 (plan 11, row B9): every player keeps the monuments it has earned.
            let monuments_undo = unless_known_noop(&mut answers.monuments, "the monument check", || {
                crate::settings::tasks::remember_monuments_if_any(&mut self.state)
            });

            // Track the move type in recent moves
            self.state
                .settings
                ._recent_moves
                .push(game_move.move_type());

            // Collect undos
            let move_undo = res.undo;

            Box::new(move |s: &mut GameState| {
                s.settings._recent_moves.pop();
                monuments_undo(s);
                connect_undo(s);
                vision_undo(s);
                discover_undo(s);
                move_undo(s);
                s._stamp = StateStamp::fresh(); // plan 13: an undone state gets a new name
            }) as UndoCallback
        };

        Some(undo)
    }

    /// End the current tribe's turn
    ///
    /// This handles:
    /// - Changing to the next alive tribe
    /// - Incrementing turn counter when wrapping around
    /// - Updating visibility for new tribe
    /// - Discovering tribes that moved into view
    /// - Rewarding production stars
    /// - Resetting/updating unit states (frozen, moved, attacked)
    fn end_turn(&mut self) -> UndoCallback {
        let state = &mut self.state;

        // Save old state for undo
        let old_pov = state.settings.current_player_turn_id;
        let old_turn = state.settings.turn;
        let old_last = state.settings._last_player_turn_id;
        let old_game_over = state.settings._game_over;

        // Track all undos in a chain
        let mut undos: Vec<UndoCallback> = Vec::new();
        let explored_before = explored::ExploredBefore::take(state); // plan 13, S11

        // === CHANGE TURN === //
        let active_pov = state.settings.current_player_turn_id;

        // Update pacifist turns
        if let Some(tribe) = state.tribes.get_mut(&active_pov) {
            let old_pacifist_turns = tribe.pacifist_turns;
            let old_attacked_this_turn = tribe.attacked_this_turn;
            // Rules v123 (Polytopia-Bot plan 11, row E7): an attack sets the counter to 0 and End Turn then adds 1
            // with Meditation, so a turn with an attack ends at 1 (T3's `core::end_turn`). Before, it ended at 0.
            let base = if tribe.attacked_this_turn {
                0
            } else {
                tribe.pacifist_turns
            };
            tribe.pacifist_turns =
                base + has_technology(&tribe.tech_vanilla, TechnologyType::Meditation) as i32;
            tribe.attacked_this_turn = false;

            undos.push(Box::new(move |s| {
                if let Some(t) = s.tribes.get_mut(&active_pov) {
                    t.pacifist_turns = old_pacifist_turns;
                    t.attacked_this_turn = old_attacked_this_turn;
                }
            }));
        }

        undos.push(actions::process_end_turn_effects(state, active_pov));

        // Rules v123 (Polytopia-Bot plan 11, row C3): the riot of an infiltrated city ends at the end of its owner's
        // turn (T3's `core::end_turn`).
        if let Some(tribe) = state.tribes.get_mut(&active_pov) {
            let ended: Vec<i32> = tribe
                .cities
                .iter_mut()
                .filter(|c| c.riot)
                .map(|c| {
                    c.riot = false;
                    c.idx
                })
                .collect();
            if !ended.is_empty() {
                undos.push(Box::new(move |s| {
                    if let Some(t) = s.tribes.get_mut(&active_pov) {
                        for c in t.cities.iter_mut().filter(|c| ended.contains(&c.idx)) {
                            c.riot = true;
                        }
                    }
                }));
            }
        }

        // Rules v123 (Polytopia-Bot plan 11, row D4): the cool-downs of the player ending its turn end (T3's
        // `core::end_turn`).
        undos.push(actions::diplomacy::end_turn(state, active_pov));

        state.settings._last_player_turn_id = active_pov;
        state.settings.current_player_turn_id += 1;

        // Wrap around to first player
        if state.settings.current_player_turn_id > state.settings._max_tribe_count {
            state.settings.current_player_turn_id = STARTING_OWNER_ID;
        }

        // Skip dead/resigned/missing tribes
        loop {
            // Unwrapping to `true` ensures that if a tribe ID doesn't exist in the map
            // (e.g. empty slots up to max_tribe_count), we correctly skip them.
            let should_skip = state
                .tribes
                .get(&state.settings.current_player_turn_id)
                .map(|t| t.killed_turn > 0 || t.resigned_turn > 0)
                .unwrap_or(true);

            if !should_skip {
                break;
            }

            state.settings.current_player_turn_id += 1;
            if state.settings.current_player_turn_id > state.settings._max_tribe_count {
                state.settings.current_player_turn_id = STARTING_OWNER_ID;
            }
        }

        // If we wrapped around to the start, increment turn
        if state.settings.current_player_turn_id == STARTING_OWNER_ID {
            state.settings.turn += 1;
        }

        // Check for game over
        if is_game_over(state) {
            state.settings._game_over = true;
            return Box::new(move |s| {
                for undo in undos.into_iter().rev() {
                    undo(s);
                }
                s.settings._game_over = old_game_over;
                s.settings.current_player_turn_id = old_pov;
                s.settings.turn = old_turn;
                s.settings._last_player_turn_id = old_last;
            });
        }

        // === NEW TRIBE TURN === //

        let new_pov = state.settings.current_player_turn_id;

        // Rules v123 (Polytopia-Bot plan 11, row V5): nothing is explored at the start of a turn. Tiles are explored
        // when units move, are trained or upgraded, when borders grow and by the other actions that explore; the
        // game-start exploration in `from_json` stays.

        // Rules v123 (Polytopia-Bot plan 11, rows D1 and D4): diplomacy's turn start (offers from players gone are
        // dropped, cool-downs end on their clocks), then each waiting peace offer meets its sender (T3's `core::end_turn`,
        // the game's "check diplomacy").
        undos.push(actions::diplomacy::start_turn(state, new_pov));
        let senders: Vec<PlayerId> = actions::diplomacy::others_in_turn_order(state, new_pov)
            .into_iter()
            .filter(|q| {
                state.tribes[&new_pov]
                    .relations
                    .get(q)
                    .is_some_and(|r| r.has_offered_peace)
                    && actions::diplomacy::is_alive(state, *q)
            })
            .collect();
        for sender in senders {
            undos.push(actions::meet_tribe(state, new_pov, sender));
        }

        // Process start turn effects
        undos.push(actions::process_start_turn_effects(state, new_pov));

        // Try discovering tribes that moved into view
        if state.settings._fow {
            undos.push(try_discover_other_tribes(state));
        }

        // Reward production if not the first turn
        if state.settings.turn > 0 {
            if let Some(tribe) = state.tribes.get(&new_pov) {
                let spt = get_total_production(state, &tribe.cities);
                if spt > 0 {
                    undos.push(gain_stars(state, spt));
                }
            }
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): the Sanctuaries attract game after the income.
            undos.push(actions::sanctuary_attract(state, new_pov));
            // Rules v123 (Polytopia-Bot plan 11, rows B13 and B14): after the income, which read the stored levels,
            // the mover's Windmills, Sawmills, Forges and Markets catch up with their neighbours.
            undos.push(crate::actions::structure::refresh_production_levels(state, new_pov));
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): Fungi grow after the income too.
            undos.push(actions::fungi_growth(state, new_pov));
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris; polytopia-sim's `start_turn`): the mover's ice banks
            // take their level, then its land takes a spreading climate back.
            undos.push(actions::freeze::start_ice_bank_levels(state, new_pov));
            undos.push(actions::freeze::restore_climate_at_turn_start(state, new_pov));
        }
        // Rules v123 (Polytopia-Bot plan 11, row E5): cities that gained enough population off their turn level up now.
        undos.push(crate::actions::city::start_level_ups(state, new_pov));

        // Update all unit states
        if let Some(tribe) = state.tribes.get(&new_pov) {
            let _unit_count = tribe.units.len();
            let frozen_units: Vec<(usize, bool)> = tribe
                .units
                .iter()
                .enumerate()
                .map(|(i, u)| (i, has_effect(u, UnitEffect::Frozen)))
                .collect();

            for (unit_idx, is_frozen) in frozen_units {
                if is_frozen {
                    // A frozen unit's turn is spent. Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): it stays
                    // Frozen until its owner ends this turn (polytopia-sim's `end_of_turn_effects`, `thaw_units`).
                    undos.push(end_unit_turn(state, new_pov, unit_idx));
                } else {
                    // Normal units get their turn reset
                    undos.push(start_unit_turn(state, new_pov, unit_idx));

                    // // add debug log
                    // println!(
                    //     "Unit {} started turn",
                    //     state.tribes.get(&new_pov).unwrap().units[unit_idx]
                    //         .coords
                    //         .idx
                    // );

                    // // print attacked and moved
                    // println!(
                    //     "Unit {} attacked: {}, moved: {}",
                    //     state.tribes.get(&new_pov).unwrap().units[unit_idx]
                    //         .coords
                    //         .idx,
                    //     state.tribes.get(&new_pov).unwrap().units[unit_idx].attacked,
                    //     state.tribes.get(&new_pov).unwrap().units[unit_idx].moved
                    // );
                }
            }
        }

        // Rules v123 (plan 11, row V7): the game checks Diplomacy's capital vision after End Turn too, for the
        // player whose turn starts.
        undos.push(actions::discovery::capital_vision(state));
        // Rules v123 (plan 11, row E5): if the capital vision explored, the routes and the connections of the player
        // who ended the turn are updated, as after any action that explores.
        if explored_before.changed(state) {
            undos.push(actions::connection::update_capital_connections(state, active_pov));
        }
        // Rules v123 (plan 11, row B9): the game remembers earned monuments after End Turn too.
        undos.push(crate::settings::tasks::remember_monuments(state));

        // Create the combined undo callback
        Box::new(move |s| {
            // Undo all collected operations in reverse
            for undo in undos.into_iter().rev() {
                undo(s);
            }

            // Restore turn state
            s.settings._game_over = old_game_over;
            s.settings.current_player_turn_id = old_pov;
            s.settings.turn = old_turn;
            s.settings._last_player_turn_id = old_last;
        })
    }

    // === Convenience accessors === //

    /// Get the current player's tribe
    pub fn current_tribe(&self) -> Option<&TribeState> {
        get_pov_tribe(&self.state)
    }

    /// Check if the game is over
    pub fn is_game_over(&self) -> bool {
        is_game_over(&self.state)
    }

    /// Get the current turn number
    pub fn turn(&self) -> i32 {
        self.state.settings.turn
    }

    /// Get the map size
    pub fn map_size(&self) -> i32 {
        self.state.settings.size
    }

    /// Get current player ID
    pub fn current_player_id(&self) -> PlayerId {
        self.state.settings.current_player_turn_id
    }

    /// Get total tile count
    pub fn tile_count(&self) -> i32 {
        self.state.settings.size * self.state.settings.size
    }
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for Game {
    fn clone(&self) -> Self {
        // Direct clone without JSON serialization
        // This preserves exact state without re-running post_load()

        let cloned = Self {
            state: self.state.clone(),
        };

        cloned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_game() {
        let game = Game::new();
        assert_eq!(game.state.settings.turn, 0);
        assert_eq!(game.state.settings.mode, ModeType::Domination);
    }

    #[test]
    fn test_legal_moves_includes_end_turn() {
        let game = Game::new();
        let moves = game.legal_moves();
        assert!(moves.iter().any(|m| m.move_type() == MoveType::EndTurn));
    }

    #[test]
    fn test_clone_game() {
        let game = Game::new();
        let cloned = game.clone_game();
        assert_eq!(game.map_size(), cloned.map_size());
        assert_eq!(game.turn(), cloned.turn());
    }

    #[test]
    fn test_initial_vision() {
        use crate::mapgen::{MapGenSettings, generate};
        let settings = MapGenSettings {
            size: MapSize::Tiny,
            tribes: vec![TribeType::Imperius, TribeType::Bardur],
            ..Default::default()
        };
        let mut game = Game::new();
        game.state = generate(settings);
        game.post_load();

        let p1_explored = game
            .state
            .tiles
            .values()
            .filter(|t| t.explorers.contains(&1))
            .count();
        let p2_explored = game
            .state
            .tiles
            .values()
            .filter(|t| t.explorers.contains(&2))
            .count();

        // Each player should have ~25 tiles explored (radius 2 around capital)
        assert!(
            p1_explored >= 9,
            "P1 should have at least city radius 1 explored"
        );
        assert!(
            p2_explored >= 9,
            "P2 should have at least city radius 1 explored"
        );
    }
}
