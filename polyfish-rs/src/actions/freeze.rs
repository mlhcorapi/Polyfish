// Modified 2026-12-21 (Polytopia-Bot plan 13, S3): `can_break_ice` and `can_freeze_area` walk the neighbours without collecting them.
//! Freezing, breaking ice and the Polaris climate.
//!
//! Added in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 11 amendment 3, Polaris): polytopia-sim's
//! `engine/freeze.rs` (rules version 123; its `docs/freezing.md`). Before, a freeze turned the water next to the unit
//! into ice and froze the enemy units there, and nothing else: no climate, no flood, no ice bank level, and the units
//! kept their moves until their owner's turn.
//!
//! - **What can be frozen** by a player: water and ocean, a flooded tile, a tile of another climate (or with a skin;
//!   Polyfish gives players none), and a tile whose unit the player sees and may freeze. A unit may be frozen when it is
//!   not the player's own, not a peace partner's or in the cool-down after peace, and not frozen already.
//! - **A frozen tile** turns to Ice when it is water, loses Swamped (a flood stays), and takes the player's climate.
//! - **A frozen unit**: the attack is noted against its owner, it is marked moved and attacked and Frozen, and the
//!   freezer's Pacifist task starts again. It thaws when its owner ends a turn.
//! - **A freeze-area action** decides every tile and unit of the square before anything freezes, then freezes the units
//!   and tiles in tile order, and updates the freezer's connections.
//! - **Ice banks** take the level `frozen tiles / 20` (at most 30) after a tile freezes, after ice breaks and after a
//!   build, and at their owner's turn start.
//! - **The spread**: a capture or a border growth freezes the city's tiles for Polaris and takes the Polaris climate
//!   back for any other tribe (on land that is not ice); at the start of a turn a player's own land takes its climate
//!   back the same way.
//! - **Break Ice** is a unit command: every breakable ice tile of the square round the unit, its own tile included,
//!   turns to Ocean, or to Water when land that is not ice lies beside it on a side.

use crate::actions::{UndoCallback, chain_undos, noop_undo};
use crate::functions::{get_unit_at, has_skill, is_at_peace, is_protected};
use crate::states::{GameState, TileState, UnitState};
use crate::PlayerId;
use crate::types::{SkillType, StructureType, TerrainType, TileEffect, TribeType, UnitEffect};

/// Frozen tiles per ice bank level, and the bank's top level (polytopia-sim's rules data v28).
const TILES_PER_LEVEL: i32 = 20;
const ICE_BANK_MAX_LEVEL: i32 = 30;

/// The climate a player's freezing paints: its tribe's.
fn player_climate(state: &GameState, player: PlayerId) -> TribeType {
    state.tribes.get(&player).map_or(TribeType::None, |t| t.tribe_type)
}

/// Whether a climate spreads (the climate of a tribe with the spread ability: Polaris).
fn climate_spreads(climate: TribeType) -> bool {
    climate == TribeType::Polaris
}

/// polytopia-sim's `is_land`: field, mountain, forest and ice.
fn is_land(terrain: TerrainType) -> bool {
    matches!(terrain, TerrainType::Field | TerrainType::Mountain | TerrainType::Forest | TerrainType::Ice)
}

fn is_water(terrain: TerrainType) -> bool {
    matches!(terrain, TerrainType::Water | TerrainType::Ocean)
}

/// The square of `radius` round `center` and the centre itself, in tile order (polytopia-sim sorts by row, then column).
fn square(state: &GameState, center: i32, radius: i32) -> Vec<i32> {
    let mut tiles = crate::functions::get_adjacent_indices(state, center, radius);
    tiles.push(center);
    tiles.sort_unstable();
    tiles
}

/// Where a unit stands: its owner and its index in the owner's list.
fn unit_slot(state: &GameState, idx: i32) -> Option<(PlayerId, usize)> {
    let unit = get_unit_at(state, idx)?;
    let owner = unit.owner;
    let slot = state.tribes.get(&owner)?.units.iter().position(|u| u.coords.idx == idx)?;
    Some((owner, slot))
}

/// Whether `player` may freeze `unit`: not its own, not a peace partner's or one in the cool-down after peace, and not
/// frozen already (polytopia-sim's `unit_freezable`).
pub fn unit_freezable(state: &GameState, unit: &UnitState, player: PlayerId) -> bool {
    !is_protected(state, player, unit.owner) && !unit.effects.contains(&UnitEffect::Frozen)
}

/// Whether `player` may freeze the tile at `idx` (polytopia-sim's `tile_freezable`, version 123); with `only_owned` the
/// tile must be the player's.
pub fn tile_freezable(state: &GameState, idx: i32, player: PlayerId, only_owned: bool) -> bool {
    let Some(tile) = state.tiles.get(&idx) else {
        return false;
    };
    if only_owned && tile.owner != player {
        return false;
    }
    if is_water(tile.terrain_type) || tile.is_flooded() {
        return true;
    }
    if tile.climate != player_climate(state, player) || tile.skin_type != 0 {
        return true;
    }
    get_unit_at(state, idx)
        .filter(|u| {
            !u.effects.contains(&UnitEffect::Invisible) || u.owner == player || is_at_peace(state, player, u.owner)
        })
        .is_some_and(|u| unit_freezable(state, u, player))
}

/// Restore the parts of a tile that freezing and breaking change (terrain, effects, climate and skin), and nothing else:
/// a whole-tile copy would also bring back the unit cache of a move whose own undo ran first.
fn tile_undo(state: &GameState, idx: i32) -> UndoCallback {
    let Some(t) = state.tiles.get(&idx) else {
        return noop_undo();
    };
    let (terrain, effects, climate, skin) = (t.terrain_type, t.effects.clone(), t.climate, t.skin_type);
    Box::new(move |s| {
        if let Some(t) = s.tiles.get_mut(&idx) {
            t.terrain_type = terrain;
            t.effects = effects;
            t.climate = climate;
            t.skin_type = skin;
        }
    })
}

fn set_tile(state: &mut GameState, idx: i32, change: impl FnOnce(&mut TileState)) -> UndoCallback {
    let undo = tile_undo(state, idx);
    if let Some(tile) = state.tiles.get_mut(&idx) {
        change(tile);
    }
    undo
}

/// Freeze one tile for `player`, if it still can be (polytopia-sim's `freeze_tile` without the ice bank check, which the
/// callers run once they are done): water turns to Ice, Swamped is lifted (a flood stays), and the tile takes the
/// player's climate.
fn freeze_tile(state: &mut GameState, player: PlayerId, idx: i32) -> UndoCallback {
    if !tile_freezable(state, idx, player, false) {
        return noop_undo();
    }
    let climate = player_climate(state, player);
    set_tile(state, idx, |t| {
        if is_water(t.terrain_type) {
            t.terrain_type = TerrainType::Ice;
        }
        if t.effects.contains(&TileEffect::Flooded) {
            t.effects.remove(&TileEffect::Swamped);
        }
        t.climate = climate;
        t.skin_type = 0;
    })
}

/// Freeze the unit at `idx` as an attack of `player` on its owner (polytopia-sim's `freeze_unit`): the attack is noted,
/// the unit is marked moved, attacked and Frozen, and the freezer's Pacifist task starts again. A freeze is always the
/// mover's, so `diplomacy::hostile` notes it.
pub fn freeze_unit(state: &mut GameState, player: PlayerId, idx: i32) -> UndoCallback {
    let Some((owner, slot)) = unit_slot(state, idx) else {
        return noop_undo();
    };
    let mut undos = vec![crate::actions::diplomacy::hostile(state, owner)];
    if let Some(unit) = state.tribes.get_mut(&owner).and_then(|t| t.units.get_mut(slot)) {
        let (moved, attacked, frozen) = (unit.moved, unit.attacked, unit.effects.contains(&UnitEffect::Frozen));
        let stepped = std::mem::take(&mut unit.stepped);
        unit.moved = true;
        unit.attacked = true;
        unit.effects.insert(UnitEffect::Frozen);
        undos.push(Box::new(move |s| {
            if let Some(unit) = s.tribes.get_mut(&owner).and_then(|t| t.units.get_mut(slot)) {
                unit.moved = moved;
                unit.attacked = attacked;
                unit.stepped = stepped;
                if !frozen {
                    unit.effects.remove(&UnitEffect::Frozen);
                }
            }
        }));
    }
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a frozen unit with Tentacles lets go of its tiles
    // (polytopia-sim's `freeze_unit`).
    if state.tribes.get(&owner).and_then(|t| t.units.get(slot)).is_some_and(|u| crate::actions::tentacles::has_tentacles(u.unit_type)) {
        undos.push(crate::actions::tentacles::update_tentacles(state));
    }
    if let Some(tribe) = state.tribes.get_mut(&player) {
        let old = std::mem::replace(&mut tribe.attacked_this_turn, true);
        undos.push(Box::new(move |s| {
            if let Some(t) = s.tribes.get_mut(&player) {
                t.attacked_this_turn = old;
            }
        }));
    }
    chain_undos(undos)
}

/// The freeze-area action (polytopia-sim's `freeze_area`): every tile and unit of the square of `radius` round `center`
/// is judged first, then the units (with `freeze_units`) and tiles freeze in tile order; then the ice banks are checked
/// and the freezer's connections updated.
pub fn freeze_area(
    state: &mut GameState,
    player: PlayerId,
    center: i32,
    radius: i32,
    freeze_units: bool,
    only_owned: bool,
) -> UndoCallback {
    let plan: Vec<(i32, bool, bool)> = square(state, center, radius)
        .into_iter()
        .map(|idx| {
            let tile = tile_freezable(state, idx, player, only_owned);
            let unit = freeze_units && get_unit_at(state, idx).is_some_and(|u| unit_freezable(state, u, player));
            (idx, tile, unit)
        })
        .collect();
    let mut undos = Vec::new();
    for (idx, tile, unit) in plan {
        if unit {
            undos.push(freeze_unit(state, player, idx));
        }
        if tile {
            undos.push(freeze_tile(state, player, idx));
        }
    }
    undos.push(check_ice_bank_levels(state));
    undos.push(crate::actions::connection::update_capital_connections(state, player));
    chain_undos(undos)
}

/// The Autofreeze of a Mooni or Gaami that reaches `idx` by a move that is not a push.
pub fn autofreeze(state: &mut GameState, player: PlayerId, unit: &UnitState, idx: i32) -> UndoCallback {
    if has_skill(unit, SkillType::AutoFreeze) {
        freeze_area(state, player, idx, 1, true, false)
    } else {
        noop_undo()
    }
}

/// Whether a tile counts as frozen for the ice banks: Ice, or land of the Polaris climate (polytopia-sim's
/// `tile_is_frozen`; water of the Polaris climate does not).
pub fn tile_is_frozen(tile: &TileState) -> bool {
    tile.terrain_type == TerrainType::Ice || (tile.climate == TribeType::Polaris && !is_water(tile.terrain_type))
}

/// The level every ice bank has: one for every 20 frozen tiles on the map, at most 30.
pub fn ice_bank_level(state: &GameState) -> i32 {
    let frozen = state.tiles.values().filter(|t| tile_is_frozen(t)).count() as i32;
    (frozen / TILES_PER_LEVEL).min(ICE_BANK_MAX_LEVEL)
}

/// Set the level of every ice bank of `owner` (every player's with `None`) to [`ice_bank_level`] (polytopia-sim's
/// `check_ice_bank_levels`, and the level sync of its owner's turn start). A level-up of an ice bank gives nothing.
fn set_ice_bank_levels(state: &mut GameState, owner: Option<PlayerId>) -> UndoCallback {
    let banks: Vec<i32> = state
        .structures
        .iter()
        .filter(|(_, s)| s.as_ref().is_some_and(|s| s.structure_type == StructureType::IceBank))
        .map(|(&idx, _)| idx)
        .filter(|idx| owner.is_none_or(|o| state.tiles.get(idx).is_some_and(|t| t.owner == o)))
        .collect();
    if banks.is_empty() {
        return noop_undo();
    }
    let level = ice_bank_level(state);
    let mut old = Vec::new();
    for idx in banks {
        if let Some(Some(s)) = state.structures.get_mut(&idx)
            && s.level != level
        {
            old.push((idx, s.level));
            s.level = level;
        }
    }
    if old.is_empty() {
        return noop_undo();
    }
    Box::new(move |s| {
        for (idx, level) in old {
            if let Some(Some(st)) = s.structures.get_mut(&idx) {
                st.level = level;
            }
        }
    })
}

/// polytopia-sim's `check_ice_bank_levels`: after a tile freezes, after ice breaks and after a build.
pub fn check_ice_bank_levels(state: &mut GameState) -> UndoCallback {
    set_ice_bank_levels(state, None)
}

/// The start of `player`'s turn: its ice banks take their level, as every other improvement's is brought up to date.
pub fn start_ice_bank_levels(state: &mut GameState, player: PlayerId) -> UndoCallback {
    set_ice_bank_levels(state, Some(player))
}

/// A spreading climate is taken back when its tile is held by a player of another tribe (polytopia-sim's
/// `restore_climate`): the tile takes the holder's climate, on land that is not ice. A Polaris holder leaves it.
fn restore_climate(state: &mut GameState, player: PlayerId, idx: i32) -> UndoCallback {
    let Some(tile) = state.tiles.get(&idx) else {
        return noop_undo();
    };
    if !climate_spreads(tile.climate) {
        return noop_undo();
    }
    let climate = player_climate(state, player);
    if climate_spreads(climate) {
        // Only the skin is brought into line; Polyfish's players have none.
        if !is_land(tile.terrain_type) || tile.skin_type == 0 {
            return noop_undo();
        }
        return set_tile(state, idx, |t| t.skin_type = 0);
    }
    if !is_land(tile.terrain_type) || tile.terrain_type == TerrainType::Ice {
        return noop_undo();
    }
    set_tile(state, idx, |t| {
        t.climate = climate;
        t.skin_type = 0;
    })
}

/// The tiles a city rules.
fn city_area(state: &GameState, city: i32) -> Vec<i32> {
    let mut tiles: Vec<i32> = state
        .tiles
        .iter()
        .filter(|(_, t)| t.ruling_city_coords.is_some_and(|c| c.idx == city))
        .map(|(&idx, _)| idx)
        .collect();
    tiles.sort_unstable();
    tiles
}

/// What a capture or a border growth does to the climate of the city's tiles (polytopia-sim's `capture_climate`): a
/// Polaris player freezes every tile the city rules (no units), any other player takes the Polaris climate back.
pub fn capture_climate(state: &mut GameState, player: PlayerId, city: i32) -> UndoCallback {
    let spreads = climate_spreads(player_climate(state, player));
    let mut undos = Vec::new();
    for idx in city_area(state, city) {
        undos.push(if spreads { freeze_tile(state, player, idx) } else { restore_climate(state, player, idx) });
    }
    if spreads {
        undos.push(check_ice_bank_levels(state));
    }
    chain_undos(undos)
}

/// A border growth's own freeze: a Polaris city freezes the square of its new border round it, its owner's tiles only
/// and no units (after [`capture_climate`]).
pub fn border_growth_freeze(state: &mut GameState, player: PlayerId, city: i32, radius: i32) -> UndoCallback {
    if climate_spreads(player_climate(state, player)) {
        freeze_area(state, player, city, radius, false, true)
    } else {
        noop_undo()
    }
}

/// The start of `player`'s turn (polytopia-sim's `restore_climate_at_turn_start`): each tile the player owns has a
/// spreading climate taken back.
pub fn restore_climate_at_turn_start(state: &mut GameState, player: PlayerId) -> UndoCallback {
    let mut owned: Vec<i32> = state.tiles.iter().filter(|(_, t)| t.owner == player).map(|(&i, _)| i).collect();
    owned.sort_unstable();
    chain_undos(owned.into_iter().map(|idx| restore_climate(state, player, idx)).collect())
}

/// Whether the unit at a tile hides from `viewer`: it is invisible and neither the viewer's nor a peace partner's.
fn hidden_from(state: &GameState, unit: &UnitState, viewer: PlayerId) -> bool {
    unit.effects.contains(&UnitEffect::Invisible) && unit.owner != viewer && !is_at_peace(state, viewer, unit.owner)
}

/// Whether `viewer` may break the ice at `idx` (polytopia-sim's `has_breakable_ice`, version 123): an ice tile with no
/// unit, or with a unit that swims or flies or hides from the viewer, or one with Algae or a bridge.
pub fn has_breakable_ice(state: &GameState, idx: i32, viewer: PlayerId) -> bool {
    let Some(tile) = state.tiles.get(&idx) else {
        return false;
    };
    if tile.terrain_type != TerrainType::Ice {
        return false;
    }
    let Some(unit) = get_unit_at(state, idx) else {
        return true;
    };
    if has_skill(unit, SkillType::Float) {
        return true;
    }
    if tile.is_algae()
        || crate::functions::get_structure_type_at(state, idx) == Some(StructureType::Bridge)
        || has_skill(unit, SkillType::Fly)
    {
        return true;
    }
    hidden_from(state, unit, viewer)
}

/// Whether the unit can break ice (polytopia-sim's `can_break_ice`): it is not a tail segment, has not attacked, has not
/// moved unless it has Dash, has no Autofreeze, and breakable ice lies next to it.
pub fn can_break_ice(state: &GameState, unit: &UnitState) -> bool {
    if unit.parent_unit_idx.is_some() || unit.attacked {
        return false;
    }
    if (unit.moved && !has_skill(unit, SkillType::Dash)) || has_skill(unit, SkillType::AutoFreeze) {
        return false;
    }
    // Polytopia-Bot plan 13, S3: the neighbours as an iterator, not a collected vector (same order).
    crate::functions::adjacent_indices(state.settings.size, unit.coords.idx, 1)
        .any(|idx| has_breakable_ice(state, idx, unit.owner))
}

/// Whether the unit can freeze the area round it (polytopia-sim's `can_freeze_area`): it has Freeze Area, has neither
/// moved nor attacked, and a tile next to it can be frozen.
pub fn can_freeze_area(state: &GameState, unit: &UnitState) -> bool {
    !unit.moved
        && !unit.attacked
        && has_skill(unit, SkillType::FreezeArea)
        && crate::functions::adjacent_indices(state.settings.size, unit.coords.idx, 1)
            .any(|idx| tile_freezable(state, idx, unit.owner, false))
}

/// The break-ice command of the unit at `idx` (polytopia-sim's `do_break_ice`): the unit is spent and shows itself;
/// every breakable ice tile of the square round it, its own tile included, breaks (a tile holding a unit hidden from
/// the player reveals the unit instead); the ice banks are checked and the player's connections updated.
pub fn break_ice(state: &mut GameState, idx: i32) -> UndoCallback {
    let Some((owner, slot)) = unit_slot(state, idx) else {
        return noop_undo();
    };
    let mut undos = vec![crate::actions::end_unit_turn(state, owner, slot)];
    undos.push(crate::actions::try_remove_effect(state, owner, slot, UnitEffect::Invisible));
    let plan: Vec<i32> =
        square(state, idx, 1).into_iter().filter(|&i| has_breakable_ice(state, i, owner)).collect();
    for tile in plan {
        if let Some(hidden) = get_unit_at(state, tile).filter(|u| hidden_from(state, u, owner)).map(|u| u.coords.idx)
        {
            if let Some((o, s)) = unit_slot(state, hidden) {
                undos.push(crate::actions::try_remove_effect(state, o, s, UnitEffect::Invisible));
            }
            continue;
        }
        if !has_breakable_ice(state, tile, owner) {
            continue;
        }
        let size = state.settings.size;
        let (x, y) = (tile % size, tile / size);
        let shallow = [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().any(|(dx, dy)| {
            let (nx, ny) = (x + dx, y + dy);
            (0..size).contains(&nx)
                && (0..size).contains(&ny)
                && state
                    .tiles
                    .get(&(ny * size + nx))
                    .is_some_and(|t| is_land(t.terrain_type) && t.terrain_type != TerrainType::Ice)
        });
        undos.push(set_tile(state, tile, |t| {
            t.terrain_type = if shallow { TerrainType::Water } else { TerrainType::Ocean };
            t.skin_type = 0;
        }));
    }
    undos.push(check_ice_bank_levels(state));
    undos.push(crate::actions::connection::update_capital_connections(state, owner));
    chain_undos(undos)
}
