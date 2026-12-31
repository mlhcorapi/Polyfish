//! Step move implementation

use crate::actions::units::step_unit;
use crate::functions::get_true_unit_at;
use crate::moves::{Move, MoveResult};
use crate::states::GameState;
use crate::types::MoveType;

/// A step move - moving a unit from one tile to another
#[derive(Debug, Clone)]
pub struct StepMove {
    /// Source tile index
    pub src_index: i32,
    /// Target tile index  
    pub target_index: i32,
}

impl StepMove {
    pub fn new(src_index: i32, target_index: i32) -> Self {
        Self {
            src_index,
            target_index,
        }
    }
}

impl Move for StepMove {
    fn move_type(&self) -> MoveType {
        MoveType::Step
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let pov_id = state.settings.current_player_turn_id;

        // Find the unit at src
        let (unit_owner, unit_idx) = {
            let mut found = None;
            if let Some(tribe) = state.tribes.get(&pov_id) {
                for (idx, unit) in tribe.units.iter().enumerate() {
                    if unit.coords.idx == self.src_index {
                        found = Some((pov_id, idx));
                        break;
                    }
                }
            }
            match found {
                Some(f) => f,
                // A silent Ok here would record a training sample for a move that
                // changed nothing; Err routes it into self_play's aborted_games.
                None => return Err(format!("No unit at source tile {}", self.src_index)),
            }
        };

        // Collision detection for invisible units
        if let Some(other_unit) = get_true_unit_at(state, self.target_index) {
            if other_unit.owner != unit_owner
                && other_unit
                    .effects
                    .contains(&crate::types::UnitEffect::Invisible)
            {
                // Reveal the cloak
                let other_owner = other_unit.owner;
                let other_pos = state.tribes[&other_owner]
                    .units
                    .iter()
                    .position(|u| u.coords.idx == self.target_index)
                    .unwrap();

                let undo_reveal = crate::actions::try_remove_effect(
                    state,
                    other_owner,
                    other_pos,
                    crate::types::UnitEffect::Invisible,
                );

                // mlhcorapi fork (Polytopia-Bot plan 50): it turns to the unit it bumped into.
                let undo_reveal = if state.settings.facing {
                    let to_it =
                        crate::actions::facing::between(state.settings.size, self.src_index, self.target_index);
                    let turned = crate::actions::facing::turn(state, unit_owner, unit_idx, to_it);
                    crate::actions::chain_undos(vec![undo_reveal, turned])
                } else {
                    undo_reveal
                };

                // Rules v123 (Polytopia-Bot plan 11, row U15): the mover stays where it is and keeps its move (T3's
                // `core::move_adjacent`); Polyfish used to end its turn. The game's meeting check follows the action.
                return Ok(MoveResult {
                    undo: undo_reveal,
                    rewards: None,
                });
            }
        }

        let undo = step_unit(state, unit_owner, unit_idx, self.target_index, false);
        // Rules v123 (Polytopia-Bot plan 11, row D3): ending a move on another player's city is a hostile action against
        // that player (T3's `core::step`, the game's move action).
        let city_owner =
            crate::functions::get_city_at(state, self.target_index).map_or(0, |c| c.owner);
        let hostile = if city_owner != 0 && city_owner != unit_owner {
            crate::actions::diplomacy::hostile(state, city_owner)
        } else {
            crate::actions::noop_undo()
        };

        Ok(MoveResult {
            undo: crate::actions::chain_undos(vec![undo, hostile]),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Step: {} -> {}", self.src_index, self.target_index)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "src": self.src_index,
            "target": self.target_index,
        })
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.src_index as usize)
    }

    #[inline]
    fn target_idx(&self) -> Result<usize, String> {
        Ok(self.target_index as usize)
    }
}
