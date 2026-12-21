//! Clear a tile effect (rules v123, Polytopia-Bot plan 11 amendment 3, Cymanti). Added by the mlhcorapi fork.
//!
//! A unit that swims, is amphibious or flies and can still move or attack can clear the Algae on its tile; the unit is
//! then spent (polytopia-sim's `clear_effect_commands` and `do_clear_tile_effect`, the game's clear-tile-effect
//! command). It is Polyfish's `AbilityType::Drain`, which had no move before. Clearing a flood is the Aquarion PR's.

use crate::moves::{Move, MoveResult};
use crate::states::{GameState, UnitState};
use crate::types::{AbilityType, MoveType, SkillType, TileEffect, UnitEffect};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearEffectMove {
    pub src_index: i32,
}

impl ClearEffectMove {
    pub fn new(src_index: i32) -> Self {
        Self { src_index }
    }
}

/// Whether the unit can clear its tile's Algae: the tile has Algae, the unit swims, is amphibious or flies, and it can
/// move (not moved, not frozen) or attack (not attacked, not frozen, and not moved unless it has Dash).
pub fn can_clear_algae(state: &GameState, unit: &UnitState) -> bool {
    use crate::functions::has_skill;
    let frozen = unit.effects.contains(&UnitEffect::Frozen);
    let can_move = !unit.moved && !frozen;
    let can_attack = !unit.attacked && !frozen && (!unit.moved || has_skill(unit, SkillType::Dash));
    (can_move || can_attack)
        && (has_skill(unit, SkillType::Float)
            || has_skill(unit, SkillType::Amphibious)
            || has_skill(unit, SkillType::Fly))
        && state
            .tiles
            .get(&unit.coords.idx)
            .is_some_and(|t| t.is_algae())
}

impl Move for ClearEffectMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let idx = self.src_index;
        let owner = state.settings.current_player_turn_id;
        let unit_idx = state
            .tribes
            .get(&owner)
            .and_then(|t| t.units.iter().position(|u| u.coords.idx == idx))
            .ok_or("Unit not found")?;
        if !can_clear_algae(state, &state.tribes[&owner].units[unit_idx]) {
            return Err("This unit cannot clear a tile effect here".to_string());
        }
        let mut undos: Vec<crate::actions::UndoCallback> = Vec::new();
        // The effect goes (Algae takes Foam with it).
        let old_effects = state.tiles[&idx].effects.clone();
        if let Some(tile) = state.tiles.get_mut(&idx) {
            tile.effects.remove(&TileEffect::Algae);
            tile.effects.remove(&TileEffect::Foam);
        }
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(t) = s.tiles.get_mut(&idx) {
                t.effects = old_effects;
            }
        }));
        // The unit is spent (polytopia-sim's `make_exhausted`: moved and attacked, Boosted removed, and its tail spent).
        let mut chain = Some(unit_idx);
        while let Some(i) = chain {
            undos.push(crate::actions::end_unit_turn(state, owner, i));
            chain = state.tribes[&owner]
                .units
                .get(i)
                .and_then(|u| u.child_unit_idx);
        }
        undos.push(crate::actions::try_remove_effect(
            state,
            owner,
            unit_idx,
            UnitEffect::Boosted,
        ));
        undos.push(crate::actions::connection::update_capital_connections(
            state, owner,
        ));
        Ok(MoveResult {
            undo: crate::actions::chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Clear the Algae at {}", self.src_index)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "src": self.src_index,
        })
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.src_index as usize)
    }

    #[inline]
    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::Drain)
    }
}
