//! Attack move implementation

use crate::moves::{Move, MoveResult};
use crate::states::GameState;
use crate::types::MoveType;

#[derive(Debug, Clone, serde::Serialize)]
pub struct AttackMove {
    pub src_index: i32,
    pub target_index: i32,
}

impl AttackMove {
    pub fn new(src_index: i32, target_index: i32) -> Self {
        Self {
            src_index,
            target_index,
        }
    }
}

impl Move for AttackMove {
    fn move_type(&self) -> MoveType {
        MoveType::Attack
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        // Rules v123 (Polytopia-Bot plan 11, row D3): the attack is a hostile action against its victim, read before the
        // attack changes the board (T3's `core::step`): the target tile's owner for an Infiltrate attacker, else the
        // target unit's owner unless it is protected (row D5).
        let mover = state.settings.current_player_turn_id;
        let victim = {
            let infiltrate =
                crate::functions::get_unit_at(state, self.src_index).is_some_and(|u| {
                    crate::functions::has_skill(u, crate::types::SkillType::Infiltrate)
                });
            let tile = state.tiles.get(&self.target_index);
            if infiltrate {
                tile.map_or(0, |t| t.owner)
            } else {
                let owner = tile.and_then(|t| t._unit_owner_id).unwrap_or(0);
                if crate::functions::is_protected(state, mover, owner) {
                    0
                } else {
                    owner
                }
            }
        };
        let result = self.execute_attack(state)?;
        let hostile = crate::actions::diplomacy::hostile(state, victim);
        Ok(MoveResult {
            undo: crate::actions::chain_undos(vec![result.undo, hostile]),
            rewards: result.rewards,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Attack: {} -> {}", self.src_index, self.target_index)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": MoveType::Attack,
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

impl AttackMove {
    fn execute_attack(&self, state: &mut GameState) -> Result<MoveResult, String> {
        // Find attacker
        let (attacker_owner, attacker_idx) = {
            let tile = state
                .tiles
                .get(&self.src_index)
                .ok_or("Source tile not found")?;
            let owner = tile._unit_owner_id.ok_or("No unit at source")?;
            let tribe = state.tribes.get(&owner).ok_or("Tribe not found")?;
            let idx = tribe
                .units
                .iter()
                .position(|u| u.coords.idx == self.src_index)
                .ok_or("Unit not found in tribe")?;
            (owner, idx)
        };

        // Rules v123 (Polytopia-Bot plan 11, row C3): a Cloak or Dinghy attacking another player's city infiltrates it,
        // whether or not a unit stands there (T3's `core::step` sends every Infiltrate attack to `infiltration`). The
        // Moth (Cymanti) keeps its own path until the special tribes' phase.
        {
            let attacker = &state.tribes[&attacker_owner].units[attacker_idx];
            let infiltrator =
                crate::functions::has_skill(attacker, crate::types::SkillType::Infiltrate)
                    && attacker.unit_type != crate::types::UnitType::Moth;
            let city_owner =
                crate::functions::get_city_at(state, self.target_index).map(|c| c.owner);
            if infiltrator && city_owner.is_some_and(|o| o != attacker_owner) {
                let undo = crate::actions::units::infiltrate_city(
                    state,
                    attacker_owner,
                    attacker_idx,
                    self.target_index,
                );
                return Ok(MoveResult {
                    undo,
                    rewards: None,
                });
            }
        }

        // Find defender (Unit or City for Infiltration)
        let (defender_owner, defender_idx) = {
            let tile = state
                .tiles
                .get(&self.target_index)
                .ok_or("Target tile not found")?;

            if let Some(owner) = tile._unit_owner_id {
                let tribe = state.tribes.get(&owner).ok_or("Tribe not found")?;
                let idx = tribe
                    .units
                    .iter()
                    .position(|u| u.coords.idx == self.target_index)
                    .ok_or("Unit not found in tribe")?;
                (owner, Some(idx))
            } else {
                // Check if targeting a city for infiltration
                // Attacker must have Infiltrate
                if let Some(att_tribe) = state.tribes.get(&attacker_owner) {
                    if let Some(att_unit) = att_tribe.units.get(attacker_idx) {
                        let settings = crate::settings::units::get_unit_setting(att_unit.unit_type);
                        if settings
                            .skills
                            .contains(&crate::types::SkillType::Infiltrate)
                        {
                            if crate::functions::is_enemy_city(
                                state,
                                self.target_index,
                                attacker_owner,
                            ) {
                                // Return city owner and None for unit index
                                (tile.owner, None)
                            } else {
                                return Err(
                                    "No unit at target and not an enemy city for infiltration"
                                        .to_string(),
                                );
                            }
                        } else {
                            return Err("No unit at target".to_string());
                        }
                    } else {
                        return Err("Attacker unit not found".to_string());
                    }
                } else {
                    return Err("Attacker tribe not found".to_string());
                }
            }
        };

        // Peace check. Rules v123 (Polytopia-Bot plan 11, row D5): the cool-down after a broken peace protects too.
        if crate::functions::is_protected(state, attacker_owner, defender_owner) {
            return Err(
                "Cannot attack a tribe you are at peace with. Break peace first.".to_string(),
            );
        }

        // Rules v123 (Polytopia-Bot plan 11, row U8): a Convert unit with no attack (the Mind Bender) converts the
        // target: no damage, no hit back, no kill. The converter is exhausted and the new owner explores around the
        // converted unit (T3's `military::convert`). Polyfish used to make it a zero-damage attack.
        if defender_idx.is_some() {
            let attacker = &state.tribes[&attacker_owner].units[attacker_idx];
            let settings = crate::settings::units::get_unit_setting(attacker.unit_type);
            if settings.skills.contains(&crate::types::SkillType::Convert) && settings.attack <= 0.0
            {
                return Ok(MoveResult {
                    undo: crate::actions::units::convert_by_attack(
                        state,
                        attacker_owner,
                        attacker_idx,
                        self.target_index,
                    )?,
                    rewards: None,
                });
            }
        }

        // Rules v123 (Polytopia-Bot plan 11, row E7): `attack_unit` marks the tribe as having attacked (the Pacifist
        // task) only when the attack damages a unit that is not hidden, or freezes one.
        let attacker_tile = state.tribes[&attacker_owner].units[attacker_idx].coords.idx;
        let converts = defender_idx.is_some()
            && crate::settings::units::get_unit_setting(
                state.tribes[&attacker_owner].units[attacker_idx].unit_type,
            )
            .skills
            .contains(&crate::types::SkillType::Convert);
        let attack_undo = crate::actions::units::attack_unit(
            state,
            attacker_owner,
            attacker_idx,
            defender_owner,
            defender_idx,
        );

        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a Convert unit that deals damage (the Shaman) converts
        // the target after the damage when it survived it (polytopia-sim's `do_attack`, step 4); no hit back (above).
        if converts
            && state
                .tiles
                .get(&self.target_index)
                .and_then(|t| t._unit_owner_id)
                == Some(defender_owner)
            && let Some(idx) = state
                .tribes
                .get(&attacker_owner)
                .and_then(|t| t.units.iter().position(|u| u.coords.idx == attacker_tile))
        {
            // `convert_by_attack` fails only without a converter or a target, which the checks above rule out.
            if let Ok(convert_undo) = crate::actions::units::convert_by_attack(
                state,
                attacker_owner,
                idx,
                self.target_index,
            ) {
                return Ok(MoveResult {
                    undo: crate::actions::chain_undos(vec![attack_undo, convert_undo]),
                    rewards: None,
                });
            }
        }

        Ok(MoveResult {
            undo: attack_undo,
            rewards: None,
        })
    }
}
