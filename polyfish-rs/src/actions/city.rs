//! City-related actions (population, territory)

use crate::{PlayerId, StructureType};
use crate::actions::discovery::discover_tiles;
use crate::actions::{UndoCallback, chain_undos};
use crate::coords::Coords;
use crate::functions::get_structure_type_at;
use crate::states::GameState;

/// Add population to a city
///
/// This handles:
/// - Adding population
/// - Leveling up if threshold reached
/// - Generating rewards (stubbed for now)
/// - Updating score
///
/// Rules v123 (Polytopia-Bot plan 11, row E5): the city may belong to any player (a connection lost by the player who
/// is not moving, for example), as in T3's `add_population_vector`; it levels up only on its owner's turn, otherwise
/// at its owner's next turn start ([`start_level_ups`]). Before, only the mover's cities changed.
pub fn add_population(state: &mut GameState, city_tile_idx: i32, amount: i32) -> UndoCallback {
    let mover = state.settings.current_player_turn_id;
    let Some(pov_id) = state
        .tribes
        .iter()
        .find(|(_, t)| t.cities.iter().any(|c| c.idx == city_tile_idx))
        .map(|(&id, _)| id)
    else {
        return Box::new(|_| {});
    };
    let levels_up = pov_id == mover;

    // Find the city. Capture only the fields this function mutates — a
    // whole-struct clone would clobber sibling undos (e.g. the
    // connected_to_capital restore in update_capital_connections) when
    // chained in the same move.
    let (city_idx, old_population, old_progress, old_level, old_production) = {
        let tribe = match state.tribes.get(&pov_id) {
            Some(t) => t,
            None => return Box::new(|_| {}),
        };
        match tribe
            .cities
            .iter()
            .enumerate()
            .find(|(_, c)| c.idx == city_tile_idx)
        {
            Some((idx, c)) => (idx, c.population, c.progress, c.level, c.production),
            None => return Box::new(|_| {}),
        }
    };

    let mut undos: Vec<UndoCallback> = Vec::new();

    // Update city
    if let Some(tribe) = state.tribes.get_mut(&pov_id) {
        if let Some(city) = tribe.cities.get_mut(city_idx) {
            // Capture old structure level for undo
            let old_struct_level = state
                .structures
                .get(&city_tile_idx)
                .and_then(|s| s.as_ref())
                .map(|s| s.level);

            let score_before = crate::score::get_city_score(city);
            city.population += amount;
            city.progress += amount;

            while levels_up && city.progress >= city.level + 1 {
                let next = city.level + 1;
                city.level += 1;
                city.progress -= next;
                city.production += 1; // Level up bonus

                // Update structure level if it exists
                if let Some(Some(struct_state)) = state.structures.get_mut(&city_tile_idx) {
                    struct_state.level += 1;
                }
            }

            // Rules v123 (Polytopia-Bot plan 11, row E3): a city never loses a level; population lost below its last
            // level-up stays as negative progress, which costs income (E2) and score. Before, the city dropped a level
            // for each level's worth lost, down to level 1.

            // Rules v123 (plan 11, row E8): the score changes by the city's score after minus before
            // (`score::get_city_score`; T3's `add_population_vector`). It was 5 per population and 50 per level-up.
            let total_score = crate::score::get_city_score(city) - score_before;
            tribe.score += total_score;

            if total_score != 0 || old_struct_level.is_some() {
                undos.push(Box::new(move |s: &mut GameState| {
                    if let Some(t) = s.tribes.get_mut(&pov_id) {
                        t.score -= total_score;
                    }
                    // Restore structure level
                    if let Some(old_lvl) = old_struct_level {
                        if let Some(Some(st)) = s.structures.get_mut(&city_tile_idx) {
                            st.level = old_lvl;
                        }
                    }
                }));
            }
            // No level up = NO score awarded (matching TS behavior)
        }
    }

    // Restore city state on undo (only the fields mutated above)
    undos.push(Box::new(move |s: &mut GameState| {
        if let Some(tribe) = s.tribes.get_mut(&pov_id) {
            if let Some(city) = tribe.cities.get_mut(city_idx) {
                city.population = old_population;
                city.progress = old_progress;
                city.level = old_level;
                city.production = old_production;
            }
        }
    }));

    chain_undos(undos)
}

/// Rules v123 (Polytopia-Bot plan 11, row E5): at the start of `owner`'s turn, after its income, each of its cities
/// that gained enough population off its turn levels up, from the highest tile down (T3's `economy::start_level_ups`).
pub fn start_level_ups(state: &mut GameState, owner: crate::states::PlayerId) -> UndoCallback {
    let mut ready: Vec<i32> = state
        .tribes
        .get(&owner)
        .map(|t| {
            t.cities
                .iter()
                .filter(|c| c.progress >= c.level + 1)
                .map(|c| c.idx)
                .collect()
        })
        .unwrap_or_default();
    if ready.is_empty() {
        return Box::new(|_| {});
    }
    ready.sort_unstable_by(|a, b| b.cmp(a));
    let undos: Vec<UndoCallback> = ready
        .into_iter()
        .map(|idx| add_population(state, idx, 0))
        .collect();
    chain_undos(undos)
}

/// Claim territory for a city
pub fn claim_territory(
    state: &mut GameState,
    territory: &[i32],
    city_tile_idx: i32,
    force: bool,
) -> UndoCallback {
    let pov_id = state.settings.current_player_turn_id;
    let city_coords = Coords::from_index(city_tile_idx, state.settings.size);

    let tiles_to_claim: Vec<i32> = if !force {
        territory
            .iter()
            .cloned()
            .filter(|&idx| {
                state.tiles.get(&idx).is_some_and(|tile| tile.owner == 0)
                    && (idx == city_tile_idx
                        || get_structure_type_at(state, idx) != Some(StructureType::Village))
            })
            .collect()
    } else {
        territory.to_vec()
    };

    if tiles_to_claim.is_empty() {
        return Box::new(|_| {});
    }

    // Claim tiles
    let mut old_owners: Vec<(i32, i32, Option<Coords>)> = Vec::with_capacity(tiles_to_claim.len());

    for &idx in &tiles_to_claim {
        if let Some(tile) = state.tiles.get_mut(&idx) {
            old_owners.push((idx, tile.owner, tile.ruling_city_coords.clone()));
            tile.owner = pov_id;
            tile.ruling_city_coords = Some(city_coords.clone());
        }
    }

    // Update city's own territory list
    let mut added_indices = Vec::new();
    let mut city_idx_in_tribe = None;
    if let Some(tribe) = state.tribes.get_mut(&pov_id) {
        if let Some(pos) = tribe.cities.iter().position(|c| c.idx == city_tile_idx) {
            let city = &mut tribe.cities[pos];
            for &idx in &tiles_to_claim {
                if !city._territory.contains(&idx) {
                    city._territory.push(idx);
                    added_indices.push(idx);
                }
            }
            city_idx_in_tribe = Some(pos);
        }
    }

    // Score the ownership *transitions*: each tile is worth 20 plus whatever
    // structure stands on it, and only tiles that changed hands move score.
    // The recompute reads the same per-tile value off tile ownership (#40).
    let mut score_gain = 0;
    let mut old_owner_deductions: Vec<(PlayerId, i32)> = Vec::new();
    for (idx, owner, _coords) in &old_owners {
        if *owner == pov_id {
            continue;
        }
        let tile_score = crate::score::get_tile_score(state, *idx);
        score_gain += tile_score;
        if *owner != 0 {
            old_owner_deductions.push((*owner, tile_score));
        }
    }
    if let Some(tribe) = state.tribes.get_mut(&pov_id) {
        tribe.score += score_gain;
    }
    for (owner, amount) in &old_owner_deductions {
        if let Some(old_tribe) = state.tribes.get_mut(owner) {
            old_tribe.score -= amount;
        }
    }

    let num_newly_added = added_indices.len();
    Box::new(move |s| {
        // Undo score
        if let Some(tribe) = s.tribes.get_mut(&pov_id) {
            tribe.score -= score_gain;
        }

        // Restore old owner scores
        for (owner, amount) in old_owner_deductions {
            if let Some(tribe) = s.tribes.get_mut(&owner) {
                tribe.score += amount;
            }
        }

        // Restore city's own territory list
        if let Some(tribe_idx) = city_idx_in_tribe {
            if let Some(tribe) = s.tribes.get_mut(&pov_id) {
                if let Some(city) = tribe.cities.get_mut(tribe_idx) {
                    // Remove the last N indices that were added
                    let new_len = city._territory.len().saturating_sub(num_newly_added);
                    city._territory.truncate(new_len);
                }
            }
        }

        // Restore tiles
        for (idx, owner, ruling_coords) in old_owners {
            if let Some(tile) = s.tiles.get_mut(&idx) {
                tile.owner = owner;
                tile.ruling_city_coords = ruling_coords;
            }
        }
    })
}

/// Capture a city or village
/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a captured city's or village's tile floods for a tribe
/// with the Flooded ability (Aquarion) and drains for any other (polytopia-sim's capture). Before, it kept its effects.
fn capture_flood(state: &mut GameState, player: PlayerId, tile_idx: i32) -> UndoCallback {
    if crate::actions::flood::has_flooded_ability(state, player) {
        crate::actions::flood::flood_tile(state, tile_idx)
    } else {
        crate::actions::flood::drain_tile(state, tile_idx)
    }
}

pub fn capture_city(state: &mut GameState, tile_idx: i32) -> Result<UndoCallback, String> {
    use crate::functions::get_square_indices;
    use crate::states::CityState;
    use crate::types::TribeType;

    let pov_id = state.settings.current_player_turn_id;
    let mut undos: Vec<UndoCallback> = Vec::new();
    let tile_owner = state.tiles.get(&tile_idx).map(|t| t.owner).unwrap_or(0);

    // Rules v123 (Polytopia-Bot plan 11, phase 4): the structures' population before the capture, for
    // `adjust_building_population` after it.
    let contribution_before = crate::actions::structure::population_contribution(state);

    // Case 1: Capture Enemy City
    if tile_owner > 0 && tile_owner != pov_id {
        let mut old_city: Option<CityState> = None;
        let mut old_city_idx: Option<usize> = None;

        // Remove from old tribe
        if let Some(old_tribe) = state.tribes.get_mut(&tile_owner) {
            if let Some(pos) = old_tribe.cities.iter().position(|c| c.idx == tile_idx) {
                old_city_idx = Some(pos);
                old_city = Some(old_tribe.cities.remove(pos));
            }
        }

        if let Some(mut city) = old_city {
            let city_name_old = city.name.clone();
            let old_capital_val = state
                .tiles
                .get(&tile_idx)
                .map(|t| t.capital_of)
                .unwrap_or(0);
            if state.settings.mode == crate::types::ModeType::Might
                && state.tribes.len() == 2
                && old_capital_val != 0
                && state.tribes[&tile_owner].starting_tile_coords.idx == tile_idx
            {
                let old_winner = state.settings.might_winner.replace(pov_id);
                let old_game_over = std::mem::replace(&mut state.settings._game_over, true);
                undos.push(Box::new(move |s| {
                    s.settings.might_winner = old_winner;
                    s.settings._game_over = old_game_over;
                }));
            }

            // Update city ownership and name
            city.owner = pov_id;
            let tribe_type = state
                .tribes
                .get(&pov_id)
                .map(|t| t.tribe_type)
                .unwrap_or(TribeType::None);

            city.name = format!(
                "{:?} {}",
                tribe_type,
                if old_capital_val > 0 {
                    "Capital"
                } else {
                    "City"
                }
            ).into();

            // Ownership of the city tile itself is transferred by the
            // `claim_territory` call below, so that its 20 points move with it.
            // Rules v123 (Polytopia-Bot plan 11, row C1): a captured capital stays its original owner's capital
            // (`capital_of` is kept), which decides income, connections and embassies after a recapture (T3's
            // `capture::city`).

            // Rules v123 (plan 11, row C5): the captor gets no reward the old owner never chose (a Luxidoor start's
            // skipped levels 2 and 3 included). The game owes a reward only through a pending level-up, which a capture
            // never adds, so unchosen levels are filled with `None`, as T3 writes them (kind 0).
            let old_rewards = city.rewards.clone();
            let was_connected = city.connected_to_capital;
            let owed = (city.level - 1).max(0) as usize;
            if city.rewards.len() < owed {
                city.rewards
                    .resize(owed, crate::types::CityRewardType::None);
            }

            // What the city itself carries: level, population and parks. Its
            // territory (and the structures on it) is moved by the
            // `claim_territory` call below, per tile (#40).
            let city_score = crate::score::get_city_transfer_score(&city);

            // Add to new owner
            if let Some(new_tribe) = state.tribes.get_mut(&pov_id) {
                new_tribe.score += city_score;
                new_tribe.cities.push(city.clone());
            }

            // Subtract from old owner (Separate borrow to avoid conflict)
            if let Some(old_tribe) = state.tribes.get_mut(&tile_owner) {
                old_tribe.score -= city_score;
            }

            // Tribe elimination check
            let is_eliminated = state
                .tribes
                .get(&tile_owner)
                .map(|t| t.cities.is_empty())
                .unwrap_or(false);

            if is_eliminated {
                // Collect unit count first to avoid borrow issues during cleanup
                let unit_count = if let Some(old_tribe) = state.tribes.get_mut(&tile_owner) {
                    old_tribe.killed_turn = state.settings.turn;
                    old_tribe.killer_id = pov_id;
                    old_tribe.units.len()
                } else {
                    0
                };

                // Rules v123 (Polytopia-Bot plan 11, row U7): every unit of the eliminated player is disbanded, its
                // refund paid to that player, and none counts as a casualty (T3's `capture`, `disband_of`).
                for i in (0..unit_count).rev() {
                    undos.push(crate::actions::units::disband_unit(state, tile_owner, i)?);
                }
            }

            // Undo logic
            let c_clone = city.clone();
            undos.push(Box::new(move |s| {
                // Restore tribe status
                if let Some(ot) = s.tribes.get_mut(&tile_owner) {
                    if ot.killer_id == pov_id && ot.killed_turn == s.settings.turn {
                        ot.killer_id = 0;
                        ot.killed_turn = 0;
                    }
                }
                // Remove from new
                if let Some(nt) = s.tribes.get_mut(&pov_id) {
                    if let Some(p) = nt.cities.iter().position(|c| c.idx == c_clone.idx) {
                        // println!(
                        //     "🐛 CaptureUndo: Removing city at {} from tribe {}",
                        //     c_clone.idx, pov_id
                        // );
                        nt.cities.remove(p);
                    } else {
                        eprintln!(
                            "🐛 CaptureUndo: FAILED to find city at {} in tribe {}",
                            c_clone.idx, pov_id
                        );
                    }
                }
                // Restore tiles
                if let Some(tile) = s.tiles.get_mut(&c_clone.idx) {
                    tile.owner = tile_owner;
                }
                // Add back to old
                let mut restored = c_clone.clone();
                restored.owner = tile_owner;
                restored.name = city_name_old;
                restored.rewards = old_rewards;

                let city_score = crate::score::get_city_transfer_score(&restored);

                // Undo score transfer - New Owner (sequential borrow)
                if let Some(nt) = s.tribes.get_mut(&pov_id) {
                    nt.score -= city_score;
                }

                // Undo score transfer and restoration - Old Owner (sequential borrow)
                if let Some(ot) = s.tribes.get_mut(&tile_owner) {
                    ot.score += city_score;
                    if let Some(pos) = old_city_idx {
                        ot.cities.insert(pos, restored);
                    } else {
                        ot.cities.push(restored);
                    }
                }
            }));

            // Claim territory — the city tile included, since older cities do
            // not list their own tile in `_territory`.
            let mut claimed = city._territory.clone();
            if !claimed.contains(&tile_idx) {
                claimed.push(tile_idx);
            }
            undos.push(claim_territory(state, &claimed, tile_idx, true));
            undos.push(crate::actions::structure::adjust_building_population(
                state,
                &contribution_before,
            ));
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris; polytopia-sim's `capture_climate`): Polaris
            // freezes the city's tiles, any other tribe takes the Polaris climate back from its land.
            undos.push(crate::actions::freeze::capture_climate(state, pov_id, tile_idx));
            undos.push(capture_flood(state, pov_id, tile_idx));
            // Rules v123 (Polytopia-Bot plan 11, phase 4, found by the rules gate): the captor explores the whole square
            // of the city's border radius, tiles another city rules included (T3's `capture::city`, "get city area").
            let radius = city.border_size.max(1);
            undos.push(discover_tiles(
                state,
                pov_id,
                None,
                Some(crate::functions::get_square_indices(
                    tile_idx,
                    radius,
                    state.settings.size,
                )),
            ));

            // Rules v123 (Polytopia-Bot plan 11, row D3): taking a capital ends every embassy with the player who held
            // it, and the capture is a hostile action against that player (T3's `capture::city`).
            if old_capital_val > 0 {
                undos.push(crate::actions::diplomacy::end_embassies_with(
                    state, tile_owner,
                ));
            }
            undos.push(crate::actions::diplomacy::hostile(state, tile_owner));

            // Rules v123 (Polytopia-Bot plan 11, phase 4, found by the rules gate): a city connected to its old owner's
            // capital takes 1 population from that capital; if the captor's connection reaches it, the captor's capital
            // gains 1 and the city keeps its own, else the city disconnects and, once the captor's connections are
            // updated, loses its 1 (T3's `capture::city`; the game's change and disconnect city actions).
            let mut hub_loss = false;
            if was_connected {
                if let Some(old_capital) =
                    crate::functions::get_capital_city(state, tile_owner).map(|c| c.idx)
                {
                    undos.push(add_population(state, old_capital, -1));
                }
                match crate::actions::connection::capital_reach(state, pov_id, tile_idx) {
                    Some((capital, true)) if capital != tile_idx => {
                        undos.push(add_population(state, capital, 1));
                    }
                    _ => {
                        if let Some(c) = state
                            .tribes
                            .get_mut(&pov_id)
                            .and_then(|t| t.cities.iter_mut().find(|c| c.idx == tile_idx))
                        {
                            c.connected_to_capital = false;
                            undos.push(Box::new(move |s: &mut GameState| {
                                if let Some(c) = s
                                    .tribes
                                    .get_mut(&pov_id)
                                    .and_then(|t| t.cities.iter_mut().find(|c| c.idx == tile_idx))
                                {
                                    c.connected_to_capital = true;
                                }
                            }));
                        }
                        hub_loss = true;
                    }
                }
            }

            // Refresh connections for BOTH tribes
            undos.push(crate::actions::connection::update_capital_connections(
                state, pov_id,
            ));
            if hub_loss {
                undos.push(add_population(state, tile_idx, -1));
            }
            undos.push(crate::actions::connection::update_capital_connections(
                state, tile_owner,
            ));
        }
    } else {
        // Case 2: Capture Neutral Village (New City)
        let territory = get_square_indices(tile_idx, 1, state.settings.size);
        let tribe_type = state
            .tribes
            .get(&pov_id)
            .map(|t| t.tribe_type)
            .unwrap_or(TribeType::None);

        let created_city = CityState {
            idx: tile_idx,
            name: format!("{:?} City", tribe_type).into(),
            population: 0,
            progress: 0,
            border_size: 1,
            connected_to_capital: false,
            level: 1,
            production: 1,
            owner: pov_id,
            rewards: Vec::new(),
            _territory: Vec::new(),
            riot: false,
        };

        if let Some(tribe) = state.tribes.get_mut(&pov_id) {
            // New City Base (100)
            tribe.score += crate::score::CITY_BASE_SCORE;
            tribe.cities.push(created_city.clone());
        }

        undos.push(Box::new(move |s| {
            if let Some(tribe) = s.tribes.get_mut(&pov_id) {
                tribe.score -= crate::score::CITY_BASE_SCORE;
                tribe.cities.pop();
            }
        }));

        undos.push(claim_territory(state, &territory, tile_idx, false));
        undos.push(crate::actions::structure::adjust_building_population(
            state,
            &contribution_before,
        ));
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): as for a city.
        undos.push(crate::actions::freeze::capture_climate(state, pov_id, tile_idx));
        undos.push(capture_flood(state, pov_id, tile_idx));
        undos.push(discover_tiles(state, pov_id, None, Some(territory)));

        // Refresh connection for capturer
        undos.push(crate::actions::connection::update_capital_connections(
            state, pov_id,
        ));
    }

    Ok(chain_undos(undos))
}
