//! Structure-related actions (create, destroy)
// Modified in the mlhcorapi/Polyfish fork, 2026-12-16: create_structure undo keeps an existing unique-improvement entry.
use crate::actions::city::add_population;
use crate::actions::discovery::discover_tiles;
use crate::actions::tech::unlock_tech;
use crate::actions::{UndoCallback, chain_undos, gain_stars};
use crate::functions::{
    get_adjacent_indices, get_best_capital, get_city_owning_tile, get_structure_at,
};
use crate::settings::structures::get_structure_setting;
use crate::states::{GameState, StructureState};
use crate::types::{
    ResourceType, RuinsRewardType, StructureType, TechnologyType, TerrainType, TribeType,
    UnitType,
};

/// Helper to generate the next seed using xxHash32, matching the game's deterministic RNG
fn next_rng_xxhash(current_seed: &mut i64, initial_seed: i64) -> i64 {
    let next = crate::hash::get_hash(initial_seed as u32, &[*current_seed as i32]);
    *current_seed = next as i64;
    *current_seed
}

/// Player whose score a structure at `idx` counts toward: the tile's owner,
/// or nobody on neutral ground — the recompute scores structures through tile
/// ownership (#40).
fn structure_score_owner(state: &GameState, idx: i32) -> Option<crate::states::PlayerId> {
    state.tiles.get(&idx).map(|t| t.owner).filter(|&o| o > 0)
}

/// Create a structure at a tile
pub fn create_structure(
    state: &mut GameState,
    idx: i32,
    structure_type: StructureType,
    level: i32,
) -> UndoCallback {
    let old_struct = state.structures.get(&idx).cloned();

    let structure = StructureState {
        structure_type,
        level,
        founded: state.settings.turn,
    };
    let structure_score = crate::score::get_structure_score(&structure);

    if structure_type != StructureType::Road {
        state.structures.insert(idx, Some(structure));
    }

    // Valid references for move closure
    let pov_id = state.settings.current_player_turn_id;
    let old_has_road = state.tiles.get(&idx).map(|t| t.has_road).unwrap_or(false);

    // Sync has_road and Algae effect
    if structure_type == StructureType::Road {
        if let Some(tile) = state.tiles.get_mut(&idx) {
            tile.has_road = true;
        }
    } else if structure_type == StructureType::Algae {
        if let Some(tile) = state.tiles.get_mut(&idx) {
            tile.effects.insert(crate::TileEffect::Algae);
        }
    }

    let mut undos: Vec<UndoCallback> = Vec::new();

    // Update connections if Road or Port. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): every route opener
    // too (an Outpost or a Mycelium, as polytopia-sim's `build_improvement` and `destroy_improvement` update routes).
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): and the Atoll.
    if matches!(
        structure_type,
        StructureType::Road
            | StructureType::Port
            | StructureType::Bridge
            | StructureType::Outpost
            | StructureType::Mycelium
            | StructureType::Atoll
    ) {
        undos.push(crate::actions::connection::update_capital_connections(
            state, pov_id,
        ));
    }

    // Award score for the structure (monuments 400, temples 100 per level).
    // The recompute credits the owner of the city holding the tile, so credit
    // that player here rather than whoever is to move (#40).
    let score_gain = structure_score;
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, found by the registered special set): the Ice Bank is unique too
    // (polytopia-sim's ability `unique`), so its builder records it, scoring nothing.
    if score_gain > 0 || structure_type == StructureType::IceBank {
        // Undo removes the entry only if this build added it: a second temple must
        // not erase the first (mlhcorapi fork: fix for undo losing a temple).
        let newly_recorded = state
            .tribes
            .get_mut(&pov_id)
            .is_some_and(|tribe| tribe.built_unique_improvements.insert(structure_type));
        if newly_recorded {
            undos.push(Box::new(move |s| {
                if let Some(t) = s.tribes.get_mut(&pov_id) {
                    t.built_unique_improvements.remove(&structure_type);
                }
            }));
        }
    }
    if score_gain > 0 {
        if let Some(score_owner) = structure_score_owner(state, idx) {
            if let Some(tribe) = state.tribes.get_mut(&score_owner) {
                tribe.score += score_gain;
            }
            undos.push(Box::new(move |s| {
                if let Some(t) = s.tribes.get_mut(&score_owner) {
                    t.score -= score_gain;
                }
            }));
        }
    }

    undos.push(Box::new(move |s| {
        // Undo connection logic handled by its own closure in chain

        // Restore has_road and Algae effect
        if structure_type == StructureType::Road {
            if let Some(tile) = s.tiles.get_mut(&idx) {
                tile.has_road = old_has_road;
            }
        } else if structure_type == StructureType::Algae {
            if let Some(tile) = s.tiles.get_mut(&idx) {
                tile.effects.remove(&crate::TileEffect::Algae);
            }
        }

        if let Some(old) = old_struct {
            s.structures.insert(idx, old);
        } else {
            s.structures.shift_remove(&idx);
        }
    }));

    chain_undos(undos)
}

/// Destroy a structure at a tile
pub fn destroy_structure(state: &mut GameState, idx: i32) -> UndoCallback {
    let structure = match state.structures.get(&idx).cloned().flatten() {
        Some(s) => s,
        None => return Box::new(|_| {}),
    };

    // Remove structure
    state.structures.shift_remove(&idx);

    let mut undos: Vec<UndoCallback> = Vec::new();

    // Handle score reduction, off the player the build credited — the tile's
    // owner, who may no longer be the player to move (#40).
    let score_loss = crate::score::get_structure_score(&structure);
    if score_loss > 0 {
        if let Some(score_owner) = structure_score_owner(state, idx) {
            if let Some(tribe) = state.tribes.get_mut(&score_owner) {
                tribe.score -= score_loss;
            }
            undos.push(Box::new(move |s| {
                if let Some(t) = s.tribes.get_mut(&score_owner) {
                    t.score += score_loss;
                }
            }));
        }
    }

    // Restore structure on undo
    let undo_structure = structure.clone();
    undos.push(Box::new(move |s: &mut GameState| {
        s.structures.insert(idx, Some(undo_structure.clone()));
    }));

    adjust_structure_population(state, idx, structure.structure_type, -1, &mut undos);
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): a Fungi also takes back the population each level it grew
    // gave (polytopia-sim's `do_destroy`: the growth rewards times the level; Polyfish counts the game's level 0 as 1).
    if structure.structure_type == StructureType::Fungi && structure.level > 1 {
        if let Some(city) = get_city_owning_tile(state, idx).map(|c| c.idx) {
            undos.push(add_population(state, city, 1 - structure.level));
        }
    }

    // Valid stats for undo
    let pov_id = state.settings.current_player_turn_id;
    let old_has_road = state.tiles.get(&idx).map(|t| t.has_road).unwrap_or(false);

    // Sync has_road and Algae effect
    if structure.structure_type == StructureType::Road {
        if let Some(tile) = state.tiles.get_mut(&idx) {
            tile.has_road = false;
        }
    } else if structure.structure_type == StructureType::Algae {
        if let Some(tile) = state.tiles.get_mut(&idx) {
            tile.effects.remove(&crate::TileEffect::Algae);
        }
    }

    // Update connections if Road or Port. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): every route opener
    // too (an Outpost or a Mycelium, as polytopia-sim's `build_improvement` and `destroy_improvement` update routes).
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): and the Atoll.
    if matches!(
        structure.structure_type,
        StructureType::Road
            | StructureType::Port
            | StructureType::Bridge
            | StructureType::Outpost
            | StructureType::Mycelium
            | StructureType::Atoll
    ) {
        undos.push(crate::actions::connection::update_capital_connections(
            state, pov_id,
        ));
    }

    undos.push(Box::new(move |s: &mut GameState| {
        // Restore has_road and Algae effect
        if structure.structure_type == StructureType::Road {
            if let Some(tile) = s.tiles.get_mut(&idx) {
                tile.has_road = old_has_road;
            }
        } else if structure.structure_type == StructureType::Algae {
            if let Some(tile) = s.tiles.get_mut(&idx) {
                tile.effects.insert(crate::TileEffect::Algae);
            }
        }
    }));

    chain_undos(undos)
}

/// The structures whose level the game keeps from their neighbours: Windmill, Sawmill, Forge (a count of the Farms,
/// Lumber Huts or Mines around them) and Market (from those three's levels).
fn has_neighbour_level(structure_type: StructureType) -> bool {
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): and the Sanctuary, from the game around it.
    structure_type == StructureType::Sanctuary
        || !get_structure_setting(structure_type)
            .adjacent_types
            .is_empty()
}

/// Rules v123 (Polytopia-Bot plan 11, rows B13 and B14): store every Windmill's, Sawmill's and Forge's level (the
/// number of same-owner neighbours with a Farm, Lumber Hut or Mine) and then every Market's (from those new levels), as
/// the game does after every build, destroy and city capture (T3's `structures::adjust_building_population`; the
/// population side is `adjust_structure_population`). Before, these structures stayed at level 1. The Market's income
/// reads the stored levels ([`crate::functions::get_market_income`]).
pub fn sync_production_levels(state: &mut GameState) -> UndoCallback {
    use crate::functions::{market_level, production_level};
    let mut new_levels: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
    let mut markets = Vec::new();
    for (&idx, structure) in state.structures.iter() {
        let Some(structure) = structure else { continue };
        if structure.structure_type == StructureType::Market {
            markets.push(idx);
        } else if structure.structure_type == StructureType::Sanctuary {
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): a Sanctuary's level moves only by the checks round
            // the tile that changed (`sync_sanctuaries_around`) and at its owner's turn start, as polytopia-sim's
            // surrounding-area check has it; this map-wide store left it to T3's other buildings. Before, any build,
            // destroy or capture re-levelled every Sanctuary on the map.
            continue;
        } else if let Some(level) = production_level(state, idx) {
            new_levels.insert(idx, level);
        }
    }
    for idx in markets {
        let level = market_level(state, idx, |j| {
            new_levels
                .get(&j)
                .copied()
                .unwrap_or_else(|| get_structure_at(state, j).map_or(0, |s| s.level))
        });
        new_levels.insert(idx, level);
    }
    let mut old_levels = Vec::new();
    for (idx, level) in new_levels {
        if let Some(Some(structure)) = state.structures.get_mut(&idx) {
            if structure.level != level {
                old_levels.push((idx, structure.level));
                structure.level = level;
            }
        }
    }
    if old_levels.is_empty() {
        return Box::new(|_| {});
    }
    Box::new(move |s: &mut GameState| {
        for (idx, level) in old_levels.into_iter().rev() {
            if let Some(Some(structure)) = s.structures.get_mut(&idx) {
                structure.level = level;
            }
        }
    })
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): every Sanctuary on `idx` or next to it takes the level the
/// game around it gives (polytopia-sim's surrounding-area check; a Sanctuary gives no population, so its level moves
/// in one step).
pub fn sync_sanctuaries_around(state: &mut GameState, idx: i32) -> UndoCallback {
    let mut tiles = crate::functions::get_adjacent_indices(state, idx, 1);
    tiles.push(idx);
    let mut old_levels: Vec<(i32, i32)> = Vec::new();
    for j in tiles {
        let is_sanctuary =
            get_structure_at(state, j).is_some_and(|s| s.structure_type == StructureType::Sanctuary);
        if !is_sanctuary {
            continue;
        }
        let level = crate::functions::sanctuary_level(state, j);
        if let Some(Some(structure)) = state.structures.get_mut(&j) {
            if structure.level != level {
                old_levels.push((j, structure.level));
                structure.level = level;
            }
        }
    }
    if old_levels.is_empty() {
        return Box::new(|_| {});
    }
    Box::new(move |s: &mut GameState| {
        for (j, level) in old_levels.into_iter().rev() {
            if let Some(Some(structure)) = s.structures.get_mut(&j) {
                structure.level = level;
            }
        }
    })
}

/// The population each tile's structure gives its city as things stand (T3's `structures::population_contribution`):
/// a Windmill, Sawmill or Forge gives its population once per same-owner neighbour that feeds it, any other structure
/// its population once.
pub fn population_contribution(state: &GameState) -> std::collections::BTreeMap<i32, i32> {
    use crate::functions::production_level;
    let mut out = std::collections::BTreeMap::new();
    for (&idx, structure) in state.structures.iter() {
        let Some(structure) = structure else { continue };
        let settings = get_structure_setting(structure.structure_type);
        if settings.reward_pop == 0 {
            continue;
        }
        let times = if settings.adjacent_types.is_empty() {
            1
        } else {
            production_level(state, idx).unwrap_or(0)
        };
        out.insert(idx, settings.reward_pop * times);
    }
    out
}

/// Rules v123 (Polytopia-Bot plan 11, phase 4, found by the rules gate): after a capture, every city gains or loses the
/// population its structures' contributions changed by since `before` (tiles whose city has the tile's owner only),
/// and the levels are stored (T3's `structures::adjust_building_population`, which the game's capture runs).
pub fn adjust_building_population(
    state: &mut GameState,
    before: &std::collections::BTreeMap<i32, i32>,
) -> UndoCallback {
    let after = population_contribution(state);
    let tiles: std::collections::BTreeSet<i32> = before.keys().chain(after.keys()).copied().collect();
    let mut amount: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
    for idx in tiles {
        let delta = after.get(&idx).copied().unwrap_or(0) - before.get(&idx).copied().unwrap_or(0);
        if delta == 0 {
            continue;
        }
        let tile_owner = state.tiles.get(&idx).map_or(0, |t| t.owner);
        if let Some(city) = get_city_owning_tile(state, idx).filter(|c| c.owner == tile_owner) {
            *amount.entry(city.idx).or_insert(0) += delta;
        }
    }
    let mut undos = vec![sync_production_levels(state)];
    for (city, delta) in amount {
        if delta != 0 {
            undos.push(crate::actions::city::add_population(state, city, delta));
        }
    }
    chain_undos(undos)
}

/// Rules v123 (Polytopia-Bot plan 11, rows B13 and B14): at the start of `owner`'s turn, after its income, every
/// Windmill, Sawmill, Forge and Market on its tiles moves its stored level one step at a time to what its neighbours
/// give now, each step changing its city's population by the structure's population (T3's
/// `structures::refresh_levels`, whose last-in-first-out order is kept: a Market reads its neighbours' levels as they
/// stand when its turn in the queue comes).
pub fn refresh_production_levels(
    state: &mut GameState,
    owner: crate::states::PlayerId,
) -> UndoCallback {
    use crate::functions::{market_level, production_level};
    let level_now = |state: &GameState, idx: i32| -> i32 {
        match get_structure_at(state, idx).map(|s| s.structure_type) {
            Some(StructureType::Market) => market_level(state, idx, |j| {
                get_structure_at(state, j).map_or(0, |s| s.level)
            }),
            _ => production_level(state, idx).unwrap_or(0),
        }
    };
    let size = state.settings.size;
    let mut queue: Vec<(i32, i32)> = Vec::new();
    for idx in 0..size * size {
        let Some(structure) = get_structure_at(state, idx) else {
            continue;
        };
        if !has_neighbour_level(structure.structure_type)
            || state.tiles.get(&idx).is_none_or(|t| t.owner != owner)
        {
            continue;
        }
        let d = level_now(state, idx) - structure.level;
        for _ in 0..d.abs() {
            queue.push((idx, d.signum()));
        }
    }
    if queue.is_empty() {
        return Box::new(|_| {});
    }
    let mut old_levels: Vec<(i32, i32)> = Vec::new();
    let mut amount: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
    while let Some((idx, sign)) = queue.pop() {
        let now = level_now(state, idx);
        let Some(Some(structure)) = state.structures.get_mut(&idx) else {
            continue;
        };
        let stored = structure.level;
        if (sign > 0 && stored < now) || (sign < 0 && stored > now && stored > 0) {
            if !old_levels.iter().any(|(i, _)| *i == idx) {
                old_levels.push((idx, stored));
            }
            structure.level += sign;
            let population = get_structure_setting(structure.structure_type).reward_pop;
            let city = state
                .tiles
                .get(&idx)
                .and_then(|t| t.ruling_city_coords)
                .map(|c| c.idx)
                .filter(|&c| {
                    crate::functions::get_city_at(state, c).is_some_and(|c| c.owner == owner)
                });
            if let Some(city) = city {
                *amount.entry(city).or_insert(0) += sign * population;
            }
        }
    }
    let mut undos: Vec<UndoCallback> = Vec::new();
    undos.push(Box::new(move |s: &mut GameState| {
        for (idx, level) in old_levels.into_iter().rev() {
            if let Some(Some(structure)) = s.structures.get_mut(&idx) {
                structure.level = level;
            }
        }
    }));
    for (city, amount) in amount {
        if amount != 0 {
            undos.push(add_population(state, city, amount));
        }
    }
    chain_undos(undos)
}

/// Build a structure (spend stars, create, add pop)
pub fn build_structure(
    state: &mut GameState,
    idx: i32,
    structure_type: StructureType,
) -> UndoCallback {
    use crate::actions::spend_stars;
    use crate::settings::structures::get_structure_setting;

    let mut undos = Vec::new();
    let settings = get_structure_setting(structure_type);

    // 1. Spend stars
    if let Some(cost) = settings.cost {
        undos.push(spend_stars(state, cost));
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, found by the registered special set): every build ends with the
    // Ice Banks' level check (polytopia-sim's `Command::Build`), so a new Ice Bank takes the live level at once.
    if structure_type == StructureType::Algae {
        undos.push(build_algae(state, idx));
        undos.push(crate::actions::freeze::check_ice_bank_levels(state));
        return chain_undos(undos);
    }
    if structure_type == StructureType::Canal {
        undos.push(build_canal(state, idx));
        undos.push(sync_sanctuaries_around(state, idx));
        undos.push(crate::actions::freeze::check_ice_bank_levels(state));
        return chain_undos(undos);
    }
    if structure_type == StructureType::Fertilize {
        undos.push(crate::actions::resource::consume_resource(
            state,
            idx,
            Some(crate::types::ResourceType::Crop),
        ));
        undos.push(crate::actions::freeze::check_ice_bank_levels(state));
        return chain_undos(undos);
    }

    // 2. Create structure
    undos.push(create_structure(state, idx, structure_type, 1));

    adjust_structure_population(state, idx, structure_type, 1, &mut undos);
    // Rules v123 (plan 11, rows B13 and B14): store the neighbour-given levels.
    undos.push(sync_production_levels(state));
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): the build's surrounding-area check levels the Sanctuaries
    // on and around the tile (polytopia-sim's `build_level_ups`).
    undos.push(sync_sanctuaries_around(state, idx));
    undos.push(crate::actions::freeze::check_ice_bank_levels(state));

    chain_undos(undos)
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): Algae is a discrete build (polytopia-sim's `build_improvement`
/// for the rules data's `creates`): the tile gets the Algae effect, and fruit unless the builder sees a resource there; it
/// becomes wetland, so the builder's connections are updated. No building is stored and no population is given. Before,
/// Algae was a building that gave its city 1 population.
pub fn build_algae(state: &mut GameState, idx: i32) -> UndoCallback {
    let mut undos: Vec<UndoCallback> = Vec::new();
    if let Some(tile) = state.tiles.get_mut(&idx)
        && tile.effects.insert(crate::TileEffect::Algae)
    {
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(t) = s.tiles.get_mut(&idx) {
                t.effects.remove(&crate::TileEffect::Algae);
            }
        }));
    }
    if crate::functions::get_resource_at(state, idx).is_none() {
        undos.push(crate::actions::resource::consume_resource(
            state,
            idx,
            Some(crate::types::ResourceType::Fruit),
        ));
    }
    let pov_id = state.settings.current_player_turn_id;
    undos.push(crate::actions::connection::update_capital_connections(state, pov_id));
    chain_undos(undos)
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): the Canal, a Manual, Discrete build with the Flood ability
/// (polytopia-sim's `build_improvement`): no building is stored; the flood-tile action floods the tile (updating the
/// builder's connections and giving the unit there the bubble step), then the unit that dug it is spent.
pub fn build_canal(state: &mut GameState, idx: i32) -> UndoCallback {
    let pov_id = state.settings.current_player_turn_id;
    let mut undos = vec![crate::actions::flood::flood_tile_action(state, pov_id, idx)];
    if let Some((owner, slot)) = crate::actions::flood::unit_slot(state, idx) {
        undos.push(crate::actions::units::end_unit_turn(state, owner, slot));
    }
    chain_undos(undos)
}

fn adjust_structure_population(
    state: &mut GameState,
    idx: i32,
    structure_type: StructureType,
    change: i32,
    undos: &mut Vec<UndoCallback>,
) {
    let Some(city) = get_city_owning_tile(state, idx) else {
        return;
    };
    let (owner, city_idx) = (city.owner, city.idx);
    let settings = get_structure_setting(structure_type);
    let mut reward_pop = if settings.adjacent_types.is_empty() {
        settings.reward_pop
    } else {
        0
    };

    for nearby_idx in get_adjacent_indices(state, idx, 1) {
        if !state.tiles.get(&nearby_idx).is_some_and(|tile| tile.owner == owner) {
            continue;
        }
        let Some(nearby) = get_structure_at(state, nearby_idx) else {
            continue;
        };
        if settings.adjacent_types.contains(&nearby.structure_type) {
            reward_pop += settings.reward_pop;
        }

        // A new input building can also feed an existing improvement across a city border.
        let nearby_settings = get_structure_setting(nearby.structure_type);
        if nearby_settings.reward_pop > 0 && nearby_settings.adjacent_types.contains(&structure_type) {
            if let Some(nearby_city) = get_city_owning_tile(state, nearby_idx) {
                undos.push(add_population(
                    state,
                    nearby_city.idx,
                    change * nearby_settings.reward_pop,
                ));
            }
        }
    }

    if reward_pop != 0 {
        undos.push(add_population(state, city_idx, change * reward_pop));
    }
}

/// Capture a ruin and gain rewards
/// Rules v123 (Polytopia-Bot plan 11 amendment 3, row K2; the owner's ruling of 2026-12-21, after polytopia-sim): the
/// ruin's veteran Rammer scores the Warrior it carries, as [`crate::score::get_unit_score`] counts a passenger. T3, and
/// Polyfish before, scored the Rammer only, so the stored score drifted 10 below the recomputed one.
fn score_ruin_passenger(state: &mut GameState, owner: crate::states::PlayerId, passenger: UnitType) -> UndoCallback {
    let gain = crate::score::UNIT_COST_SCORE * crate::settings::units::get_unit_setting(passenger).cost;
    if let Some(t) = state.tribes.get_mut(&owner) {
        t.score += gain;
    }
    Box::new(move |s: &mut GameState| {
        if let Some(t) = s.tribes.get_mut(&owner) {
            t.score -= gain;
        }
    })
}

/// Whether `player`'s examination of the ruin at `idx` founds a Lost City (polytopia-sim's `ruins_reward` and
/// `valid_lost_city_location`, rules v123): above version 119, a tribe with the Flooded ability (Aquarion), and an
/// unowned Ocean tile off the map's edge with no city, village or other ruin within two tiles.
fn lost_city_due(state: &GameState, player: crate::PlayerId, idx: i32) -> bool {
    let size = state.settings.size;
    let (x, y) = (idx % size, idx / size);
    state.settings.version > 119
        && crate::actions::flood::has_flooded_ability(state, player)
        && x > 0
        && y > 0
        && x < size - 1
        && y < size - 1
        && state.tiles.get(&idx).is_some_and(|t| t.owner == 0 && t.terrain_type == TerrainType::Ocean)
        && get_adjacent_indices(state, idx, 2).into_iter().all(|n| {
            !matches!(get_structure_at(state, n).map(|s| s.structure_type), Some(StructureType::Village | StructureType::Ruin))
        })
}

/// The Lost City (polytopia-sim's `found_lost_city`, rules v123): the four tiles beside the ruin (not the diagonals)
/// turn to shallow water unless they are ice, the ruin's tile becomes a flooded field with a village that `player`
/// captures at once (after the resources round it are drawn, [`lost_city_resources`]), and the examiner takes it as its
/// home unless it is Independent. Before, a random level 3 city with walls on the ocean.
fn found_lost_city(state: &mut GameState, player: crate::PlayerId, idx: i32) -> UndoCallback {
    let size = state.settings.size;
    let (x, y) = (idx % size, idx / size);
    let mut undos: Vec<UndoCallback> = Vec::new();
    for (dx, dy) in [(-1, 0), (0, -1), (0, 1), (1, 0)] {
        let (nx, ny) = (x + dx, y + dy);
        if nx < 0 || ny < 0 || nx >= size || ny >= size {
            continue;
        }
        let n = ny * size + nx;
        if let Some(t) = state.tiles.get_mut(&n)
            && t.terrain_type != TerrainType::Ice
        {
            let old = std::mem::replace(&mut t.terrain_type, TerrainType::Water);
            undos.push(Box::new(move |s: &mut GameState| {
                if let Some(t) = s.tiles.get_mut(&n) {
                    t.terrain_type = old;
                }
            }));
        }
    }
    if let Some(t) = state.tiles.get_mut(&idx) {
        let (terrain, effects) = (t.terrain_type, t.effects.clone());
        t.terrain_type = TerrainType::Field;
        t.effects.insert(crate::TileEffect::Flooded);
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(t) = s.tiles.get_mut(&idx) {
                t.terrain_type = terrain;
                t.effects = effects;
            }
        }));
    }
    let old_structure = state.structures.insert(
        idx,
        Some(StructureState { structure_type: StructureType::Village, level: 0, founded: 0 }),
    );
    undos.push(Box::new(move |s: &mut GameState| match old_structure.clone() {
        Some(old) => {
            s.structures.insert(idx, old);
        }
        None => {
            s.structures.shift_remove(&idx);
        }
    }));
    undos.push(lost_city_resources(state, player, idx));
    if let Ok(undo) = crate::actions::city::capture_city(state, idx) {
        undos.push(undo);
    }
    if let Some(unit) = state.tribes.get_mut(&player).and_then(|t| t.units.iter_mut().find(|u| u.coords.idx == idx))
        && !crate::settings::units::has_skill(unit.unit_type, crate::types::SkillType::Independent)
    {
        let old = unit.home_coords;
        unit.home_coords = Some(crate::coords::Coords::from_index(idx, size));
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(u) = s.tribes.get_mut(&player).and_then(|t| t.units.iter_mut().find(|u| u.coords.idx == idx)) {
                u.home_coords = old;
            }
        }));
    }
    chain_undos(undos)
}

/// The game's resource odds for a tribe's land, by resource id (polytopia-sim's `tribe_continent_modifiers`: a
/// continent's defaults, Aqua Crop 0.3 for every tribe, each scaled by the tribe's `resource_modifier`).
fn tribe_resource_odds(tribe: TribeType) -> [f32; 10] {
    // none, game, crop, fish, whale, metal, fruit, spores, starfish, aqua crop
    let mut odds = [0.0, 0.5, 0.5, 0.5, 0.0, f32::from_bits(0x3f4c_cccd), 0.5, 0.0, 0.0, f32::from_bits(0x3e99_999a)];
    let scale: &[(usize, f32)] = match tribe {
        TribeType::AiMo => &[(2, 0.1)],
        TribeType::Aquarion => &[(9, 1.5), (2, 0.5)],
        TribeType::Bardur => &[(2, 0.0)],
        TribeType::Elyrion => &[(2, 1.5)],
        TribeType::Imperius => &[(6, 2.0), (1, 0.5)],
        TribeType::Kickoo => &[(3, 1.5)],
        TribeType::Oumaji => &[(1, 0.2)],
        TribeType::Quetzali => &[(2, 0.1), (6, 2.0)],
        TribeType::Vengir => &[(3, 0.1), (6, 0.1), (1, 0.1), (5, 2.0)],
        TribeType::XinXi => &[(5, 1.5)],
        TribeType::Yadakk => &[(6, 1.5)],
        TribeType::Zebasi => &[(6, 0.5)],
        TribeType::Cymanti => &[(2, 0.0), (7, 0.3)],
        _ => &[],
    };
    for &(kind, value) in scale {
        odds[kind] = value * if odds[kind] > 0.0 { odds[kind] } else { 1.0 };
    }
    odds
}

/// The Lost City's resources (polytopia-sim's `found_lost_city`, rules v123): each free tile within 1 of the new city,
/// then each free tile at distance 2 whose seeded hash of `(x, y)` is at most 1/3, gets a resource drawn as the game's
/// generator draws one (`add_resource`, keyed by the game's seed, with the player's tribe odds): every resource whose
/// hash of `(x, y, id)` is within its odds and whose terrain fits is eligible, and the hash of `(x, y, 10)` picks one.
/// A free tile has no resource, no building but a road, and no owner. No random draws are spent.
fn lost_city_resources(state: &mut GameState, player: crate::PlayerId, idx: i32) -> UndoCallback {
    const UNIT: f32 = 1.0 / 4_294_967_296.0;
    let size = state.settings.size;
    let seed = state.settings.seed as u32;
    let hash = |words: &[i32]| crate::hash::get_hash(seed, words) as f32 * UNIT;
    let Some(tribe) = state.tribes.get(&player).map(|t| t.tribe_type) else {
        return Box::new(|_| {});
    };
    let odds = tribe_resource_odds(tribe);
    let (cx, cy) = (idx % size, idx / size);
    let mut added = Vec::new();
    for ring in 1..=2 {
        let share = if ring == 1 { 1.0 } else { 1.0 / 3.0 };
        for x in cx - ring..=cx + ring {
            for y in cy - ring..=cy + ring {
                if x < 0 || y < 0 || x >= size || y >= size || (x - cx).abs().max((y - cy).abs()) != ring {
                    continue;
                }
                let i = y * size + x;
                let Some(tile) = state.tiles.get(&i) else { continue };
                let built = get_structure_at(state, i).is_some_and(|s| s.structure_type != StructureType::Road);
                if hash(&[x, y]) > share || state.resources.get(&i).is_some() || built || tile.owner != 0 {
                    continue;
                }
                let terrain = tile.terrain_type;
                let eligible: Vec<ResourceType> = (0..10)
                    .filter(|&k| odds[k] != 0.0 && hash(&[x, y, k as i32]) <= odds[k])
                    .filter_map(|k| {
                        let (kind, fits) = match k {
                            1 => (ResourceType::Game, terrain == TerrainType::Forest),
                            2 => (ResourceType::Crop, terrain == TerrainType::Field),
                            3 => (ResourceType::Fish, matches!(terrain, TerrainType::Water | TerrainType::Ocean)),
                            5 => (ResourceType::Metal, terrain == TerrainType::Mountain),
                            6 => (ResourceType::Fruit, terrain == TerrainType::Field),
                            7 => (ResourceType::Spores, matches!(terrain, TerrainType::Field | TerrainType::Forest)),
                            9 => (ResourceType::AquaCrop, matches!(terrain, TerrainType::Water | TerrainType::Ocean)),
                            // the whale (odds 0 for every tribe) and the starfish (no odds) are never drawn
                            _ => return None,
                        };
                        fits.then_some(kind)
                    })
                    .collect();
                if eligible.is_empty() {
                    continue;
                }
                let pick = crate::hash::get_hash(seed, &[x, y, 10]) % eligible.len() as u32;
                state.resources.insert(i, Some(crate::states::ResourceState { resource_type: eligible[pick as usize] }));
                added.push(i);
            }
        }
    }
    Box::new(move |s: &mut GameState| {
        for i in added.iter().rev() {
            s.resources.shift_remove(i);
        }
    })
}

/// The ruin's veteran ship for `tribe` and the veteran Warrior it carries: polytopia-sim's battleship reward (rules v123,
/// Polytopia-Bot plan 11 amendment 3): the tribe's Rammer (Aquarion's Shark, Cymanti's Boomchi), with the tribe's Warrior
/// aboard only if that ship can carry.
fn ruin_ship(tribe: TribeType) -> (UnitType, Option<UnitType>) {
    let ship = crate::settings::technology::tribe_unit(UnitType::Rammership, tribe);
    let carries = crate::settings::units::get_unit_setting(ship).skills.contains(&crate::types::SkillType::Carry);
    let passenger = carries.then(|| crate::settings::technology::tribe_unit(UnitType::Warrior, tribe));
    (ship, passenger)
}

pub fn capture_ruin(
    state: &mut GameState,
    tile_idx: i32,
    reward_hint: Option<RuinsRewardType>,
    revealed_tiles_hint: Option<Vec<i32>>,
    tech_hint: Option<TechnologyType>,
) -> UndoCallback {
    let pov_id = state.settings.current_player_turn_id;
    let mut undos: Vec<UndoCallback> = Vec::new();

    // 0. Setup RNG
    let original_seed = state.settings.seed;
    let mut current_seed = original_seed;

    undos.push(Box::new(move |s: &mut GameState| {
        s.settings.seed = original_seed;
    }));

    // Destroy ruins
    undos.push(destroy_structure(state, tile_idx));

    // If a specific reward was requested (from replay), execute it immediately
    if let Some(hint) = reward_hint {
        let ruin_tile = state.tiles.get(&tile_idx).unwrap();
        let is_water = ruin_tile.is_water_terrain();

        match hint {
            RuinsRewardType::Resources => {
                if state.settings._verbose {
                    state
                        ._messages
                        .push("Hint: Ruin reward: 10 Stars! ⭐".to_string());
                }
                undos.push(gain_stars(state, 10));
            }
            RuinsRewardType::FreeTech => {
                if let Some(tribe) = state.tribes.get(&pov_id) {
                    let researchable = crate::settings::technology::get_researchable_techs(
                        &tribe.tech_vanilla,
                        tribe.tribe_type,
                    );
                    if !researchable.is_empty() {
                        let picked = if let Some(tech) = tech_hint {
                            tech
                        } else {
                            let mut seed = state.settings.seed;
                            let r = next_rng_xxhash(&mut seed, state.initial_seed);
                            state.settings.seed = seed;
                            let index = (r as usize) % researchable.len();
                            researchable[index]
                        };

                        if state.settings._verbose {
                            state
                                ._messages
                                .push(format!("Hint: Ruin reward: Discovered {:?}! 💡", picked));
                        }
                        if let Ok(u) = unlock_tech(state, picked, true) {
                            undos.push(u);
                        }
                    } else {
                        // Fallback to stars if nothing to research
                        undos.push(gain_stars(state, 10));
                    }
                }
            }
            RuinsRewardType::PopGrowth => {
                let cap_idx = get_best_capital(state, pov_id).map(|c| c.idx);
                if let Some(idx) = cap_idx {
                    if state.settings._verbose {
                        state
                            ._messages
                            .push("Hint: Ruin reward: Population growth! 👨‍👩‍👧‍👦".to_string());
                    }
                    undos.push(crate::actions::city::add_population(state, idx, 3));
                }
            }
            RuinsRewardType::Explorer => {
                if state.settings._verbose {
                    state
                        ._messages
                        .push("Hint: Ruin reward: Explorer! 🧭".to_string());
                }
                let revealed = if let Some(tiles) = revealed_tiles_hint.clone() {
                    tiles
                } else {
                    let (_, r) = crate::actions::discovery::predict_explorer(state, tile_idx);
                    r
                };
                undos.push(discover_tiles(state, pov_id, None, Some(revealed)));
            }
            RuinsRewardType::Swordsman => {
                let tribe_type = state.tribes.get(&pov_id).map(|t| t.tribe_type).unwrap_or_default();
                if is_water {
                    // Veteran Rammer
                    let (ship, passenger) = ruin_ship(tribe_type);
                    if let Ok(res) =
                        crate::actions::units::summon_unit(state, ship, tile_idx, false, false)
                    {
                        undos.push(res.undo);
                        if let Some(u) = crate::functions::get_unit_at_mut(state, tile_idx) {
                            u.veteran = true;
                            u.health = crate::functions::get_unit_max_health(u);
                            if passenger.is_some() {
                                u.passenger_type = passenger;
                            }
                        }
                        if let Some(p) = passenger {
                            undos.push(score_ruin_passenger(state, pov_id, p));
                        }
                    }
                } else {
                    let unit_type =
                        crate::settings::technology::tribe_unit(UnitType::Swordsman, tribe_type);
                    if let Ok(res) =
                        crate::actions::units::summon_unit(state, unit_type, tile_idx, false, false)
                    {
                        undos.push(res.undo);
                        if let Some(u) = crate::functions::get_unit_at_mut(state, tile_idx) {
                            u.veteran = true;
                            u.health = crate::functions::get_unit_max_health(u);
                        }
                    }
                }
            }
            RuinsRewardType::City => {
                // Aquarion Lost City. Rules v123 (Polytopia-Bot plan 11 amendment 3): polytopia-sim's.
                undos.push(found_lost_city(state, pov_id, tile_idx));
            }
            _ => {}
        }

        return chain_undos(undos);
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): a ruin on open ocean gives a tribe with the Flooded
    // ability a Lost City, before any draw (polytopia-sim's `ruins_reward`, above version 119).
    if lost_city_due(state, pov_id, tile_idx) {
        undos.push(found_lost_city(state, pov_id, tile_idx));
        return chain_undos(undos);
    }

    // --- Dynamic/RNG logic if no hint provided ---
    // Type definition to help compiler unify closures
    type RuinRewardFn = Box<dyn FnOnce(&mut GameState) -> UndoCallback>;
    let mut possible_rewards: Vec<RuinRewardFn> = Vec::new();

    // 1. Resources (10 Stars) - Always available
    possible_rewards.push(Box::new(|s: &mut GameState| -> UndoCallback {
        if s.settings._verbose {
            s._messages.push("Ruin reward: 10 Stars! ⭐".to_string());
        }
        gain_stars(s, 10)
    }) as RuinRewardFn);

    // 2. Scrolls of Wisdom (Free Tech) - Only if researchable
    if let Some(tribe) = state.tribes.get(&pov_id) {
        let researchable = crate::settings::technology::get_researchable_techs(
            &tribe.tech_vanilla,
            tribe.tribe_type,
        );

        if !researchable.is_empty() {
            possible_rewards.push(Box::new(move |s: &mut GameState| -> UndoCallback {
                let mut seed = s.settings.seed;
                let r = next_rng_xxhash(&mut seed, s.initial_seed);
                s.settings.seed = seed;

                let index = (r as usize) % researchable.len();
                let picked = researchable[index];

                if s.settings._verbose {
                    s._messages
                        .push(format!("Ruin reward: Discovered {:?}! 💡", picked));
                }
                unlock_tech(s, picked, true).unwrap_or_else(|_| Box::new(|_| {}))
            }) as RuinRewardFn);
        }
    }

    // 3. Population (3 Population to capital) - Only if owns a capital
    if let Some(cap) = get_best_capital(state, pov_id) {
        let cap_tile_idx = cap.idx;
        possible_rewards.push(Box::new(move |s: &mut GameState| -> UndoCallback {
            if s.settings._verbose {
                s._messages
                    .push("Ruin reward: Population growth! 👨‍👩‍👧‍👦".to_string());
            }
            crate::actions::city::add_population(s, cap_tile_idx, 3)
        }) as RuinRewardFn);
    }

    // 4. Explorer (Free Explorer) - If nearby is fog AND not a Mountain
    let ruin_tile = state.tiles.get(&tile_idx).unwrap();
    let is_mountain = ruin_tile.terrain_type == TerrainType::Mountain;
    let is_water = ruin_tile.is_water_terrain();

    let mut can_discovery = !is_mountain;

    // Cymanti cannot get Explorer on Water
    if let Some(t) = state.tribes.get(&pov_id) {
        if t.tribe_type == TribeType::Cymanti && is_water {
            can_discovery = false;
        }
    }

    if can_discovery {
        let mut fog_nearby = false;
        let around = get_adjacent_indices(state, tile_idx, 2); // 5x5
        for &idx in &around {
            if !crate::functions::is_tile_explored(state, idx, pov_id) {
                fog_nearby = true;
                break;
            }
        }
        if fog_nearby {
            let tiles_hint = revealed_tiles_hint.clone();
            possible_rewards.push(Box::new(move |s: &mut GameState| -> UndoCallback {
                if s.settings._verbose {
                    s._messages.push("Ruin reward: Explorer! 🧭".to_string());
                }
                let revealed = if let Some(tiles) = tiles_hint {
                    tiles
                } else {
                    let (_, r) = crate::actions::discovery::predict_explorer(s, tile_idx);
                    r
                };
                discover_tiles(s, pov_id, None, Some(revealed))
            }) as RuinRewardFn);
        }
    }

    // 5. Units (Veteran Swordsman or Rammer)
    let ruin_tribe = state.tribes.get(&pov_id).map(|t| t.tribe_type).unwrap_or_default();
    if is_water {
        // Veteran Rammer (carrying Warrior)
        let (ship, passenger) = ruin_ship(ruin_tribe);
        possible_rewards.push(Box::new(move |s: &mut GameState| -> UndoCallback {
            let mut undos = Vec::new();
            if s.settings._verbose {
                s._messages
                    .push("Ruin reward: Veteran Rammer (Warrior)! ⛵".to_string());
            }

            match crate::actions::units::summon_unit(s, ship, tile_idx, false, false) {
                Ok(res) => {
                    undos.push(res.undo);
                    // Make veteran and add passenger
                    if let Some(u) = crate::functions::get_unit_at_mut(s, tile_idx) {
                        let old_vet = u.veteran;
                        let old_hp = u.health;
                        let old_pass = u.passenger_type;

                        u.veteran = true;
                        u.health = crate::functions::get_unit_max_health(u);
                        if passenger.is_some() {
                            u.passenger_type = passenger;
                        }

                        undos.push(Box::new(move |st: &mut GameState| {
                            if let Some(u) = crate::functions::get_unit_at_mut(st, tile_idx) {
                                u.veteran = old_vet;
                                u.health = old_hp;
                                u.passenger_type = old_pass;
                            }
                        }) as UndoCallback);
                        if let Some(p) = passenger {
                            undos.push(score_ruin_passenger(s, pov_id, p));
                        }
                    }
                }
                Err(_) => {}
            }
            chain_undos(undos)
        }) as RuinRewardFn);
    } else {
        // Veteran Swordsman
        let unit_type = crate::settings::technology::tribe_unit(UnitType::Swordsman, ruin_tribe);

        possible_rewards.push(Box::new(move |s: &mut GameState| -> UndoCallback {
            let mut undos = Vec::new();
            if s.settings._verbose {
                s._messages
                    .push(format!("Ruin reward: Veteran {:?}! ⚔️", unit_type));
            }
            match crate::actions::units::summon_unit(s, unit_type, tile_idx, false, false) {
                Ok(res) => {
                    undos.push(res.undo);
                    if let Some(u) = crate::functions::get_unit_at_mut(s, tile_idx) {
                        let old_vet = u.veteran;
                        let old_hp = u.health;

                        u.veteran = true;
                        u.health = crate::functions::get_unit_max_health(u);

                        undos.push(Box::new(move |st: &mut GameState| {
                            if let Some(u) = crate::functions::get_unit_at_mut(st, tile_idx) {
                                u.veteran = old_vet;
                                u.health = old_hp;
                            }
                        }) as UndoCallback);
                    }
                }
                Err(_) => {}
            }
            chain_undos(undos)
        }) as RuinRewardFn);
    }

    // Pick one reward using Seed RNG
    if !possible_rewards.is_empty() {
        let r = next_rng_xxhash(&mut current_seed, state.initial_seed);
        let index = (r as usize) % possible_rewards.len();

        let reward_fn = possible_rewards.remove(index);

        state.settings.seed = current_seed;
        undos.push(reward_fn(state));
    }

    chain_undos(undos)
}
