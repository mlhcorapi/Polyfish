use crate::moves::{Move, MoveResult};
use crate::states::GameState;
use crate::types::{AbilityType, MoveType};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertMove {
    pub src_index: i32,
    pub target_index: i32,
}

impl ConvertMove {
    pub fn new(src_index: i32, target_index: i32) -> Self {
        Self {
            src_index,
            target_index,
        }
    }
}

impl Move for ConvertMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        // Rules v123 (Polytopia-Bot plan 11, row E7): a conversion deals no damage, so it does not reset the
        // Pacifist task. Row U8: `convert_unit` counts the conversion for the Cymanti task.
        // mlhcorapi fork (Polytopia-Bot plan 50): the conversion is an attack without damage, so the two turn to each
        // other first.
        let mut undos = Vec::new();
        if state.settings.facing {
            undos.push(crate::actions::facing::face_each_other(state, self.src_index, self.target_index));
        }
        match crate::actions::units::convert_unit(state, self.src_index, self.target_index) {
            Ok(undo) => undos.push(undo),
            Err(e) => {
                crate::actions::chain_undos(undos)(state);
                return Err(e);
            }
        }
        Ok(MoveResult {
            undo: crate::actions::chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Convert unit at {}", self.target_index)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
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

    #[inline]
    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::Convert)
    }
}
