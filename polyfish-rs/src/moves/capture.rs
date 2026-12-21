use crate::actions::resource::consume_resource;
use crate::actions::{chain_undos, end_unit_turn, gain_stars};
use crate::functions::get_unit_at;
use crate::moves::{Move, MoveResult};
use crate::states::GameState;
use crate::types::{MoveType, ResourceType, StructureType};

/// A capture move - taking control of a village, city, or ruins
#[derive(Debug, Clone)]
pub struct CaptureMove {
    /// Tile index to capture
    pub src_index: i32,
    /// Optional reward hint (for replays)
    pub reward: Option<crate::types::RuinsRewardType>,
    /// Optional explorer deterministic path (for replays)
    pub revealed_tiles: Option<Vec<i32>>,
    /// Optional tech reward hint (for replays)
    pub tech_hint: Option<crate::types::TechnologyType>,
}

impl CaptureMove {
    pub fn new(src_index: i32) -> Self {
        Self {
            src_index,
            reward: None,
            revealed_tiles: None,
            tech_hint: None,
        }
    }

    pub fn with_reward(src_index: i32, reward: crate::types::RuinsRewardType) -> Self {
        Self {
            src_index,
            reward: Some(reward),
            revealed_tiles: None,
            tech_hint: None,
        }
    }
}

impl Move for CaptureMove {
    fn move_type(&self) -> MoveType {
        MoveType::Capture
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let _pov_id = state.settings.current_player_turn_id;
        let capturer_idx = if let Some(unit) = get_unit_at(state, self.src_index) {
            state
                .tribes
                .get(&unit.owner)
                .and_then(|t| t.units.iter().position(|u| u.coords.idx == self.src_index))
                .unwrap()
        } else {
            return Err("No unit at capture site".to_string());
        };

        let unit_owner = get_unit_at(state, self.src_index).unwrap().owner;

        let mut undos = Vec::new();

        // End unit turn. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti; polytopia-sim's `make_exhausted`): the
        // capturer's tail is spent with it and it loses Boosted. Before, only the capturer was spent.
        let mut chain = Some(capturer_idx);
        while let Some(i) = chain {
            undos.push(end_unit_turn(state, unit_owner, i));
            chain = state.tribes[&unit_owner].units.get(i).and_then(|u| u.child_unit_idx);
        }
        undos.push(crate::actions::try_remove_effect(state, unit_owner, capturer_idx, crate::types::UnitEffect::Boosted));

        // Check structure type
        let struct_type = state
            .structures
            .get(&self.src_index)
            .and_then(|s| s.as_ref())
            .map(|s| s.structure_type);

        match struct_type {
            Some(StructureType::Village) => {
                let capture_undo = crate::actions::city::capture_city(state, self.src_index)?;
                undos.push(capture_undo);

                // Rules v123 (Polytopia-Bot plan 11, row E6): the other players' units lose this city as their home
                // (T3's `capture::city`). Before, they kept it.
                let src = self.src_index;
                let mut homeless: Vec<(i32, usize, crate::coords::Coords)> = Vec::new();
                for (&owner, tribe) in state.tribes.iter_mut() {
                    if owner == unit_owner {
                        continue;
                    }
                    for (i, unit) in tribe.units.iter_mut().enumerate() {
                        if let Some(home) = unit.home_coords.filter(|h| h.idx == src) {
                            unit.home_coords = None;
                            homeless.push((owner, i, home));
                        }
                    }
                }
                if !homeless.is_empty() {
                    undos.push(Box::new(move |s: &mut crate::states::GameState| {
                        for (owner, i, home) in homeless {
                            if let Some(u) =
                                s.tribes.get_mut(&owner).and_then(|t| t.units.get_mut(i))
                            {
                                u.home_coords = Some(home);
                            }
                        }
                    }));
                }

                // Update capturer's home. Rules v123 (Polytopia-Bot plan 11, phase 4, found by the rules gate): an
                // Independent unit (a Dagger) gets none (T3's `capture::city`).
                let map_size = state.settings.size;
                if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
                    if let Some(unit) = tribe.units.get_mut(capturer_idx) {
                        let old_home_coords = unit.home_coords;
                        let independent = crate::functions::has_skill(unit, crate::types::SkillType::Independent);
                        unit.home_coords = (!independent)
                            .then(|| crate::coords::Coords::from_index(self.src_index, map_size));
                        undos.push(Box::new(move |s: &mut crate::states::GameState| {
                            if let Some(t) = s.tribes.get_mut(&unit_owner) {
                                if let Some(u) = t.units.get_mut(capturer_idx) {
                                    u.home_coords = old_home_coords;
                                }
                            }
                        }));
                    }
                }
            }
            Some(StructureType::Ruin) => {
                undos.push(crate::actions::structure::capture_ruin(
                    state,
                    self.src_index,
                    self.reward,
                    self.revealed_tiles.clone(),
                    self.tech_hint,
                ));
            }
            _ => {
                // Check Starfish (collectible resource)
                if let Some(Some(resource)) = state.resources.get(&self.src_index) {
                    if resource.resource_type == crate::types::ResourceType::Starfish {
                        // Just in case
                        if let Some(tribe) = state.tribes.get(&unit_owner) {
                            if !crate::settings::technology::has_technology(
                                &tribe.tech_vanilla,
                                crate::settings::resources::harvest_tech(
                                    crate::types::ResourceType::Starfish,
                                    tribe.tribe_type,
                                ),
                            ) {
                                return Err("Cannot gather starfish without Navigation technology"
                                    .to_string());
                            }
                        }

                        let settings = crate::settings::resources::get_resource_setting(
                            resource.resource_type,
                        );
                        undos.push(consume_resource(state, self.src_index, None));
                        undos.push(gain_stars(state, settings.reward_stars));
                    }
                }
            }
        }

        Ok(MoveResult {
            undo: chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, state: &GameState) -> String {
        let is_village = state
            .structures
            .get(&self.src_index)
            .and_then(|s| s.as_ref())
            .map(|s| s.structure_type)
            == Some(StructureType::Village);

        let is_starfish = state
            .resources
            .get(&self.src_index)
            .and_then(|s| s.as_ref())
            .map(|s| s.resource_type)
            == Some(ResourceType::Starfish);

        format!(
            "Capture {} at {}",
            if is_village {
                "Village"
            } else if is_starfish {
                "Starfish"
            } else {
                "Ruin"
            },
            self.src_index
        )
    }

    fn serialize(&self) -> serde_json::Value {
        let mut res = serde_json::json!({
            "moveType": self.move_type(),
            "src": self.src_index,
        });
        if let Some(r) = self.reward {
            res["_reward"] = serde_json::to_value(r).unwrap();
        }
        if let Some(t) = self.tech_hint {
            res["_techHint"] = serde_json::to_value(t).unwrap();
        }
        if let Some(ref tiles) = self.revealed_tiles {
            res["_revealedTiles"] = serde_json::to_value(tiles).unwrap();
        }
        res
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.src_index as usize)
    }
}
