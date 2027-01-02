//! Disembark in place (rules v123, Polytopia-Bot plan 11, row M7).
//!
//! A boat carrying a unit that stands on a Bridge or on a wetland tile (Flooded or Algae) can land its passenger where
//! it stands, without moving (T3's `military::can_disembark` and `disembark`). Added by the mlhcorapi fork.

use crate::actions::UndoCallback;
use crate::moves::{Move, MoveResult};
use crate::settings::get_unit_setting;
use crate::states::{GameState, UnitState};
use crate::types::{AbilityType, MoveType, SkillType, StructureType, UnitType};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisembarkMove {
    pub src_index: i32,
}

impl DisembarkMove {
    pub fn new(src_index: i32) -> Self {
        Self { src_index }
    }
}

/// The land unit a boat lands as: its passenger, or the land form a Dinghy (Cloak), Pirate (Dagger) or Juggernaut
/// (Giant) carries implicitly.
pub fn landed_type(unit: &UnitState) -> Option<UnitType> {
    unit.passenger_type.or(match unit.unit_type {
        UnitType::Dinghy => Some(UnitType::Cloak),
        UnitType::Pirate => Some(UnitType::Dagger),
        UnitType::Juggernaut => Some(UnitType::Giant),
        _ => None,
    })
}

/// A boat with a unit on board on a Bridge or a wetland tile. Like T3, no moved, attacked or health check: the game
/// lists the command for every unit of the mover's.
pub fn can_disembark(state: &GameState, unit: &UnitState) -> bool {
    if !crate::settings::has_skill(unit.unit_type, SkillType::Carry) || landed_type(unit).is_none() {
        return false;
    }
    let idx = unit.coords.idx;
    crate::functions::get_structure_type_at(state, idx) == Some(StructureType::Bridge)
        || state
            .tiles
            .get(&idx)
            .is_some_and(|t| t.is_flooded() || t.is_algae())
}

impl Move for DisembarkMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let owner = state
            .tiles
            .get(&self.src_index)
            .and_then(|t| t._unit_owner_id)
            .ok_or("No unit at source")?;
        let idx = state.tribes[&owner]
            .units
            .iter()
            .position(|u| u.coords.idx == self.src_index)
            .ok_or("Unit not found")?;
        let unit = &state.tribes[&owner].units[idx];
        if !can_disembark(state, unit) {
            return Err("This unit cannot disembark here".to_string());
        }
        let old = unit.clone();
        let new_type = landed_type(unit).unwrap();
        // The boat's part of the score goes: 5 per star of the boat and its passenger before, of the land unit after.
        let before = crate::score::get_unit_score(unit);
        let unit = &mut state.tribes.get_mut(&owner).unwrap().units[idx];
        unit.unit_type = new_type;
        unit.passenger_type = None;
        unit.moved = true;
        unit.attacked = true;
        unit.stepped = false;
        let after = crate::score::get_unit_score(unit);
        debug_assert_eq!(after, get_unit_setting(new_type).cost * 5);
        let delta = after - before;
        state.tribes.get_mut(&owner).unwrap().score += delta;
        let undo: UndoCallback = Box::new(move |s: &mut GameState| {
            if let Some(t) = s.tribes.get_mut(&owner) {
                t.score -= delta;
                if let Some(u) = t.units.get_mut(idx) {
                    u.unit_type = old.unit_type;
                    u.passenger_type = old.passenger_type;
                    u.moved = old.moved;
                    u.attacked = old.attacked;
                    u.stepped = old.stepped;
                }
            }
        });
        Ok(MoveResult {
            undo,
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Disembark at {}", self.src_index)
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
        Ok(AbilityType::Disembark)
    }
}
