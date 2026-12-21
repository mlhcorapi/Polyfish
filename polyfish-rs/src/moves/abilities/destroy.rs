use crate::moves::{Move, MoveResult};
use crate::states::GameState;
use crate::types::{AbilityType, MoveType};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DestroyMove {
    pub target_index: i32,
}

impl DestroyMove {
    pub fn new(target_index: i32) -> Self {
        Self { target_index }
    }
}

impl Move for DestroyMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let destroy_undo = crate::actions::structure::destroy_structure(state, self.target_index);
        // Rules v123 (Polytopia-Bot plan 11, rows B13 and B14): store the neighbour-given levels.
        let levels_undo = crate::actions::structure::sync_production_levels(state);
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): and the Sanctuaries on and around the tile
        // (polytopia-sim's destroy ends with the surrounding-area check).
        let sanctuaries_undo = crate::actions::structure::sync_sanctuaries_around(state, self.target_index);
        Ok(MoveResult {
            undo: Box::new(move |s| {
                sanctuaries_undo(s);
                levels_undo(s);
                destroy_undo(s);
            }),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Destroy structure at {}", self.target_index)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "target": self.target_index,
        })
    }

    #[inline]
    fn target_idx(&self) -> Result<usize, String> {
        Ok(self.target_index as usize)
    }

    #[inline]
    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::Destroy)
    }
}
