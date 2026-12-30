// Modified in the mlhcorapi/Polyfish fork, 2026-12-16: generate_legal_moves bumps a counter under the `op-counters` feature.
// Modified 2026-12-17 (Polytopia-Bot plan amendment 14): the counter is a span, timed as self-time when profiling.
// Modified 2026-12-20 (Polytopia-Bot plan 13, amendment 2): each family of the list is timed when profiling (S3's profile).
// Modified 2026-12-21 (Polytopia-Bot plan 13, S3): the reachable-tile and path searches ask each tile's pure checks once
// per search (`TileAnswers`), the path search reads the tiles units stand on once (`OccupiedTiles`) and the zone of
// control from a table built once per search (`zoc_sources`), its open list is a heap; the reachable tiles are kept in a
// dense array; neighbours are walked by plain loops (`any_neighbour`). The code before is kept for tests as
// `compute_reachable_tiles_reference`, `compute_shortest_path_reference` and `is_adjacent_to_enemy_reference`.
// Modified 2026-12-22 (Polytopia-Bot plan 13, S17): a unit's capture, attack and step guards and the harvest loop are
// functions of their own, so that `one::matching_moves` runs the same code for one action.
// Modified 2026-12-22 (Polytopia-Bot plan 13, S21 and S22): a step to a neighbouring tile is its own path where no detour
// can be cheaper (`direct_step_is_the_path`), and one step's legality is read from its tile where that settles it
// (`steps_to`). The oracles are the reference searches above.
//! Move generation and move types
//!
//! This module contains the Move trait and all move type implementations.

pub mod abilities;
pub mod attack;
pub mod build;
pub mod capture;
pub mod disband;
pub mod harvest;
pub(crate) mod one;
pub mod recover;
pub mod research;
pub mod reward;
pub mod step;
pub mod summon;
pub mod upgrade;

pub use abilities::*;
pub use attack::AttackMove;
pub use build::BuildMove;
pub use capture::CaptureMove;
pub use disband::DisbandMove;
pub use harvest::HarvestMove;
pub use recover::RecoverMove;
pub use research::ResearchMove;
pub use reward::RewardMove;
pub use step::StepMove;
pub use summon::SummonMove;
pub use upgrade::UpgradeMove;

use crate::actions::UndoCallback;
use crate::functions::{
    adjacent_indices, get_adjacent_indices, get_enemy_at, get_structure_at, get_structure_type_at,
    get_unit_at,
};
use crate::settings::resources::get_resource_setting;
use crate::settings::{get_unit_setting, has_skill};
use crate::states::*;
use crate::types::*;

/// Result of executing a move
pub struct MoveResult {
    /// Undo callback to reverse the move
    pub undo: UndoCallback,
    /// Optional reward moves generated
    pub rewards: Option<Vec<Box<dyn Move>>>,
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct MoveExecution(());

impl MoveExecution {
    pub(crate) const INTERNAL: Self = Self(());
}

/// A generated game move and its descriptive metadata.
pub trait Move: std::fmt::Debug + Send + Sync + dyn_clone::DynClone {
    /// Get the move type
    fn move_type(&self) -> MoveType;

    #[doc(hidden)]
    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String>;

    /// Human-readable description
    fn describe(&self, state: &GameState) -> String;

    /// Serialize to JSON for network/storage
    fn serialize(&self) -> serde_json::Value;

    // === Policy Composition Helpers ===
    // These methods extract components needed for decomposed policy heads

    /// Get source tile index (for moves with 'from'concept)
    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Err(format!("Move {:?} requires source index", self.move_type()))
    }

    /// Get target tile index (for moves with 'to' concept)
    #[inline]
    fn target_idx(&self) -> Result<usize, String> {
        Err(format!("Move {:?} requires target index", self.move_type()))
    }

    /// Get structure type (for Build moves)
    #[inline]
    fn structure_type(&self) -> Result<StructureType, String> {
        Err(format!(
            "Move {:?} requires structure type",
            self.move_type()
        ))
    }

    /// Get unit type (for Summon moves)
    #[inline]
    fn unit_type(&self) -> Result<UnitType, String> {
        Err(format!("Move {:?} requires unit type", self.move_type()))
    }

    fn is_upgrade(&self) -> bool {
        false
    }

    /// Get tech type (for Research moves)
    #[inline]
    fn tech_type(&self) -> Result<TechnologyType, String> {
        Err(format!("Move {:?} requires tech type", self.move_type()))
    }

    /// Get ability type (for Ability moves)
    #[inline]
    fn ability_type(&self) -> Result<AbilityType, String> {
        Err(format!("Move {:?} requires ability type", self.move_type()))
    }

    /// Get reward type (for Reward moves)
    #[inline]
    fn reward_type(&self) -> Result<CityRewardType, String> {
        Err(format!("Move {:?} requires reward type", self.move_type()))
    }
}

/// End turn move
#[derive(Debug, Clone)]
pub struct EndTurnMove;

impl Move for EndTurnMove {
    fn move_type(&self) -> MoveType {
        MoveType::EndTurn
    }

    fn execute(
        &self,
        _state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        // EndTurn is handled specially in Game::play_move
        Ok(MoveResult {
            undo: Box::new(|_| {}),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        "End Turn".to_string()
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({ "moveType": MoveType::EndTurn })
    }
}

/// Resign move
#[derive(Debug, Clone)]
pub struct ResignMove;

impl Move for ResignMove {
    fn move_type(&self) -> MoveType {
        MoveType::Resign
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let pov_id = state.settings.current_player_turn_id;
        let turn = state.settings.turn;
        let mut undos = Vec::new();

        let old_resigned = state
            .tribes
            .get(&pov_id)
            .map(|t| t.resigned_turn)
            .unwrap_or(0);

        if let Some(tribe) = state.tribes.get_mut(&pov_id) {
            tribe.resigned_turn = turn;
        }

        // Remove all units - done after dropping the mutable tribe borrow to avoid conflict
        let unit_count = state
            .tribes
            .get(&pov_id)
            .map(|t| t.units.len())
            .unwrap_or(0);
        for i in (0..unit_count).rev() {
            undos.push(crate::actions::units::remove_unit(
                state, pov_id, i, None, None,
            ));
        }

        undos.push(Box::new(move |s| {
            if let Some(t) = s.tribes.get_mut(&pov_id) {
                t.resigned_turn = old_resigned;
            }
        }));

        Ok(MoveResult {
            undo: crate::actions::chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        "Resign".to_string()
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({ "moveType": MoveType::Resign })
    }
}

/// Generate all legal moves for the current player
/// Ends a family of list building while profiling (fork, plan 13: S3's profile; `op-counters` only).
macro_rules! family_lap {
    ($family:ident, $moves:expr) => {
        #[cfg(feature = "op-counters")]
        crate::op_counters::family_lap(crate::op_counters::$family, $moves.len());
    };
}

pub fn generate_legal_moves(state: &GameState) -> Vec<Box<dyn Move>> {
    #[cfg(feature = "op-counters")]
    let _span = crate::op_counters::span(crate::op_counters::LEGAL);
    let mut moves: Vec<Box<dyn Move>> = Vec::new();
    if state.settings.might_winner.is_some() {
        return moves;
    }
    #[cfg(feature = "op-counters")]
    let _families = crate::op_counters::families(0);

    // let pov_id = state.settings.current_player_turn_id;
    // if let Some(tribe) = state.tribes.get(&pov_id) {
    //     println!("🐛 Player {} has {} stars", pov_id, tribe.stars);
    // }
    // Rules v123 (Polytopia-Bot plan 11, row D2): a waiting peace offer is answered before anything else, rewards too.
    if crate::moves::abilities::diplomacy::generate_peace_answers(state, &mut moves) {
        return moves;
    }
    crate::moves::reward::generate_reward_moves(state, &mut moves);
    family_lap!(F_REWARDS, moves);
    if !moves.is_empty() {
        return moves;
    }

    // EndTurn is always available
    moves.push(Box::new(EndTurnMove));

    let occupied = OccupiedTiles::new(state);
    family_lap!(F_SETUP, moves);
    // 2. Army Moves (Units, Summons, Upgrades)
    // Unit-action moves are emitted per unit inside generate_unit_moves.
    generate_unit_moves(state, &occupied, &mut moves);
    crate::moves::summon::generate_summon_moves(state, &mut moves);
    family_lap!(F_SUMMONS, moves);
    crate::moves::upgrade::generate_upgrade_moves(state, &mut moves);
    family_lap!(F_UPGRADES, moves);

    // 3. Econ Moves (Research, Build, Harvest, Econ Abilities)
    generate_econ_moves(state, &occupied, &mut moves);
    family_lap!(F_ECONOMY, moves);
    crate::moves::abilities::unit_actions::generate_economic_ability_moves(state, &mut moves);
    family_lap!(F_ECON_ABILITIES, moves);
    crate::moves::abilities::diplomacy::generate_diplomacy_moves(state, &mut moves);
    family_lap!(F_DIPLOMACY, moves);

    moves
}

// Built from the units once per legal enumeration. Custom indexes outside the
// inline range still use the existing lookup, including its owner ordering.
struct OccupiedTiles([u64; 16]);

impl OccupiedTiles {
    fn new(state: &GameState) -> Self {
        let mut occupied = Self([0; 16]);
        for unit in state.tribes.values().flat_map(|tribe| &tribe.units) {
            let index = unit.coords.idx as usize;
            if let Some(word) = occupied.0.get_mut(index / 64) {
                *word |= 1 << (index % 64);
            }
        }
        occupied
    }

    fn may_contain(&self, index: i32) -> bool {
        let index = index as usize;
        self.0.get(index / 64).is_none_or(|word| word & (1 << (index % 64)) != 0)
    }

    fn enemy_at<'a>(&self, state: &'a GameState, index: i32, pov: PlayerId) -> Option<&'a UnitState> {
        if self.may_contain(index) {
            get_enemy_at(state, index, pov)
        } else {
            None
        }
    }
}

fn generate_unit_moves(state: &GameState, occupied: &OccupiedTiles, moves: &mut Vec<Box<dyn Move>>) {
    let pov_id = state.settings.current_player_turn_id;

    // Get current player's tribe
    let tribe = match state.tribes.get(&pov_id) {
        Some(t) => t,
        None => return,
    };

    for unit in &tribe.units {
        // PER UNIT ORDER: captures, actions, attacks, steps

        // 1. Capture
        unit_captures(state, unit, moves);
        family_lap!(F_CAPTURES, moves);

        // 2. Actions (Promote, Disband, Recover, Ability skills)
        crate::moves::abilities::unit_actions::generate_unit_action_moves_for_unit(
            state, tribe, unit, moves,
        );
        family_lap!(F_UNIT_ACTIONS, moves);

        // 3. Attack
        unit_attacks(state, unit, occupied, moves);
        family_lap!(F_ATTACKS, moves);

        // 4. Steps
        unit_steps(state, unit, occupied, moves);
        family_lap!(F_STEPS, moves);
    }
}

// The guards of a unit's captures, attacks and steps, shared by the whole list above and `one::matching_moves`
// (Polytopia-Bot plan 13, S17).

fn unit_captures(state: &GameState, unit: &UnitState, moves: &mut Vec<Box<dyn Move>>) {
    if !unit.moved && !unit.attacked {
        generate_capture_moves(state, unit, moves);
    }
}

/// Attacks require positive health.
fn unit_attacks(state: &GameState, unit: &UnitState, occupied: &OccupiedTiles, moves: &mut Vec<Box<dyn Move>>) {
    if !unit.attacked && unit.health > 0.0 {
        generate_attack_moves(state, unit, unit.coords.idx, occupied, moves);
    }
}

/// Escape units will have moved=false after attacking, so this covers them.
fn unit_steps(state: &GameState, unit: &UnitState, occupied: &OccupiedTiles, moves: &mut Vec<Box<dyn Move>>) {
    if !unit.moved {
        generate_step_moves(state, unit, occupied, moves);
    }
}

/// [`unit_steps`]' move to one tile, if it holds one (Polytopia-Bot plan 13, S22).
fn unit_step_to(
    state: &GameState,
    unit: &UnitState,
    occupied: &OccupiedTiles,
    target: i32,
    moves: &mut Vec<Box<dyn Move>>,
) {
    if steps_to(state, unit, occupied, target) {
        moves.push(Box::new(StepMove::new(unit.coords.idx, target)));
    }
}

/// Generate capture moves
fn generate_capture_moves(state: &GameState, unit: &UnitState, moves: &mut Vec<Box<dyn Move>>) {
    let idx = unit.coords.idx;
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a tail segment (a unit with a leader) captures no city
    // or village and examines no ruin (polytopia-sim's `can_capture` and `can_examine_ruins`).
    if let Some(structure) = get_structure_at(state, idx).filter(|_| unit.parent_unit_idx.is_none()) {
        match structure.structure_type {
            StructureType::Village => {
                let tile = state.tiles.get(&idx);
                let tile_owner = tile.map(|t| t.owner);
                // Village is capturable if it has no owner or is owned by an enemy. Rules v123 (Polytopia-Bot plan 11,
                // row D5): not a protected player's city (T3's `capture`).
                if tile_owner.is_none()
                    || (tile_owner != Some(unit.owner)
                        && !crate::functions::is_protected(
                            state,
                            unit.owner,
                            tile_owner.unwrap_or(0),
                        ))
                {
                    moves.push(Box::new(CaptureMove::new(idx)));
                }
            }
            StructureType::Ruin => {
                moves.push(Box::new(CaptureMove::new(idx)));
            }
            _ => {}
        }
    }

    // Check Starfish (resource)
    // Rules v123 (Polytopia-Bot plan 11, row B11): Star Fishing is a build, so not on a tile with a structure (a port).
    if let Some(Some(resource)) = state.resources.get(&idx).as_ref()
        && crate::functions::get_structure_at(state, idx).is_none()
    {
        if resource.resource_type == ResourceType::Starfish {
            let tribe = &state.tribes[&unit.owner];
            if crate::settings::technology::has_technology(
                &tribe.tech_vanilla,
                crate::settings::resources::harvest_tech(ResourceType::Starfish, tribe.tribe_type),
            ) {
                moves.push(Box::new(CaptureMove::new(idx)));
            }
        }
    }
}

/// Generate harvest moves
fn generate_harvest_moves(state: &GameState, occupied: &OccupiedTiles, moves: &mut Vec<Box<dyn Move>>) {
    let pov_id = state.settings.current_player_turn_id;

    // Get current player's tribe
    let tribe = match state.tribes.get(&pov_id) {
        Some(t) => t,
        None => return,
    };

    // Iterate cities for territory-based econ moves
    for city in &tribe.cities {
        for &tile_idx in &city._territory {
            if state.tiles.get(&tile_idx).is_none_or(|tile| {
                tile.owner != pov_id
                    || tile.ruling_city_coords.is_some_and(|coords| coords.idx != city.idx)
            }) {
                continue;
            }
            // Check for harvesting
            if let Some(Some(resource)) = state.resources.get(&tile_idx).as_ref() {
                // Must not have a structure
                if get_structure_at(state, tile_idx).is_some()
                    || occupied.enemy_at(state, tile_idx, pov_id).is_some()
                {
                    continue;
                }

                let settings = get_resource_setting(resource.resource_type);
                let tech_ok = match crate::settings::resources::harvest_tech(resource.resource_type, tribe.tribe_type) {
                    TechnologyType::Basic => true,
                    tech => crate::settings::technology::has_technology(&tribe.tech_vanilla, tech),
                };

                // Cannot harvest if structure is required or if it requires capture
                if settings.struct_required.is_none()
                    && !settings.requires_capture
                    && tech_ok
                    && tribe.stars >= settings.cost.unwrap_or(0)
                {
                    moves.push(Box::new(HarvestMove::new(tile_idx)));
                }
            }
        }
    }
}

/// Generate economy moves
fn generate_econ_moves(state: &GameState, occupied: &OccupiedTiles, moves: &mut Vec<Box<dyn Move>>) {
    generate_harvest_moves(state, occupied, moves);

    // Generate research moves
    crate::moves::research::generate_research_moves(state, moves);

    // Generate build moves
    crate::moves::build::generate_build_moves_with_occupancy(state, occupied, moves);
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): the Canal, under the player's units.
    crate::moves::build::generate_canal_moves(state, moves);

    // Generate forest moves (Clear/Grow/Burn)
    crate::moves::abilities::forest::generate_forest_moves(state, moves);
}

#[derive(Clone, Copy, PartialEq)]
struct ReachableNode {
    index: i32,
    cost: f32,
    terminal: bool,
}

impl Eq for ReachableNode {}

impl std::cmp::Ord for ReachableNode {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .cost
            .partial_cmp(&self.cost)
            .unwrap_or(std::cmp::Ordering::Equal)
    }
}

impl std::cmp::PartialOrd for ReachableNode {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Generate step moves for a unit using pathfinding
fn generate_step_moves(
    state: &GameState,
    unit: &UnitState,
    occupied: &OccupiedTiles,
    moves: &mut Vec<Box<dyn Move>>,
) {
    for tile_index in step_targets(state, unit, occupied) {
        moves.push(Box::new(StepMove::new(unit.coords.idx, tile_index)));
    }
}

pub fn legal_step_targets(state: &GameState, unit: &UnitState) -> Vec<i32> {
    step_targets(state, unit, &OccupiedTiles::new(state)).collect()
}

fn step_targets<'a>(
    state: &'a GameState,
    unit: &UnitState,
    occupied: &'a OccupiedTiles,
) -> impl Iterator<Item = i32> + use<'a> {
    let source = unit.coords.idx;
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a tail segment (a unit with a leader) never moves on its
    // own; it follows its leader (polytopia-sim's `move_destinations`).
    let reachable = if unit.moved || unit.parent_unit_idx.is_some() {
        Default::default()
    } else {
        compute_reachable_tiles(state, unit, occupied)
    };
    let owner = unit.owner;
    let infiltrate = has_skill(unit.unit_type, SkillType::Infiltrate);
    reachable
        .into_iter()
        .map(|(index, _)| index)
        .filter(move |&index| may_stop_on(state, source, owner, infiltrate, occupied, index))
}

/// Whether a unit that can reach `index` may end its step there (Polytopia-Bot plan 13, S22: taken out of
/// [`step_targets`], which [`steps_to`] answers for one tile).
fn may_stop_on(
    state: &GameState,
    source: i32,
    owner: PlayerId,
    infiltrate: bool,
    occupied: &OccupiedTiles,
    index: i32,
) -> bool {
    // Rules v123 (Polytopia-Bot plan 11, row U15): a tile held by a unit hidden from the mover is a destination
    // (the move reveals it); row M4: see `may_finish_on`.
    index != source
        && (!occupied.may_contain(index)
            || crate::functions::get_true_unit_at(state, index).is_none_or(|other| hidden_from(state, other, owner)))
        && may_finish_on(state, owner, infiltrate, index)
}

/// Polytopia-Bot plan 13, S22: whether [`step_targets`] holds `target`, without the search where the tile itself says
/// so. A tile the unit cannot step onto, or not stop on, is no target. An open tile next to the unit is one: the search
/// takes every open neighbour of its first tile, whatever the step costs. Any other tile is searched for.
fn steps_to(state: &GameState, unit: &UnitState, occupied: &OccupiedTiles, target: i32) -> bool {
    let size = state.settings.size;
    let source = unit.coords.idx;
    if unit.moved || unit.parent_unit_idx.is_some() || target < 0 || target >= size * size {
        return false;
    }
    let infiltrate = has_skill(unit.unit_type, SkillType::Infiltrate);
    if !is_steppable(state, unit, target, false, Some(occupied))
        || !may_stop_on(state, source, unit.owner, infiltrate, occupied, target)
    {
        return false;
    }
    let next_to = (target % size - source % size).abs() <= 1 && (target / size - source / size).abs() <= 1;
    if next_to
        && crate::functions::get_unit_movement(state, unit) > 0
        && !bridge_blocks(state, unit, source, target)
        && compute_movement_cost(state, unit, source, target) >= 0.0
    {
        return true;
    }
    step_targets(state, unit, occupied).any(|index| index == target)
}

/// Rules v123 (Polytopia-Bot plan 11, rows U15, M3): a unit of another player is hidden from `viewer` when it is
/// invisible and its owner is not at peace with the viewer (T3's `State::hidden_from`).
fn hidden_from(state: &GameState, unit: &UnitState, viewer: PlayerId) -> bool {
    unit.owner != 0
        && unit.owner != viewer
        && unit.effects.contains(&UnitEffect::Invisible)
        && !crate::functions::is_at_peace(state, viewer, unit.owner)
}

/// Rules v123 (Polytopia-Bot plan 11, row M4): an Infiltrate unit (a Cloak or Dinghy) never ends its move on an
/// opponent's city, and no unit ends it on the city of a peace partner, or of a player in the cool-down after a broken
/// peace (row D4) (T3's `kernels::reach`, "is allowed to finish on tile").
fn may_finish_on(state: &GameState, owner: PlayerId, infiltrate: bool, idx: i32) -> bool {
    if crate::functions::get_city_at(state, idx).is_none() {
        return true;
    }
    let city_owner = state.tiles.get(&idx).map_or(0, |t| t.owner);
    city_owner == 0
        || city_owner == owner
        || (!infiltrate && !crate::functions::is_protected(state, owner, city_owner))
}

/// Rules v123 (Polytopia-Bot plan 11, row M5): without water movement (Fishing), a bridge cannot be entered across
/// its span: not straight from the east or west onto a north-south bridge, nor straight from the north or south onto
/// an east-west one. Diagonal steps are allowed (T3's `kernels::bridge_blocks`). Units that float or fly are exempt.
fn bridge_blocks(state: &GameState, unit: &UnitState, from: i32, to: i32) -> bool {
    if get_structure_type_at(state, to) != Some(StructureType::Bridge)
        || has_skill(unit.unit_type, SkillType::Float)
        || has_skill(unit.unit_type, SkillType::Fly)
        || state.tiles.get(&to).is_some_and(|t| t.is_frozen())
    {
        return false;
    }
    let water_move = state.tribes.get(&unit.owner).is_some_and(|tribe| {
        tribe.tech_vanilla.iter().any(|t| {
            crate::settings::technology::technology_setting(t.tech_type).unlocks_terrain
                == Some(TerrainType::Water)
        })
    });
    if water_move {
        return false;
    }
    let size = state.settings.size;
    let (dx, dy) = (to % size - from % size, to / size - from / size);
    match crate::moves::build::bridge_span(state, to) {
        1 => dy == 0,
        2 => dx == 0,
        _ => false,
    }
}

/// Rules v123 (Polytopia-Bot plan 11, row M1): entering a forest ends the move unless the step runs from a road to a
/// road (T3's `kernels::forest_step`); a road on the forest tile alone is no longer enough. Creep and Fly units are
/// exempt, and boats never use roads.
fn forest_ends_move(state: &GameState, unit: &UnitState, from: i32, to: i32) -> bool {
    forest_ends_move_with(state, unit, from, to, &mut |i| is_roadpath_and_usable(state, unit, i))
}

/// `forest_ends_move`, with `is_roadpath_and_usable` asked through `road` (Polytopia-Bot plan 13, S3).
fn forest_ends_move_with(
    state: &GameState,
    unit: &UnitState,
    from: i32,
    to: i32,
    road: &mut impl FnMut(i32) -> bool,
) -> bool {
    let settings = get_unit_setting(unit.unit_type);
    if settings.skills.contains(&SkillType::Creep) || settings.skills.contains(&SkillType::Fly) {
        return false;
    }
    if state.tiles.get(&to).is_none_or(|t| t.terrain_type != TerrainType::Forest) {
        return false;
    }
    !road_edge_with(state, unit, from, to, road)
}

/// Both ends of the step are usable roads and the unit may use roads (not a Creep, Fly or Float unit, not onto ice).
/// Polytopia-Bot plan 13, S3: was `road_edge`; `is_roadpath_and_usable` is now asked through `road`.
fn road_edge_with(
    state: &GameState,
    unit: &UnitState,
    from: i32,
    to: i32,
    road: &mut impl FnMut(i32) -> bool,
) -> bool {
    let settings = get_unit_setting(unit.unit_type);
    !settings.skills.contains(&SkillType::Creep)
        && !settings.skills.contains(&SkillType::Fly)
        && !settings.skills.contains(&SkillType::Float)
        && !state.tiles.get(&to).is_some_and(|t| t.is_frozen())
        && road(from)
        && road(to)
}

/// Polytopia-Bot plan 13, S3: one search's answers to a pure per-tile check (0 not asked yet, 1 no, 2 yes), each made
/// the first time the search asks for that tile. Nothing changes the state during a search, so a kept answer is the
/// check's own. A tile outside the array is asked every time.
/// The answers sit in a slice of one allocation that the search makes for all of them.
struct TileAnswers<'a>(&'a mut [u8]);

impl TileAnswers<'_> {
    #[inline]
    fn get(&mut self, idx: i32, check: impl FnOnce() -> bool) -> bool {
        let Some(slot) = usize::try_from(idx).ok().and_then(|i| self.0.get_mut(i)) else {
            return check();
        };
        match *slot {
            1 => false,
            2 => true,
            _ => {
                let answer = check();
                *slot = if answer { 2 } else { 1 };
                answer
            }
        }
    }
}

/// Reachable tiles and their costs, in increasing tile order (as a `BTreeMap` iterates them: `generate_step_moves`
/// emits moves in this order, and hash order would permute the list run to run, audit T3).
///
/// Polytopia-Bot plan 13, S3: the same search as `compute_reachable_tiles_reference`, step for step, with the costs
/// in a dense array instead of a `BTreeMap`, and each tile's `is_steppable`, `is_terminal` and
/// `is_roadpath_and_usable` asked once per search ([`TileAnswers`]).
fn compute_reachable_tiles(
    state: &GameState,
    unit: &UnitState,
    occupied: &OccupiedTiles,
) -> Vec<(i32, f32)> {
    let size = state.settings.size;
    let n = (size * size).max(0) as usize;
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a unit with a tail moves as far as any other
    // (polytopia-sim's `move_destinations`); Polyfish capped it at one tile.
    let effective_movement = crate::functions::get_unit_movement(state, unit) as f32;
    let source = unit.coords.idx;
    let mut reachable: Vec<Option<f32>> = vec![None; n];
    let mut answers = vec![0u8; 3 * n];
    let (steppable, rest) = answers.split_at_mut(n);
    let (terminal, roads) = rest.split_at_mut(n);
    let mut steppable = TileAnswers(steppable);
    let mut terminal = TileAnswers(terminal);
    let mut roads = TileAnswers(roads);
    let mut open_list = std::collections::BinaryHeap::new();

    open_list.push(ReachableNode {
        index: source,
        cost: 0.0,
        terminal: false,
    });
    reachable[source as usize] = Some(0.0);

    while let Some(current) = open_list.pop() {
        // If current path already exists and is better, skip
        if let Some(best_cost) = reachable[current.index as usize] {
            if current.cost > best_cost {
                continue;
            }
        }

        if current.terminal {
            continue;
        }

        // The "Round Up" rule allows moving INTO a tile as long as we had > 0 movement remaining.
        if current.cost >= effective_movement {
            continue;
        }

        for n_idx in adjacent_indices(size, current.index, 1) {
            if n_idx == source {
                continue;
            }

            if !steppable.get(n_idx, || is_steppable(state, unit, n_idx, false, Some(occupied)))
                || bridge_blocks(state, unit, current.index, n_idx)
            {
                continue;
            }

            let mut road = |i: i32| roads.get(i, || is_roadpath_and_usable(state, unit, i));
            let move_cost = compute_movement_cost_with(state, unit, current.index, n_idx, &mut road);
            if move_cost < 0.0 {
                continue;
            }

            let mut new_cost = current.cost + move_cost;
            if forest_ends_move_with(state, unit, current.index, n_idx, &mut road) {
                new_cost = new_cost.max(effective_movement);
            }

            let existing_cost = reachable[n_idx as usize];
            if existing_cost.is_none() || new_cost < existing_cost.unwrap() {
                reachable[n_idx as usize] = Some(new_cost);
                // Keep endpoints in the result without queuing tiles from
                // which the unit cannot start another step.
                if new_cost < effective_movement
                    && !terminal.get(n_idx, || is_terminal(state, unit, n_idx, Some(occupied)))
                {
                    open_list.push(ReachableNode {
                        index: n_idx,
                        cost: new_cost,
                        terminal: false,
                    });
                }
            }
        }
    }

    reachable
        .into_iter()
        .enumerate()
        .filter_map(|(i, cost)| cost.map(|c| (i as i32, c)))
        .collect()
}

/// Polytopia-Bot plan 13, S3: the search before S3, kept as the oracle of `memo_tests`. Reachable tiles keyed by index. A `BTreeMap` rather than a `HashMap`
/// because `generate_step_moves` iterates it to emit moves: hash order varies
/// between map instances, so the legal-move list came out permuted run to run
/// and no search could be replayed (audit T3). Ordering is also not a cost
/// here — the graph is <=121 nodes and this drops a SipHash per probe.
#[cfg(test)]
fn compute_reachable_tiles_reference(
    state: &GameState,
    unit: &UnitState,
    occupied: &OccupiedTiles,
) -> std::collections::BTreeMap<i32, f32> {
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a unit with a tail moves as far as any other
    // (polytopia-sim's `move_destinations`); Polyfish capped it at one tile.
    let effective_movement = crate::functions::get_unit_movement(state, unit) as f32;
    let mut reachable = std::collections::BTreeMap::new();
    let mut open_list = std::collections::BinaryHeap::new();

    open_list.push(ReachableNode {
        index: unit.coords.idx,
        cost: 0.0,
        terminal: false,
    });
    reachable.insert(unit.coords.idx, 0.0);

    while let Some(current) = open_list.pop() {
        // If current path already exists and is better, skip
        if let Some(&best_cost) = reachable.get(&current.index) {
            if current.cost > best_cost {
                continue;
            }
        }

        if current.terminal {
            continue;
        }

        // If we have exhausted movement, we cannot expand further.
        // But we allow the node itself to be reachable (moved into).
        // The "Round Up" rule allows moving INTO a tile as long as we had > 0 movement remaining.
        // So checking >= effective_movement means we have 0 remaining capacity to START a move.
        // Exception: if cost is exactly 0.0 (unlikely for steps), infinite loop?
        // Game costs are > 0.
        if current.cost >= effective_movement {
            continue;
        }

        for n_idx in adjacent_indices(state.settings.size, current.index, 1) {
            if n_idx == unit.coords.idx {
                continue;
            }

            if !is_steppable(state, unit, n_idx, false, Some(occupied))
                || bridge_blocks(state, unit, current.index, n_idx)
            {
                continue;
            }

            let move_cost = compute_movement_cost(state, unit, current.index, n_idx);
            if move_cost < 0.0 {
                continue;
            }

            let mut new_cost = current.cost + move_cost;
            if forest_ends_move(state, unit, current.index, n_idx) {
                new_cost = new_cost.max(effective_movement);
            }

            // "Rounding up" rule: We allow the move even if new_cost > effective_movement,
            // provided current.cost < effective_movement (checked above).

            let existing_cost = reachable.get(&n_idx);
            if existing_cost.is_none() || new_cost < *existing_cost.unwrap() {
                reachable.insert(n_idx, new_cost);
                // Keep endpoints in the result without queuing tiles from
                // which the unit cannot start another step.
                if new_cost < effective_movement && !is_terminal(state, unit, n_idx, Some(occupied)) {
                    open_list.push(ReachableNode {
                        index: n_idx,
                        cost: new_cost,
                        terminal: false,
                    });
                }
            }
        }
    }

    reachable
}

/// The path a commanded move takes, which decides the tiles it explores. Rules v123 (Polytopia-Bot plan 11, row V8):
/// the game's own path search as T3 has it (`pathfinding::search`): A* over a sorted open list (equal priorities
/// first in, first out), priority = straight-line distance to the target + the cost so far (the start: the Manhattan
/// distance), costs in tenths of a move (10 a step, 5 road to road, 1000 for a step that ends the move), no closed set
/// (a tile is queued again whenever its cost improves, or when it has none yet), expansion while the cost is below the
/// unit's movement × 10, at most 1000 pops, neighbours with the x offset outer and the y offset inner. Returns the
/// path without the source. If it finds nothing, Polyfish's own search is the fallback (T3 falls back to its
/// reference Dijkstra).
///
/// Polytopia-Bot plan 13, S3: each tile's `is_steppable`, zone of control and `is_roadpath_and_usable` are asked once
/// per search ([`TileAnswers`]), `is_steppable` skips the tiles no unit stands on ([`OccupiedTiles`], as the legal list's
/// step search does), the zone of control reads a table of the tiles that exert one, built once per search, and the
/// sorted open list is a heap with the same order ([`OpenEntry`]); the search is otherwise
/// `compute_shortest_path_reference`'s, step for step.
pub fn compute_shortest_path(
    state: &GameState,
    unit: &UnitState,
    target_idx: i32,
) -> Option<Vec<i32>> {
    let source = unit.coords.idx;
    if source == target_idx {
        return Some(Vec::new());
    }
    let size = state.settings.size;
    let n = (size * size) as usize;
    let max_cost = crate::functions::get_unit_movement(state, unit) * 10;
    let settings = get_unit_setting(unit.unit_type);
    let aquatic = settings.skills.contains(&SkillType::Float);
    let fly = settings.skills.contains(&SkillType::Fly);
    let rules = StepRules::of(state, unit, aquatic, fly);
    if direct_step_is_the_path(state, unit, &rules, target_idx, max_cost) {
        return Some(vec![target_idx]);
    }
    // One allocation for the kept answers and the zone-of-control sources, one for the costs and the links.
    let mut flags = vec![0u8; 4 * n];
    let (steppable, rest) = flags.split_at_mut(n);
    let (zocs, rest) = rest.split_at_mut(n);
    let (roads, sources) = rest.split_at_mut(n);
    let mut steppable = TileAnswers(steppable);
    let mut zocs = TileAnswers(zocs);
    let mut roads = TileAnswers(roads);
    // The tiles units stand on, read once: a tile no unit stands on holds no unit for `is_steppable` and no enemy for
    // the zone of control, so the checks answer as with `None`.
    let occupied = OccupiedTiles::new(state);
    let mut zone = ZoneOfControl { state, owner: unit.owner, occupied: &occupied, sources };
    let (tx, ty) = (target_idx % size, target_idx / size);
    let dist = |i: i32| {
        let (dx, dy) = (tx - i % size, ty - i / size);
        ((dy * dy + dx * dx) as f32).sqrt()
    };
    let mut links = vec![0i32; 2 * n];
    let (cost_so_far, came_from) = links.split_at_mut(n);
    came_from.fill(-1);
    // The open list: the lowest priority first, equal priorities in the order they were pushed, as the reference's
    // sorted list (inserted after its equal entries) gives them. Priorities are finite and not negative.
    let mut open: std::collections::BinaryHeap<OpenEntry> = std::collections::BinaryHeap::with_capacity(32);
    let mut pushed = 0u32;
    let mut push = |open: &mut std::collections::BinaryHeap<OpenEntry>, prio: f32, idx: i32| {
        open.push(OpenEntry { prio, order: pushed, idx });
        pushed += 1;
    };
    let (sx, sy) = (source % size, source / size);
    push(&mut open, ((tx - sx).abs() + (ty - sy).abs()) as f32, source);
    let mut found = false;
    for _ in 0..1000 {
        let Some(OpenEntry { idx: at, .. }) = open.pop() else { break };
        if at == target_idx {
            found = true;
            break;
        }
        let here = cost_so_far[at as usize];
        if here < max_cost {
            let (ax, ay) = (at % size, at / size);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let (x, y) = (ax + dx, ay + dy);
                    if (dx == 0 && dy == 0) || x < 0 || y < 0 || x >= size || y >= size {
                        continue;
                    }
                    let dest = y * size + x;
                    let accessible = dest == source
                        || (steppable.get(dest, || is_steppable(state, unit, dest, false, Some(&occupied)))
                            && !bridge_blocks(state, unit, at, dest));
                    if !accessible {
                        continue;
                    }
                    let next = path_step_cost_with(
                        state,
                        unit,
                        &rules,
                        at,
                        dest,
                        &mut |i| zocs.get(i, || zone.at(i)),
                        &mut |i| roads.get(i, || is_roadpath_and_usable(state, unit, i)),
                    ) + here;
                    let old = cost_so_far[dest as usize];
                    if old < 1 || next < old {
                        cost_so_far[dest as usize] = next;
                        came_from[dest as usize] = at;
                        push(&mut open, dist(dest) + next as f32, dest);
                    }
                }
            }
        }
        if open.is_empty() {
            break;
        }
    }
    if found {
        let mut path = Vec::new();
        let mut at = target_idx;
        for _ in 0..=n {
            if at == source {
                path.reverse();
                return Some(path);
            }
            path.push(at);
            match came_from[at as usize] {
                -1 => break,
                c => at = c,
            }
        }
    }
    compute_shortest_path_dijkstra(state, unit, target_idx)
}

/// Polytopia-Bot plan 13, S21: whether the search would answer with the single step from the unit's tile to `target`, a
/// tile next to it. The search's costs say when, without running it: a step costs 5, 9, 10 or 1000, and what a step onto
/// a tile costs depends on the tile it leaves only through a road edge (5). So when the direct step is open and
/// - costs at most 10, no detour is cheaper (it takes two steps, 10 or more), and a path is replaced only by a cheaper
///   one; or
/// - costs 1000 onto a tile that ends no road edge, every way in costs 1000, so every detour costs more. The search
///   then pops every cheaper entry first, so this is asked only where those stay under its limit of 1000 pops: a unit
///   that moves two tiles or fewer queues tiles at most 4 away (81), each at most once from each neighbour (8), since
///   a tile's cost only falls and the straight-line distance never overstates what is left.
fn direct_step_is_the_path(state: &GameState, unit: &UnitState, rules: &StepRules, target: i32, max_cost: i32) -> bool {
    let size = state.settings.size;
    let source = unit.coords.idx;
    let next_to = (target % size - source % size).abs() <= 1 && (target / size - source / size).abs() <= 1;
    if !next_to
        || max_cost <= 0
        || !is_steppable(state, unit, target, false, None)
        || bridge_blocks(state, unit, source, target)
    {
        return false;
    }
    let cost = path_step_cost_with(
        state,
        unit,
        rules,
        source,
        target,
        &mut |i| is_adjacent_to_enemy(state, i, unit.owner, None),
        &mut |i| is_roadpath_and_usable(state, unit, i),
    );
    cost <= 10 || (max_cost <= 20 && !is_roadpath_and_usable(state, unit, target))
}

/// Polytopia-Bot plan 13, S3: an entry of `compute_shortest_path`'s open list, ordered so that a `BinaryHeap` pops the
/// lowest priority first and, among equal priorities, the one pushed first.
struct OpenEntry {
    prio: f32,
    order: u32,
    idx: i32,
}

impl PartialEq for OpenEntry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for OpenEntry {}

impl PartialOrd for OpenEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OpenEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other.prio.total_cmp(&self.prio).then_with(|| other.order.cmp(&self.order))
    }
}

/// Polytopia-Bot plan 13, S3: the search before S3, kept as the oracle of `memo_tests`. The path a commanded move takes, which decides the tiles it explores. Rules v123 (Polytopia-Bot plan 11, row V8):
/// the game's own path search as T3 has it (`pathfinding::search`): A* over a sorted open list (equal priorities
/// first in, first out), priority = straight-line distance to the target + the cost so far (the start: the Manhattan
/// distance), costs in tenths of a move (10 a step, 5 road to road, 1000 for a step that ends the move), no closed set
/// (a tile is queued again whenever its cost improves, or when it has none yet), expansion while the cost is below the
/// unit's movement × 10, at most 1000 pops, neighbours with the x offset outer and the y offset inner. Returns the
/// path without the source. If it finds nothing, Polyfish's own search is the fallback (T3 falls back to its
/// reference Dijkstra).
#[cfg(test)]
pub(crate) fn compute_shortest_path_reference(
    state: &GameState,
    unit: &UnitState,
    target_idx: i32,
) -> Option<Vec<i32>> {
    let source = unit.coords.idx;
    if source == target_idx {
        return Some(Vec::new());
    }
    let size = state.settings.size;
    let n = (size * size) as usize;
    let max_cost = crate::functions::get_unit_movement(state, unit) * 10;
    let settings = get_unit_setting(unit.unit_type);
    let aquatic = settings.skills.contains(&SkillType::Float);
    let fly = settings.skills.contains(&SkillType::Fly);
    let accessible = |from: i32, i: i32| {
        i == source || (is_steppable(state, unit, i, false, None) && !bridge_blocks(state, unit, from, i))
    };
    let (tx, ty) = (target_idx % size, target_idx / size);
    let dist = |i: i32| {
        let (dx, dy) = (tx - i % size, ty - i / size);
        ((dy * dy + dx * dx) as f32).sqrt()
    };
    let mut cost_so_far = vec![0i32; n];
    let mut came_from = vec![-1i32; n];
    // Sorted open list: pop the lowest priority; equal priorities in insertion order.
    let mut open: std::collections::VecDeque<(f32, i32)> = std::collections::VecDeque::new();
    let push = |open: &mut std::collections::VecDeque<(f32, i32)>, prio: f32, i: i32| {
        let at = open.partition_point(|&(p, _)| p <= prio);
        open.insert(at, (prio, i));
    };
    let (sx, sy) = (source % size, source / size);
    push(&mut open, ((tx - sx).abs() + (ty - sy).abs()) as f32, source);
    let mut found = false;
    for _ in 0..1000 {
        let Some((_, at)) = open.pop_front() else { break };
        if at == target_idx {
            found = true;
            break;
        }
        let here = cost_so_far[at as usize];
        if here < max_cost {
            let (ax, ay) = (at % size, at / size);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let (x, y) = (ax + dx, ay + dy);
                    if (dx == 0 && dy == 0) || x < 0 || y < 0 || x >= size || y >= size {
                        continue;
                    }
                    let dest = y * size + x;
                    if !accessible(at, dest) {
                        continue;
                    }
                    let next = path_step_cost(state, unit, aquatic, fly, at, dest) + here;
                    let old = cost_so_far[dest as usize];
                    if old < 1 || next < old {
                        cost_so_far[dest as usize] = next;
                        came_from[dest as usize] = at;
                        push(&mut open, dist(dest) + next as f32, dest);
                    }
                }
            }
        }
        if open.is_empty() {
            break;
        }
    }
    if found {
        let mut path = Vec::new();
        let mut at = target_idx;
        for _ in 0..=n {
            if at == source {
                path.reverse();
                return Some(path);
            }
            path.push(at);
            match came_from[at as usize] {
                -1 => break,
                c => at = c,
            }
        }
    }
    compute_shortest_path_dijkstra(state, unit, target_idx)
}

/// The cost of one step for `compute_shortest_path`, in tenths of a move (T3's `pathfinding::search`, "get movement
/// cost"): 1000 onto the mover's own port (a land unit embarks), into an enemy's zone of control (unless the unit
/// ignores it), onto land for a boat, onto a mountain or forest (unless road to road), or onto Algae for a land unit;
/// 5 road to road; else 10. Fly: 10; Creep: 10 on water and on land that is not a mountain; Skate: 10 on ice, else
/// 1000; a Polarism owner's unit: 9 onto ice.
#[cfg(test)]
fn path_step_cost(state: &GameState, unit: &UnitState, aquatic: bool, fly: bool, from: i32, to: i32) -> i32 {
    let settings = get_unit_setting(unit.unit_type);
    let Some(tile) = state.tiles.get(&to) else {
        return 1000;
    };
    let creep = settings.skills.contains(&SkillType::Creep);
    // Rules v123 (Polytopia-Bot plan 11, row D5): a peace partner's Port serves as the mover's own.
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): a Port on frozen water (Ice) is plain ice, as polytopia-sim's
    // port checks ask for water.
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a Port on flooded land or Algae counts as on water
    // (polytopia-sim's `will_embark_onto` reads wetland as water).
    let own_port = get_structure_type_at(state, to) == Some(StructureType::Port)
        && tile.is_water_terrain()
        && crate::functions::port_serves(state, tile.owner, unit.owner);
    if !aquatic && !fly && own_port {
        return 1000;
    }
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion's registered set): Creep does not pass the zone of
    // control here either (polytopia-sim's movement cost checks it before Creep, as `is_terminal` does), so a
    // Centipede's path goes round it. Before, Creep ignored it in the path.
    let ignores_zoc = settings.skills.contains(&SkillType::Infiltrate)
        || settings.skills.contains(&SkillType::Sneak)
        || unit.effects.contains(&UnitEffect::Invisible);
    if !ignores_zoc && is_adjacent_to_enemy_reference(state, to, unit.owner) {
        return 1000;
    }
    if fly {
        return 10;
    }
    let ice = tile.is_frozen();
    if settings.skills.contains(&SkillType::Skate) {
        return if ice { 10 } else { 1000 };
    }
    let glide = state.tribes.get(&unit.owner).is_some_and(|t| {
        crate::settings::technology::has_technology(&t.tech_vanilla, TechnologyType::Polarism)
    });
    if glide && ice {
        return 9;
    }
    let water = matches!(tile.terrain_type, TerrainType::Water | TerrainType::Ocean);
    if water {
        if creep {
            return 10;
        }
    } else {
        if aquatic && !tile.is_flooded() {
            return 1000;
        }
        if creep && tile.terrain_type != TerrainType::Mountain {
            return 10;
        }
    }
    if road_edge_with(state, unit, from, to, &mut |i| is_roadpath_and_usable(state, unit, i)) {
        return 5;
    }
    if matches!(tile.terrain_type, TerrainType::Mountain | TerrainType::Forest)
        || (tile.is_flooded()
            && (settings.skills.contains(&SkillType::Water) || settings.skills.contains(&SkillType::Carry)))
    {
        return 1000;
    }
    if !aquatic && tile.is_algae() {
        return 1000;
    }
    10
}

/// Polytopia-Bot plan 13, S3: what `path_step_cost` reads of the unit and its tribe, which one search does not change,
/// worked out once per search.
struct StepRules {
    aquatic: bool,
    fly: bool,
    creep: bool,
    ignores_zoc: bool,
    skate: bool,
    glide: bool,
    water_or_carry: bool,
}

impl StepRules {
    fn of(state: &GameState, unit: &UnitState, aquatic: bool, fly: bool) -> Self {
        let settings = get_unit_setting(unit.unit_type);
        StepRules {
            aquatic,
            fly,
            creep: settings.skills.contains(&SkillType::Creep),
            ignores_zoc: settings.skills.contains(&SkillType::Infiltrate)
                || settings.skills.contains(&SkillType::Sneak)
                || unit.effects.contains(&UnitEffect::Invisible),
            skate: settings.skills.contains(&SkillType::Skate),
            glide: state.tribes.get(&unit.owner).is_some_and(|t| {
                crate::settings::technology::has_technology(&t.tech_vanilla, TechnologyType::Polarism)
            }),
            water_or_carry: settings.skills.contains(&SkillType::Water) || settings.skills.contains(&SkillType::Carry),
        }
    }
}

/// `path_step_cost`, with the unit's rules from [`StepRules`] and the zone-of-control check and
/// `is_roadpath_and_usable` asked through `zoc` and `road` (Polytopia-Bot plan 13, S3).
fn path_step_cost_with(
    state: &GameState,
    unit: &UnitState,
    rules: &StepRules,
    from: i32,
    to: i32,
    zoc: &mut impl FnMut(i32) -> bool,
    road: &mut impl FnMut(i32) -> bool,
) -> i32 {
    let StepRules { aquatic, fly, creep, ignores_zoc, skate, glide, water_or_carry } = *rules;
    let Some(tile) = state.tiles.get(&to) else {
        return 1000;
    };
    // Rules v123 (Polytopia-Bot plan 11, row D5): a peace partner's Port serves as the mover's own.
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): a Port on frozen water (Ice) is plain ice, as polytopia-sim's
    // port checks ask for water.
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a Port on flooded land or Algae counts as on water
    // (polytopia-sim's `will_embark_onto` reads wetland as water).
    let own_port = get_structure_type_at(state, to) == Some(StructureType::Port)
        && tile.is_water_terrain()
        && crate::functions::port_serves(state, tile.owner, unit.owner);
    if !aquatic && !fly && own_port {
        return 1000;
    }
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion's registered set): Creep does not pass the zone of
    // control here either (polytopia-sim's movement cost checks it before Creep, as `is_terminal` does), so a
    // Centipede's path goes round it. Before, Creep ignored it in the path (`ignores_zoc`: Infiltrate, Sneak or
    // Invisible).
    if !ignores_zoc && zoc(to) {
        return 1000;
    }
    if fly {
        return 10;
    }
    let ice = tile.is_frozen();
    if skate {
        return if ice { 10 } else { 1000 };
    }
    if glide && ice {
        return 9;
    }
    let water = matches!(tile.terrain_type, TerrainType::Water | TerrainType::Ocean);
    if water {
        if creep {
            return 10;
        }
    } else {
        if aquatic && !tile.is_flooded() {
            return 1000;
        }
        if creep && tile.terrain_type != TerrainType::Mountain {
            return 10;
        }
    }
    if road_edge_with(state, unit, from, to, road) {
        return 5;
    }
    if matches!(tile.terrain_type, TerrainType::Mountain | TerrainType::Forest) || (tile.is_flooded() && water_or_carry) {
        return 1000;
    }
    if !aquatic && tile.is_algae() {
        return 1000;
    }
    10
}

fn compute_shortest_path_dijkstra(
    state: &GameState,
    unit: &UnitState,
    target_idx: i32,
) -> Option<Vec<i32>> {
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a unit with a tail moves as far as any other
    // (polytopia-sim's `move_destinations`); Polyfish capped it at one tile.
    let effective_movement = crate::functions::get_unit_movement(state, unit) as f32;
    let mut reachable = std::collections::HashMap::new();
    let mut parent = std::collections::HashMap::new();
    let mut open_list = std::collections::BinaryHeap::new();

    open_list.push(ReachableNode {
        index: unit.coords.idx,
        cost: 0.0,
        terminal: false,
    });
    reachable.insert(unit.coords.idx, 0.0);

    while let Some(current) = open_list.pop() {
        if current.index == target_idx {
            let mut path = Vec::new();
            let mut curr = target_idx;
            while curr != unit.coords.idx {
                path.push(curr);
                // In case parent is missing due to disconnected components (shouldn't happen here)
                if let Some(&p) = parent.get(&curr) {
                    curr = p;
                } else {
                    break;
                }
            }
            path.reverse();
            return Some(path);
        }

        // If current path already exists and is better, skip
        if let Some(&best_cost) = reachable.get(&current.index) {
            if current.cost > best_cost {
                continue;
            }
        }

        if current.terminal {
            continue;
        }

        if current.cost >= effective_movement {
            continue;
        }

        for n_idx in adjacent_indices(state.settings.size, current.index, 1) {
            if n_idx == unit.coords.idx {
                continue;
            }

            if !is_steppable(state, unit, n_idx, false, None) || bridge_blocks(state, unit, current.index, n_idx) {
                continue;
            }

            let move_cost = compute_movement_cost(state, unit, current.index, n_idx);
            if move_cost < 0.0 {
                continue;
            }

            let mut new_cost = current.cost + move_cost;
            if forest_ends_move(state, unit, current.index, n_idx) {
                new_cost = new_cost.max(effective_movement);
            }

            let terminal = is_terminal(state, unit, n_idx, None);

            let existing_cost = reachable.get(&n_idx);
            if existing_cost.is_none() || new_cost < *existing_cost.unwrap() {
                reachable.insert(n_idx, new_cost);
                parent.insert(n_idx, current.index);
                open_list.push(ReachableNode {
                    index: n_idx,
                    cost: new_cost,
                    terminal,
                });
            }
        }
    }

    None
}

fn compute_movement_cost(state: &GameState, unit: &UnitState, from_idx: i32, to_idx: i32) -> f32 {
    compute_movement_cost_with(state, unit, from_idx, to_idx, &mut |i| is_roadpath_and_usable(state, unit, i))
}

/// `compute_movement_cost`, with `is_roadpath_and_usable` asked through `road` (Polytopia-Bot plan 13, S3).
fn compute_movement_cost_with(
    state: &GameState,
    unit: &UnitState,
    from_idx: i32,
    to_idx: i32,
    road: &mut impl FnMut(i32) -> bool,
) -> f32 {
    let cost: f32 = 1.0;

    let settings = get_unit_setting(unit.unit_type);

    if settings.skills.contains(&SkillType::Fly) {
        return cost;
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris; polytopia-sim's movement cost): Glide (Polarism) makes
    // every step onto ice cost 0.9 for a unit that does not skate, before Creep and roads. Before, only a unit's first
    // step, from its own tile, cost 0.5.
    if !settings.skills.contains(&SkillType::Skate)
        && state.tiles.get(&to_idx).is_some_and(|t| t.terrain_type == TerrainType::Ice)
        && state.tribes.get(&unit.owner).is_some_and(|t| {
            crate::settings::technology::has_technology(&t.tech_vanilla, TechnologyType::Polarism)
        })
    {
        return 0.9;
    }

    // Creeping disables road bonuses
    if settings.skills.contains(&SkillType::Creep) {
        return cost;
    }

    // Road bonus. Rules v123 (Polytopia-Bot plan 11, row M1): never for a boat, and never onto ice (T3).
    if road_edge_with(state, unit, from_idx, to_idx, road) {
        return 0.5;
    }

    // Terrain specific costs
    if let Some(tile) = state.tiles.get(&to_idx) {
        // Amphibious units moving on land are slowed (Cost = 2.0)
        // "slows movement on land". Land is any non-water, non-flooded tile.
        if crate::functions::is_amphibious(unit) {
            if !tile.is_water_terrain() {
                return 2.0;
            }
        }
    }

    cost
}

fn is_terminal(
    state: &GameState,
    unit: &UnitState,
    tile_idx: i32,
    occupied: Option<&OccupiedTiles>,
) -> bool {
    let settings = get_unit_setting(unit.unit_type);
    if settings.skills.contains(&SkillType::Fly) {
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): a flying unit stops in an enemy's zone of control
        // like any other unit (polytopia-sim's movement cost checks the zone of control before Fly); nothing else
        // stops it. Before, nothing did.
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): Creep no longer ignores it (below).
        let ignores_zoc = settings.skills.contains(&SkillType::Infiltrate)
            || settings.skills.contains(&SkillType::Sneak)
            || unit.effects.contains(&UnitEffect::Invisible);
        return !ignores_zoc && is_adjacent_to_enemy(state, tile_idx, unit.owner, occupied);
    }

    let tile = state.tiles.get(&tile_idx).unwrap();

    // Skate units are restricted to 1 movement on land (non-ice tiles)
    if settings.skills.contains(&SkillType::Skate) && !tile.is_frozen() {
        return true;
    }

    // Embark (Land unit to Port)
    // Rules v123 (Polytopia-Bot plan 11, row D5): a peace partner's Port serves as the mover's own.
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): a Port on frozen water (Ice) is plain ice, as polytopia-sim's
    // port checks ask for water.
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a Port on flooded land or Algae counts as on water
    // (polytopia-sim's `will_embark_onto` reads wetland as water).
    let is_port = get_structure_type_at(state, tile_idx) == Some(StructureType::Port)
        && tile.is_water_terrain()
        && crate::functions::port_serves(state, tile.owner, unit.owner);

    // "Most land units moving into a Port... unable to perform actions... applied to land units"
    // Exceptions: Water, Amphibious, Flying.
    let is_aquatic = settings.skills.contains(&SkillType::Float);
    let is_amphibious = crate::functions::is_amphibious(unit);

    if is_port && !is_aquatic && !is_amphibious {
        return true;
    }

    // Zone of Control (ZOC)
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): Creep does not ignore it (polytopia-sim's movement cost
    // checks the zone of control before Creep; only Sneak, Hide and invisibility pass), so a Kiton or a Centipede stops
    // next to an enemy.
    if is_adjacent_to_enemy(state, tile_idx, unit.owner, occupied) {
        let ignores_zoc = settings.skills.contains(&SkillType::Infiltrate)
            || settings.skills.contains(&SkillType::Sneak)
            || unit.effects.contains(&UnitEffect::Invisible);
        if !ignores_zoc {
            return true;
        }
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris; polytopia-sim's movement cost): past the zone of control,
    // a skater's step onto ice, and a Polarism owner's step onto ice (Glide), cost a step whatever else lies there
    // (Algae included). Before, Algae on ice stopped them.
    let glide = tile.terrain_type == TerrainType::Ice
        && state.tribes.get(&unit.owner).is_some_and(|t| {
            crate::settings::technology::has_technology(&t.tech_vanilla, TechnologyType::Polarism)
        });
    if settings.skills.contains(&SkillType::Skate) || glide {
        return false;
    }

    if tile.is_water_terrain() {
        // Navigate on to village
        if settings.skills.contains(&SkillType::Navigate)
            && get_structure_type_at(state, tile_idx) == Some(StructureType::Village)
        {
            return true;
        }
    } else {
        // Disembark (Water unit to Land)
        // If Amphibious, land is not terminal (just slow, handled in cost).
        if is_naval_unit(unit.unit_type) && !is_amphibious {
            return true;
        }
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a water-bound unit (Water skill: the Raychi, ships)
    // stops on any tile that is not water or ocean, flooded land and cities included (polytopia-sim's movement cost:
    // a swimmer on dry land, and a water-bound unit on flooded land, is blocked).
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): every boat (Carry) is water-bound too, as polytopia-sim's
    // ships have the Water ability, so a boat that enters flooded land stops there.
    if (settings.skills.contains(&SkillType::Water) || is_naval_unit(unit.unit_type))
        && !matches!(tile.terrain_type, TerrainType::Water | TerrainType::Ocean)
    {
        return true;
    }
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): any swimmer (Float: ships, amphibious units such as the
    // Boomchi) stops on dry land, land that is not flooded (polytopia-sim's movement cost: Swim onto it is blocked).
    if settings.skills.contains(&SkillType::Float)
        && !matches!(tile.terrain_type, TerrainType::Water | TerrainType::Ocean)
        && !tile.is_flooded()
    {
        return true;
    }

    // blocking terrain (Rough Terrain)
    // "Units cannot move through them (they can move onto them, but no further in the same turn)"
    // Flooded rough terrain usually acts like water (not terminal for aquatic)
    // Algae is Rough Terrain (stops movement). Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): only for a
    // land-bound unit (polytopia-sim's `finish_step`), so not for a swimmer (Float) either.
    if tile.is_algae()
        && !settings.skills.contains(&SkillType::Creep)
        && !settings.skills.contains(&SkillType::Fly)
        && !settings.skills.contains(&SkillType::Float)
    // Respect "stops the movement of units without the creep or fly unit skills"
    {
        return true;
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a forest stops the move flooded or not (polytopia-sim's
    // `finish_step` reads the terrain only). Before, a flooded forest did not.
    match tile.terrain_type {
        TerrainType::Forest => {
            let has_creep = settings.skills.contains(&SkillType::Creep);
            let has_usable_road = is_roadpath_and_usable(state, unit, tile_idx);
            // Forest blocks unless Creep or Road
            if !has_creep && !has_usable_road {
                return true;
            }
        }
        TerrainType::Mountain => {
            // Mountain blocks movement (Creep no longer overcomes this penalty)
            return true;
        }
        _ => {}
    }

    false
}

fn is_roadpath_and_usable(state: &GameState, unit: &UnitState, idx: i32) -> bool {
    let tile = match state.tiles.get(&idx) {
        Some(t) => t,
        None => return false,
    };

    // Bridges also act as roads!
    let structure = get_structure_at(state, idx);
    let has_road = tile.has_road
        || crate::functions::get_city_at(state, idx).is_some()
        || (structure.is_some() && structure.unwrap().structure_type == StructureType::Bridge)
        // Also acts like a city
        || (structure.is_some() && structure.unwrap().structure_type == StructureType::Village);
    if !has_road {
        return false;
    }

    // Usable if friendly, neutral or at peace. Infiltrate is purely an attack-targeting
    // skill (only adjacent enemy cities); the road/terrain exemptions its carriers enjoy
    // come from Creep (Cloak) or Fly (Moth), handled in compute_movement_cost/is_terminal.
    tile.owner == unit.owner
        || tile.owner == 0
        || crate::functions::is_at_peace(state, unit.owner, tile.owner)
}

fn is_naval_unit(unit_type: UnitType) -> bool {
    crate::settings::units::get_unit_setting(unit_type)
        .skills
        .contains(&SkillType::Carry)
}

fn is_adjacent_to_enemy(
    state: &GameState,
    idx: i32,
    owner: PlayerId,
    occupied: Option<&OccupiedTiles>,
) -> bool {
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a tail segment (a unit with a leader) exerts no zone of
    // control (polytopia-sim's `exerts_zoc` from version 115).
    any_neighbour(state.settings.size, idx, |neighbor| {
        occupied.is_none_or(|tiles| tiles.may_contain(neighbor)) && exerts_zoc_on(state, neighbor, owner)
    })
}

/// Polytopia-Bot plan 13, S3: `is_adjacent_to_enemy` as it was, over `adjacent_indices`, the oracle of `memo_tests`.
#[cfg(test)]
fn is_adjacent_to_enemy_reference(state: &GameState, idx: i32, owner: PlayerId) -> bool {
    adjacent_indices(state.settings.size, idx, 1).any(|neighbor| {
        get_enemy_at(state, neighbor, owner).is_some_and(|u| u.parent_unit_idx.is_none())
    })
}

/// Polytopia-Bot plan 13, S3: whether `check` holds for any of the tiles `adjacent_indices(size, idx, 1)` gives, in the
/// same order (row by row, then column by column), walked by two plain loops instead of the iterator's adapters.
#[inline]
fn any_neighbour(size: i32, idx: i32, mut check: impl FnMut(i32) -> bool) -> bool {
    let (x, y) = (idx % size, idx / size);
    let (x_last, y_last) = ((x + 1).min(size - 1), (y + 1).min(size - 1));
    let mut ny = (y - 1).max(0);
    while ny <= y_last {
        let mut nx = (x - 1).max(0);
        while nx <= x_last {
            if (nx != x || ny != y) && check(ny * size + nx) {
                return true;
            }
            nx += 1;
        }
        ny += 1;
    }
    false
}

/// Polytopia-Bot plan 13, S3: [`is_adjacent_to_enemy`] with the occupancy, keeping for one search whether each
/// neighbour it reads exerts a zone of control on `owner`'s units (`sources`, one byte per tile: 0 not read yet, 1 no,
/// 2 yes). A neighbour's answer depends on the state only, which a search does not change.
struct ZoneOfControl<'a> {
    state: &'a GameState,
    owner: PlayerId,
    occupied: &'a OccupiedTiles,
    sources: &'a mut [u8],
}

impl ZoneOfControl<'_> {
    fn at(&mut self, idx: i32) -> bool {
        let Self { state, owner, occupied, ref mut sources } = *self;
        any_neighbour(state.settings.size, idx, |neighbor| {
            let slot = &mut sources[neighbor as usize];
            if *slot == 0 {
                let exerts = occupied.may_contain(neighbor) && exerts_zoc_on(state, neighbor, owner);
                *slot = if exerts { 2 } else { 1 };
            }
            *slot == 2
        })
    }
}

/// Whether the unit at `idx` exerts a zone of control on `owner`'s units (Polytopia-Bot plan 13, S3: taken out of
/// [`is_adjacent_to_enemy`] for the path search's table of sources).
fn exerts_zoc_on(state: &GameState, idx: i32, owner: PlayerId) -> bool {
    get_enemy_at(state, idx, owner).is_some_and(|u| u.parent_unit_idx.is_none())
}

/// Generate attack moves for a unit
fn generate_attack_moves(
    state: &GameState,
    unit: &UnitState,
    from_idx: i32,
    occupied: &OccupiedTiles,
    moves: &mut Vec<Box<dyn Move>>,
) {
    // If unit has moved, it needs Dash to attack
    // Skate units on land cannot use Dash
    let on_ice = crate::functions::is_tile_frozen(state, from_idx);
    let can_dash = crate::functions::has_skill(unit, SkillType::Dash)
        && (!crate::functions::has_skill(unit, SkillType::Skate) || on_ice);

    if unit.moved && !can_dash {
        return;
    }
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a tail segment (a unit with a leader) never attacks
    // (polytopia-sim's `attack_options`).
    if unit.parent_unit_idx.is_some() {
        return;
    }
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): a unit with no attack (the Mooni) never attacks unless
    // it converts or infiltrates (polytopia-sim's `attack_options`). A boat is judged by its passenger, as before.
    if unit.passenger_type.is_none()
        && get_unit_setting(unit.unit_type).attack == 0.0
        && !crate::functions::has_skill(unit, SkillType::Convert)
        && !crate::functions::has_skill(unit, SkillType::Infiltrate)
    {
        return;
    }

    // Rules v123 (Polytopia-Bot plan 11, row U13): only targets on tiles the attacker's owner has explored (T3's
    // `military::attack_targets`); a hidden unit was already never a target.
    let explored = |idx: i32| {
        !state.settings._fow
            || state.tiles.get(&idx).is_some_and(|t| t.explorers.contains(&unit.owner))
    };

    if crate::functions::has_skill(unit, SkillType::Infiltrate) {
        for target_idx in get_adjacent_indices(state, from_idx, 1) {
            // Rules v123 (Polytopia-Bot plan 11, row C3): not a peace partner's city, and not a rioting one (T3's
            // `military::attack_targets`).
            let city = crate::functions::get_city_at(state, target_idx);
            if explored(target_idx)
                && crate::functions::is_enemy_city(state, target_idx, unit.owner)
                && !crate::functions::is_under_siege(state, target_idx)
                && city.is_some_and(|c| {
                    !c.riot && !crate::functions::is_protected(state, unit.owner, c.owner)
                })
            {
                moves.push(Box::new(AttackMove::new(from_idx, target_idx)));
            }
        }
    } else {
        if crate::functions::get_unit_attack(state, unit) < 0.0 {
            return;
        }

        let range = get_unit_setting(unit.unit_type).range;
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a Drench unit (the Aquapult, from version 105) can
        // attack every explored tile in range that can flood, whatever stands on it (polytopia-sim's `attack_options`).
        let drench =
            state.settings.version > 104 && crate::functions::has_skill(unit, SkillType::Drench);

        // Check all tiles in range
        for target_idx in adjacent_indices(state.settings.size, from_idx, range) {
            if !explored(target_idx) {
                continue;
            }
            if drench && crate::actions::flood::floodable(state, target_idx) {
                moves.push(Box::new(AttackMove::new(from_idx, target_idx)));
                continue;
            }
            if let Some(enemy) = occupied.enemy_at(state, target_idx, unit.owner) {
                // Rules v123 (Polytopia-Bot plan 11, row D5): no attack on a player in a cool-down either.
                if !crate::functions::is_protected(state, unit.owner, enemy.owner) {
                    moves.push(Box::new(AttackMove::new(from_idx, target_idx)));
                }
            }
        }
    }
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): whether a Segment of `owner` next to `from` could stand on
/// `at` (polytopia-sim's `segment_accessible`, the path finder's test), for an Eat unit's new segment.
pub fn segment_may_stand(state: &GameState, owner: PlayerId, from: i32, at: i32) -> bool {
    let probe = UnitState {
        owner,
        unit_type: UnitType::Segment,
        coords: crate::coords::Coords::from_index(from, state.settings.size),
        ..Default::default()
    };
    is_steppable(state, &probe, at, true, None)
}

fn is_steppable(
    state: &GameState,
    unit: &UnitState,
    idx: i32,
    strict: bool,
    occupied: Option<&OccupiedTiles>,
) -> bool {
    let Some(tile) = state.tiles.get(&idx).filter(|tile| tile.explorers.contains(&unit.owner)) else {
        return false;
    };
    may_enter(state, unit, idx, tile, strict, occupied)
}

/// `is_steppable` for a tile that the unit's player has explored (Polytopia-Bot plan 50: split off for a push).
#[inline]
fn may_enter(
    state: &GameState,
    unit: &UnitState,
    idx: i32,
    tile: &TileState,
    strict: bool,
    occupied: Option<&OccupiedTiles>,
) -> bool {
    let settings = get_unit_setting(unit.unit_type);

    let tribe = state.tribes.get(&unit.owner).unwrap();
    // This tile is explored, so the fog-of-war accessor would read the same value.
    let terrain = tile.terrain_type;

    // tech check using FOW-safe terrain
    if !is_navigationable_terrain(state, tribe, unit.unit_type, terrain, tile) {
        return false;
    }

    // SkillType::Water units can only move on water/ocean/flooded tiles, and (Rules v123, Polytopia-Bot plan 11
    // amendment 3, Cymanti) onto a city or village, as polytopia-sim's `terrain_accessible` lets any unit.
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion's registered set): and onto any tile with Algae, Ice
    // included, since polytopia-sim's wetland is a Flooded or Algae effect whatever the terrain.
    if settings.skills.contains(&SkillType::Water) {
        let is_water_like = matches!(terrain, TerrainType::Water | TerrainType::Ocean)
            || tile.is_flooded()
            || tile.is_algae()
            || get_structure_type_at(state, idx) == Some(StructureType::Village);
        if !is_water_like {
            return false;
        }
    }

    // cannot step if the tile is occupied by an enemy (or any unit if strict).
    // Rules v123 (Polytopia-Bot plan 11, rows U15, M2 and M3): a unit hidden from the mover does not block (moving onto
    // it reveals it), and a Hide unit, or any unit when the other unit is a peace partner's, may pass through the tile
    // but not end there (`step_targets`; T3's `kernels::reach`, `hide_passable` and `peace_unit`).
    if occupied.is_none_or(|tiles| tiles.may_contain(idx)) && let Some(other) = get_unit_at(state, idx) {
        if strict {
            return false;
        }
        if other.owner != unit.owner
            && !hidden_from(state, other, unit.owner)
            && !settings.skills.contains(&SkillType::Hide)
            && !crate::functions::is_at_peace(state, unit.owner, other.owner)
        {
            return false;
        }
    }

    let is_aquatic = settings.skills.contains(&SkillType::Float)
        || settings.skills.contains(&SkillType::Fly)
        || settings.skills.contains(&SkillType::Water);

    if !is_aquatic {
        // Algae and Bridges act like a bridge for land units
        let has_bridge = get_structure_type_at(state, idx) == Some(StructureType::Bridge);
        if tile.is_algae() || has_bridge {
            // Pass
        } else if let Some(structure) = get_structure_at(state, idx) {
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): a Port on Ice is plain ice (polytopia-sim's port
            // check asks for water).
            if structure.structure_type == StructureType::Port
                && matches!(tile.terrain_type, TerrainType::Water | TerrainType::Ocean)
            {
                // Rules v123 (Polytopia-Bot plan 11, row D5): a peace partner's Port serves as the mover's own.
                return crate::functions::port_serves(state, tile.owner, unit.owner);
            }
        }
    }

    if settings.skills.contains(&SkillType::Navigate) {
        let is_water = matches!(terrain, TerrainType::Water | TerrainType::Ocean);
        if !is_water {
            if let Some(structure) = get_structure_at(state, idx) {
                match structure.structure_type {
                    StructureType::Village | StructureType::Ruin => return true,
                    _ => return false,
                }
            } else {
                return false;
            }
        }
    } else if is_aquatic {
        // Aquatic units can step on any water/ocean
        let is_water = matches!(terrain, TerrainType::Water | TerrainType::Ocean);
        if is_water {
            return true;
        }
    } else {
        // Fallback to non-water units, unsteppable
        let is_water = matches!(terrain, TerrainType::Water | TerrainType::Ocean);
        if is_water {
            // algae and bridges are steppable water
            let has_bridge = get_structure_type_at(state, idx) == Some(StructureType::Bridge);
            return tile.is_algae() || has_bridge;
        }
    }

    true
}

/// mlhcorapi fork (Polytopia-Bot plan 50): whether a pushed unit can go to `to`, a tile next to it. The game asks for a
/// path of one move there (polytopia-sim's `push_occupant`; T3's engine and polybots-engine do the same): a step's own
/// rules, on a tile that no unit holds. A bridge that can't be entered from the unit's tile may still be reached by two
/// steps of half a move, over a road.
///
/// The unit's player has explored all the tiles around it. A player's view doesn't say what the other player has
/// explored, so there this isn't asked.
pub(crate) fn pushed_can_reach(state: &GameState, unit: &UnitState, to: i32) -> bool {
    let from = unit.coords.idx;
    let known = state.tiles.get(&from).is_some_and(|tile| tile.explorers.contains(&unit.owner));
    let open = |idx: i32| {
        state.tiles.get(&idx).is_some_and(|tile| {
            (!known || tile.explorers.contains(&unit.owner)) && may_enter(state, unit, idx, tile, false, None)
        })
    };
    if crate::functions::get_true_unit_at(state, to).is_some()
        || !may_finish_on(state, unit.owner, has_skill(unit.unit_type, SkillType::Infiltrate), to)
        || !open(to)
    {
        return false;
    }
    if !bridge_blocks(state, unit, from, to) {
        return true;
    }
    let skills = &get_unit_setting(unit.unit_type).skills;
    let rules = StepRules::of(state, unit, skills.contains(&SkillType::Float), skills.contains(&SkillType::Fly));
    let target = crate::coords::Coords::from_index(to, state.settings.size);
    adjacent_indices(state.settings.size, from, 1).any(|over| {
        let at = crate::coords::Coords::from_index(over, state.settings.size);
        over != to
            && (at.x - target.x).abs() <= 1
            && (at.y - target.y).abs() <= 1
            && open(over)
            && !bridge_blocks(state, unit, from, over)
            && !bridge_blocks(state, unit, over, to)
            && path_step_cost_with(
                state,
                unit,
                &rules,
                from,
                over,
                &mut |i| is_adjacent_to_enemy(state, i, unit.owner, None),
                &mut |i| is_roadpath_and_usable(state, unit, i),
            ) < 10
    })
}

/// FOW-safe version that takes terrain as a parameter (may be predicted during MCTS)
fn is_navigationable_terrain(
    state: &GameState,
    tribe: &TribeState,
    unit_type: UnitType,
    terrain: TerrainType,
    tile: &TileState,
) -> bool {
    if has_skill(unit_type, SkillType::Fly) || has_skill(unit_type, SkillType::Navigate) {
        return true;
    }

    if has_skill(unit_type, SkillType::Water) {
        // Restricted to water/ocean/algae/ice/flooded land. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti):
        // and any city or village, which every unit may enter (polytopia-sim's `terrain_accessible`).
        let is_water_like = matches!(terrain, TerrainType::Water | TerrainType::Ocean)
            || tile.is_algae()
            || tile.is_frozen()
            || tile.is_flooded()
            || get_structure_type_at(state, tile.coords.idx) == Some(StructureType::Village);
        return is_water_like;
    }

    let has_bridge = get_structure_type_at(state, tile.coords.idx) == Some(StructureType::Bridge);
    if tile.is_frozen() || tile.is_algae() || has_bridge {
        return true;
    }

    match terrain {
        TerrainType::Water => tribe.tech_vanilla.iter().any(|t| {
            let s = crate::settings::technology::technology_setting(t.tech_type);
            s.unlocks_terrain == Some(TerrainType::Water)
        }),
        TerrainType::Ocean => tribe.tech_vanilla.iter().any(|t| {
            let s = crate::settings::technology::technology_setting(t.tech_type);
            s.unlocks_terrain == Some(TerrainType::Ocean)
        }),
        TerrainType::Mountain => tribe.tech_vanilla.iter().any(|t| {
            let s = crate::settings::technology::technology_setting(t.tech_type);
            s.unlocks_terrain == Some(TerrainType::Mountain)
        }),
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): flooded land is land every unit may enter (wetland is
        // unlocked from the start, polytopia-sim's `terrain_accessible`). Before, it needed water movement.
        _ => true,
    }
}

#[cfg(test)]
mod execute_tests;

/// Polytopia-Bot plan 13, S3: the searches with each tile's checks asked once give the searches' own answers.
#[cfg(test)]
mod memo_tests {
    use super::*;
    use crate::research::{self, MatchConfig, Opponent};
    use crate::types::{MapSize, MapType, TribeType};
    use crate::Action;

    /// The path search's step cost with the unit's rules worked out once ([`StepRules`]) is the step cost as it was
    /// (`path_step_cost`), for every pair of neighbouring tiles, for every unit type (as the mover's first unit, with
    /// and without Invisible), on boards of random games as they are, with Polarism for every tribe, and with every third
    /// land tile flooded.
    #[test]
    fn step_rules_answer_as_the_reference() {
        use strum::IntoEnumIterator;
        let maps = [MapType::Drylands, MapType::Lakes, MapType::Archipelago, MapType::WaterWorld];
        let tribes = [TribeType::Polaris, TribeType::Aquarion, TribeType::Cymanti, TribeType::Elyrion, TribeType::Kickoo];
        let mut x: u64 = 0x8CB9_2BA7_2F3D_8DD7;
        let mut next = move || {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let (mut pairs, mut differ_by_rule) = (0usize, 0usize);
        for g in 0..6usize {
            let mut game = research::new_match_on(
                MapSize::Tiny,
                maps[g % maps.len()],
                [tribes[g % tribes.len()], tribes[(g + 2) % tribes.len()]],
                980_001 + g as i64,
                MatchConfig::new(Opponent::Human, 2),
            );
            for ply in 0..100 {
                if game.is_game_over() {
                    break;
                }
                if ply % 20 == 10 {
                    for (polarism, flood) in [(false, false), (true, false), (false, true)] {
                        let mut state = game.state.clone();
                        if flood {
                            for (index, tile) in state.tiles.iter_mut() {
                                if index % 3 == 0 && !tile.is_water_terrain() {
                                    tile.effects.insert(TileEffect::Flooded);
                                }
                            }
                        }
                        if polarism {
                            for tribe in state.tribes.values_mut() {
                                tribe.tech_vanilla.push(TechnologyState {
                                    tech_type: TechnologyType::Polarism,
                                    discovered: true,
                                    discovered_turn: 0,
                                });
                            }
                        }
                        let state = &state;
                        let mover = state.settings.current_player_turn_id;
                        let Some(first) = state.tribes.get(&mover).and_then(|t| t.units.first()) else { continue };
                        let size = state.settings.size;
                        for unit_type in UnitType::iter() {
                            for invisible in [false, true] {
                                let mut unit = first.clone();
                                unit.unit_type = unit_type;
                                if invisible {
                                    unit.effects.insert(UnitEffect::Invisible);
                                } else {
                                    unit.effects.remove(&UnitEffect::Invisible);
                                }
                                let settings = get_unit_setting(unit.unit_type);
                                let aquatic = settings.skills.contains(&SkillType::Float);
                                let fly = settings.skills.contains(&SkillType::Fly);
                                let rules = StepRules::of(state, &unit, aquatic, fly);
                                let plain = StepRules::of(&game.state, first, false, false);
                                for from in 0..size * size {
                                    for to in adjacent_indices(size, from, 1) {
                                        let new = path_step_cost_with(
                                            state,
                                            &unit,
                                            &rules,
                                            from,
                                            to,
                                            &mut |i| is_adjacent_to_enemy(state, i, unit.owner, None),
                                            &mut |i| is_roadpath_and_usable(state, &unit, i),
                                        );
                                        let old = path_step_cost(state, &unit, aquatic, fly, from, to);
                                        assert_eq!(new, old, "game {g} ply {ply}: {unit_type:?} {from}->{to}");
                                        // How often the rules matter: the cost with another unit's rules differs.
                                        let other = path_step_cost_with(
                                            state,
                                            &unit,
                                            &plain,
                                            from,
                                            to,
                                            &mut |i| is_adjacent_to_enemy(state, i, unit.owner, None),
                                            &mut |i| is_roadpath_and_usable(state, &unit, i),
                                        );
                                        differ_by_rule += usize::from(other != old);
                                        pairs += 1;
                                    }
                                }
                            }
                        }
                    }
                }
                let actions: Vec<Action> =
                    game.legal_actions().into_iter().filter(|a| *a != Action::Resign).collect();
                let action = actions[(next() as usize) % actions.len()].clone();
                let _ = game.play(&action).expect("a legal action");
            }
        }
        eprintln!("step_rules: {pairs} tile pairs, {differ_by_rule} where another unit's rules give another cost");
        assert!(pairs > 100_000 && differ_by_rule > 1000);
    }

    /// S21 and S22: where the direct step to a neighbouring tile is taken for the path without a search
    /// ([`direct_step_is_the_path`]), the reference search answers with that step; elsewhere the search answers as
    /// before; and a unit's legal steps, whole ([`step_targets`]) and tile by tile ([`steps_to`]), are the reference's. Every unit type, moved to a tile next to an enemy and to two random ones, on boards of random games as
    /// they are; with every tile explored, every technology and roads on half the land; with Polarism, a third of the
    /// land flooded and frozen roads besides; and with roads and bridges but no added technology.
    #[test]
    fn direct_steps_answer_as_the_reference() {
        use strum::IntoEnumIterator;
        let maps = [MapType::Drylands, MapType::Lakes, MapType::Archipelago, MapType::Continents];
        let tribes = [TribeType::Bardur, TribeType::Polaris, TribeType::Aquarion, TribeType::Cymanti, TribeType::Kickoo];
        let mut x: u64 = 0xD1B5_4A32_D192_ED03;
        let mut next = move || {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        // Neighbouring targets answered directly at a cost of at most 10 and at 1000, answered by the search with
        // another path than the direct step, and unreachable.
        let (mut cheap, mut dear, mut around, mut none, mut searched) = (0usize, 0usize, 0usize, 0usize, 0usize);
        for g in 0..5usize {
            let mut game = research::new_match_on(
                MapSize::Tiny,
                maps[g % maps.len()],
                [tribes[g % tribes.len()], tribes[(g + 2) % tribes.len()]],
                985_001 + g as i64,
                MatchConfig::new(Opponent::Human, 2),
            );
            for ply in 0..90 {
                if game.is_game_over() {
                    break;
                }
                if ply % 15 == 14 {
                    for (roads, changed, bridges) in
                        [(false, false, false), (true, false, false), (true, true, false), (true, false, true)]
                    {
                        let mut state = game.state.clone();
                        let players: Vec<PlayerId> = state.tribes.keys().copied().collect();
                        for (index, tile) in state.tiles.iter_mut() {
                            if roads {
                                tile.explorers.extend(players.iter().copied());
                            }
                            if roads && (index / 2 + index) % 2 == 0 && !tile.is_water_terrain() {
                                tile.has_road = true;
                            }
                            if changed && index % 3 == 0 && !tile.is_water_terrain() {
                                tile.effects.insert(TileEffect::Flooded);
                            }
                            if changed && index % 5 == 1 {
                                tile.terrain_type = TerrainType::Ice;
                                tile.has_road = true;
                            }
                        }
                        // Bridges over every water tile between two land tiles, before the technology for boats, which
                        // opens them from every side.
                        if bridges {
                            let water: Vec<i32> = state
                                .tiles
                                .iter()
                                .filter(|(_, t)| t.terrain_type == TerrainType::Water)
                                .map(|(&i, _)| i)
                                .filter(|&i| build::bridge_span(&state, i) != 0)
                                .collect();
                            for index in water {
                                let bridge = StructureState { structure_type: StructureType::Bridge, level: 1, founded: 0 };
                                state.structures.insert(index, Some(bridge));
                            }
                        }
                        // Every technology (Polarism only on the changed boards), so that most terrain is open.
                        if roads && !bridges {
                            for tribe in state.tribes.values_mut() {
                                for tech_type in TechnologyType::iter() {
                                    if tech_type != TechnologyType::Polarism || changed {
                                        let known = TechnologyState { tech_type, discovered: true, discovered_turn: 0 };
                                        tribe.tech_vanilla.push(known);
                                    }
                                }
                            }
                        }
                        let state = &state;
                        let mover = state.settings.current_player_turn_id;
                        let Some(first) = state.tribes.get(&mover).and_then(|t| t.units.first()) else { continue };
                        let size = state.settings.size;
                        let occupied = OccupiedTiles::new(state);
                        let near: Vec<i32> =
                            (0..size * size).filter(|&i| is_adjacent_to_enemy_reference(state, i, mover)).collect();
                        for unit_type in UnitType::iter() {
                            let mut sources = vec![(next() % (size * size) as u64) as i32; 1];
                            sources.push((next() % (size * size) as u64) as i32);
                            if !near.is_empty() {
                                sources.push(near[(next() as usize) % near.len()]);
                            }
                            for source in sources {
                                let mut unit = first.clone();
                                unit.unit_type = unit_type;
                                unit.coords = crate::Coords::from_index(source, size);
                                let settings = get_unit_setting(unit.unit_type);
                                let aquatic = settings.skills.contains(&SkillType::Float);
                                let fly = settings.skills.contains(&SkillType::Fly);
                                let rules = StepRules::of(state, &unit, aquatic, fly);
                                let max_cost = crate::functions::get_unit_movement(state, &unit) * 10;
                                // S22 on the same boards: the unit's legal steps, whole and tile by tile.
                                unit.moved = false;
                                unit.parent_unit_idx = None;
                                let infiltrate = has_skill(unit_type, SkillType::Infiltrate);
                                let expected: Vec<i32> = compute_reachable_tiles_reference(state, &unit, &occupied)
                                    .into_keys()
                                    .filter(|&i| may_stop_on(state, source, unit.owner, infiltrate, &occupied, i))
                                    .collect();
                                let listed: Vec<i32> = step_targets(state, &unit, &occupied).collect();
                                assert_eq!(listed, expected, "game {g} ply {ply}: {unit_type:?} at {source}");
                                for i in 0..size * size {
                                    let one = steps_to(state, &unit, &occupied, i);
                                    assert_eq!(one, expected.contains(&i), "game {g}: {unit_type:?} {source} to {i}");
                                }
                                for target in adjacent_indices(size, source, 1) {
                                    let new = compute_shortest_path(state, &unit, target);
                                    let old = compute_shortest_path_reference(state, &unit, target);
                                    assert_eq!(new, old, "game {g} ply {ply}: {unit_type:?} {source}->{target}");
                                    if direct_step_is_the_path(state, &unit, &rules, target, max_cost) {
                                        if path_step_cost(state, &unit, aquatic, fly, source, target) <= 10 {
                                            cheap += 1;
                                        } else {
                                            dear += 1;
                                        }
                                    } else {
                                        searched += 1;
                                        around += usize::from(old.as_ref().is_some_and(|p| p.len() > 1));
                                        none += usize::from(old.is_none());
                                    }
                                }
                            }
                        }
                    }
                }
                let actions: Vec<Action> =
                    game.legal_actions().into_iter().filter(|a| *a != Action::Resign).collect();
                let action = actions[(next() as usize) % actions.len()].clone();
                let _ = game.play(&action).expect("a legal action");
            }
        }
        eprintln!(
            "direct_steps: {cheap} direct at a cost of at most 10, {dear} direct at 1000, {searched} searched \
             ({around} of them around another tile, {none} without a path)"
        );
        assert!(cheap > 10_000 && dear > 5_000 && around > 50 && none > 1000);
    }

    /// Before every action of random games, for every unit on the board: the reachable tiles and their costs (bit for
    /// bit), and the path to each of a sample of targets, reachable or not, are the reference searches' answers.
    #[test]
    fn memoized_searches_answer_as_the_reference() {
        let maps = [
            MapType::Drylands,
            MapType::Lakes,
            MapType::Continents,
            MapType::Archipelago,
            MapType::WaterWorld,
            MapType::Pangea,
        ];
        let tribes = [
            TribeType::Imperius,
            TribeType::Bardur,
            TribeType::Oumaji,
            TribeType::Kickoo,
            TribeType::Hoodrick,
            TribeType::Luxidoor,
            TribeType::Vengir,
            TribeType::Zebasi,
            TribeType::AiMo,
            TribeType::Quetzali,
            TribeType::Yadakk,
            TribeType::XinXi,
            TribeType::Aquarion,
            TribeType::Elyrion,
            TribeType::Polaris,
            TribeType::Cymanti,
        ];
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        // Roads, techs, steps and attacks are drawn more often, so that roads, zones of control and terrain unlocks
        // come up in the searches.
        let weight = |a: &Action| match a {
            Action::Build { structure: StructureType::Road, .. } => 12,
            Action::Research { .. } | Action::Attack { .. } => 4,
            Action::Step { .. } | Action::Summon { .. } => 3,
            _ => 1,
        };
        let (mut units, mut reached, mut paths, mut found, mut roads) = (0usize, 0usize, 0usize, 0usize, 0usize);
        let (mut zocs, mut steps) = (0usize, 0usize);
        for g in 0..16usize {
            let size = if g % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
            let mut game = research::new_match_on(
                size,
                maps[g % maps.len()],
                [tribes[g % tribes.len()], tribes[(g + 5) % tribes.len()]],
                960_001 + g as i64,
                MatchConfig::new(Opponent::Human, 2),
            );
            for _ply in 0..160 {
                if game.is_game_over() {
                    break;
                }
                let state = &game.state;
                let n = state.settings.size * state.settings.size;
                let occupied = OccupiedTiles::new(state);
                for unit in state.tribes.values().flat_map(|tribe| &tribe.units) {
                    units += 1;
                    let new = compute_reachable_tiles(state, unit, &occupied);
                    let old: Vec<(i32, f32)> =
                        compute_reachable_tiles_reference(state, unit, &occupied).into_iter().collect();
                    assert_eq!(new.len(), old.len(), "game {g}: reachable tiles of the unit at {}", unit.coords.idx);
                    for (a, b) in new.iter().zip(&old) {
                        assert!(a.0 == b.0 && a.1.to_bits() == b.1.to_bits(), "game {g}: {a:?} against {b:?}");
                    }
                    // S22: the legal steps of the unit, and the answer for each tile alone, against the
                    // reference's reach with the same filter. A unit that has moved, and one that has not.
                    for moved in [false, true] {
                        let mut unit = unit.clone();
                        unit.moved = moved;
                        let infiltrate = has_skill(unit.unit_type, SkillType::Infiltrate);
                        let expected: Vec<i32> = old
                            .iter()
                            .map(|&(i, _)| i)
                            .filter(|_| !moved && unit.parent_unit_idx.is_none())
                            .filter(|&i| may_stop_on(state, unit.coords.idx, unit.owner, infiltrate, &occupied, i))
                            .collect();
                        assert_eq!(step_targets(state, &unit, &occupied).collect::<Vec<_>>(), expected, "game {g}");
                        for i in -1..=n {
                            let one = steps_to(state, &unit, &occupied, i);
                            assert_eq!(one, expected.contains(&i), "game {g}: {} to {i}", unit.coords.idx);
                        }
                        steps += expected.len();
                    }
                    reached += new.len();
                    roads += (0..n).filter(|&i| is_roadpath_and_usable(state, unit, i)).count();
                    // The path search's zone of control answers as `is_adjacent_to_enemy` on every tile, asked in a
                    // random order so that its kept sources come from earlier tiles' questions.
                    let mut sources = vec![0u8; n as usize];
                    let mut zone = ZoneOfControl { state, owner: unit.owner, occupied: &occupied, sources: &mut sources };
                    let start = (next() % n as u64) as i32;
                    for k in 0..n {
                        let i = (start + k * 37) % n;
                        assert_eq!(zone.at(i), is_adjacent_to_enemy_reference(state, i, unit.owner), "game {g}: {i}");
                    }
                    for i in 0..n {
                        let zoc = is_adjacent_to_enemy_reference(state, i, unit.owner);
                        assert_eq!(is_adjacent_to_enemy(state, i, unit.owner, None), zoc, "game {g}: zone at {i}");
                        assert_eq!(is_adjacent_to_enemy(state, i, unit.owner, Some(&occupied)), zoc, "game {g}: {i}");
                        zocs += usize::from(zoc);
                    }
                    if unit.owner != state.settings.current_player_turn_id {
                        continue;
                    }
                    let mut targets: Vec<i32> = new.iter().map(|&(i, _)| i).collect();
                    while targets.len() > 6 {
                        targets.swap_remove((next() as usize) % targets.len());
                    }
                    targets.push((next() % n as u64) as i32);
                    targets.push((next() % n as u64) as i32);
                    for target in targets {
                        let new = compute_shortest_path(state, unit, target);
                        let old = compute_shortest_path_reference(state, unit, target);
                        assert_eq!(new, old, "game {g}: path of the unit at {} to {target}", unit.coords.idx);
                        paths += 1;
                        found += usize::from(new.is_some());
                    }
                }
                let actions: Vec<Action> = game
                    .legal_actions()
                    .into_iter()
                    .filter(|a| *a != Action::Resign)
                    .collect();
                let total: u64 = actions.iter().map(|a| weight(a) as u64).sum();
                let mut pick = next() % total;
                let mut chosen = actions.len() - 1;
                for (i, a) in actions.iter().enumerate() {
                    let w = weight(a) as u64;
                    if pick < w {
                        chosen = i;
                        break;
                    }
                    pick -= w;
                }
                let action = actions[chosen].clone();
                let _ = game.play(&action).expect("a legal action");
            }
        }
        eprintln!(
            "memo_tests: {units} unit searches, {reached} reachable tiles, {paths} paths ({found} found), \
             {roads} usable road tiles seen, {zocs} tiles in a zone of control, {steps} legal steps"
        );
        assert!(units > 1000 && paths > 1000 && roads > 100 && zocs > 100);
        assert!(steps > 10_000);
    }
}
