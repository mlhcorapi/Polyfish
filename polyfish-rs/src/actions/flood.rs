//! Flooding, draining and Bubble: Aquarion's water rules.
//!
//! Added in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 11 amendment 3, Aquarion): polytopia-sim's
//! `flood_tile`, `drain_tile`, `flood_tile_action` and the bubble rules of `engine/apply.rs` (rules version 123).
//!
//! - **What can flood**: a land tile that is not Water, Ocean, Mountain or Ice and is not flooded yet; a building or a
//!   city on it does not matter.
//! - **A flood** gives the tile the Flooded effect (and Swamped for the Swamp skin, which Polyfish gives no player).
//! - **The flood-tile action** (a Canal, a Crab's step, a Drench hit) floods a floodable tile, updates the player's
//!   connections and gives a unit standing there the bubble step.
//! - **A drain** (a capture by a tribe without the Flooded ability, or a unit clearing the flood) lifts Flooded and
//!   Algae, and Swamped on a tile with the Swamp skin.
//! - **Bubble**: a player with Waterways (the Bubble ability) whose Amphibious unit ends a move on a flooded tile, or
//!   stands on one that floods, gets the Bubble effect (one more movement). It loses it when it is hit, and when it ends
//!   a move on dry land (land that is neither flooded nor under Algae).

use crate::PlayerId;
use crate::actions::{UndoCallback, chain_undos, noop_undo};
use crate::states::GameState;
use crate::types::{SkillType, TechnologyType, TerrainType, TileEffect, TribeType, UnitEffect};

/// The Swamp skin: a flood on it adds Swamped (polytopia-sim's `SKIN_SWAMP`).
const SKIN_SWAMP: i32 = 17;

/// Whether the tile at `idx` can flood (polytopia-sim's `floodable`).
pub fn floodable(state: &GameState, idx: i32) -> bool {
    state.tiles.get(&idx).is_some_and(|t| {
        !matches!(
            t.terrain_type,
            TerrainType::Water | TerrainType::Ocean | TerrainType::Mountain | TerrainType::Ice
        ) && !t.is_flooded()
    })
}

/// Whether `player`'s tribe has the Flooded tribe ability (Aquarion): a city it captures floods.
pub fn has_flooded_ability(state: &GameState, player: PlayerId) -> bool {
    state
        .tribes
        .get(&player)
        .is_some_and(|t| t.tribe_type == TribeType::Aquarion)
}

fn tile_effects_undo(state: &GameState, idx: i32) -> UndoCallback {
    let Some(t) = state.tiles.get(&idx) else {
        return noop_undo();
    };
    let effects = t.effects.clone();
    Box::new(move |s| {
        if let Some(t) = s.tiles.get_mut(&idx) {
            t.effects = effects;
        }
    })
}

/// Flood the tile at `idx` (polytopia-sim's `flood_tile`): Flooded, and Swamped on the Swamp skin.
pub fn flood_tile(state: &mut GameState, idx: i32) -> UndoCallback {
    let undo = tile_effects_undo(state, idx);
    if let Some(t) = state.tiles.get_mut(&idx) {
        t.effects.insert(TileEffect::Flooded);
        if t.skin_type == SKIN_SWAMP {
            t.effects.insert(TileEffect::Swamped);
        }
    }
    undo
}

/// Drain the tile at `idx` (polytopia-sim's `drain_tile`): it loses Algae and Flooded, and Swamped on the Swamp skin.
pub fn drain_tile(state: &mut GameState, idx: i32) -> UndoCallback {
    let undo = tile_effects_undo(state, idx);
    if let Some(t) = state.tiles.get_mut(&idx) {
        t.effects.remove(&TileEffect::Algae);
        t.effects.remove(&TileEffect::Flooded);
        if t.skin_type == SKIN_SWAMP {
            t.effects.remove(&TileEffect::Swamped);
        }
    }
    undo
}

/// The flood-tile action of `player` on `idx` (polytopia-sim's `flood_tile_action`): only on a floodable tile; the tile
/// floods, the player's connections are updated, and a unit standing there gets the bubble step.
pub fn flood_tile_action(state: &mut GameState, player: PlayerId, idx: i32) -> UndoCallback {
    if !floodable(state, idx) {
        return noop_undo();
    }
    let mut undos = vec![flood_tile(state, idx)];
    undos.push(crate::actions::connection::update_capital_connections(
        state, player,
    ));
    if let Some((owner, slot)) = unit_slot(state, idx) {
        undos.push(bubble_step(state, owner, slot));
    }
    chain_undos(undos)
}

/// Where a unit stands: its owner and its index in the owner's list.
pub fn unit_slot(state: &GameState, idx: i32) -> Option<(PlayerId, usize)> {
    let unit = crate::functions::get_unit_at(state, idx)?;
    let owner = unit.owner;
    let slot = state
        .tribes
        .get(&owner)?
        .units
        .iter()
        .position(|u| u.coords.idx == idx)?;
    Some((owner, slot))
}

/// Whether the bubble step gives `owner`'s unit `slot` the Bubble effect (polytopia-sim's `bubble_step_due`): its owner
/// has Waterways, it is Amphibious, it stands on a flooded tile and has no Bubble yet.
pub fn bubble_step_due(state: &GameState, owner: PlayerId, slot: usize) -> bool {
    let Some(tribe) = state.tribes.get(&owner) else {
        return false;
    };
    let Some(unit) = tribe.units.get(slot) else {
        return false;
    };
    crate::settings::technology::has_technology(&tribe.tech_vanilla, TechnologyType::Waterways)
        && state
            .tiles
            .get(&unit.coords.idx)
            .is_some_and(|t| t.is_flooded())
        && crate::functions::has_skill(unit, SkillType::Amphibious)
        && !unit.effects.contains(&UnitEffect::Bubble)
}

/// The bubble step (polytopia-sim's `check_bubble_step`).
pub fn bubble_step(state: &mut GameState, owner: PlayerId, slot: usize) -> UndoCallback {
    if bubble_step_due(state, owner, slot) {
        crate::actions::try_add_effect(state, owner, slot, UnitEffect::Bubble)
    } else {
        noop_undo()
    }
}

/// The last bubble rule of a move (polytopia-sim's `drop_bubble_on_dry_land`): an Amphibious unit with Bubble that ends
/// on land that is neither flooded nor under Algae loses it.
pub fn drop_bubble_on_dry_land(
    state: &mut GameState,
    owner: PlayerId,
    slot: usize,
) -> UndoCallback {
    let Some(unit) = state.tribes.get(&owner).and_then(|t| t.units.get(slot)) else {
        return noop_undo();
    };
    let dry = state.tiles.get(&unit.coords.idx).is_some_and(|t| {
        matches!(
            t.terrain_type,
            TerrainType::Field | TerrainType::Mountain | TerrainType::Forest | TerrainType::Ice
        ) && !t.is_flooded()
            && !t.is_algae()
    });
    if dry
        && unit.effects.contains(&UnitEffect::Bubble)
        && crate::functions::has_skill(unit, SkillType::Amphibious)
    {
        crate::actions::try_remove_effect(state, owner, slot, UnitEffect::Bubble)
    } else {
        noop_undo()
    }
}
