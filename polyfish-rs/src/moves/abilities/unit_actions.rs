use crate::functions::{self, get_adjacent_indices, get_unit_max_health, has_effect};
use crate::moves::Move;
use crate::moves::{DisbandMove, PromoteMove, RecoverMove};
use crate::settings::technology;
use crate::states::{GameState, TribeState, UnitState};
use crate::types::{SkillType, StructureType, TechnologyType, TerrainType, UnitEffect};

use super::break_ice::generate_break_ice_moves_for_unit;
use super::*;

pub fn generate_unit_action_moves_for_unit(
    state: &GameState,
    tribe: &TribeState,
    unit: &UnitState,
    moves: &mut Vec<Box<dyn Move>>,
) {
    let pov_id = state.settings.current_player_turn_id;
    let idx = unit.coords.idx;

    // Promote
    if functions::is_promotable(unit) {
        moves.push(Box::new(PromoteMove::new(idx)));
    }

    // Explode. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `can_explode` (version above
    // 114): a unit that is not frozen and was not trained this turn, or any unit with a leader (a tail segment), with or
    // without enemies around and whether or not it has moved or attacked. Before, only with an enemy next to it.
    if functions::has_skill(unit, SkillType::Explode)
        && !unit.effects.contains(&UnitEffect::Frozen)
        && (unit.created_turn != state.settings.turn || unit.parent_unit_idx.is_some())
    {
        moves.push(Box::new(ExplodeMove::new(idx)));
    }

    // Rules v123 (Polytopia-Bot plan 11, row M7): disembark in place, whether or not the boat has moved or attacked.
    if super::disembark::can_disembark(state, unit) {
        moves.push(Box::new(DisembarkMove::new(idx)));
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): clear the Algae on the unit's tile.
    if super::clear_effect::can_clear_algae(state, unit) {
        moves.push(Box::new(ClearEffectMove::new(idx)));
    }

    if unit.moved || unit.attacked {
        return;
    }

    // Disband. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): not a tail segment (polytopia-sim's disband
    // needs a unit with no leader).
    if unit.parent_unit_idx.is_none()
        && technology::has_technology(&tribe.tech_vanilla, TechnologyType::FreeSpirit)
    {
        moves.push(Box::new(DisbandMove::new(idx)));
    }

    // Recover. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `can_recover`: not a tail
    // segment, not frozen, and hurt or poisoned (a poisoned unit at full health recovers to be cured).
    if unit.parent_unit_idx.is_none()
        && !has_effect(unit, UnitEffect::Frozen)
        && (unit.health < get_unit_max_health(unit) || has_effect(unit, UnitEffect::Poison))
    {
        moves.push(Box::new(RecoverMove::new(idx)));
    }

    // Ability Skills
    if functions::has_skill(unit, SkillType::HealOthers) {
        let damaged_around = get_adjacent_indices(state, idx, 1).iter().any(|&adj| {
            if let Some(target) = functions::get_unit_at(state, adj) {
                return target.owner == pov_id && target.health < get_unit_max_health(target);
            }
            false
        });
        if damaged_around {
            moves.push(Box::new(HealOthersMove::new(idx)));
        }
    } else if functions::has_skill(unit, SkillType::Swarm) {
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): offered when polytopia-sim's `boost_options` is not
        // empty (an own neighbour that is not Boosted, not Swift and not a tail segment).
        if !crate::actions::units::boost_options(state, pov_id, idx).is_empty() {
            moves.push(Box::new(BoostMove::new(idx)));
        }
    } else if functions::has_skill(unit, SkillType::FreezeArea) {
        // Worth using if there is an unfrozen enemy OR unfrozen water to freeze.
        let stuff_around = get_adjacent_indices(state, idx, 1).iter().any(|&adj| {
            if let Some(enemy) = functions::get_enemy_at(state, adj, pov_id) {
                if !has_effect(enemy, UnitEffect::Frozen) {
                    return true;
                }
            }
            state
                .tiles
                .get(&adj)
                .map(|t| matches!(t.terrain_type, TerrainType::Water | TerrainType::Ocean))
                .unwrap_or(false)
        });
        if stuff_around {
            moves.push(Box::new(FreezeAreaMove::new(idx)));
        }
    }

    // Break Ice
    generate_break_ice_moves_for_unit(state, unit, moves);
}

pub fn generate_economic_ability_moves(state: &GameState, moves: &mut Vec<Box<dyn Move>>) {
    let pov_id = state.settings.current_player_turn_id;
    let tribe = match state.tribes.get(&pov_id) {
        Some(t) => t,
        None => return,
    };

    // Rules v123 (Polytopia-Bot plan 11, row B5): Destroy comes with Chivalry (Aquarion: Spearing), not Free Spirit.
    // Amendment 3 (Cymanti): its Shock has no Destroy; Recycling, which replaces Construction, brings Decompose
    // (polytopia-sim's rules data v28). Decompose was read from Construction, which Cymanti never has.
    let is_cymanti = tribe.tribe_type == crate::types::TribeType::Cymanti;
    let has_destroy = !is_cymanti
        && technology::has_technology(
            &tribe.tech_vanilla,
            technology::resolve_tech_for_tribe(TechnologyType::Chivalry, tribe.tribe_type),
        );
    let has_decompose = technology::has_technology(&tribe.tech_vanilla, TechnologyType::Recycling);

    if has_destroy || (is_cymanti && has_decompose) {
        for city in &tribe.cities {
            for &tile_idx in &city._territory {
                if functions::get_enemy_at(state, tile_idx, pov_id).is_some() {
                    continue;
                }

                if let Some(st_type) = functions::get_structure_type_at(state, tile_idx) {
                    // Rules v123 (plan 11, rows B4 and B5): a Lighthouse cannot be destroyed, nor a Bridge with
                    // any unit on it (a hidden one too).
                    let blocked = st_type == StructureType::Lighthouse
                        || (st_type == StructureType::Bridge
                            && functions::get_unit_at(state, tile_idx).is_some());
                    if st_type != StructureType::Village
                        && st_type != StructureType::Ruin
                        && !blocked
                    {
                        if is_cymanti && has_decompose {
                            // Prevent infinite decomposition queue
                            let already_queued = state._end_of_turn_queue.iter().any(|q| match q {
                                crate::states::EndOfTurnAction::Decompose {
                                    tile_index, ..
                                } => *tile_index == tile_idx,
                            });
                            if !already_queued {
                                moves.push(Box::new(DecomposeMove::new(tile_idx)));
                            }
                        } else if has_destroy {
                            moves.push(Box::new(DestroyMove::new(tile_idx)));
                        }
                    }
                }
            }
        }
    }

    // Enchant Animal (Elyrion)
    // Needs ForestMagic tech
    if technology::has_technology(&tribe.tech_vanilla, TechnologyType::ForestMagic) {
        for city in &tribe.cities {
            for &tile_idx in &city._territory {
                // Check enemy
                if functions::get_enemy_at(state, tile_idx, pov_id).is_some() {
                    continue;
                }

                // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): Enchant Animal is a build in the game, so a
                // tile with a building refuses it (polytopia-sim's `can_build_on`).
                if functions::get_structure_type_at(state, tile_idx).is_some() {
                    continue;
                }

                // Check for Game/Animal resource
                if let Some(Some(resource)) = state.resources.get(&tile_idx).as_ref() {
                    if resource.resource_type == crate::types::ResourceType::Game {
                        if tribe.stars >= crate::version_sync::get_polytaur_cost(state) {
                            moves.push(Box::new(EnchantAnimalMove::new(tile_idx)));
                        }
                    }
                }
            }
        }
    }
}
