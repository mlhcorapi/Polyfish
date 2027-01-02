// Modified in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 13, S10): a step collects the tiles it reveals in
// a sorted vector, not a SipHash set.
// Modified 2026-12-22 (Polytopia-Bot plan 13, S16): the revealed tiles' vector is sized once.
//! Unit-specific action functions
//!
//! These are the core actions for manipulating units in the game.

use crate::actions::UndoCallback;
use crate::coords::Coords;
use crate::functions::*;
use crate::settings::{get_unit_setting, has_skill};
use crate::states::*;
use crate::types::*;

/// Remove a unit from the game
///
/// This handles:
/// - Removing from tribe's unit list
/// - Updating tile unit owner tracking
/// - Kill/casualty tracking
/// - Score adjustments
pub fn remove_unit(
    state: &mut GameState,
    unit_owner: PlayerId,
    unit_idx: usize,
    killer_owner: Option<PlayerId>,
    killer_idx: Option<usize>,
) -> UndoCallback {
    remove_unit_counted(state, unit_owner, unit_idx, killer_owner, killer_idx, true)
}

/// [`remove_unit`], with `casualty` saying whether the owner counts the unit as a casualty. Rules v123
/// (Polytopia-Bot plan 11, rows U7 and U10): a disbanded unit is not one (T3's `military::remove`).
pub fn remove_unit_counted(
    state: &mut GameState,
    unit_owner: PlayerId,
    unit_idx: usize,
    killer_owner: Option<PlayerId>,
    killer_idx: Option<usize>,
    casualty: bool,
) -> UndoCallback {
    // Get the unit to remove
    let (removed_unit, tile_idx) = {
        let tribe = match state.tribes.get(&unit_owner) {
            Some(t) => t,
            None => return Box::new(|_| {}),
        };
        let unit = match tribe.units.get(unit_idx) {
            Some(u) => u,
            None => return Box::new(|_| {}),
        };
        (unit.clone(), unit.coords.idx)
    };

    let mut undos: Vec<UndoCallback> = Vec::new();
    let removed_unit_type = removed_unit.unit_type;

    // Fog memory: witnesses saw the unit die — clear their ghost here (real moves only).
    if state.settings._are_you_sure {
        undos.push(crate::memory::note_unit_removed(state, tile_idx));
    }

    if state.settings._verbose {
        println!(
            "Removing unit {:?} ({})",
            removed_unit.unit_type, removed_unit.coords.idx
        );
    }

    // 0. Drop Spores if Poisoned. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): as polytopia-sim's
    // `kill_unit`, whatever stands on the tile (a disband clears the poison first, so it leaves none).
    if removed_unit.effects.contains(&UnitEffect::Poison) {
        undos.push(spawn_spores(state, tile_idx));
    }

    // Get unit and passenger cost for score
    let cost = get_unit_setting(removed_unit.unit_type).cost
        + removed_unit
            .passenger_type
            .map(|p| get_unit_setting(p).cost)
            .unwrap_or(0);
    let score_deduction = 5 * cost;

    // Clear tile unit owner
    if let Some(tile) = state.tiles.get_mut(&tile_idx) {
        tile._unit_owner_id = None;
    }

    // Centipede head replacement logic
    // If unit has a child segment, promote it to head
    let (now, version) = (state.settings.turn, state.settings.version);
    if let Some(child_idx) = removed_unit.child_unit_idx {
        if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
            // Adjust index if child is after removed unit
            let adj_child_idx = if child_idx > unit_idx {
                child_idx - 1
            } else {
                child_idx
            };

            let mut score_delta = 0;
            if let Some(child) = tribe.units.get_mut(child_idx) {
                let old_type = child.unit_type;
                let old_health = child.health;
                let old_parent = child.parent_unit_idx;
                let old_created = child.created_turn;
                let old_moved = child.moved;
                let old_attacked = child.attacked;
                let old_stepped = child.stepped;
                let score_before = crate::score::get_unit_score(child);

                // Promote segment to Centipede
                if child.unit_type == crate::types::UnitType::Segment {
                    let old_max_hp = crate::functions::get_unit_max_health(child);
                    let mut damage = old_max_hp - child.health;

                    // Versions < 115 had a bug where damage was not inherited
                    if state.settings.version < 115 {
                        damage = 0.0;
                    }

                    child.unit_type = crate::types::UnitType::Centipede;

                    let new_max_hp = crate::functions::get_unit_max_health(child);
                    child.health = (new_max_hp - damage).max(1.0);
                    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): the new head is made this turn
                    // (polytopia-sim's `upgrade_unit`). Its owner's score follows its new type, as `refresh_scores` has
                    // it; Polyfish kept the segment's score, so the score drifted from its recompute.
                    if version >= 123 {
                        child.created_turn = now;
                    }
                    score_delta = crate::score::get_unit_score(child) - score_before;
                }
                // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): the follower takes over the dead unit's moved
                // and attacked flags (polytopia-sim's `kill_unit`).
                if version >= 123 {
                    child.moved = removed_unit.moved;
                    child.attacked = removed_unit.attacked;
                    child.stepped = removed_unit.stepped;
                }
                // Clear parent link since head is gone
                child.parent_unit_idx = None;

                undos.push(Box::new(move |s| {
                    if let Some(tribe) = s.tribes.get_mut(&unit_owner) {
                        let restored_child_idx = if adj_child_idx >= unit_idx {
                            adj_child_idx + 1
                        } else {
                            adj_child_idx
                        };
                        if let Some(c) = tribe.units.get_mut(restored_child_idx) {
                            c.unit_type = old_type;
                            c.health = old_health;
                            c.parent_unit_idx = old_parent;
                            c.created_turn = old_created;
                            c.moved = old_moved;
                            c.attacked = old_attacked;
                            c.stepped = old_stepped;
                        }
                        tribe.score -= score_delta;
                    }
                }));
            }
            tribe.score += score_delta;
        }
    }

    // Remove from tribe and update stats. The chain links as they stand, so the undo restores them exactly (re-patching
    // the shifted indices left a link to the removed unit cleared).
    let mut links: Option<Vec<(Option<usize>, Option<usize>)>> = None;
    if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
        if tribe.units.iter().any(|u| u.parent_unit_idx.is_some() || u.child_unit_idx.is_some()) {
            links = Some(tribe.units.iter().map(|u| (u.parent_unit_idx, u.child_unit_idx)).collect());
        }
        if unit_idx < tribe.units.len() {
            tribe.units.remove(unit_idx);

            // PATCH: All subsequent units in the vector have shifted!
            // We MUST update all parent_unit_idx and child_unit_idx links in the entire tribe
            // otherwise Centipede chains will shatter or point to wrong units.
            for u in &mut tribe.units {
                if let Some(p_idx) = u.parent_unit_idx {
                    if p_idx == unit_idx {
                        u.parent_unit_idx = None;
                    } else if p_idx > unit_idx {
                        u.parent_unit_idx = Some(p_idx - 1);
                    }
                }
                if let Some(c_idx) = u.child_unit_idx {
                    if c_idx == unit_idx {
                        u.child_unit_idx = None;
                    } else if c_idx > unit_idx {
                        u.child_unit_idx = Some(c_idx - 1);
                    }
                }
            }
        }
        // Rules v123 (row U8): a converted unit's score now belongs to its new owner, so it is deducted like any
        // other unit's.
        tribe.score -= score_deduction;
        tribe.casualties += casualty as i32;
    }

    // Update killer stats
    // Rules v123 (Polytopia-Bot plan 11, row U3): no experience for a killer that carries units (every boat) or is
    // Static; a boat's passenger keeps the kills it had when it boarded (T3's `military::remove`).
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a kill with no killing unit (an explosion's) still counts
    // for the killer's player (polytopia-sim's `perform_attack`).
    let mut killer_xp = false;
    if let Some(k_owner) = killer_owner {
        if let Some(killer_tribe) = state.tribes.get_mut(&k_owner) {
            killer_tribe.kills += 1;

            // Adjust index if killer was after removed unit and in the same tribe
            let adj_k_idx = killer_idx.map(|k_idx| {
                if k_owner == unit_owner && k_idx > unit_idx {
                    k_idx - 1
                } else {
                    k_idx
                }
            });

            if let Some(killer_unit) = adj_k_idx.and_then(|i| killer_tribe.units.get_mut(i)) {
                let skills = &get_unit_setting(killer_unit.unit_type).skills;
                killer_xp = !skills.contains(&SkillType::Carry) && !skills.contains(&SkillType::Static);
                if killer_xp {
                    killer_unit.kills += 1;
                }
            }
        }
    }

    undos.push(Box::new(move |s| {
        // Undo killer stats
        if let Some(k_owner) = killer_owner {
            if let Some(killer_tribe) = s.tribes.get_mut(&k_owner) {
                killer_tribe.kills -= 1;

                // Adjust index if killer was after removed unit and in the same tribe
                let adj_k_idx = killer_idx.map(|k_idx| {
                    if k_owner == unit_owner && k_idx > unit_idx {
                        k_idx - 1
                    } else {
                        k_idx
                    }
                });

                if killer_xp && let Some(killer_unit) = adj_k_idx.and_then(|i| killer_tribe.units.get_mut(i)) {
                    killer_unit.kills -= 1;
                }
            }
        }

        // Restore to tribe
        if let Some(tribe) = s.tribes.get_mut(&unit_owner) {
            tribe.score += score_deduction;
            tribe.casualties -= casualty as i32;
            tribe.units.insert(unit_idx, removed_unit.clone());

            if let Some(links) = &links {
                for (u, &(parent, child)) in tribe.units.iter_mut().zip(links) {
                    u.parent_unit_idx = parent;
                    u.child_unit_idx = child;
                }
            }
        }

        // Restore tile unit owner
        if let Some(tile) = s.tiles.get_mut(&tile_idx) {
            tile._unit_owner_id = Some(unit_owner);
        }
    }));

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a unit with Tentacles that dies or is disbanded lets go
    // of its tiles (polytopia-sim's `kill_unit` and disband).
    if crate::actions::tentacles::has_tentacles(removed_unit_type) {
        undos.push(crate::actions::tentacles::update_tentacles(state));
    }

    crate::actions::chain_undos(undos)
}

/// Stomp: damage every enemy unit next to `to_tile_idx` with half the stomping unit's attack, rounded down; a Poison
/// stomper also poisons them. Rules v123 (Polytopia-Bot plan 11, row U14): also run when a Giant embarks and becomes a
/// Juggernaut (T3's `relocate_one`), so it lives in its own function.
pub(crate) fn stomp_area(
    state: &mut GameState,
    unit_owner: PlayerId,
    unit_idx: usize,
    to_tile_idx: i32,
    poison: bool,
) -> UndoCallback {
    let mut undos: Vec<UndoCallback> = Vec::new();
    let adjacent_tiles = get_adjacent_indices(state, to_tile_idx, 1);

    // Attacker stats (refetching to get current health/max_health from state)
    let (full, atk_atk, atk_health, atk_max_health) = {
        let tribe = state.tribes.get(&unit_owner).unwrap();
        let unit = tribe.units.get(unit_idx).unwrap();
        (
            has_skill(unit.unit_type, SkillType::Tentacles),
            crate::functions::get_unit_attack(state, unit),
            unit.health,
            crate::functions::get_unit_max_health(unit),
        )
    };

    let mut stomp_targets = Vec::new();

    // 1. Identification Phase. Rules v123 (Polytopia-Bot plan 11, row D5): a player in the cool-down after a broken
    // peace is spared too, as a peace partner is (T3's `area_damage`).
    for adj_idx in adjacent_tiles {
        if let Some(adj_enemy) = crate::functions::get_true_enemy_at(state, adj_idx, unit_owner)
            && !crate::functions::is_protected(state, unit_owner, adj_enemy.owner)
        {
            let adj_owner = adj_enemy.owner;
            stomp_targets.push((adj_owner, adj_idx));
        }
    }

    // Rules v123 (Polytopia-Bot plan 11, row D3): each player whose unit takes damage suffers a hostile action.
    let mut hit_seats = std::collections::BTreeSet::new();

    // mlhcorapi fork (Polytopia-Bot plan 50): the hits land in reverse order and each turns the stomping unit to its
    // victim, so it ends facing the first one.
    if state.settings.facing
        && let Some(first) = crate::actions::facing::first_hit(state, stomp_targets.iter().map(|&(_, i)| i))
    {
        let to_victim = crate::actions::facing::between(state.settings.size, to_tile_idx, first);
        undos.push(crate::actions::facing::turn(state, unit_owner, unit_idx, to_victim));
    }

    // 2. Application Phase
    for (adj_owner, adj_tile_idx) in stomp_targets {
        // Re-find the unit's current array index since indices shift on removal
        let current_adj_unit_idx = state
            .tribes
            .get(&adj_owner)
            .and_then(|t| t.units.iter().position(|u| u.coords.idx == adj_tile_idx));

        if let Some(adj_unit_idx) = current_adj_unit_idx {
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a stomp hit loses its victim Boosted, Swift and
            // Bubble, as every hit does (polytopia-sim's `area_damage` and `perform_attack`).
            for effect in [UnitEffect::Boosted, UnitEffect::Swift, UnitEffect::Bubble] {
                undos.push(crate::actions::try_remove_effect(
                    state,
                    adj_owner,
                    adj_unit_idx,
                    effect,
                ));
            }
            if state.settings.facing {
                let to_stomper = crate::actions::facing::between(state.settings.size, adj_tile_idx, to_tile_idx);
                undos.push(crate::actions::facing::turn(state, adj_owner, adj_unit_idx, to_stomper));
            }
            // Calculate Damage using combat formula
            let (stomp_damage, unit_died, target_hidden) = {
                let tribe = state.tribes.get(&adj_owner).unwrap();
                let unit = tribe.units.get(adj_unit_idx).unwrap();
                let target_hidden = unit.effects.contains(&UnitEffect::Invisible);

                let def_def = crate::functions::get_unit_defense(unit);
                let def_health = unit.health;
                let def_max_health = crate::functions::get_unit_max_health(unit);
                let def_bonus = crate::functions::get_defense_bonus(state, unit);

                if state.settings._verbose {
                    println!("Attacked {:?} ({})", unit.unit_type, unit.coords.idx);
                }

                let combat = calculate_combat(
                    atk_atk,
                    atk_health,
                    atk_max_health,
                    def_def,
                    def_health,
                    def_max_health,
                    def_bonus,
                );

                // Stomp deals 50% damage, rounded down (same internal logic). Rules v123 (Polytopia-Bot plan 11 amendment
                // 3, Aquarion): Tentacles deal the full damage (polytopia-sim's `area_damage`).
                let damage = if full { combat.attack_damage } else { combat.splash_damage.floor() };

                (damage, def_health - damage <= 0.0, target_hidden)
            };

            // Rules v123 (Polytopia-Bot plan 11, row E7): a stomp that damages a unit that is not hidden resets
            // the Pacifist task, as an attack does (T3's `area_damage`).
            if stomp_damage > 0.0 && !target_hidden {
                if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
                    let old_attacked = std::mem::replace(&mut tribe.attacked_this_turn, true);
                    undos.push(Box::new(move |s| {
                        if let Some(t) = s.tribes.get_mut(&unit_owner) {
                            t.attacked_this_turn = old_attacked;
                        }
                    }));
                }
            }

            if state.settings._are_you_sure && stomp_damage > 0.0 {
                undos.push(crate::memory::note_attacked(state, adj_owner, adj_tile_idx));
            }
            if stomp_damage > 0.0 {
                hit_seats.insert(adj_owner);
            }

            if stomp_damage > 0.0 {
                if let Some(tribe) = state.tribes.get_mut(&adj_owner) {
                    if let Some(unit) = tribe.units.get_mut(adj_unit_idx) {
                        unit.health -= stomp_damage as f32;

                        // Undo for this damage
                        undos.push(Box::new(move |s| {
                            if let Some(t) = s.tribes.get_mut(&adj_owner) {
                                if let Some(u) =
                                    t.units.iter_mut().find(|u| u.coords.idx == adj_tile_idx)
                                {
                                    u.health += stomp_damage;
                                }
                            }
                        }));
                    }
                }
            }

            // Apply Poison. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a survivor only (polytopia-sim's
            // `area_damage` hits through `perform_attack`).
            if poison && !unit_died {
                undos.push(crate::actions::try_add_effect(
                    state,
                    adj_owner,
                    adj_unit_idx,
                    UnitEffect::Poison,
                ));
            }

            // Remove if dead
            if unit_died {
                // RE-FIND AGAIN because try_add_effect or other logic might have triggered a removal
                let final_adj_unit_idx = state
                    .tribes
                    .get(&adj_owner)
                    .and_then(|t| t.units.iter().position(|u| u.coords.idx == adj_tile_idx));

                if let Some(u_idx) = final_adj_unit_idx {
                    undos.push(remove_unit(
                        state,
                        adj_owner,
                        u_idx,
                        Some(unit_owner),
                        Some(unit_idx),
                    ));
                }
            }
        }
    }
    for seat in hit_seats {
        undos.push(crate::actions::diplomacy::hostile(state, seat));
    }
    crate::actions::chain_undos(undos)
}

/// Step a unit to a new tile
///
/// This handles:
/// - Moving the unit
/// - Embark/disembark logic
/// - Skill activations (Dash, Hide, Stomp, AutoFreeze)
/// - Ending the unit's turn
pub fn step_unit(
    state: &mut GameState,
    unit_owner: PlayerId,
    unit_idx: usize,
    to_tile_idx: i32,
    involuntary: bool,
) -> UndoCallback {
    step_unit_as(state, unit_owner, unit_idx, to_tile_idx, involuntary, false)
}

/// [`step_unit`], with `pushed` set for a push. Rules v123 (Polytopia-Bot plan 11, phase 4, found by the rules gate): a
/// pushed unit does not stomp, since a push skips the arrival abilities (T3's `relocate_as`); a unit advancing after a
/// kill still stomps, and so does a Giant pushed onto a Port, which embarks as a Juggernaut (row U14).
pub fn step_unit_as(
    state: &mut GameState,
    unit_owner: PlayerId,
    unit_idx: usize,
    to_tile_idx: i32,
    involuntary: bool,
    pushed: bool,
) -> UndoCallback {
    let map_size = state.settings.size;

    // Get current unit state and compute path
    let (
        old_tile_idx,
        old_moved,
        old_attacked,
        old_stepped,
        old_type,
        old_passenger,
        old_prev_coords,
        old_last_attack,
        path,
    ) = {
        let tribe = match state.tribes.get(&unit_owner) {
            Some(t) => t,
            None => return Box::new(|_| {}),
        };
        let unit = match tribe.units.get(unit_idx) {
            Some(u) => u,
            None => return Box::new(|_| {}),
        };

        // Compute path before moving (if it's not involuntary)
        let path = if !involuntary {
            crate::moves::compute_shortest_path(state, unit, to_tile_idx)
                .unwrap_or_else(|| vec![to_tile_idx])
        } else {
            vec![to_tile_idx]
        };

        // println!("Shortest path: {:?}", path);

        (
            unit.coords.idx,
            unit.moved,
            unit.attacked,
            unit.stepped,
            unit.unit_type,
            unit.passenger_type,
            unit.prev_coords,
            unit.last_attack_coords,
            path,
        )
    };

    // Clear old tile unit owner
    if let Some(tile) = state.tiles.get_mut(&old_tile_idx) {
        tile._unit_owner_id = None;
    }

    // Move the unit
    if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
        if let Some(unit) = tribe.units.get_mut(unit_idx) {
            unit.prev_coords.copy_from(&unit.coords);
            unit.coords.set_at(to_tile_idx, map_size);
            unit.last_attack_coords = None;

            // Version-dependent exhaustion logic:
            // - Before v115: All involuntary moves (pushes) do not exhaust the unit.
            // - v115 and later: Only units with Skate skill avoid exhaustion when pushed.
            // dev: idek, adventure-of-assha_1774823883 crashes because of it. this fixes it.
            // - Rules v123 (Polytopia-Bot plan 11 amendment 3, row K7; the owner's ruling of 2026-12-21, after
            //   polytopia-sim): from version 123 a push does not use the unit up (retail's move with the reason Push);
            //   a push that embarks or disembarks it still does, below. An advance after a kill or a segment following
            //   its leader (involuntary, not pushed) is unchanged.
            let exhaust = if pushed && state.settings.version >= 123 {
                false
            } else if state.settings.version < 115 {
                !involuntary
            } else {
                !involuntary || !has_skill(unit.unit_type, SkillType::Skate)
            };

            if exhaust {
                unit.moved = true;
                unit.attacked = true;
                unit.stepped = false;
            }
        }
    }

    // Set new tile unit owner
    if let Some(tile) = state.tiles.get_mut(&to_tile_idx) {
        tile._unit_owner_id = Some(unit_owner);
    }

    let mut undos = Vec::new();
    let _rewards: Option<()> = None; // Stars, task progress

    // mlhcorapi fork (Polytopia-Bot plan 50): the unit faces along the last step of its way. This is the first undo, so it
    // is the last to run: a stomp below turns the unit again.
    if state.settings.facing {
        let from = path.len().checked_sub(2).map_or(old_tile_idx, |i| path[i]);
        let along = crate::actions::facing::between(map_size, from, to_tile_idx);
        undos.push(crate::actions::facing::turn(state, unit_owner, unit_idx, along));
    }

    let tiles_to_reveal = if let Some(tribe) = state.tribes.get(&unit_owner) {
        if let Some(unit) = tribe.units.get(unit_idx) {
            // mlhcorapi fork (Polytopia-Bot plan 13, S10): the tiles in a vector, sorted and deduplicated, in place
            // of a SipHash set: the same tiles, in ascending order (the set's order varied between runs, and
            // `discover_tiles` does not depend on it).
            // Plan 13, S16: sized once for the largest square (range 2: 25 tiles a step), and the path walked
            // without a copy; the same tiles, sorted and deduplicated below.
            let mut all_revealed: Vec<i32> = Vec::with_capacity((1 + path.len()) * 25);

            // Include starting position and all intermediate/final steps
            for path_idx in std::iter::once(old_tile_idx).chain(path.iter().copied()) {
                let range = if has_skill(unit.unit_type, SkillType::Scout)
                    || state.tiles.get(&path_idx).map_or(false, |t| {
                        t.terrain_type == crate::types::TerrainType::Mountain
                    }) {
                    2
                } else {
                    1
                };
                all_revealed.extend(crate::functions::adjacent_indices(
                    state.settings.size,
                    path_idx,
                    range,
                ));
                all_revealed.push(path_idx);
            }
            all_revealed.sort_unstable();
            all_revealed.dedup();
            Some(all_revealed)
        } else {
            None
        }
    } else {
        None
    };

    if let Some(indices) = tiles_to_reveal {
        undos.push(crate::actions::discovery::discover_tiles(
            state,
            unit_owner,
            None,
            Some(indices),
        ));
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a unit that reaches a Tentacle tile takes a hit from the
    // enemy tentacle unit next to it, its damage fixed now, before the unit embarks (polytopia-sim's `tentacle_hit`); the
    // hit lands at the end of the step.
    let tentacle_hit = crate::actions::tentacles::tentacle_hit(state, unit_owner, unit_idx, to_tile_idx);

    // Algae: Auto-spawn algae on water/ocean tiles. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti):
    // polytopia-sim's `algae_trail`, the Living Island's trail: every water or ocean tile without Algae on the way,
    // the one it leaves included (a move's whole path; a push or an advance from and to), gets Algae with no fruit
    // (the Algae spawn build), then the owner's routes and connections are updated. Before, only the tile it reached.
    if has_skill(old_type, SkillType::Algae) {
        let trail: Vec<i32> = std::iter::once(old_tile_idx).chain(path.iter().copied()).collect();
        let mut spawned = false;
        for at in trail {
            let Some(t) = state.tiles.get_mut(&at) else {
                continue;
            };
            let wet = matches!(
                t.terrain_type,
                crate::types::TerrainType::Water | crate::types::TerrainType::Ocean
            );
            if wet && t.effects.insert(TileEffect::Algae) {
                spawned = true;
                undos.push(Box::new(move |s| {
                    if let Some(t) = s.tiles.get_mut(&at) {
                        t.effects.remove(&TileEffect::Algae);
                    }
                }));
            }
        }
        if spawned {
            undos.push(crate::actions::connection::update_capital_connections(
                state, unit_owner,
            ));
        }
    }

    // Stomp: Deal damage to adjacent enemies (Plus formation) after moving. Rules v123 (Polytopia-Bot plan 11, phase
    // 4, found by the rules gate): not after a push, which skips the arrival abilities (T3's `relocate_as`).
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): Tentacles hit the neighbours too, with full damage
    // (polytopia-sim's `area_damage`).
    if !pushed && (has_skill(old_type, SkillType::Stomp) || has_skill(old_type, SkillType::Tentacles)) {
        undos.push(stomp_area(
            state,
            unit_owner,
            unit_idx,
            to_tile_idx,
            has_skill(old_type, SkillType::Poison),
        ));
    }

    // mlhcorapi fork (Polytopia-Bot plan 24, section 18.9): read before a Mooni or Gaami freezes the tile it steps on.
    let onto_ice = state.tiles.get(&to_tile_idx).is_some_and(|t| t.is_frozen());

    // AutoFreeze. Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris; polytopia-sim's `do_move`): a move that is
    // not a push (an advance after a kill included) freezes the square round the tile reached, units included.
    if has_skill(old_type, SkillType::AutoFreeze) && !pushed {
        undos.push(crate::actions::freeze_area(state, unit_owner, to_tile_idx));
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `check_step_on_poison`. A unit that steps
    // onto a Fungi or a Clathrus (the improvements with the Poison ability, whoever owns them) is poisoned, unless its
    // tribe resists poison (Cymanti) or it flies; a move, an advance after a kill, a push and a tail segment following
    // its leader all step. Before, only a step onto an enemy Clathrus poisoned at once, and a Fungi poisoned a foreign
    // unit standing on it at the end of a turn.
    if steps_onto_poison(state, unit_owner, old_type, to_tile_idx) {
        undos.push(poison_unit(state, unit_owner, unit_idx));
    }

    // Check embark/disembark
    // Embark retypes the unit in place (Cloak 8★ → Dinghy 2★) and score
    // prices the current type, so the difference is settled after the chain
    // below rather than left to drift (#40).
    let unit_score_before = state
        .tribes
        .get(&unit_owner)
        .and_then(|t| t.units.get(unit_idx))
        .map(crate::score::get_unit_score)
        .unwrap_or(0);
    let struct_at_dest = get_structure_type_at(state, to_tile_idx);
    let destination = &state.tiles[&to_tile_idx];
    // Rules v123 (Polytopia-Bot plan 11, row D5): a land unit embarks on a peace partner's Port as on its own (an advance
    // after a kill, or a push by the old rule, only reaches the mover's own Port: `can_advance_onto`,
    // `is_steppable_for_push`).
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): a Port on Ice is plain ice; nothing embarks there
    // (polytopia-sim's embark asks for water).
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a Port on flooded land or Algae counts as on water
    // (polytopia-sim's `will_embark_onto` reads wetland as water).
    let is_port = struct_at_dest == Some(StructureType::Port)
        && destination.is_water_terrain()
        && crate::functions::port_serves(state, destination.owner, unit_owner);
    let passenger = old_passenger.or(match old_type {
        UnitType::Juggernaut => Some(UnitType::Giant),
        UnitType::Dinghy => Some(UnitType::Cloak),
        UnitType::Pirate => Some(UnitType::Dagger),
        _ => None,
    });
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a city counts as land for a boat even when it is flooded
    // (polytopia-sim's `will_embark_onto`), so the boat lands its unit there.
    let city_at_dest = crate::functions::get_city_at(state, to_tile_idx).is_some();
    let destination = &state.tiles[&to_tile_idx];
    let disembark = passenger.filter(|_| !destination.is_water_terrain() || city_at_dest);
    let mut should_remove_invis = false;
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, row K3; the owner, 2026-12-21): boarding spends the unit's attack,
    // as both references have it (polytopia-sim's `embark`; T3's move gives no Dash after an embark), so a Cloak boarding
    // as a Dinghy or a Dagger as a Pirate keeps no attack.
    let mut embarked = false;

    // Embark logic
    if is_port
        && !crate::functions::has_skill(
            {
                let tribe = state.tribes.get(&unit_owner).unwrap();
                tribe.units.get(unit_idx).unwrap()
            },
            SkillType::Float,
        )
        && !crate::functions::has_skill(
            {
                let tribe = state.tribes.get(&unit_owner).unwrap();
                tribe.units.get(unit_idx).unwrap()
            },
            SkillType::Fly,
        )
    {
        if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
            if let Some(unit) = tribe.units.get_mut(unit_idx) {
                match old_type {
                    UnitType::Raft | UnitType::Pirate | UnitType::Juggernaut | UnitType::Dinghy => {
                        // just in case, nothing happens, we're already in a boat.
                    }
                    UnitType::Cloak => unit.unit_type = UnitType::Dinghy,
                    UnitType::Dagger => unit.unit_type = UnitType::Pirate,
                    UnitType::Giant => unit.unit_type = UnitType::Juggernaut,
                    _ => {
                        unit.unit_type = UnitType::Raft;
                        unit.passenger_type = Some(old_type);
                    }
                }
                embarked = !matches!(
                    old_type,
                    UnitType::Raft | UnitType::Pirate | UnitType::Juggernaut | UnitType::Dinghy
                );
            }
        }
    }
    // Carry disembark: Naval units with passengers moving to land transform and spawn passenger
    else if let Some(land_unit_type) = disembark {
        if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
            if let Some(unit) = tribe.units.get_mut(unit_idx) {
                unit.unit_type = land_unit_type;
                unit.passenger_type = None;
                unit.attacked = true;
            }
        }
    }
    // Hide logic. Rules v123 (Polytopia-Bot plan 11, phase 3, found by the rules gate): judged by the type after an
    // embark or disembark, so a Cloak boarding as a Dinghy or a Dinghy landing as a Cloak hides too; a push does not hide
    // (T3's `relocate_one`).
    if !involuntary
        && crate::functions::has_skill(
            {
                let tribe = state.tribes.get(&unit_owner).unwrap();
                tribe.units.get(unit_idx).unwrap()
            },
            SkillType::Hide,
        )
        && !crate::functions::has_effect(
            {
                let tribe = state.tribes.get(&unit_owner).unwrap();
                tribe.units.get(unit_idx).unwrap()
            },
            UnitEffect::Invisible,
        )
    {
        if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
            if let Some(unit) = tribe.units.get_mut(unit_idx) {
                should_remove_invis = true;
                unit.effects.insert(UnitEffect::Invisible);
            }
        }
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, row K7): a push that embarks or disembarks the unit uses it up,
    // as polytopia-sim's `embark` and `disembark` do; the undo of this step restores both flags.
    if pushed && state.settings.version >= 123 && (embarked || disembark.is_some()) {
        if let Some(unit) = state.tribes.get_mut(&unit_owner).and_then(|t| t.units.get_mut(unit_idx)) {
            unit.moved = true;
            unit.attacked = true;
            unit.stepped = false;
        }
    }

    // Rules v123 (Polytopia-Bot plan 11, row U14): a unit that embarks as a boat with Stomp (a Giant becoming a
    // Juggernaut) stomps where it embarked (T3's `relocate_one`), after a push too (found by the rules gate).
    let new_type = state.tribes[&unit_owner].units[unit_idx].unit_type;
    if is_port && has_skill(new_type, SkillType::Stomp) && !has_skill(old_type, SkillType::Stomp) {
        undos.push(stomp_area(state, unit_owner, unit_idx, to_tile_idx, false));
    }

    let unit_score_after = state
        .tribes
        .get(&unit_owner)
        .and_then(|t| t.units.get(unit_idx))
        .map(crate::score::get_unit_score)
        .unwrap_or(unit_score_before);
    if unit_score_after != unit_score_before {
        let delta = unit_score_after - unit_score_before;
        if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
            tribe.score += delta;
        }
        undos.push(Box::new(move |s| {
            if let Some(t) = s.tribes.get_mut(&unit_owner) {
                t.score -= delta;
            }
        }));
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): a unit that grows and lands more than two turns after it
    // was made grows up at once, a free upgrade to its next stage if the owner has that unit unlocked (polytopia-sim's
    // `disembark`; on board it does not grow at the end of the turn, `grow_units`).
    let mut undo_growth: Option<UndoCallback> = None;
    if let Some(land_unit_type) = disembark {
        let now = state.settings.turn;
        let created = state.tribes[&unit_owner].units[unit_idx].created_turn;
        if let Some((target, _)) = crate::actions::grows_into(land_unit_type)
            && now - created > 2
            && crate::moves::upgrade::upgrade_unlocked(&state.tribes[&unit_owner], target)
        {
            // mlhcorapi fork (Polytopia-Bot plan 24, section 18.9): taken back before the step is, below. The other way round
            // it put the land unit's type back over the boat's.
            undo_growth = upgrade_unit_paying(state, to_tile_idx, target, 0).ok();
        }
    }

    let has_dash = crate::functions::has_skill(
        {
            let tribe = state.tribes.get(&unit_owner).unwrap();
            tribe.units.get(unit_idx).unwrap()
        },
        SkillType::Dash,
    );

    // Dash logic (must be before ending turn/attacked status update if we want to allow move-then-attack)
    // If unit has dash, we might want to reset it.
    if !involuntary
        && disembark.is_none()
        && !embarked
        && !old_moved
        && !old_attacked  // prevent Dash after Escape (which resets moved but not attacked)
        && has_dash
    {
        // Dash allows attacking after moving
        // Prohibited for Skate units on land
        let on_ice = state
            .tiles
            .get(&to_tile_idx)
            .map_or(false, |t| t.is_frozen());
        let can_dash = !crate::functions::has_skill(
            {
                let tribe = state.tribes.get(&unit_owner).unwrap();
                tribe.units.get(unit_idx).unwrap()
            },
            SkillType::Skate,
        ) || on_ice;

        if can_dash {
            if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
                if let Some(unit) = tribe.units.get_mut(unit_idx) {
                    unit.attacked = false;
                    // println!("DEBUG STEP: Dash triggered! Unit {} attacked set to false", unit.coords.idx);
                }
            }
        }
    }

    // mlhcorapi fork (Polytopia-Bot plan 24, section 18.7): a unit without Dash that has only moved is marked as having
    // attacked, but the game doesn't count that as an attack: see `UnitState::stepped` and `upgrade_unit_paying`. A step of a
    // Skate unit that ends off the ice does spend its attack (polytopia-sim's move action), as the move that hides a unit does.
    if !involuntary && disembark.is_none() && !embarked && !should_remove_invis && !old_moved && !old_attacked {
        if let Some(unit) = state.tribes.get_mut(&unit_owner).and_then(|t| t.units.get_mut(unit_idx)) {
            unit.stepped = unit.attacked && (onto_ice || !has_skill(unit.unit_type, SkillType::Skate));
        }
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, row K3; the owner, 2026-12-21): the move that hides a Hide unit
    // spends its attack, so a Cloak cannot infiltrate on the turn it hides (polytopia-sim's hide action; T3 sets the
    // same flag). The undo below restores the flag.
    if should_remove_invis {
        if let Some(unit) = state.tribes.get_mut(&unit_owner).and_then(|t| t.units.get_mut(unit_idx)) {
            unit.attacked = true;
        }
    }

    undos.push(Box::new(move |s| {
        // Undo Hide
        if should_remove_invis {
            if let Some(tribe) = s.tribes.get_mut(&unit_owner) {
                if let Some(unit) = tribe.units.get_mut(unit_idx) {
                    unit.effects.remove(&UnitEffect::Invisible);
                }
            }
        }

        // Clear new tile
        if let Some(tile) = s.tiles.get_mut(&to_tile_idx) {
            tile._unit_owner_id = None;
        }

        // Restore unit state
        if let Some(tribe) = s.tribes.get_mut(&unit_owner) {
            if let Some(unit) = tribe.units.get_mut(unit_idx) {
                unit.coords.set_at(old_tile_idx, map_size);
                unit.prev_coords = old_prev_coords;
                unit.last_attack_coords = old_last_attack;
                unit.unit_type = old_type;
                unit.passenger_type = old_passenger;
                unit.moved = old_moved;
                unit.attacked = old_attacked;
                unit.stepped = old_stepped;
            }
        }

        // Restore old tile
        if let Some(tile) = s.tiles.get_mut(&old_tile_idx) {
            tile._unit_owner_id = Some(unit_owner);
        }
    }));
    undos.extend(undo_growth);

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): the rest of the move action, in polytopia-sim's order
    // (`tentacle_hit_then_bubble_step`, `drop_bubble_on_dry_land`, `update_tentacles`): the bubble step is judged before
    // the tentacle hit lands and given after it; an Amphibious unit with Bubble that ends on dry land loses it; a unit
    // with Tentacles moves its Tentacle tiles. A unit the hit kills does nothing more.
    let bubble_due = crate::actions::flood::bubble_step_due(state, unit_owner, unit_idx);
    let mut alive = true;
    if let Some(hit) = tentacle_hit {
        let (undo, dead) = crate::actions::tentacles::land_tentacle_hit(state, to_tile_idx, hit);
        undos.push(undo);
        alive = !dead;
    }
    if alive {
        if bubble_due {
            undos.push(crate::actions::try_add_effect(state, unit_owner, unit_idx, UnitEffect::Bubble));
        }
        undos.push(crate::actions::flood::drop_bubble_on_dry_land(state, unit_owner, unit_idx));
    }
    if has_skill(old_type, SkillType::Tentacles) {
        undos.push(crate::actions::tentacles::update_tentacles(state));
    }

    // Segment chain following: Move child to parent's old position. Rules v123 (Polytopia-Bot plan 11 amendment 3,
    // Cymanti): only when it is no longer next to the tile its leader reached (polytopia-sim's `followers_follow`); a
    // follower that stays keeps its own tail in place.
    if let Some(child_idx) = {
        state
            .tribes
            .get(&unit_owner)
            .filter(|_| alive)
            .and_then(|t| t.units.get(unit_idx))
            .and_then(|u| u.child_unit_idx)
    } {
        let child_tile = state.tribes[&unit_owner].units.get(child_idx).map(|u| u.coords.idx);
        let adjacent = child_tile.is_some_and(|c| {
            crate::functions::get_chebyshev_distance(c, to_tile_idx, state.settings.size) < 2
        });
        if !adjacent {
            // Move child to this unit's previous position. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): the
            // follower is marked moved but keeps its attack flag, as polytopia-sim's `followers_follow` has it; the undo of
            // the step restores both flags.
            let child_attacked = state.tribes[&unit_owner]
                .units
                .get(child_idx)
                .map(|u| (u.attacked, u.stepped));
            undos.push(step_unit(state, unit_owner, child_idx, old_tile_idx, true));
            if let (Some((attacked, stepped)), Some(child)) = (
                child_attacked,
                state
                    .tribes
                    .get_mut(&unit_owner)
                    .and_then(|t| t.units.get_mut(child_idx)),
            ) {
                child.moved = true;
                child.attacked = attacked;
                child.stepped = stepped;
            }
        }
    }

    // AutoFlood. Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): the last part of the move, a push or an advance
    // (polytopia-sim's `flood_tile_action`): a floodable tile floods, the connections are updated and the unit gets the
    // bubble step. Before, the tile flooded at once, before the rest of the move, whatever its terrain.
    if alive && has_skill(old_type, SkillType::AutoFlood) {
        undos.push(crate::actions::flood::flood_tile_action(state, unit_owner, to_tile_idx));
    }

    crate::actions::chain_undos(undos)
}

/// Calculate combat damage between attacker and defender
pub fn calculate_combat(
    attacker_attack: f32,
    attacker_health: f32,
    attacker_max_health: f32,
    defender_defense: f32,
    defender_health: f32,
    defender_max_health: f32,
    defense_bonus: f32,
) -> CombatResult {
    // Polytopia official damage formula:
    // attackForce = attacker.attack * (attacker.health / attacker.maxHealth)
    // defenseForce = defender.defense * (defender.health / defender.maxHealth) * defenseBonus
    // totalDamage = attackForce + defenseForce
    // attackResult = round((attackForce / totalDamage) * attacker.attack * 4.5)
    // defenseResult = round((defenseForce / totalDamage) * defender.defense * 4.5)

    let attack_force = (attacker_attack) * (attacker_health / attacker_max_health);
    let defense_force =
        (defender_defense) * (defender_health / defender_max_health) * (defense_bonus);

    let total_force = attack_force + defense_force;
    let attack_result_raw = if total_force > 0.0 {
        (attack_force / total_force) * (attacker_attack) * 4.5
    } else {
        0.0
    };
    let attack_result = (attack_result_raw + 0.000001).round() as f32;

    // Retaliation damage (if defender survives)
    let defense_result_raw = if (defender_health) - (attack_result) > 0.0 {
        if total_force > 0.0 {
            (defense_force / total_force) * (defender_defense) * 4.5
        } else {
            0.0
        }
    } else {
        0.0
    };
    let defense_result = (defense_result_raw + 0.000001).round() as f32;

    // println!(
    //     "Combat: atk_health={}/{}, atk_result={}[{}]({}), def_result={}[{}], def_health={}/{}, final_health={}[{}]",
    //     attacker_health,
    //     attacker_max_health,
    //     attack_result,
    //     attacker_attack,
    //     attack_result_raw,
    //     defense_result,
    //     defender_defense,
    //     defender_health,
    //     defender_max_health,
    //     defender_health - attack_result,
    //     defense_bonus
    // );

    CombatResult {
        attack_damage: attack_result,
        defense_damage: defense_result,
        // Splash damage is exactly 50% of the damage dealt to the PRIMARY target.
        // (Official Polytopia allows this to result in x.5 decimals for health, but since health is i32 here, we round)
        splash_damage: attack_result * 0.5,
    }
}

/// Attack action - one unit attacks another
///
/// This handles:
/// - Damage calculation and application
/// - Splash damage for units with Splash skill
/// - Unit death and removal
/// - Retaliation damage
/// - Moving to defender's tile if killed (for melee)
pub fn attack_unit(
    state: &mut GameState,
    attacker_owner: PlayerId,
    attacker_idx: usize,
    defender_owner: PlayerId,
    defender_idx: Option<usize>,
) -> UndoCallback {
    let mut undos: Vec<UndoCallback> = Vec::new();
    // Whether the attacker advanced onto the dead defender's tile.
    let mut advanced = false;
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): an advance onto a Tentacle tile can kill the attacker.
    let mut attacker_lost = false;

    // Get attacker stats
    let (atk_atk, atk_health, atk_max_health, atk_skills, atk_type, atk_coords) = {
        let tribe = state.tribes.get(&attacker_owner).unwrap();
        let unit = tribe.units.get(attacker_idx).unwrap();
        (
            get_unit_attack(state, unit),
            unit.health,
            get_unit_max_health(unit),
            &get_unit_setting(unit.unit_type).skills,
            unit.unit_type,
            unit.coords.idx,
        )
    };

    // If defender_idx is None, this is an Infiltration attack on a city
    if defender_idx.is_none() {
        if atk_skills.contains(&SkillType::Infiltrate) {
            // Determine spawn type (Moth -> InsectEgg, Cloak -> Daggers)
            let is_moth = atk_type == UnitType::Moth;

            // Logic for Infiltration
            // 1. Defenses broken / Poisoned? (Moth poisons defenses)
            // 2. Spawn units
            // 3. Remove infiltrator

            // Assume target is where the attack was directed
            // Wait, we don't have target coord here if we don't look it up or pass it.
            // AttackMove passed defender_owner based on City Owner. We don't have city coord directly from `defender_idx: None`.
            // BUT `AttackMove` passes `self.target` which is the tile index. We usually pass indices to actions.
            // Problem: `attack_unit` takes defender_idx (unit index). It doesn't take tile index.
            // We need to find the city tile.
            // Since we know defender_owner, iterating their cities to find one adjacent to attacker?
            // Attack range is 1 for Infiltrate.

            let target_city_idx = if let Some(def_tribe) = state.tribes.get(&defender_owner) {
                def_tribe.cities.iter().find_map(|c| {
                    if crate::functions::get_adjacent_indices(state, atk_coords, 1).contains(&c.idx)
                    {
                        Some(c.idx)
                    } else {
                        None
                    }
                })
            } else {
                None
            };

            if let Some(city_tile_idx) = target_city_idx {
                // 1. Cause Riot
                // if let Some(def_tribe) = state.tribes.get_mut(&defender_owner) {
                //     if let Some(c) = def_tribe
                //         .cities
                //         .iter_mut()
                //         .find(|c| c.idx == city_tile_idx)
                //     {
                //         c._riot = true;
                //         // Add undo
                //         undos.push(Box::new(move |s| {
                //             if let Some(t) = s.tribes.get_mut(&defender_owner) {
                //                 if let Some(c) =
                //                     t.cities.iter_mut().find(|c| c.idx == city_tile_idx)
                //                 {
                //                     c._riot = false;
                //                 }
                //             }
                //         }));
                //     }
                // }

                // 2. Spawn Logic
                if is_moth {
                    // Moth: Poison adjacent units and spawn Eggs
                    let adj = crate::functions::get_adjacent_indices(state, city_tile_idx, 1);
                    for t_idx in &adj {
                        if let Some(enemy) =
                            crate::functions::get_enemy_at(state, *t_idx, attacker_owner)
                        {
                            // Poison enemy
                            let enemy_owner = enemy.owner;
                            if let Some(e_tribe) = state.tribes.get(&enemy_owner) {
                                if let Some(e_idx) =
                                    e_tribe.units.iter().position(|u| u.coords.idx == *t_idx)
                                {
                                    undos.push(crate::actions::try_add_effect(
                                        state,
                                        enemy_owner,
                                        e_idx,
                                        UnitEffect::Poison,
                                    ));
                                }
                            }
                        }
                    }

                    // Spawn Eggs
                    let mut spawn_count = 0;
                    for t_idx in &adj {
                        if spawn_count >= 3 {
                            break;
                        }
                        if crate::functions::get_unit_at(state, *t_idx).is_none() {
                            undos.push(spawn_unit(
                                state,
                                attacker_owner,
                                UnitType::InsectEgg,
                                *t_idx,
                                false,
                            ));
                            spawn_count += 1;
                        }
                    }
                } else {
                    // Cloak: Spawn Daggers
                    let adj = crate::functions::get_adjacent_indices(state, city_tile_idx, 1);
                    let mut spawn_count = 0;
                    for t_idx in &adj {
                        if spawn_count >= 3 {
                            break;
                        }
                        if crate::functions::get_unit_at(state, *t_idx).is_none() {
                            undos.push(spawn_unit(
                                state,
                                attacker_owner,
                                UnitType::Dagger,
                                *t_idx,
                                false,
                            ));
                            spawn_count += 1;
                        }
                    }
                }

                // 3. Remove Infiltrator
                undos.push(remove_unit(state, attacker_owner, attacker_idx, None, None));
            }

            return crate::actions::chain_undos(undos);
        } else {
            return Box::new(|_| {}); // Should not happen given AttackMove checks
        }
    }

    let defender_idx = defender_idx.unwrap(); // fast fail if logic error

    let (def_def, def_health, def_max_health, defense_bonus, def_coords) = {
        let tribe = state.tribes.get(&defender_owner).unwrap();
        let unit = tribe.units.get(defender_idx).unwrap();
        (
            get_unit_defense(unit),
            unit.health,
            get_unit_max_health(unit),
            get_defense_bonus(state, unit),
            unit.coords.idx,
        )
    };

    // Calculate combat result
    let result = calculate_combat(
        atk_atk,
        atk_health,
        atk_max_health,
        def_def,
        def_health,
        def_max_health,
        defense_bonus,
    );

    // Firing changes a ranged unit's facing without changing its position.
    if get_unit_setting(atk_type).range > 1 {
        let tribe = state.tribes.get_mut(&attacker_owner).unwrap();
        let unit = tribe.units.get_mut(attacker_idx).unwrap();
        let target = Coords::from_index(def_coords, state.settings.size);
        let old_last_attack = unit.last_attack_coords.replace(target);
        undos.push(Box::new(move |s| {
            if let Some(tribe) = s.tribes.get_mut(&attacker_owner) {
                if let Some(unit) = tribe.units.get_mut(attacker_idx) {
                    unit.last_attack_coords = old_last_attack;
                }
            }
        }));
    }

    // mlhcorapi fork (Polytopia-Bot plan 50): the two units turn to each other.
    if state.settings.facing {
        let size = state.settings.size;
        let to_defender = crate::actions::facing::between(size, atk_coords, def_coords);
        let to_attacker = crate::actions::facing::between(size, def_coords, atk_coords);
        undos.push(crate::actions::facing::turn(state, attacker_owner, attacker_idx, to_defender));
        undos.push(crate::actions::facing::turn(state, defender_owner, defender_idx, to_attacker));
    }

    // Apply damage to defender
    let def_damage = result.attack_damage;

    // Rules v123 (Polytopia-Bot plan 11, row E7): an attack resets the attacker's Pacifist task only when it damages
    // a unit that is not hidden (the target or a splashed neighbour), or freezes one (T3's `military::attack` and
    // `area_damage`). Before, every attack did, a 0-damage one too.
    let defender_hidden = state
        .tribes
        .get(&defender_owner)
        .and_then(|t| t.units.get(defender_idx))
        .is_some_and(|u| u.effects.contains(&UnitEffect::Invisible));
    let mut pacifist_reset =
        atk_skills.contains(&SkillType::Freeze) || (def_damage > 0.0 && !defender_hidden);
    let mut splash_hit_seats = std::collections::BTreeSet::new();

    // Fog memory: defender remembers being hit here (real moves only).
    if state.settings._are_you_sure && def_damage > 0.0 {
        undos.push(crate::memory::note_attacked(
            state,
            defender_owner,
            def_coords,
        ));
    }

    if let Some(tribe) = state.tribes.get_mut(&defender_owner) {
        if let Some(unit) = tribe.units.get_mut(defender_idx) {
            unit.health -= def_damage;

            // Boost effect is lost when attacked
            if unit.effects.contains(&UnitEffect::Boosted) {
                unit.effects.remove(&UnitEffect::Boosted);

                undos.push(Box::new(move |s| {
                    if let Some(t) = s.tribes.get_mut(&defender_owner) {
                        if let Some(u) = t.units.get_mut(defender_idx) {
                            u.effects.insert(UnitEffect::Boosted);
                        }
                    }
                }));
            }
        }
    }
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): the victim of an attack also loses Swift and Bubble
    // (polytopia-sim's `perform_attack`).
    for effect in [UnitEffect::Swift, UnitEffect::Bubble] {
        undos.push(crate::actions::try_remove_effect(state, defender_owner, defender_idx, effect));
    }

    // Apply Poison to primary target. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): only a target that
    // survives the hit (polytopia-sim's `perform_attack`), so a unit killed unpoisoned leaves no spores.
    let defender_survives = state
        .tribes
        .get(&defender_owner)
        .and_then(|t| t.units.get(defender_idx))
        .is_some_and(|u| u.health > 0.0);
    if atk_skills.contains(&SkillType::Poison) && defender_survives {
        undos.push(crate::actions::try_add_effect(
            state,
            defender_owner,
            defender_idx,
            UnitEffect::Poison,
        ));
    }
    undos.push(Box::new(move |s| {
        if let Some(tribe) = s.tribes.get_mut(&defender_owner) {
            if let Some(unit) = tribe.units.get_mut(defender_idx) {
                unit.health += def_damage;
            }
        }
    }));

    // Apply splash damage to adjacent enemies if attacker has Splash skill
    // must not be a bomber if the version is <= 104
    // bombers did not have splash skill
    if atk_skills.contains(&SkillType::Splash) {
        let adjacent_tiles = crate::functions::get_adjacent_indices(state, def_coords, 1);
        // mlhcorapi fork (Polytopia-Bot plan 50): the hits land in reverse order and each turns the attacker to its
        // victim, so it ends facing the first one.
        if state.settings.facing && !atk_skills.contains(&SkillType::Poison) {
            let hit = adjacent_tiles.iter().copied().filter(|&i| {
                crate::functions::get_true_enemy_at(state, i, attacker_owner)
                    .is_some_and(|u| !crate::functions::is_protected(state, attacker_owner, u.owner))
            });
            if let Some(first) = crate::actions::facing::first_hit(state, hit) {
                let to_victim = crate::actions::facing::between(state.settings.size, atk_coords, first);
                undos.push(crate::actions::facing::turn(state, attacker_owner, attacker_idx, to_victim));
            }
        }

        for adj_idx in adjacent_tiles {
            // Find enemy at this tile
            if let Some(adj_enemy) =
                crate::functions::get_true_enemy_at(state, adj_idx, attacker_owner)
                    .filter(|u| !crate::functions::is_protected(state, attacker_owner, u.owner))
            {
                // Rules v123 (Polytopia-Bot plan 11 amendment 3, found by the registered special set): a Poison attacker's
                // splash (the Exida's) only poisons the units round the target (polytopia-sim's `poison_unit_action`), with
                // no damage. Before, it hit them for half damage and then poisoned the survivors.
                if atk_skills.contains(&SkillType::Poison) {
                    let adj_owner = adj_enemy.owner;
                    if let Some(i) = state
                        .tribes
                        .get(&adj_owner)
                        .and_then(|t| t.units.iter().position(|u| u.coords.idx == adj_idx))
                    {
                        undos.push(crate::actions::try_add_effect(state, adj_owner, i, UnitEffect::Poison));
                    }
                    continue;
                }
                // Calculate individual splash damage (50% of potential attack damage on THIS unit)
                let adj_res = calculate_combat(
                    atk_atk,
                    atk_health,
                    atk_max_health,
                    get_unit_defense(adj_enemy),
                    adj_enemy.health,
                    get_unit_max_health(adj_enemy),
                    get_defense_bonus(state, adj_enemy),
                );
                // Rules v123 (Polytopia-Bot plan 11, row U17): half the damage, floored to a whole point (T3's
                // `kernels::combat` and `area_damage`), as the stomp already is.
                let individual_splash_damage = adj_res.splash_damage.floor();
                if individual_splash_damage > 0.0
                    && !adj_enemy.effects.contains(&UnitEffect::Invisible)
                {
                    pacifist_reset = true;
                }

                let adj_owner = adj_enemy.owner;
                let mut unit_died = false;

                // Re-find the unit's current array index since indices shift on removal
                let current_adj_unit_idx = state
                    .tribes
                    .get(&adj_owner)
                    .and_then(|t| t.units.iter().position(|u| u.coords.idx == adj_idx));

                if let Some(adj_unit_idx) = current_adj_unit_idx {
                    if state.settings.facing {
                        let size = state.settings.size;
                        let to_attacker = crate::actions::facing::between(size, adj_idx, atk_coords);
                        undos.push(crate::actions::facing::turn(state, adj_owner, adj_unit_idx, to_attacker));
                    }
                    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): each splash hit is an attack on its
                    // victim, which loses Boosted, Swift and Bubble (polytopia-sim's `perform_attack`).
                    for effect in [UnitEffect::Boosted, UnitEffect::Swift, UnitEffect::Bubble] {
                        undos.push(crate::actions::try_remove_effect(
                            state,
                            adj_owner,
                            adj_unit_idx,
                            effect,
                        ));
                    }
                    // Fog memory: splashed unit remembers being hit here.
                    if state.settings._are_you_sure && individual_splash_damage > 0.0 {
                        undos.push(crate::memory::note_attacked(state, adj_owner, adj_idx));
                    }
                    if individual_splash_damage > 0.0 {
                        splash_hit_seats.insert(adj_owner);
                    }

                    // Apply Damage
                    if let Some(tribe) = state.tribes.get_mut(&adj_owner)
                        && individual_splash_damage > 0.0
                    {
                        if let Some(unit) = tribe.units.get_mut(adj_unit_idx) {
                            if state.settings._verbose {
                                println!(
                                    "Splash: {:?} - {} ({})",
                                    unit.unit_type, individual_splash_damage, unit.coords.idx
                                );
                            }

                            unit.health -= individual_splash_damage;
                            if unit.health <= 0.0 {
                                unit_died = true;
                            }

                            // Undo for this splash damage
                            undos.push(Box::new(move |s| {
                                if let Some(t) = s.tribes.get_mut(&adj_owner) {
                                    if let Some(u) =
                                        t.units.iter_mut().find(|u| u.coords.idx == adj_idx)
                                    {
                                        u.health += individual_splash_damage;
                                    }
                                }
                            }));
                        }
                    }

                    // Apply Poison (if attacker has it). Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a
                    // survivor only (polytopia-sim's `perform_attack`).
                    if atk_skills.contains(&SkillType::Poison) && !unit_died {
                        undos.push(crate::actions::try_add_effect(
                            state,
                            adj_owner,
                            adj_unit_idx,
                            UnitEffect::Poison,
                        ));
                    }

                    // Check if splashed unit died
                    if unit_died {
                        // RE-FIND AGAIN because try_add_effect or other logic might have triggered a removal (rare but safe)
                        let final_adj_unit_idx = state
                            .tribes
                            .get(&adj_owner)
                            .and_then(|t| t.units.iter().position(|u| u.coords.idx == adj_idx));

                        if let Some(u_idx) = final_adj_unit_idx {
                            undos.push(remove_unit(
                                state,
                                adj_owner,
                                u_idx,
                                Some(attacker_owner),
                                Some(attacker_idx),
                            ));
                        }
                    }
                }
            }
        }
    }

    if pacifist_reset {
        if let Some(tribe) = state.tribes.get_mut(&attacker_owner) {
            let old_attacked = std::mem::replace(&mut tribe.attacked_this_turn, true);
            undos.push(Box::new(move |s| {
                if let Some(t) = s.tribes.get_mut(&attacker_owner) {
                    t.attacked_this_turn = old_attacked;
                }
            }));
        }
    }
    // Rules v123 (Polytopia-Bot plan 11, rows D3 and D5): splash spares players in a cool-down, as peace partners, and is
    // a hostile action against each player whose unit it damages (T3's `area_damage`).
    for seat in splash_hit_seats {
        undos.push(crate::actions::diplomacy::hostile(state, seat));
    }

    // Check if defender died (must re-find because indices shift if splash damage removed OTHER units of the same tribe!)
    let defender_health_after = {
        state
            .tribes
            .get(&defender_owner)
            .and_then(|t| t.units.iter().find(|u| u.coords.idx == def_coords))
            .map(|u| u.health)
            .unwrap_or(0.0)
    };

    // Refresh BOTH attacker and defender indices for subsequent parts of this function
    // (Indices might have shifted if splash damage removed ANY unit in their respective tribes)
    let defender_idx = state
        .tribes
        .get(&defender_owner)
        .and_then(|t| t.units.iter().position(|u| u.coords.idx == def_coords))
        .unwrap_or(defender_idx);

    let attacker_idx = state
        .tribes
        .get(&attacker_owner)
        .and_then(|t| t.units.iter().position(|u| u.coords.idx == atk_coords))
        .unwrap_or(attacker_idx);

    if defender_health_after <= 0.0 {
        let advance_terrain = state
            .tribes
            .get(&attacker_owner)
            .and_then(|t| t.units.get(attacker_idx))
            .is_some_and(|u| can_advance_onto(state, u, def_coords));
        // Remove defender
        undos.push(remove_unit(
            state,
            defender_owner,
            defender_idx,
            Some(attacker_owner),
            Some(attacker_idx),
        ));

        // After primary defender removal, refresh attacker_idx again just in case
        let attacker_idx = state
            .tribes
            .get(&attacker_owner)
            .and_then(|t| t.units.iter().position(|u| u.coords.idx == atk_coords))
            .unwrap_or(attacker_idx);

        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): an Eat unit grows its tail after the advance, at the
        // tail's end (`eat`); Polyfish put the new segment behind the head, on the tile it attacked from.
        let chain_before = if atk_skills.contains(&SkillType::Eat) {
            chain_tiles(state, attacker_owner, attacker_idx)
        } else {
            Vec::new()
        };

        // Move attacker to defender's position if melee
        let atk_settings = get_unit_setting({
            state
                .tribes
                .get(&attacker_owner)
                .and_then(|t| t.units.get(attacker_idx))
                .map(|u| u.unit_type)
                .unwrap_or(UnitType::None)
        });

        if atk_settings.range < 2 {
            let can_step = advance_terrain && get_true_unit_at(state, def_coords).is_none();

            if can_step {
                undos.push(step_unit(
                    state,
                    attacker_owner,
                    attacker_idx,
                    def_coords,
                    true,
                ));
                advanced = true;
                attacker_lost = !state
                    .tribes
                    .get(&attacker_owner)
                    .and_then(|t| t.units.get(attacker_idx))
                    .is_some_and(|u| u.coords.idx == def_coords);
            }
        }
        if atk_skills.contains(&SkillType::Eat) && !attacker_lost {
            undos.push(eat(state, attacker_owner, attacker_idx, atk_coords, def_coords, &chain_before));
        }
    } else {
        // Apply retaliation damage to attacker (skip if defender has Stiff, attacker has Surprise, or is out of range)
        let def_setting = get_unit_setting({
            state
                .tribes
                .get(&defender_owner)
                .and_then(|t| t.units.get(defender_idx))
                .map(|u| u.unit_type)
                .unwrap_or(UnitType::Warrior)
        });
        let def_range = def_setting.range;
        let def_skills = &def_setting.skills;

        let distance =
            crate::functions::get_chebyshev_distance(atk_coords, def_coords, state.settings.size);

        // Rules v123 (Polytopia-Bot plan 11, row U2): only a defender whose owner has explored the attacker's tile
        // hits back (T3's `military::attack`: the attacker must be one of the defender's attack options).
        let seen = !state.settings._fow
            || state
                .tiles
                .get(&atk_coords)
                .is_some_and(|t| t.explorers.contains(&defender_owner));
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): nothing hits back at a Convert unit (the Shaman),
        // as polytopia-sim's `can_defender_retaliate` has it.
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): nor at a Freeze unit (the Ice Archer), whose hit
        // only freezes the survivor (polytopia-sim's attack command), and a frozen defender does not hit back
        // (polytopia-sim's `can_defender_retaliate`).
        let def_frozen = state
            .tribes
            .get(&defender_owner)
            .and_then(|t| t.units.get(defender_idx))
            .is_some_and(|u| u.effects.contains(&UnitEffect::Frozen));
        let can_retaliate = !def_skills.contains(&SkillType::Stiff)
            && !def_frozen
            && !atk_skills.contains(&SkillType::Surprise)
            && !atk_skills.contains(&SkillType::Convert)
            && !atk_skills.contains(&SkillType::Freeze)
            && distance <= def_range
            && seen;

        let atk_damage = result.defense_damage;
        if atk_damage > 0.0 && can_retaliate {
            if state.settings.facing {
                let to_defender = crate::actions::facing::between(state.settings.size, atk_coords, def_coords);
                undos.push(crate::actions::facing::turn(state, attacker_owner, attacker_idx, to_defender));
            }
            // Fog memory: attacker remembers taking retaliation here (real moves only).
            if state.settings._are_you_sure {
                undos.push(crate::memory::note_attacked(
                    state,
                    attacker_owner,
                    atk_coords,
                ));
            }
            if let Some(tribe) = state.tribes.get_mut(&attacker_owner) {
                if let Some(unit) = tribe.units.get_mut(attacker_idx) {
                    unit.health -= atk_damage;
                }
            }
            undos.push(Box::new(move |s| {
                if let Some(tribe) = s.tribes.get_mut(&attacker_owner) {
                    if let Some(unit) = tribe.units.get_mut(attacker_idx) {
                        unit.health += atk_damage;
                    }
                }
            }));
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): the hit back is an attack on the attacker, which
            // loses Boosted, Swift and Bubble (polytopia-sim's `perform_attack`).
            for effect in [UnitEffect::Boosted, UnitEffect::Swift, UnitEffect::Bubble] {
                undos.push(crate::actions::try_remove_effect(state, attacker_owner, attacker_idx, effect));
            }

            // Check if attacker died from retaliation
            let attacker_health_after = {
                state
                    .tribes
                    .get(&attacker_owner)
                    .and_then(|t| t.units.get(attacker_idx))
                    .map(|u| u.health)
                    .unwrap_or(0.0)
            };

            if attacker_health_after <= 0.0 {
                undos.push(remove_unit(
                    state,
                    attacker_owner,
                    attacker_idx,
                    Some(defender_owner),
                    Some(defender_idx),
                ));
                return crate::actions::chain_undos(undos);
            }

            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a Poison defender's hit back poisons the attacker
            // that survives it, at any range (polytopia-sim's `perform_attack`); no hit back (a Stiff defender such as
            // the Moth, or one out of range), no poison. Before, any contact attack on a Poison unit poisoned.
            if def_skills.contains(&SkillType::Poison) {
                undos.push(crate::actions::try_add_effect(
                    state,
                    attacker_owner,
                    attacker_idx,
                    UnitEffect::Poison,
                ));
            }
        }

        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris; polytopia-sim's `freeze_unit`): a Freeze attacker
        // freezes the unit it hit if it survived, as a freeze-area action freezes a unit (Frozen, moved and attacked,
        // thawing at the end of its owner's turn). Before, it only added Frozen, and the defender hit back.
        if atk_skills.contains(&SkillType::Freeze) {
            undos.push(crate::actions::freeze::freeze_unit(state, attacker_owner, def_coords));
        }
    }

    // Rules v123 (Polytopia-Bot plan 11, row U6): after a kill, Persist leaves the unit able to attack only when it
    // has another target from where it now stands (T3's `military::attack`).
    let persist_target = defender_health_after <= 0.0
        && !attacker_lost
        && state
            .tribes
            .get(&attacker_owner)
            .and_then(|t| t.units.get(attacker_idx))
            .is_some_and(|u| has_skill(u.unit_type, SkillType::Persist) && persist_has_target(state, u));

    // End attacker's turn (unless Persist allows chain attacks or DoubleAttack allows second attack)
    if let Some(tribe) = state.tribes.get_mut(&attacker_owner).filter(|_| !attacker_lost) {
        if let Some(unit) = tribe.units.get_mut(attacker_idx) {
            let old_attacked = unit.attacked;
            let old_moved = unit.moved;
            let old_attacks_performed = unit.attacks_performed;

            let killed_defender = defender_health_after <= 0.0;
            // A transport cannot inherit a passenger's Persist on embark or disembark.
            let has_persist = atk_skills.contains(&SkillType::Persist)
                && crate::settings::units::has_skill(unit.unit_type, SkillType::Persist);
            let has_double_attack = crate::functions::has_skill(unit, SkillType::DoubleAttack);

            // Increment attack counter for DoubleAttack tracking
            unit.attacks_performed += 1;

            if killed_defender && has_persist {
                // A kill advance uses the push path, which exhausts the unit from v115 onward.
                unit.attacked = !persist_target;
            } else {
                // DoubleAttack allows 2 attacks, so only set attacked=true after 2nd attack
                if has_double_attack && unit.attacks_performed < 2 {
                    // Don't set attacked yet, allow second attack
                } else {
                    unit.attacked = true;
                }
            }

            // Escape allows moving after attacking
            // Prohibited for Skate units on land
            let on_ice = state
                .tiles
                .get(&unit.coords.idx)
                .map_or(false, |t| t.is_frozen());
            let can_escape = crate::functions::has_skill(unit, SkillType::Escape)
                && (!crate::functions::has_skill(unit, SkillType::Skate) || on_ice);

            if can_escape {
                // Escape: allow moving after attack — reset moved even if step_unit set it
                unit.moved = false;
            } else {
                unit.moved = true;
            }

            // Rules v123 (Polytopia-Bot plan 11, phase 4, found by the rules gate with peace offers on): an advance that
            // embarked or disembarked the attacker (its type changed), or took a Skate unit off the ice, ends its turn:
            // the game's embark or disembark action runs after the attack's own marks (T3's `military::attack`).
            let skated_off = advanced && has_skill(atk_type, SkillType::Skate) && !on_ice;
            if advanced && (unit.unit_type != atk_type || skated_off) {
                unit.moved = true;
                unit.attacked = true;
            }

            undos.push(Box::new(move |s| {
                if let Some(tribe) = s.tribes.get_mut(&attacker_owner) {
                    if let Some(u) = tribe.units.get_mut(attacker_idx) {
                        u.attacked = old_attacked;
                        u.moved = old_moved;
                        u.attacks_performed = old_attacks_performed;
                    }
                }
            }));
        }
    }
    Box::new(move |s| {
        for undo in undos.into_iter().rev() {
            undo(s);
        }
    })
}

/// Rules v123 (Polytopia-Bot plan 11, row U6): whether a Persist unit that has just killed has another target from
/// its tile. When its range is within its sight (1, or 2 for a Scout), every other player's unit in range counts,
/// hidden or on an unexplored tile, except a protected player's (row D5); otherwise only the units it could attack (T3's
/// `military::attack`, the game's attack options with hidden units included).
fn persist_has_target(state: &GameState, unit: &UnitState) -> bool {
    let range = get_unit_setting(unit.unit_type).range;
    let sight = 1 + has_skill(unit.unit_type, SkillType::Scout) as i32;
    let owner = unit.owner;
    get_adjacent_indices(state, unit.coords.idx, range)
        .into_iter()
        .any(|t| {
            let Some(tile) = state.tiles.get(&t) else {
                return false;
            };
            let Some(other) = tile._unit_owner_id.filter(|&o| o != 0 && o != owner) else {
                return false;
            };
            // Rules v123 (Polytopia-Bot plan 11, row D5): a player in the cool-down after a broken peace is no target.
            if crate::functions::is_protected(state, owner, other) {
                return false;
            }
            range <= sight
                || ((!state.settings._fow || tile.explorers.contains(&owner))
                    && get_true_unit_at(state, t)
                        .is_some_and(|u| !u.effects.contains(&UnitEffect::Invisible)))
        })
}

/// Rules v123 (Polytopia-Bot plan 11, phase 3, found by the rules gate): whether a unit that has killed its target
/// may advance onto the target's tile, by the unit's allowed terrain (T3's `military::attack`, "get battle results"):
/// a flyer anywhere; a boat onto a bridge, water, ocean with Sailing (or Algae), and land (a mountain with Climbing;
/// a water-only unit only onto Flooded land or a village); a land unit onto field, forest and ice, a mountain with
/// Climbing, and water or ocean only by a bridge, Algae, or its owner's own port when it can enter that water (Fishing
/// for water, Sailing for ocean) and can embark. The gate found Polyfish letting a boat advance onto ocean without
/// Sailing (three cases); the other terms follow T3's code and were not seen to differ.
///
/// Rules v123 (plan 11 amendment 3, Cymanti): the caller judges this before the kill and checks the tile is then free,
/// as polytopia-sim decides the advance in its battle query, so the Algae of a poisoned victim's spores opens no water.
fn can_advance_onto(state: &GameState, unit: &UnitState, idx: i32) -> bool {
    let Some(tile) = state.tiles.get(&idx) else {
        return false;
    };
    let settings = get_unit_setting(unit.unit_type);
    if settings.skills.contains(&SkillType::Fly) {
        return true;
    }
    let Some(tribe) = state.tribes.get(&unit.owner) else {
        return false;
    };
    let unlocked = |terrain: TerrainType| {
        tribe.tech_vanilla.iter().any(|t| {
            crate::settings::technology::technology_setting(t.tech_type).unlocks_terrain == Some(terrain)
        })
    };
    let structure = get_structure_type_at(state, idx);
    let bridge = structure == Some(StructureType::Bridge);
    if settings.skills.contains(&SkillType::Float) {
        return bridge
            || match tile.terrain_type {
                TerrainType::Water => true,
                TerrainType::Ocean => unlocked(TerrainType::Ocean) || tile.is_algae(),
                _ if settings.skills.contains(&SkillType::Water) => {
                    tile.is_flooded() || structure == Some(StructureType::Village)
                }
                TerrainType::Mountain => unlocked(TerrainType::Mountain),
                _ => true,
            };
    }
    match tile.terrain_type {
        TerrainType::Mountain => unlocked(TerrainType::Mountain),
        TerrainType::Water | TerrainType::Ocean => {
            bridge
                || tile.is_algae()
                || (unlocked(tile.terrain_type)
                    && structure == Some(StructureType::Port)
                    && tile.owner == unit.owner
                    && tribe.tribe_type != TribeType::Cymanti)
        }
        _ => true,
    }
}

/// Heal a unit
pub fn heal_unit(
    state: &mut GameState,
    unit_owner: PlayerId,
    unit_idx: usize,
    amount: f32,
) -> UndoCallback {
    let (old_health, old_poisoned) = {
        state
            .tribes
            .get(&unit_owner)
            .and_then(|t| t.units.get(unit_idx))
            .map(|u| (u.health, u.effects.contains(&UnitEffect::Poison)))
            .unwrap_or((0.0, false))
    };

    if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
        if let Some(unit) = tribe.units.get_mut(unit_idx) {
            if unit.effects.contains(&UnitEffect::Poison) {
                // If poisoned, healing only removes poison and gives no health back
                unit.effects.remove(&UnitEffect::Poison);
            } else {
                let max_hp = get_unit_max_health(unit);
                unit.health = (unit.health + amount).min(max_hp);
            }
        }
    }

    Box::new(move |s| {
        if let Some(tribe) = s.tribes.get_mut(&unit_owner) {
            if let Some(unit) = tribe.units.get_mut(unit_idx) {
                unit.health = old_health;
                if old_poisoned {
                    unit.effects.insert(UnitEffect::Poison);
                } else {
                    unit.effects.remove(&UnitEffect::Poison);
                }
            }
        }
    })
}

// Helper functions

// /// Check if there are enemies in range from a tile
// fn has_enemies_in_range(state: &GameState, owner: PlayerId, from_idx: i32, range: i32) -> bool {
//     let adjacent = get_adjacent_indices(state, from_idx, range);
//     for idx in adjacent {
//         if let Some(_enemy) = get_enemy_at(state, idx, owner) {
//             return true;
//         }
//     }
//     false
// }

/// Spores grow on a tile (a poisoned unit's death, an explosion). Rules v123 (Polytopia-Bot plan 11 amendment 3,
/// Cymanti): polytopia-sim's `spawn_spore_resource`: a water or ocean tile first gets Algae (its build), then the tile's
/// resource becomes Spores whatever stands there. Before, a tile with a building got nothing and water only Algae.
pub fn spawn_spores(state: &mut GameState, idx: i32) -> UndoCallback {
    let mut undos: Vec<UndoCallback> = Vec::new();
    let water = state
        .tiles
        .get(&idx)
        .is_some_and(|t| matches!(t.terrain_type, TerrainType::Water | TerrainType::Ocean));
    if water
        && let Some(tile) = state.tiles.get_mut(&idx)
        && tile.effects.insert(TileEffect::Algae)
    {
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(t) = s.tiles.get_mut(&idx) {
                t.effects.remove(&TileEffect::Algae);
            }
        }));
        // The algae build adds an effect, so it re-runs the mover's routes and connections (algae is wetland).
        let mover = state.settings.current_player_turn_id;
        undos.push(crate::actions::connection::update_capital_connections(state, mover));
    }
    undos.push(crate::actions::resource::consume_resource(
        state,
        idx,
        Some(crate::types::ResourceType::Spores),
    ));
    crate::actions::chain_undos(undos)
}

/// Push a unit to a valid adjacent tile
pub fn push_unit(state: &mut GameState, tile_idx: i32) -> Result<crate::moves::MoveResult, String> {
    use crate::functions::{calculate_pushable_position, get_true_unit_at};
    use crate::moves::MoveResult;

    // Find unit to push
    let (unit_owner, unit_idx) = {
        let unit = match get_true_unit_at(state, tile_idx) {
            Some(u) => u,
            None => {
                return Ok(MoveResult {
                    undo: Box::new(|_| {}),
                    rewards: None,
                });
            }
        };

        let tribe = state.tribes.get(&unit.owner).ok_or("Tribe not found")?;
        let idx = tribe
            .units
            .iter()
            .position(|u| u.coords.idx == tile_idx)
            .ok_or("Unit idx not found")?;
        (unit.owner, idx)
    };

    // mlhcorapi fork (Polytopia-Bot plan 50): another player's hidden unit comes into view before it is pushed (T3's
    // engine and polybots-engine), unless the two are at peace.
    let mover = state.settings.current_player_turn_id;
    let undo_reveal = if state.settings.facing
        && unit_owner != mover
        && !crate::functions::is_at_peace(state, mover, unit_owner)
    {
        crate::actions::try_remove_effect(state, unit_owner, unit_idx, UnitEffect::Invisible)
    } else {
        Box::new(|_: &mut GameState| {}) as UndoCallback
    };

    let unit = get_true_unit_at(state, tile_idx).unwrap();
    let old_moved = unit.moved;
    let old_attacked = unit.attacked;

    // Calculate destination
    let moved_to = calculate_pushable_position(state, unit);

    let undo_push: UndoCallback;
    let rewards = None;

    if let Some(dest_idx) = moved_to {
        if get_true_unit_at(state, dest_idx).is_some() {
            return Err("Push target occupied".to_string());
        }

        // Push is a forced step
        let undo = step_unit_as(state, unit_owner, unit_idx, dest_idx, true, true);
        undo_push = undo;
    } else {
        // If no valid position, unit dies (is squashed). With the facings kept it is no casualty of its player
        // (Polytopia-Bot plan 50; polytopia-sim and polybots-engine).
        let casualty = !state.settings.facing;
        undo_push = remove_unit_counted(state, unit_owner, unit_idx, None, None, casualty);
    }

    // log the move
    if state.settings._verbose {
        println!(
            "🐛 Pushed unit {} from {} to {}",
            unit_owner,
            tile_idx,
            moved_to.unwrap_or(-1)
        );
    }

    // Restore unit state on undo
    let final_undo = Box::new(move |s: &mut GameState| {
        undo_push(s);
        if let Some(tribe) = s.tribes.get_mut(&unit_owner) {
            if let Some(unit) = tribe.units.get_mut(unit_idx) {
                unit.moved = old_moved;
                unit.attacked = old_attacked;
            }
        }
        undo_reveal(s);
    });

    Ok(MoveResult {
        undo: final_undo,
        rewards,
    })
}

/// Internal helper to spawn a unit into the state.
/// This handles UnitState initialization, tribe unit list, score, and tile owner tracking.
pub fn spawn_unit(
    state: &mut GameState,
    owner: PlayerId,
    unit_type: UnitType,
    tile_idx: i32,
    force_independent: bool,
) -> UndoCallback {
    let settings = get_unit_setting(unit_type);
    let independent = force_independent || settings.skills.contains(&SkillType::Independent);
    let map_size = state.settings.size;

    let new_unit = UnitState {
        owner,
        unit_type,
        health: settings.health,
        prev_coords: Coords::invalid(),
        direction: crate::actions::facing::of_new_unit(state, tile_idx),
        flipped: false,
        veteran: false,
        kills: 0,
        created_turn: state.settings.turn,
        home_coords: if independent {
            None
        } else {
            Some(Coords::from_index(tile_idx, map_size))
        },
        coords: Coords::from_index(tile_idx, map_size),
        moved: true,
        attacked: true,
        stepped: false,
        effects: Default::default(),
        passenger_type: None,
        converted: false,
        attacks_performed: 0,
        parent_unit_idx: None,
        child_unit_idx: None,
        last_attack_coords: None,
    };

    let old_unit_owner: Option<PlayerId> =
        state.tiles.get(&tile_idx).and_then(|t| t._unit_owner_id);
    let mut undos: Vec<UndoCallback> = Vec::new();

    // 1. Add to tribe units and update score
    if let Some(tribe) = state.tribes.get_mut(&owner) {
        tribe.units.push(new_unit);
        let score_gain = 5 * settings.cost;
        tribe.score += score_gain;

        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(t) = s.tribes.get_mut(&owner) {
                t.score -= score_gain;
                t.units.pop();
            }
        }) as UndoCallback);
    }

    // 2. Set tile owner
    if let Some(tile) = state.tiles.get_mut(&tile_idx) {
        tile._unit_owner_id = Some(owner);
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(t) = s.tiles.get_mut(&tile_idx) {
                t._unit_owner_id = old_unit_owner;
            }
        }) as UndoCallback);
    }

    // 3. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `spawn_unit` checks the tile for poison
    // as a step does, so a unit placed on a Fungi or a Clathrus (an infiltration's Daggers) starts poisoned.
    if steps_onto_poison(state, owner, unit_type, tile_idx) {
        if let Some(new_idx) = state.tribes.get(&owner).and_then(|t| t.units.len().checked_sub(1)) {
            undos.push(poison_unit(state, owner, new_idx));
        }
    }

    // 4. Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a new unit with Tentacles holds the tiles around it
    // (polytopia-sim's `spawn_unit`).
    if crate::actions::tentacles::has_tentacles(unit_type) {
        undos.push(crate::actions::tentacles::update_tentacles(state));
    }

    crate::actions::chain_undos(undos)
}

/// Summon a unit at a specific tile
pub fn summon_unit(
    state: &mut GameState,
    unit_type: UnitType,
    spawn_tile_idx: i32,
    costs: bool,
    force_independent: bool,
) -> Result<crate::moves::MoveResult, String> {
    use crate::actions::discovery::discover_tiles;
    use crate::actions::spend_stars;
    use crate::moves::MoveResult;

    let pov_id = state.settings.current_player_turn_id;
    let settings = get_unit_setting(unit_type);

    // Push occupied unit away if any
    let push_result = push_unit(state, spawn_tile_idx)?;
    let mut undos = Vec::new();

    undos.push(push_result.undo);

    // Spend stars
    if costs {
        undos.push(spend_stars(state, settings.cost));
    }

    // Spawn unit
    undos.push(spawn_unit(
        state,
        pov_id,
        unit_type,
        spawn_tile_idx,
        force_independent,
    ));

    // Trained units start exhausted
    if let Some(tribe) = state.tribes.get_mut(&pov_id) {
        if let Some(unit) = tribe.units.last_mut() {
            unit.moved = true;
            unit.attacked = true;
        }
    }

    // Discover tiles around unit
    let unit_copy = state
        .tribes
        .get(&pov_id)
        .and_then(|t| t.units.last())
        .cloned();
    let discover_undo = discover_tiles(state, pov_id, unit_copy.as_ref(), None);
    undos.push(discover_undo);

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): a trained unit freezes nothing (polytopia-sim's
    // `do_train`); only a move does. Before, a trained Mooni or Gaami froze the square round its city.

    Ok(MoveResult {
        undo: crate::actions::chain_undos(undos),
        rewards: None,
    })
}

/// End a unit's turn (mark as moved/attacked)
pub fn end_unit_turn(state: &mut GameState, unit_owner: PlayerId, unit_idx: usize) -> UndoCallback {
    crate::actions::end_unit_turn(state, unit_owner, unit_idx)
}

/// Spawn a unit at a city (e.g. for rewards)
pub fn spawn_unit_at_city(
    state: &mut GameState,
    city_tile_idx: i32,
    unit_type: UnitType,
) -> UndoCallback {
    match summon_unit(state, unit_type, city_tile_idx, false, false) {
        Ok(result) => result.undo,
        Err(_) => Box::new(|_| {}),
    }
}

/// Deal raw damage to a unit (without an attacker unit)
pub fn deal_damage(
    state: &mut GameState,
    owner: PlayerId,
    unit_idx: usize,
    damage: f32,
    killer_owner: Option<PlayerId>,
) -> UndoCallback {
    let mut undos = Vec::new();

    if let Some(tribe) = state.tribes.get_mut(&owner) {
        if let Some(unit) = tribe.units.get_mut(unit_idx) {
            let old_hp = unit.health;
            unit.health -= damage;

            undos.push(Box::new(move |s: &mut GameState| {
                if let Some(t) = s.tribes.get_mut(&owner) {
                    if let Some(u) = t.units.get_mut(unit_idx) {
                        u.health = old_hp;
                    }
                }
            }) as UndoCallback);

            if unit.health <= 0.0 {
                undos.push(remove_unit(state, owner, unit_idx, killer_owner, None));
            }
        }
    }

    crate::actions::chain_undos(undos)
}

/// Rules v123 (Polytopia-Bot plan 11, row C3): the tiles an infiltration spawns on, best first (T3's
/// `infiltration::spawn_order`, the game's "infiltration reward action"). A tile qualifies if the target city rules it,
/// no unit stands on it, the infiltrator's owner has explored it and could stand there (a mountain with Climbing; water
/// with Fishing or ocean with Sailing, or a bridge). Its priority: +2 for the city tile, -0.1 for water, +0.5 for a
/// resource the owner sees, +1 for a defence bonus, plus the game's hash of (x, y, turn) times 0.1 to break ties.
pub fn infiltration_spawn_order(state: &GameState, owner: PlayerId, city_idx: i32) -> Vec<i32> {
    use crate::settings::technology::has_technology;
    let size = state.settings.size;
    let Some(city_owner) = crate::functions::get_city_at(state, city_idx).map(|c| c.owner) else {
        return Vec::new();
    };
    let tribe = &state.tribes[&owner];
    let has = |t: TechnologyType| has_technology(&tribe.tech_vanilla, t);
    let seed = state.initial_seed as u32;
    let mut keyed: Vec<(f32, i32)> = Vec::new();
    for i in 0..size * size {
        let Some(tile) = state.tiles.get(&i) else {
            continue;
        };
        let ruled = tile.owner == city_owner
            && (i == city_idx
                || tile
                    .ruling_city_coords
                    .as_ref()
                    .is_some_and(|c| c.idx == city_idx));
        let terrain = tile.terrain_type;
        let water = matches!(terrain, TerrainType::Water | TerrainType::Ocean);
        let structure = crate::functions::get_structure_type_at(state, i);
        let bridge = structure == Some(StructureType::Bridge);
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): Aqua Base unlocks water and Marine Life ocean.
        let standable = (terrain != TerrainType::Mountain || has(TechnologyType::Climbing))
            && (bridge
                || ((terrain != TerrainType::Water
                    || has(TechnologyType::Fishing)
                    || has(TechnologyType::AquaBase))
                    && (terrain != TerrainType::Ocean
                        || has(TechnologyType::Sailing)
                        || has(TechnologyType::MarineLife))));
        let explored = !state.settings._fow || tile.explorers.contains(&owner);
        if !ruled || get_true_unit_at(state, i).is_some() || !standable || !explored {
            continue;
        }
        let defense = (terrain == TerrainType::Mountain && has(TechnologyType::Climbing))
            || (terrain == TerrainType::Forest && has(TechnologyType::Archery))
            || (water && has(TechnologyType::Aquatism));
        let known_resource = structure.is_none()
            && state
                .resources
                .get(&i)
                .and_then(|r| r.as_ref())
                .is_some_and(|r| {
                    crate::functions::is_resource_visible_to_tribe(
                        state,
                        r.resource_type,
                        owner,
                        Some(i),
                    )
                });
        let words = [i % size, i / size, state.settings.turn];
        let noise = crate::hash::get_hash(seed, &[crate::hash::get_hash(seed, &words) as i32])
            as f32
            * 0.1f32
            / 4294967296.0f32;
        let city = crate::functions::get_city_at(state, i).is_some();
        let priority = noise + city as i32 as f32 * 2.0 - water as i32 as f32 * 0.1
            + known_resource as i32 as f32 * 0.5
            + defense as i32 as f32;
        keyed.push((-priority, i));
    }
    keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, i)| i).collect()
}

/// Infiltrate a city with a Cloak or Dinghy. Rules v123 (Polytopia-Bot plan 11, row C3), T3's
/// `infiltration::execute`: the infiltrator is used up (not a casualty: Polytopia-Bot plan 11 amendment 3, row K6, the
/// owner's ruling of 2026-12-21, after polytopia-sim; T3 counts one); the city's unit, if any, is hit as by a Dagger
/// (no hit back; a kill counts for the infiltrator's owner, no unit gets it); the owner gains the city's own production
/// (+1 for its owner's capital); the city riots; and as many Daggers as its level (at most 5) spawn, without a home, on
/// [`infiltration_spawn_order`]'s tiles, a Pirate on water that is not a bridge.
pub fn infiltrate_city(
    state: &mut GameState,
    unit_owner: PlayerId,
    unit_idx: usize,
    target_city_idx: i32,
) -> UndoCallback {
    let mut undos: Vec<UndoCallback> = Vec::new();
    let Some((city_owner, production, level)) =
        crate::functions::get_city_at(state, target_city_idx)
            .map(|c| (c.owner, c.production, c.level))
    else {
        return Box::new(|_| {});
    };
    let capital = state
        .tiles
        .get(&target_city_idx)
        .is_some_and(|t| t.capital_of == city_owner);
    let innate = (production + capital as i32).max(0);
    let count = level.clamp(0, 5) as usize;

    // 1. The infiltrator is used up.
    undos.push(remove_unit_counted(state, unit_owner, unit_idx, None, None, false));

    // 2. The city's unit takes a Dagger's attack.
    let defender = state.tribes.iter().find_map(|(&o, t)| {
        t.units
            .iter()
            .position(|u| u.coords.idx == target_city_idx)
            .map(|i| (o, i))
    });
    if let Some((def_owner, def_idx)) = defender.filter(|&(o, _)| o > 0 && o != unit_owner) {
        let dagger = get_unit_setting(UnitType::Dagger);
        let damage = {
            let unit = &state.tribes[&def_owner].units[def_idx];
            calculate_combat(
                dagger.attack,
                dagger.health,
                dagger.health,
                get_unit_defense(unit),
                unit.health,
                get_unit_max_health(unit),
                get_defense_bonus(state, unit),
            )
            .attack_damage
        };
        let unit = &mut state.tribes.get_mut(&def_owner).unwrap().units[def_idx];
        let old_health = unit.health;
        unit.health -= damage;
        let dead = unit.health <= 0.0;
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(u) = s
                .tribes
                .get_mut(&def_owner)
                .and_then(|t| t.units.get_mut(def_idx))
            {
                u.health = old_health;
            }
        }));
        for effect in [UnitEffect::Bubble, UnitEffect::Swift] {
            undos.push(crate::actions::try_remove_effect(
                state, def_owner, def_idx, effect,
            ));
        }
        // mlhcorapi fork (Polytopia-Bot plan 50): this attack has no origin, tile (-1, -1), and the unit turns to it.
        if state.settings.facing {
            let size = state.settings.size;
            let to_nowhere =
                crate::actions::facing::of_vector(-1 - target_city_idx % size, -1 - target_city_idx / size);
            undos.push(crate::actions::facing::turn(state, def_owner, def_idx, to_nowhere));
        }
        if dead {
            undos.push(remove_unit(state, def_owner, def_idx, None, None));
            if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
                tribe.kills += 1;
                undos.push(Box::new(move |s: &mut GameState| {
                    if let Some(t) = s.tribes.get_mut(&unit_owner) {
                        t.kills -= 1;
                    }
                }));
            }
        }
    }

    // 3. The city's production, and the riot.
    if innate > 0 {
        undos.push(crate::actions::gain_stars(state, innate));
    }
    if let Some(city) = state
        .tribes
        .get_mut(&city_owner)
        .and_then(|t| t.cities.iter_mut().find(|c| c.idx == target_city_idx))
    {
        let old_riot = city.riot;
        city.riot = true;
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(c) = s
                .tribes
                .get_mut(&city_owner)
                .and_then(|t| t.cities.iter_mut().find(|c| c.idx == target_city_idx))
            {
                c.riot = old_riot;
            }
        }));
    }

    // 4. The Daggers. Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): the tribe's own Dagger (Aquarion's
    // Mermaid Dagger), which a water tile takes aboard a Pirate only if it cannot swim (polytopia-sim's infiltration).
    let order = infiltration_spawn_order(state, unit_owner, target_city_idx);
    let tribe_type = state.tribes.get(&unit_owner).map(|t| t.tribe_type).unwrap_or_default();
    let land = crate::settings::technology::tribe_unit(UnitType::Dagger, tribe_type);
    for &at in order.iter().take(count) {
        let on_water = state.tiles.get(&at).is_some_and(|t| t.is_water_terrain())
            && crate::functions::get_structure_type_at(state, at) != Some(StructureType::Bridge);
        let kind = if on_water && !has_skill(land, SkillType::Float) {
            UnitType::Pirate
        } else {
            land
        };
        if let Ok(res) = summon_unit(state, kind, at, false, true) {
            undos.push(res.undo);
            if state.settings.facing {
                let to_city = crate::actions::facing::between(state.settings.size, at, target_city_idx);
                undos.push(crate::actions::facing::turn_at(state, at, to_city));
            }
        }
    }

    crate::actions::chain_undos(undos)
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): whether a unit of `owner` and type `unit_type` that steps
/// onto `tile_idx` is poisoned there (polytopia-sim's `check_step_on_poison`): the tile holds a Fungi or a Clathrus, the
/// unit's tribe does not resist poison (Cymanti does) and the unit cannot fly.
pub fn steps_onto_poison(state: &GameState, owner: PlayerId, unit_type: UnitType, tile_idx: i32) -> bool {
    matches!(
        get_structure_type_at(state, tile_idx),
        Some(StructureType::Fungi | StructureType::Clathrus)
    ) && state.tribes.get(&owner).is_some_and(|t| t.tribe_type != crate::types::TribeType::Cymanti)
        && !has_skill(unit_type, SkillType::Fly)
}

fn direction_of(state: &GameState, from: i32, to: i32) -> i32 {
    crate::actions::facing::between(state.settings.size, from, to)
}

use crate::actions::facing::DIRECTIONS;

/// The tiles of a unit's tail, its own first (unit index, tile).
fn chain_tiles(state: &GameState, owner: PlayerId, head: usize) -> Vec<(usize, i32)> {
    let mut out = Vec::new();
    let mut next = Some(head);
    while let Some(i) = next {
        let Some(u) = state.tribes.get(&owner).and_then(|t| t.units.get(i)) else { break };
        if out.iter().any(|&(j, _)| j == i) {
            break;
        }
        out.push((i, u.coords.idx));
        next = u.child_unit_idx;
    }
    out
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `eat`, after an Eat unit's kill (and its
/// advance). A new Segment (no home, used up) joins the end of the tail, on the first free tile round the last unit
/// that a Segment could stand on, searched from behind that unit's facing outwards; none fits, none grows. Polyfish
/// does not keep facings, so the facing is the one this attack gave (`before`: the chain's tiles before the advance).
fn eat(state: &mut GameState, owner: PlayerId, head: usize, origin: i32, target: i32, before: &[(usize, i32)]) -> UndoCallback {
    let chain = chain_tiles(state, owner, head);
    let Some(&(tail, tail_tile)) = chain.last() else {
        return Box::new(|_| {});
    };
    let facing = if state.settings.facing {
        state.tribes[&owner].units[tail].direction
    } else if tail == head {
        direction_of(state, origin, target)
    } else {
        match before.iter().find(|&&(i, _)| i == tail) {
            Some(&(_, old)) if old != tail_tile => direction_of(state, old, tail_tile),
            _ => state.tribes[&owner].units[tail].direction,
        }
    };
    let size = state.settings.size;
    let base = (facing + 4) % 8;
    for k in 1..=8i32 {
        let off = k / (if (k - 1) % 2 == 0 { 2 } else { -2 });
        let (dx, dy) = DIRECTIONS[(base + off).rem_euclid(8) as usize];
        let (x, y) = (tail_tile % size + dx, tail_tile / size + dy);
        if x < 0 || y < 0 || x >= size || y >= size {
            continue;
        }
        let at = y * size + x;
        if get_true_unit_at(state, at).is_some() || !crate::moves::segment_may_stand(state, owner, tail_tile, at) {
            continue;
        }
        let mut undos = vec![spawn_unit(state, owner, UnitType::Segment, at, true)];
        let tribe = state.tribes.get_mut(&owner).unwrap();
        let new_idx = tribe.units.len() - 1;
        tribe.units[new_idx].parent_unit_idx = Some(tail);
        tribe.units[tail].child_unit_idx = Some(new_idx);
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(u) = s.tribes.get_mut(&owner).and_then(|t| t.units.get_mut(tail)) {
                u.child_unit_idx = None;
            }
        }));
        let segment = state.tribes[&owner].units[new_idx].clone();
        undos.push(crate::actions::discovery::discover_tiles(state, owner, Some(&segment), None));
        return crate::actions::chain_undos(undos);
    }
    Box::new(|_| {})
}

/// Poison a unit
pub fn poison_unit(state: &mut GameState, unit_owner: PlayerId, unit_idx: usize) -> UndoCallback {
    let old_has_poison = if let Some(tribe) = state.tribes.get(&unit_owner) {
        if let Some(unit) = tribe.units.get(unit_idx) {
            unit.effects.contains(&crate::types::UnitEffect::Poison)
        } else {
            return Box::new(|_| {});
        }
    } else {
        return Box::new(|_| {});
    };

    if old_has_poison {
        return Box::new(|_| {});
    }

    if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
        if let Some(unit) = tribe.units.get_mut(unit_idx) {
            unit.effects.insert(crate::types::UnitEffect::Poison);
        }
    }

    Box::new(move |s| {
        if let Some(tribe) = s.tribes.get_mut(&unit_owner) {
            if let Some(unit) = tribe.units.get_mut(unit_idx) {
                unit.effects.remove(&crate::types::UnitEffect::Poison);
            }
        }
    })
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `boost_options`. The neighbours (not the
/// centre) holding a unit of `owner` that is not Boosted, not Swift and has no leader (is not a tail segment).
pub fn boost_options(state: &GameState, owner: PlayerId, unit_idx: i32) -> Vec<i32> {
    crate::functions::get_adjacent_indices(state, unit_idx, 1)
        .into_iter()
        .filter(|&adj| {
            crate::functions::get_true_unit_at(state, adj).is_some_and(|u| {
                u.owner == owner
                    && !u.effects.contains(&crate::types::UnitEffect::Boosted)
                    && !u.effects.contains(&crate::types::UnitEffect::Swift)
                    && u.parent_unit_idx.is_none()
            })
        })
        .collect()
}

/// Swarm's boost. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `boost_others` from version
/// 115: every boost option gets Swift (one more movement until it is attacked), no longer Boosted (which also adds
/// attack).
pub fn boost_unit(state: &mut GameState, unit_idx: i32) -> UndoCallback {
    let unit_owner = match state.tiles.get(&unit_idx).and_then(|t| t._unit_owner_id) {
        Some(owner) if owner != 0 => owner,
        _ => return Box::new(|_| {}),
    };
    let mut undos: Vec<UndoCallback> = Vec::new();
    for adj_idx in boost_options(state, unit_owner, unit_idx) {
        let Some(tribe) = state.tribes.get_mut(&unit_owner) else {
            continue;
        };
        let Some(idx) = tribe.units.iter().position(|u| u.coords.idx == adj_idx) else {
            continue;
        };
        if tribe.units[idx].effects.insert(crate::types::UnitEffect::Swift) {
            undos.push(Box::new(move |s| {
                if let Some(t) = s.tribes.get_mut(&unit_owner) {
                    if let Some(u) = t.units.get_mut(idx) {
                        u.effects.remove(&crate::types::UnitEffect::Swift);
                    }
                }
            }));
        }
    }
    crate::actions::chain_undos(undos)
}

pub fn convert_unit(
    state: &mut GameState,
    converter_idx: i32,
    target_idx: i32,
) -> Result<UndoCallback, String> {
    // 1. Validate
    let converter_owner = state
        .tiles
        .get(&converter_idx)
        .and_then(|t| t._unit_owner_id)
        .ok_or("No converter")?;
    let target_owner = state
        .tiles
        .get(&target_idx)
        .and_then(|t| t._unit_owner_id)
        .ok_or("No target")?;

    // Rules v123 (Polytopia-Bot plan 11, row U8): the converted unit's new home is the converter's current capital
    // (its capital while it owns it, else its first city in tile order), or none for an Independent unit or a player
    // with no city (T3's `military::convert_action`, `structures::current_capital`).
    let target_type = state.tribes[&target_owner]
        .units
        .iter()
        .find(|u| u.coords.idx == target_idx)
        .map(|u| u.unit_type)
        .ok_or("Target unit not found")?;
    let new_home = if has_skill(target_type, SkillType::Independent) {
        None
    } else {
        crate::functions::get_capital_city(state, converter_owner)
            .map(|c| c.idx)
            .or_else(|| state.tribes[&converter_owner].cities.iter().map(|c| c.idx).min())
            .map(|idx| Coords::from_index(idx, state.settings.size))
    };
    let rituals = crate::settings::technology::has_technology(
        &state.tribes[&converter_owner].tech_vanilla,
        TechnologyType::Rituals,
    );

    // 2. Perform conversion (change owner)
    // Find unit in old tribe
    let (mut unit, old_idx) = {
        let tribe = state
            .tribes
            .get_mut(&target_owner)
            .ok_or("Target tribe not found")?;
        let idx = tribe
            .units
            .iter()
            .position(|u| u.coords.idx == target_idx)
            .ok_or("Target unit not found")?;
        let unit = tribe.units.remove(idx); // Take it out

        // PATCH: All subsequent units in the OLD tribe's vector have shifted!
        for u in &mut tribe.units {
            if let Some(p_idx) = u.parent_unit_idx {
                if p_idx == idx {
                    u.parent_unit_idx = None;
                } else if p_idx > idx {
                    u.parent_unit_idx = Some(p_idx - 1);
                }
            }
            if let Some(c_idx) = u.child_unit_idx {
                if c_idx == idx {
                    u.child_unit_idx = None;
                } else if c_idx > idx {
                    u.child_unit_idx = Some(c_idx - 1);
                }
            }
        }

        (unit, idx)
    };

    // Capture ORIGINAL state for undo
    let original_unit = unit.clone();

    // Insert into new tribe
    let new_idx = {
        let tribe = state
            .tribes
            .get_mut(&converter_owner)
            .ok_or("Converter tribe not found")?;
        // Update unit owner field
        unit.owner = converter_owner;
        unit.converted = true; // Mark as converted
        unit.attacked = true;
        unit.stepped = false;
        unit.moved = true;
        unit.home_coords = new_home;
        // Rules v123 (row U8): the unit keeps its health, veteran status and effects, except Bubble and Swift.
        unit.effects.remove(&UnitEffect::Bubble);
        unit.effects.remove(&UnitEffect::Swift);
        if rituals {
            // The Cymanti conversion task counts conversions only once Rituals is researched (T3).
            tribe.conversions += 1;
        }

        tribe.units.push(unit); // Move the modified unit
        tribe.units.len() - 1
    };

    // 3. Update scores
    // Old tribe loses points (5 * cumulative cost of unit + passenger)
    let cost = get_unit_setting(original_unit.unit_type).cost
        + original_unit
            .passenger_type
            .map(|p| get_unit_setting(p).cost)
            .unwrap_or(0);
    let score_loss = 5 * cost;

    if let Some(old_tribe) = state.tribes.get_mut(&target_owner) {
        old_tribe.score -= score_loss;
    }
    // Rules v123 (row U8): the unit's full score moves to the converter (T3). Polyfish counted a converted unit as
    // worth nothing to its new owner.
    if let Some(new_tribe) = state.tribes.get_mut(&converter_owner) {
        new_tribe.score += score_loss;
    }

    // Update tile owner
    if let Some(tile) = state.tiles.get_mut(&target_idx) {
        tile._unit_owner_id = Some(converter_owner);
    }

    // Undo
    Ok(Box::new(move |s| {
        // Restore scores
        if let Some(old_tribe) = s.tribes.get_mut(&target_owner) {
            old_tribe.score += score_loss;
        }

        // 1. Remove from new tribe
        if let Some(tribe) = s.tribes.get_mut(&converter_owner) {
            tribe.score -= score_loss;
            if rituals {
                tribe.conversions -= 1;
            }
            if new_idx < tribe.units.len() {
                tribe.units.remove(new_idx);
            }
        }

        // 2. Add back to old tribe at the ORIGINAL index
        if let Some(tribe) = s.tribes.get_mut(&target_owner) {
            tribe.units.insert(old_idx, original_unit.clone());

            // PATCH: Re-patch everyone because the insert shifted them back!
            for (i, u) in tribe.units.iter_mut().enumerate() {
                if i == old_idx {
                    continue; // Skip the one we just restored
                }
                if let Some(p_idx) = u.parent_unit_idx {
                    if p_idx >= old_idx {
                        u.parent_unit_idx = Some(p_idx + 1);
                    }
                }
                if let Some(c_idx) = u.child_unit_idx {
                    if c_idx >= old_idx {
                        u.child_unit_idx = Some(c_idx + 1);
                    }
                }
            }
        }

        // 3. Restore tile
        if let Some(tile) = s.tiles.get_mut(&target_idx) {
            tile._unit_owner_id = Some(target_owner);
        }
    }))
}

/// Rules v123 (Polytopia-Bot plan 11, row U8): a Mind Bender's attack. The target changes sides (`convert_unit`), the
/// converter is exhausted, and the converter's owner explores around the converted unit: radius 2 on a mountain or
/// for a Scout, else 1 (T3's `military::convert`).
pub fn convert_by_attack(
    state: &mut GameState,
    converter_owner: PlayerId,
    converter_idx: usize,
    target_tile: i32,
) -> Result<UndoCallback, String> {
    let converter_tile = state.tribes[&converter_owner].units[converter_idx].coords.idx;
    let mut undos: Vec<UndoCallback> = Vec::new();
    // mlhcorapi fork (Polytopia-Bot plan 50): the conversion is an attack without damage, so the two turn to each other.
    if state.settings.facing {
        undos.push(crate::actions::facing::face_each_other(state, converter_tile, target_tile));
    }
    match convert_unit(state, converter_tile, target_tile) {
        Ok(undo) => undos.push(undo),
        Err(e) => {
            crate::actions::chain_undos(undos)(state);
            return Err(e);
        }
    }

    let converter = &mut state.tribes.get_mut(&converter_owner).unwrap().units[converter_idx];
    let (old_moved, old_attacked) = (converter.moved, converter.attacked);
    let had_double = converter.effects.remove(&UnitEffect::DoubleReady);
    converter.moved = true;
    converter.attacked = true;
    undos.push(Box::new(move |s: &mut GameState| {
        if let Some(u) = s.tribes.get_mut(&converter_owner).and_then(|t| t.units.get_mut(converter_idx)) {
            u.moved = old_moved;
            u.attacked = old_attacked;
            if had_double {
                u.effects.insert(UnitEffect::DoubleReady);
            }
        }
    }));

    let converted = state.tribes[&converter_owner]
        .units
        .iter()
        .find(|u| u.coords.idx == target_tile)
        .cloned();
    if let Some(unit) = converted {
        undos.push(crate::actions::discovery::discover_tiles(
            state,
            converter_owner,
            Some(&unit),
            None,
        ));
    }
    Ok(crate::actions::chain_undos(undos))
}

/// Disband a unit and partial refund
pub fn disband_unit(
    state: &mut GameState,
    unit_owner: i32,
    unit_idx: usize,
) -> Result<UndoCallback, String> {
    use crate::actions::{chain_undos, gain_stars};
    use crate::settings::get_unit_setting;

    let unit_type = if let Some(tribe) = state.tribes.get(&unit_owner) {
        if let Some(u) = tribe.units.get(unit_idx) {
            u.unit_type
        } else {
            return Err("Unit not found".to_string());
        }
    } else {
        return Err("Tribe not found".to_string());
    };

    // Rules v123 (Polytopia-Bot plan 11, row U10): half the full cost, rounded down: the unit's own cost plus the
    // cost of a unit on board. A Dinghy, Pirate or Juggernaut carries no separate unit, so a Dinghy pays back 4 and a
    // Pirate 1. The refund goes to the unit's owner (the player who disbands it, or a player losing their last city,
    // row U7). A disbanded unit is no casualty and drops no spores (T3's `military::disband_one`).
    let passenger = state.tribes[&unit_owner].units[unit_idx].passenger_type;
    let full = get_unit_setting(unit_type).cost + passenger.map(|p| get_unit_setting(p).cost).unwrap_or(0);
    let refund = full.div_euclid(2);

    let mut undos = Vec::new();
    let poisoned = state.tribes[&unit_owner].units[unit_idx]
        .effects
        .remove(&UnitEffect::Poison);
    if poisoned {
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(u) = s.tribes.get_mut(&unit_owner).and_then(|t| t.units.get_mut(unit_idx)) {
                u.effects.insert(UnitEffect::Poison);
            }
        }) as UndoCallback);
    }
    undos.push(remove_unit_counted(state, unit_owner, unit_idx, None, None, false));
    if refund > 0 {
        if unit_owner == state.settings.current_player_turn_id {
            undos.push(gain_stars(state, refund));
        } else if let Some(t) = state.tribes.get_mut(&unit_owner) {
            t.stars += refund;
            undos.push(Box::new(move |s: &mut GameState| {
                if let Some(t) = s.tribes.get_mut(&unit_owner) {
                    t.stars -= refund;
                }
            }));
        }
    }

    Ok(chain_undos(undos))
}

/// Upgrade a unit (e.g. Boat -> Ship)
pub fn upgrade_unit(
    state: &mut GameState,
    tile_idx: i32,
    target_type: crate::types::UnitType,
) -> Result<UndoCallback, String> {
    let cost = crate::settings::get_unit_setting(target_type).cost;
    upgrade_unit_paying(state, tile_idx, target_type, cost)
}

/// [`upgrade_unit`] at a given price: a unit that grows up is an upgrade that costs nothing (polytopia-sim's
/// `upgrade_unit` with cost 0). Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): the upgraded unit is a new
/// unit, made this turn, with no kills and no promotion, unless it carries a passenger (a boat's passenger keeps its
/// own); its damage carries over, as before.
pub fn upgrade_unit_paying(
    state: &mut GameState,
    tile_idx: i32,
    target_type: crate::types::UnitType,
    cost: i32,
) -> Result<UndoCallback, String> {
    use crate::actions::spend_stars;
    use crate::settings::get_unit_setting;

    let mut undos: Vec<UndoCallback> = Vec::new();

    // 1. Spend stars
    if cost > 0 {
        undos.push(spend_stars(state, cost));
    }

    // 2. Find and update unit
    let unit_owner = state
        .tiles
        .get(&tile_idx)
        .and_then(|t| t._unit_owner_id)
        .ok_or("No unit at tile")?;

    if unit_owner == 0 {
        return Err("No unit at tile".to_string());
    }

    let unit_idx = if let Some(tribe) = state.tribes.get(&unit_owner) {
        tribe
            .units
            .iter()
            .position(|u| u.coords.idx == tile_idx)
            .ok_or("Unit not found in tribe")?
    } else {
        return Err("Tribe not found".to_string());
    };

    let old_type = if let Some(tribe) = state.tribes.get(&unit_owner) {
        tribe.units[unit_idx].unit_type
    } else {
        return Err("Tribe not found".to_string());
    };

    // Update unit
    let old_health = if let Some(tribe) = state.tribes.get(&unit_owner) {
        tribe.units[unit_idx].health
    } else {
        return Err("Tribe not found".to_string());
    };

    let now = state.settings.turn;
    if let Some(tribe) = state.tribes.get_mut(&unit_owner) {
        if let Some(unit) = tribe.units.get_mut(unit_idx) {
            let old_max_hp = crate::functions::get_unit_max_health(unit);
            let damage = old_max_hp - unit.health;

            // Score adjustment
            let old_settings = get_unit_setting(old_type);
            let new_settings = get_unit_setting(target_type);
            let old_cost = old_settings.cost;
            let new_cost = new_settings.cost;
            let score_diff = 5 * (new_cost - old_cost);
            tribe.score += score_diff;

            unit.unit_type = target_type;

            let new_max_hp = crate::functions::get_unit_max_health(unit);
            unit.health = (new_max_hp - damage).max(1.0);

            // mlhcorapi fork (Polytopia-Bot plan 24, section 18.7): a ship that has only moved this turn keeps its attack for
            // what it becomes, if that has Dash (polytopia-sim's `upgrade_unit` copies both flags, and people's games show
            // it). One that carried a unit aboard this turn has none: `stepped` is not set by boarding.
            let (old_attacked, old_stepped) = (unit.attacked, unit.stepped);
            if old_stepped && has_skill(target_type, SkillType::Dash) {
                unit.attacked = false;
                unit.stepped = false;
            }

            let (old_created, old_kills, old_veteran) = (unit.created_turn, unit.kills, unit.veteran);
            if unit.passenger_type.is_none() {
                unit.created_turn = now;
                unit.kills = 0;
                unit.veteran = false;
            }

            // Undo closure data
            let score_to_restore = score_diff;

            undos.push(Box::new(move |s| {
                if let Some(t) = s.tribes.get_mut(&unit_owner) {
                    if let Some(u) = t.units.get_mut(unit_idx) {
                        u.unit_type = old_type;
                        u.health = old_health;
                        u.created_turn = old_created;
                        u.kills = old_kills;
                        u.veteran = old_veteran;
                        u.attacked = old_attacked;
                        u.stepped = old_stepped;
                        t.score -= score_to_restore;
                    }
                }
            }));
        }
    }

    // 3. Discover around the newly upgraded unit
    let new_discovery_undo = {
        let settings = get_unit_setting(target_type);
        let range = if settings.skills.contains(&crate::types::SkillType::Scout) {
            2
        } else {
            1
        };
        let mut adj = crate::functions::get_adjacent_indices(state, tile_idx, range);
        adj.push(tile_idx);
        crate::actions::discovery::discover_tiles(state, unit_owner, None, Some(adj))
    };
    undos.push(new_discovery_undo);

    Ok(crate::actions::chain_undos(undos))
}
