use crate::actions::chain_undos;
use crate::moves::{Move, MoveResult};
use crate::states::GameState;
use crate::types::{AbilityType, MoveType};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnchantAnimalMove {
    pub target_index: i32,
}

impl EnchantAnimalMove {
    pub fn new(target_index: i32) -> Self {
        Self { target_index }
    }
}

impl Move for EnchantAnimalMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let tile_idx = self.target_index;
        let pov_id = state.settings.current_player_turn_id;
        let cost = crate::version_sync::get_polytaur_cost(state);
        crate::actions::require_stars(state, cost, "enchant animal")?;

        let mut undos = Vec::new();

        // 1. Consume Resource. Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): the game is used up (a consumed
        // build, polytopia-sim's `build`); before, it was replaced by game and stayed.
        undos.push(crate::actions::resource::consume_resource(
            state, tile_idx, None,
        ));

        // 2. Spend Stars (Costs three stars)
        undos.push(crate::actions::spend_stars(state, cost));

        // 3. Handle Unit on tile (Polypush)
        let push_result = crate::actions::units::push_unit(state, tile_idx);

        match push_result {
            Ok(res) => {
                undos.push(res.undo);
            }
            Err(_) => {}
        }

        // 4. Create Polytaur
        let unit_type = crate::types::UnitType::Polytaur;
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): the Polytaur belongs to no city (polytopia-sim's
        // `trained_unit_home`: a unit a build makes off a city tile has no home after version 110).
        undos.push(crate::actions::units::spawn_unit(
            state, pov_id, unit_type, tile_idx, true,
        ));
        // It looks around as a trained unit does (polytopia-sim's `spawn_unit` explores; found by the rules gate: a
        // Polytaur beside a corner found its Lighthouse there).
        let polytaur = state
            .tribes
            .get(&pov_id)
            .and_then(|t| t.units.last())
            .cloned();
        undos.push(crate::actions::discovery::discover_tiles(
            state,
            pov_id,
            polytaur.as_ref(),
            None,
        ));

        Ok(MoveResult {
            undo: chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Enchant Animal at {}", self.target_index)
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
        Ok(AbilityType::EnchantAnimal)
    }
}
