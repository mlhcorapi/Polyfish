//! The Break Ice unit command.
//!
//! Modified in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 11 amendment 3, Polaris): polytopia-sim's
//! break-ice command (`engine/freeze.rs`). It is a command of the unit, named by the unit's tile, and breaks every
//! breakable ice tile of the square round the unit, its own tile included (`actions::freeze::break_ice`). Before, it
//! named one ice tile next to the unit, which turned to Water whatever lay beside it, a unit that had attacked could use
//! it with Double Attack, a Mooni could too, and the ice broke under any unit.

use crate::moves::{Move, MoveResult};
use crate::states::{GameState, UnitState};
use crate::types::{AbilityType, MoveType};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakIceMove {
    /// The tile of the unit that breaks the ice.
    pub target_index: i32,
}

impl BreakIceMove {
    pub fn new(target_index: i32) -> Self {
        Self { target_index }
    }
}

impl Move for BreakIceMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let pov_id = state.settings.current_player_turn_id;
        let unit = state
            .tribes
            .get(&pov_id)
            .and_then(|t| t.units.iter().find(|u| u.coords.idx == self.target_index))
            .ok_or_else(|| "No unit of the player to break the ice".to_string())?;
        if !crate::actions::freeze::can_break_ice(state, unit) {
            return Err("The unit cannot break ice".to_string());
        }
        Ok(MoveResult {
            undo: crate::actions::freeze::break_ice(state, self.target_index),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Break the ice around {}", self.target_index)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "src": self.target_index,
        })
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.target_index as usize)
    }

    #[inline]
    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::BreakIce)
    }
}

/// Offer Break Ice when the unit can break ice (polytopia-sim's `can_break_ice`).
pub fn generate_break_ice_moves_for_unit(
    state: &GameState,
    unit: &UnitState,
    moves: &mut Vec<Box<dyn Move>>,
) {
    if crate::actions::freeze::can_break_ice(state, unit) {
        moves.push(Box::new(BreakIceMove::new(unit.coords.idx)));
    }
}
