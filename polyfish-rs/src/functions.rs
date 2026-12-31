//! Core game functions and utilities
//!
//! This module contains the helper functions for querying and manipulating game state.

/// Check if a tile is in the player's own territory
pub fn is_in_own_territory(state: &GameState, idx: i32, owner: i32) -> bool {
    let result = state
        .tiles
        .get(&idx)
        .map(|t| t.owner == owner)
        .unwrap_or(false);
    // if idx == 147 {
    //     println!(
    //         "🐛 Tile 147, Owner={}, QueryOwner={}, Result={}",
    //         state.tiles.get(&idx).map(|t| t.owner).unwrap_or(-1),
    //         owner,
    //         result
    //     );
    // }
    result
}

use crate::coords::Coords;
use crate::settings::get_unit_setting;
use crate::settings::has_technology;
use crate::states::*;
use crate::types::*;

mod map_bounds;
pub use map_bounds::is_in_bounds;

/// Get the current player's tribe (POV = Point of View)
pub fn get_pov_tribe(state: &GameState) -> Option<&TribeState> {
    state.tribes.get(&state.settings.current_player_turn_id)
}

/// Get the current player's tribe mutably
pub fn get_pov_tribe_mut(state: &mut GameState) -> Option<&mut TribeState> {
    state.tribes.get_mut(&state.settings.current_player_turn_id)
}

/// Check if the game is over
pub fn is_game_over(state: &GameState) -> bool {
    if state.settings._game_over {
        return true;
    }

    // Count alive tribes
    let alive_count = state
        .tribes
        .values()
        .filter(|t| t.killed_turn <= 0 && t.resigned_turn <= 0)
        .count();

    // Game over if only one tribe left
    if alive_count <= 1 {
        return true;
    }

    // Check turn limit as a safety boundary for all modes (prevents infinite training games)
    if state.settings.turn > state.settings.max_turns {
        return true;
    }

    false
}

/// Get indices in a plus sign pattern (4 cardinal neighbors)
pub fn get_plus_sign_indices(idx: i32, size: i32) -> Vec<i32> {
    let mut indices = Vec::new();
    let (x, y) = (idx % size, idx / size);

    if x > 0 {
        indices.push(idx - 1);
    }
    if x < size - 1 {
        indices.push(idx + 1);
    }
    if y > 0 {
        indices.push(idx - size);
    }
    if y < size - 1 {
        indices.push(idx + size);
    }

    indices
}

/// Get indices in a square pattern (radius R, includes center)
pub fn get_square_indices(idx: i32, radius: i32, size: i32) -> Vec<i32> {
    let mut indices = Vec::new();
    let cx = idx % size;
    let cy = idx / size;
    for y in (cy - radius)..=(cy + radius) {
        for x in (cx - radius)..=(cx + radius) {
            if x >= 0 && x < size && y >= 0 && y < size {
                indices.push(y * size + x);
            }
        }
    }
    indices
}

/// Calculate chebyshev distance between two flat indices
pub fn get_chebyshev_distance(a: i32, b: i32, size: i32) -> i32 {
    fn abs(delta: i32) -> i32 {
        if delta < 0 { 0i32 - delta } else { delta }
    }
    let (ax, ay) = (a % size, a / size);
    let (bx, by) = (b % size, b / size);
    abs(ax - bx).max(abs(ay - by))
}

/// Calculate squared euclidean distance between two flat indices (avoids sqrt)
pub fn get_squared_euclidean_distance(a: i32, b: i32, size: i32) -> i32 {
    let (ax, ay) = (a % size, a / size);
    let (bx, by) = (b % size, b / size);
    let dx = ax - bx;
    let dy = ay - by;
    dx * dx + dy * dy
}

/// Get adjacent tile indices
pub fn get_adjacent_indices(state: &GameState, idx: i32, range: i32) -> Vec<i32> {
    adjacent_indices(state.settings.size, idx, range).collect()
}

pub(crate) fn adjacent_indices(size: i32, idx: i32, range: i32) -> impl Iterator<Item = i32> {
    let coords = Coords::from_index(idx, size);
    let xs = (coords.x - range).max(0)..=(coords.x + range).min(size - 1);
    let ys = (coords.y - range).max(0)..=(coords.y + range).min(size - 1);
    ys.flat_map(move |y| {
        xs.clone()
            .filter(move |&x| x != coords.x || y != coords.y)
            .map(move |x| y * size + x)
    })
}

/// Get adjacent tiles
pub fn get_adjacent_tiles<'a>(state: &'a GameState, idx: i32, range: i32) -> Vec<&'a TileState> {
    get_adjacent_indices(state, idx, range)
        .into_iter()
        .filter_map(|i| state.tiles.get(&i))
        .collect()
}
/// Check if a resource type is visible to a tribe (based on tech requirements)
pub fn is_resource_visible_to_tribe(
    state: &GameState,
    resource_type: ResourceType,
    tribe_id: PlayerId,
    idx: Option<i32>,
) -> bool {
    use crate::settings::technology::has_technology;
    use crate::types::TechnologyType;

    let tribe = match state.tribes.get(&tribe_id) {
        Some(t) => t,
        None => return false,
    };

    // Check FOW: must be explored by current player to see resources
    if idx.is_some() && !is_tile_explored(state, idx.unwrap(), tribe_id) {
        return false;
    }

    // Cannot see the resource if its blocked by a structure
    if idx.is_some() && get_structure_at(state, idx.unwrap()).is_some() {
        return false; // strict? should be only ruins but visually its the same thing
    }

    // Rules v123 (Polytopia-Bot plan 11, row V1): a resource shows once its improvement is unlocked or
    // unlockable. Fruit, game and fish always; crop and metal with any tech of their branch; starfish from Sailing.
    let has = |t: TechnologyType| has_technology(&tribe.tech_vanilla, t);
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti; polytopia-sim's `resource_visible_to`): Cymanti's Farming
    // unlocks Fungi, which needs spores, in place of the Farm, which needs crop; so Cymanti sees spores (Farming is a
    // starting technology) and never crop, and no other tribe sees spores.
    let cymanti = tribe.tribe_type == crate::types::TribeType::Cymanti;
    match resource_type {
        ResourceType::Fruit | ResourceType::Game | ResourceType::Fish | ResourceType::None => true,
        ResourceType::Spores => cymanti,
        ResourceType::Crop if cymanti => false,
        ResourceType::Crop => {
            has(TechnologyType::Organization)
                || has(TechnologyType::Farming)
                || has(TechnologyType::Construction)
        }
        ResourceType::Metal => {
            has(TechnologyType::Climbing)
                || has(TechnologyType::Mining)
                || has(TechnologyType::Smithery)
        }
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): Polaris's Starfishing comes with Polar Warfare, after
        // Sledding.
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): and Aquarion's after Marine Life, in Sailing's place.
        ResourceType::Starfish => {
            has(TechnologyType::Sailing)
                || has(TechnologyType::Navigation)
                || has(TechnologyType::Sledding)
                || has(TechnologyType::PolarWarfare)
                || has(TechnologyType::MarineLife)
        }
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): Aqua Crop shows to Aquarion from Aqua Fishing (the
        // Aquafarm comes with Aquaculture, one technology on), and to no other tribe. Before, with Free Diving.
        ResourceType::AquaCrop => has(TechnologyType::AquaFishing) || has(TechnologyType::Aquaculture),
    }
}

/// Get resource at a tile (respects tech visibility and FOW for current player)
pub fn get_resource_at(state: &GameState, idx: i32) -> Option<ResourceType> {
    let pov_id = state.settings.current_player_turn_id;

    let resource_type = state
        .resources
        .get(&idx)
        .and_then(|r| r.as_ref())
        .map(|r| r.resource_type)?;

    // Check tech visibility for current player
    if is_resource_visible_to_tribe(state, resource_type, pov_id, Some(idx)) {
        Some(resource_type)
    } else {
        None
    }
}

/// Get structure at a tile
pub fn get_structure_at(state: &GameState, idx: i32) -> Option<&StructureState> {
    state.structures.get(&idx).and_then(|s| s.as_ref())
}

/// Get structure type at a tile
pub fn get_structure_type_at(state: &GameState, idx: i32) -> Option<StructureType> {
    get_structure_at(state, idx).map(|s| s.structure_type)
}

/// Find unit at a tile index
pub fn get_unit_at<'a>(state: &'a GameState, idx: i32) -> Option<&'a UnitState> {
    for tribe in state.tribes.values() {
        for unit in &tribe.units {
            if unit.coords.idx == idx {
                // // Skip ships - return the passenger conceptually
                // let setting = get_unit_setting(unit.unit_type);
                // if setting.skills.contains(&SkillType::Carry) {
                //     if let Some(passenger) = unit.passenger_type {
                //         if passenger != UnitType::None {
                //             continue; // The "true" unit is the passenger
                //         }
                //     }
                // }
                return Some(unit);
            }
        }
    }
    None
}

/// Find the actual unit at a tile (including ships, not just passengers)
pub fn get_true_unit_at<'a>(state: &'a GameState, idx: i32) -> Option<&'a UnitState> {
    for tribe in state.tribes.values() {
        for unit in &tribe.units {
            if unit.coords.idx == idx {
                return Some(unit);
            }
        }
    }
    None
}

/// Find unit at a tile index (mutable)
pub fn get_unit_at_mut<'a>(state: &'a mut GameState, idx: i32) -> Option<&'a mut UnitState> {
    for tribe in state.tribes.values_mut() {
        for unit in &mut tribe.units {
            if unit.coords.idx == idx {
                return Some(unit);
            }
        }
    }
    None
}

/// Get city at a tile index
pub fn get_city_at<'a>(state: &'a GameState, idx: i32) -> Option<&'a CityState> {
    for tribe in state.tribes.values() {
        for city in &tribe.cities {
            if city.idx == idx {
                return Some(city);
            }
        }
    }
    None
}

/// Get the city that owns a tile
pub fn get_city_owning_tile<'a>(state: &'a GameState, idx: i32) -> Option<&'a CityState> {
    let tile = state.tiles.get(&idx)?;
    let ruling_coords = tile.ruling_city_coords.as_ref()?;
    get_city_at(state, ruling_coords.idx)
}

/// Get enemy unit at a tile (not matching given owner)
/// Check if a player is an enemy of another player
pub fn is_enemy(state: &GameState, pov: PlayerId, other: PlayerId) -> bool {
    if pov == other || other == 0 {
        return false;
    }
    !is_at_peace(state, pov, other)
}

pub fn get_enemy_at<'a>(
    state: &'a GameState,
    idx: i32,
    not_owner: PlayerId,
) -> Option<&'a UnitState> {
    get_unit_at(state, idx).filter(|u| {
        is_enemy(state, not_owner, u.owner) && !u.effects.contains(&UnitEffect::Invisible)
    })
}

pub fn get_true_enemy_at<'a>(
    state: &'a GameState,
    idx: i32,
    not_owner: PlayerId,
) -> Option<&'a UnitState> {
    get_true_unit_at(state, idx).filter(|u| is_enemy(state, not_owner, u.owner))
}

/// Check if a unit has an effect
pub fn has_effect(unit: &UnitState, effect: UnitEffect) -> bool {
    unit.effects.contains(&effect)
}

/// Check if a unit has a skill.
///
/// Rules v123 (Polytopia-Bot plan 11, rows U5 and U16): a boat never uses its passenger's skills (Dash, Escape,
/// Persist, Heal Others, ...); only its own type counts, as in T3. Promotion is judged by the passenger instead
/// (`is_promotable`, row U4).
pub fn has_skill(unit: &UnitState, skill: SkillType) -> bool {
    crate::settings::units::has_skill(unit.unit_type, skill)
}

/// Rules v123 (Polytopia-Bot plan 11, row U4): a unit with 3 kills that is not yet a veteran can be promoted unless
/// it is Static; a boat is judged by its passenger, so a Warrior on a boat can be promoted (T3's `promotable`).
pub fn is_promotable(unit: &UnitState) -> bool {
    let judged = unit.passenger_type.unwrap_or(unit.unit_type);
    !unit.veteran && unit.kills >= 3 && !crate::settings::units::has_skill(judged, SkillType::Static)
}

/// Check if a unit is considered "Amphibious"
pub fn is_amphibious(unit: &UnitState) -> bool {
    has_skill(unit, SkillType::Amphibious)
}

/// Get the maximum health of a unit (accounting for veteran status and pass-through)
pub fn get_unit_max_health(unit: &UnitState) -> f32 {
    // Health is determined by the passenger (inner unit) if available
    let u_type = unit.passenger_type.unwrap_or(unit.unit_type);
    let mut health = crate::settings::units::get_unit_setting(u_type).health;
    if health < 0.0 {
        health = 10.0;
    }
    if unit.veteran {
        health += 5.0;
    }
    health
}

/// Get unit attack strength (accounting for Boost)
pub fn get_unit_attack(state: &GameState, unit: &UnitState) -> f32 {
    let mut atk = crate::settings::units::get_unit_setting(unit.unit_type).attack;

    // If the unit type itself has no attack (like Transportship), inherit from passenger
    if atk < 0.0 {
        if let Some(passenger) = unit.passenger_type {
            atk = crate::settings::units::get_unit_setting(passenger).attack;
        }
    }

    if has_effect(unit, UnitEffect::Boosted) && state.settings.version < 115 {
        atk += 0.5;
    }
    atk
}

/// Get unit defense strength (accounting for Poison)
pub fn get_unit_defense(unit: &UnitState) -> f32 {
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): poison halves the defence bonus only
    // (`get_defense_bonus`, polytopia-sim's `defence_bonus`); it no longer also cut the defence by 30%.
    crate::settings::units::get_unit_setting(unit.unit_type).defense
}

/// Get unit movement (accounting for Boost, Poison, and Skate)
pub fn get_unit_movement(state: &GameState, unit: &UnitState) -> i32 {
    let mut movement = crate::settings::units::get_unit_setting(unit.unit_type).movement;

    // Boost bonus
    if has_effect(unit, UnitEffect::Boosted) {
        movement += 1;
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `movement_points` from version 115. Swift
    // or Bubble adds one more; a poisoned unit then moves `max(movement, 2) - 1` (1 stays 1, more drops by 1).
    if has_effect(unit, UnitEffect::Swift) || has_effect(unit, UnitEffect::Bubble) {
        movement += 1;
    }
    if has_effect(unit, UnitEffect::Poison) && movement > 0 {
        movement = movement.max(2) - 1;
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris; polytopia-sim's `movement_points`): Skate adds no
    // movement (a skater's own is larger); before, it added 1 when the unit stood on ice.
    let _ = state;
    movement
}

/// Get tech cost tier from a technology
pub fn get_tech_tier(tech_type: TechnologyType) -> i32 {
    crate::settings::technology::technology_setting(tech_type)
        .tier
        .unwrap_or(1)
}

/// Get defense bonus multiplier for a unit on its current tile
pub fn get_defense_bonus(state: &GameState, unit: &UnitState) -> f32 {
    // Poisoned units can now receive defense bonuses (defense is just reduced)

    let tribe = state.tribes.get(&unit.owner).unwrap();
    let tile = state.tiles.get(&unit.coords.idx).unwrap();

    let bonus = match tile.terrain_type {
        TerrainType::Water | TerrainType::Ocean => {
            // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion's registered set): Aquatism itself, not a
            // tribe's replacement (polytopia-sim's tech data: Polaris's Polarism unlocks no defence bonus). Before,
            // Polarism gave Polaris units 1.5 on water.
            if crate::settings::technology::has_technology(&tribe.tech_vanilla, TechnologyType::Aquatism) {
                1.5
            } else {
                1.0
            }
        }
        TerrainType::Forest => {
            let archery = crate::settings::technology::resolve_tech_for_tribe(
                TechnologyType::Archery,
                tribe.tribe_type,
            );
            if crate::settings::technology::has_technology(&tribe.tech_vanilla, archery) {
                1.5
            } else {
                1.0
            }
        }
        TerrainType::Mountain => {
            let climbing = crate::settings::technology::resolve_tech_for_tribe(
                TechnologyType::Climbing,
                tribe.tribe_type,
            );
            if crate::settings::technology::has_technology(&tribe.tech_vanilla, climbing) {
                1.5
            } else {
                1.0
            }
        }
        _ => {
            // City defense: applies to friendly units (owner or ally) with Fortify skill
            if let Some(city) = get_city_at(state, unit.coords.idx) {
                // Must be a friendly city and require skill
                if has_skill(unit, SkillType::Fortify)
                    && !is_enemy_city(state, city.idx, unit.owner)
                {
                    if city.has_walls() { 4.0 } else { 1.5 }
                } else {
                    1.0
                }
            } else {
                1.0
            }
        }
    };

    // Poison halves the bonus as the game does in tenths, rounding down (polytopia-sim's `defence_bonus`: 40 to 20, 15
    // to 7, 10 to 5). Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): 1.5 becomes 0.7 (it was 0.75).
    if has_effect(unit, UnitEffect::Poison) {
        if bonus == 4.0 {
            return 2.0;
        } else if bonus == 1.5 {
            return 0.7;
        } else {
            return 0.5;
        }
    }

    bonus
}

/// Get city production (stars per turn)
/// A city's own income per turn: its production, the capital's star and the special tribes' buildings, less one per
/// point of negative progress, down to 0. Markets are paid apart ([`get_market_income`]).
///
/// Rules v123 (Polytopia-Bot plan 11, rows E1, E2 and B13): any other player's unit on the city, a hidden one too, stops
/// the city's income (it was a visible enemy only), and neither that nor negative progress touches the markets, which
/// are no longer part of the city's income.
pub fn get_city_production(state: &GameState, city: &CityState) -> i32 {
    // Any other player's unit on the city stops its work (T3's `structures::income`), and so does a riot (rules v123,
    // Polytopia-Bot plan 11, row C3)
    if city.riot || get_true_unit_at(state, city.idx).is_some_and(|u| u.owner != city.owner) {
        return 0;
    }

    let mut prod = city.production;
    // Capitals get a +1 star bonus
    if let Some(tile) = state.tiles.get(&city.idx) {
        if tile.capital_of == city.owner && tile.capital_of != 0 {
            prod += 1;
            // Rules v123 (Polytopia-Bot plan 11, row D6): the host's share of every embassy with it is part of its own
            // capital's work, so a siege, a riot and negative progress cut it too (T3's `structures::income`).
            prod += state
                .tribes
                .keys()
                .filter(|&&builder| builder != city.owner)
                .map(|&builder| embassy_pay(state, builder, city.owner))
                .sum::<i32>();
        }
    }

    // Clathrus and Market bonuses
    for &idx in &city._territory {
        if let Some(structure) = crate::functions::get_structure_at(state, idx) {
            // Adjacency Bonuses
            match structure.structure_type {
                // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): the Clathrus pays on its own
                // (`get_clathrus_income`).
                StructureType::IceBank => {
                    // 2 stars a level: a level for every 20 frozen tiles on the map, at most 30 (read live, as
                    // polytopia-sim's income does).
                    prod += 2 * crate::actions::freeze::ice_bank_level(state);
                }
                // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): the Sanctuary pays on its own
                // (`get_sanctuary_income`).
                _ => {}
            }
        }
    }

    // Apply income penalty for negative population (-1 star per turn per red bar, minimum 0)
    if city.progress < 0 {
        prod = (prod + city.progress).max(0);
    }

    prod
}

/// Get total production for a list of cities: their own income plus the markets of their owner.
pub fn get_total_production(state: &GameState, cities: &[CityState]) -> i32 {
    // Rules v123 (Polytopia-Bot plan 11, row D6): the owner's embassies pay it on their own.
    let (markets, embassies, sanctuaries, clathri) = cities.first().map_or((0, 0, 0, 0), |c| {
        (
            get_market_income(state, c.owner),
            get_embassy_income(state, c.owner),
            get_sanctuary_income(state, c.owner),
            get_clathrus_income(state, c.owner),
        )
    });
    cities
        .iter()
        .map(|c| get_city_production(state, c))
        .sum::<i32>()
        + markets
        + embassies
        + sanctuaries
        + clathri
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): every Sanctuary on a tile `owner` owns pays its level in
/// stars, on its own like a Market: a siege, a riot or negative progress in its city does not stop it (polytopia-sim's
/// `tile_work`: a building that is not a city earns its work, 1, times its level). Before, it was part of its city's
/// income and counted game on any neighbour of the same owner, built on or not.
pub fn get_sanctuary_income(state: &GameState, owner: PlayerId) -> i32 {
    let stars = crate::settings::structures::get_structure_setting(StructureType::Sanctuary).reward_stars;
    state
        .structures
        .iter()
        .filter(|(idx, structure)| {
            structure
                .as_ref()
                .is_some_and(|s| s.structure_type == StructureType::Sanctuary)
                && state.tiles.get(idx).is_some_and(|t| t.owner == owner)
        })
        .map(|(&idx, _)| sanctuary_level(state, idx) * stars)
        .sum()
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): a Sanctuary's level is the number of its neighbours of the
/// same owner that hold game and no building, at most 8 (polytopia-sim's `adjacency_bonus` for an adjacency resource
/// and `improvement_level`'s cap at the improvement's `max_level`).
pub fn sanctuary_level(state: &GameState, idx: i32) -> i32 {
    const SANCTUARY_MAX_LEVEL: i32 = 8;
    let owner = state.tiles.get(&idx).map_or(0, |t| t.owner);
    let count = get_adjacent_indices(state, idx, 1)
        .into_iter()
        .filter(|&j| {
            state.tiles.get(&j).is_some_and(|t| t.owner == owner)
                && state
                    .resources
                    .get(&j)
                    .and_then(|r| r.as_ref())
                    .is_some_and(|r| r.resource_type == ResourceType::Game)
                && get_structure_at(state, j).is_none()
        })
        .count() as i32;
    count.min(SANCTUARY_MAX_LEVEL)
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): every Clathrus on a tile `owner` owns pays its level in stars,
/// on its own like a Market: the number of its neighbours of the same owner that hold a Fungi (polytopia-sim's
/// `tile_work` with the rules data's `work` 1, `simple` adjacency to Fungi, at most 8). Before, a Clathrus was part of its
/// city's income and paid a star per neighbouring Algae of the same owner.
pub fn get_clathrus_income(state: &GameState, owner: PlayerId) -> i32 {
    let stars = crate::settings::structures::get_structure_setting(StructureType::Clathrus).reward_stars;
    state
        .structures
        .iter()
        .filter(|(idx, structure)| {
            structure
                .as_ref()
                .is_some_and(|s| s.structure_type == StructureType::Clathrus)
                && state.tiles.get(idx).is_some_and(|t| t.owner == owner)
        })
        .map(|(&idx, _)| production_level(state, idx).unwrap_or(0).min(8) * stars)
        .sum()
}

/// Rules v123 (Polytopia-Bot plan 11, row B13): every Market on a tile `owner` owns pays its level in stars, on its own:
/// a siege or negative progress in its city does not stop it (T3's `structures::income`). Before, each Market added
/// 1 star per neighbouring Sawmill, Windmill or Forge of any owner, whatever its level, to its city's income.
pub fn get_market_income(state: &GameState, owner: PlayerId) -> i32 {
    let stars = crate::settings::structures::get_structure_setting(StructureType::Market).reward_stars;
    state
        .structures
        .iter()
        .filter(|(idx, structure)| {
            structure
                .as_ref()
                .is_some_and(|s| s.structure_type == StructureType::Market)
                && state.tiles.get(idx).is_some_and(|t| t.owner == owner)
        })
        .map(|(&idx, _)| market_level(state, idx, |i| structure_level_at(state, i)) * stars)
        .sum()
}

/// The stored level of the structure on `idx` (0 without one).
fn structure_level_at(state: &GameState, idx: i32) -> i32 {
    get_structure_at(state, idx).map_or(0, |s| s.level)
}

/// Rules v123 (Polytopia-Bot plan 11, row B13): a Market's level, given the levels of the structures around it: the sum,
/// over the neighbours of the same owner that hold a Sawmill, Windmill or Forge, of that neighbour's level (at least
/// 1), at most 8 (T3's `structures::market_level`).
pub fn market_level(state: &GameState, idx: i32, level: impl Fn(i32) -> i32) -> i32 {
    const MARKET_MAX_LEVEL: i32 = 8;
    let owner = state.tiles.get(&idx).map_or(0, |t| t.owner);
    if owner <= 0 {
        return 0;
    }
    let feeders = &crate::settings::structures::get_structure_setting(StructureType::Market).adjacent_types;
    let sum: i32 = get_adjacent_indices(state, idx, 1)
        .into_iter()
        .filter(|&j| {
            state.tiles.get(&j).is_some_and(|t| t.owner == owner)
                && get_structure_at(state, j).is_some_and(|s| feeders.contains(&s.structure_type))
        })
        .map(|j| level(j).max(1))
        .sum();
    sum.min(MARKET_MAX_LEVEL)
}

/// Rules v123 (Polytopia-Bot plan 11, rows B13 and B14): the level of a Windmill, Sawmill or Forge on `idx` is the
/// number of its neighbours of the same owner holding the structure it needs (Farm, Lumber Hut, Mine); T3's
/// `structures::production_levels`. Returns `None` for any other structure.
pub fn production_level(state: &GameState, idx: i32) -> Option<i32> {
    let structure = get_structure_at(state, idx)?;
    if structure.structure_type == StructureType::Market {
        return None;
    }
    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): a Sanctuary's stored level follows the game around it.
    if structure.structure_type == StructureType::Sanctuary {
        return Some(sanctuary_level(state, idx));
    }
    let needs = &crate::settings::structures::get_structure_setting(structure.structure_type).adjacent_types;
    if needs.is_empty() {
        return None;
    }
    let owner = state.tiles.get(&idx).map_or(0, |t| t.owner);
    if owner <= 0 {
        return Some(0);
    }
    Some(
        get_adjacent_indices(state, idx, 1)
            .into_iter()
            .filter(|&j| {
                state.tiles.get(&j).is_some_and(|t| t.owner == owner)
                    && get_structure_at(state, j).is_some_and(|s| needs.contains(&s.structure_type))
            })
            .count() as i32,
    )
}

/// Get total tribe SPT (stars per turn)
pub fn get_tribe_spt(state: &GameState, tribe: &TribeState) -> i32 {
    get_total_production(state, &tribe.cities)
}

/// Check if two tribes are at peace
pub fn is_at_peace(state: &GameState, tribe_a: PlayerId, tribe_b: PlayerId) -> bool {
    if let Some(tribe) = state.tribes.get(&tribe_a) {
        if let Some(relation) = tribe.relations.get(&tribe_b) {
            return relation.state == 1;
        }
    }
    false
}

/// The health `owner`'s unit on tile `idx` recovers (Recover, or resting through a turn): 4 in its own territory or,
/// rules v123 (Polytopia-Bot plan 11, row D5, found by the rules gate with peace offers on), a peace partner's, else 2
/// (T3's `core::recover` and the end of turn's "get heal amount").
pub fn recover_amount(state: &GameState, idx: i32, owner: PlayerId) -> f32 {
    let territory_owner = state.tiles.get(&idx).map_or(0, |t| t.owner);
    let friendly = territory_owner == owner
        || (territory_owner > 0 && is_at_peace(state, owner, territory_owner));
    if friendly { 4.0 } else { 2.0 }
}

/// Rules v123 (Polytopia-Bot plan 11, row D5, found by the rules gate with peace offers on): a Port on a tile owned by
/// `tile_owner` lets `unit_owner`'s land units embark there: its own, or a peace partner's when `unit_owner` can embark
/// (Fishing; never Cymanti), as T3's `kernels::movement_flags` (`MV_OWN_PORT`). Pushes and advances after a kill still
/// need the mover's own Port (T3's `push_step` and battle results).
///
/// Rules v123 (plan 11 amendment 3, Cymanti): a tribe whose Fishing unlocks no Port never embarks, at its own Port
/// either (polytopia-sim: embarking needs a known technology that unlocks the Port for the tribe; Cymanti's unlocks Algae).
pub fn port_serves(state: &GameState, tile_owner: PlayerId, unit_owner: PlayerId) -> bool {
    let has_ports = state.tribes.get(&unit_owner).is_none_or(|tribe| {
        crate::settings::structures::tribe_structure(StructureType::Port, tribe.tribe_type)
            == Some(StructureType::Port)
    });
    if tile_owner == unit_owner {
        return has_ports;
    }
    if tile_owner <= 0 || !is_at_peace(state, unit_owner, tile_owner) {
        return false;
    }
    state.tribes.get(&unit_owner).is_some_and(|tribe| {
        let fishing = crate::settings::technology::resolve_tech_for_tribe(
            TechnologyType::Fishing,
            tribe.tribe_type,
        );
        tribe.tribe_type != TribeType::Cymanti && has_technology(&tribe.tech_vanilla, fishing)
    })
}

/// Rules v123 (Polytopia-Bot plan 11, row D4): `tribe_a`'s relation to `tribe_b` is in the cool-down after a broken
/// peace (T3's `truce_breaker`).
pub fn is_in_cool_down(state: &GameState, tribe_a: PlayerId, tribe_b: PlayerId) -> bool {
    state
        .tribes
        .get(&tribe_a)
        .and_then(|t| t.relations.get(&tribe_b))
        .is_some_and(|r| r.truce_breaker != 0)
}

/// Rules v123 (Polytopia-Bot plan 11, row D5): `other`'s units and cities are out of reach of `owner`'s hostile actions
/// (attacks, captures, infiltration, area damage, freezing, explosions): they are `owner`'s own, or a peace partner's, or
/// in the cool-down after a broken peace (T3's `diplomacy::protected`). Peace alone, without the cool-down, still governs
/// roads, ports, connections and hidden units ([`is_at_peace`]).
pub fn is_protected(state: &GameState, owner: PlayerId, other: PlayerId) -> bool {
    other > 0
        && (owner == other
            || is_at_peace(state, owner, other)
            || is_in_cool_down(state, owner, other))
}

/// Rules v123 (Polytopia-Bot plan 11, rows D3 and D6): `a` and `b` are at war: not at peace, and one of them made a
/// hostile action against the other in the current turn, or in the previous turn while the mover has not yet passed the
/// attacker's place in the turn order (T3's `diplomacy::at_war`: from the attack through the start of the attacker's
/// next turn).
pub fn is_at_war(state: &GameState, a: PlayerId, b: PlayerId) -> bool {
    if is_at_peace(state, a, b) {
        return false;
    }
    let turn = state.settings.turn;
    let mover = state.settings.current_player_turn_id;
    let hostile = |attacker: PlayerId, victim: PlayerId| {
        state
            .tribes
            .get(&attacker)
            .and_then(|t| t.relations.get(&victim))
            .and_then(|r| r.last_hostile_turn)
            .is_some_and(|at| turn == at || (turn == at + 1 && mover <= attacker))
    };
    hostile(a, b) || hostile(b, a)
}

/// Rules v123 (Polytopia-Bot plan 11, row D3): whether `builder` has an embassy with `host`.
pub fn has_embassy(state: &GameState, builder: PlayerId, host: PlayerId) -> bool {
    state
        .tribes
        .get(&builder)
        .and_then(|t| t.relations.get(&host))
        .is_some_and(|r| r.embassy_level > 0)
}

/// Rules v123 (Polytopia-Bot plan 11, row D6): what `builder`'s embassy with `host` pays each of them per turn: 2 stars,
/// 4 at peace, nothing while the two are at war or without the embassy (T3's `structures::income`, "get income from
/// embassy").
pub fn embassy_pay(state: &GameState, builder: PlayerId, host: PlayerId) -> i32 {
    if !has_embassy(state, builder, host) || is_at_war(state, builder, host) {
        return 0;
    }
    if is_at_peace(state, builder, host) {
        4
    } else {
        2
    }
}

/// Rules v123 (Polytopia-Bot plan 11, row D6): the builder's share of its embassies: each pays from its host's own
/// capital while the host holds it and no other player's unit stands on it (T3's `structures::income`).
pub fn get_embassy_income(state: &GameState, builder: PlayerId) -> i32 {
    let Some(tribe) = state.tribes.get(&builder) else {
        return 0;
    };
    tribe
        .relations
        .iter()
        .filter(|(_, r)| r.embassy_level > 0)
        .map(|(&host, _)| host)
        .filter(|&host| {
            host != builder
                && get_capital_city(state, host).is_some_and(|c| {
                    !get_true_unit_at(state, c.idx).is_some_and(|u| u.owner != host)
                })
        })
        .map(|host| embassy_pay(state, builder, host))
        .sum()
}

/// Check if a city is under siege (has enemy unit on its center)
pub fn is_under_siege(state: &GameState, city_idx: i32) -> bool {
    if let Some(tile) = state.tiles.get(&city_idx) {
        return get_enemy_at(state, city_idx, tile.owner).is_some();
    }
    false
}

/// Check if a tile is a city center
pub fn is_city(state: &GameState, idx: i32) -> bool {
    state
        .tiles
        .get(&idx)
        .and_then(|t| t.ruling_city_coords.as_ref())
        .map_or(false, |c| c.idx == idx)
}

/// Check if a tile is an enemy city center
pub fn is_enemy_city(state: &GameState, idx: i32, pov_id: PlayerId) -> bool {
    if !is_city(state, idx) {
        return false;
    }
    state
        .tiles
        .get(&idx)
        .map_or(false, |t| is_enemy(state, pov_id, t.owner))
}

/// Check if a tile is an enemy capital city center
pub fn is_enemy_capital(state: &GameState, idx: i32, pov_id: PlayerId) -> bool {
    if !is_enemy_city(state, idx, pov_id) {
        return false;
    }
    state.tiles.get(&idx).map_or(false, |t| t.capital_of != 0)
}

/// Check if a tile is frozen: Ice, or land of the Polaris climate. Rules v123 (Polytopia-Bot plan 11 amendment 3,
/// Polaris; polytopia-sim's `tile_is_frozen`): water of the Polaris climate (broken ice) is not.
pub fn is_tile_frozen(state: &GameState, idx: i32) -> bool {
    state.tiles.get(&idx).is_some_and(crate::actions::freeze::tile_is_frozen)
}

/// Count total frozen tiles globally
pub fn count_frozen_tiles(state: &GameState) -> i32 {
    let mut count = 0;
    for idx in state.tiles.keys() {
        if is_tile_frozen(state, *idx) {
            count += 1;
        }
    }
    count
}

/// Check if a tile is occupied by a unit
pub fn is_tile_occupied(state: &GameState, idx: i32) -> bool {
    crate::functions::get_unit_at(state, idx).is_some()
}

/// Check if a tile is explored by a player (Fog of War)
pub fn is_tile_explored(state: &GameState, idx: i32, player_id: PlayerId) -> bool {
    if !state.settings._fow {
        return true;
    }
    state
        .tiles
        .get(&idx)
        .map(|t| t.explorers.contains(&player_id))
        .unwrap_or(false)
}

/// Get the capital city of a tribe
pub fn get_capital_city(state: &GameState, player_id: PlayerId) -> Option<&CityState> {
    state.tribes.get(&player_id).and_then(|tribe| {
        tribe.cities.iter().find(|c| {
            state
                .tiles
                .get(&c.idx)
                .map(|t| t.capital_of == player_id)
                .unwrap_or(false)
        })
    })
}

/// Get the "best" capital for a tribe: its own original capital while it holds it, else its city with the lowest
/// tile index. Rules v123 (Polytopia-Bot plan 11, row C1): a captured capital stays its original owner's, so another
/// player's capital is never this tribe's (T3's `structures::current_capital`, "get current capital coordinates").
pub fn get_best_capital(state: &GameState, player_id: PlayerId) -> Option<&CityState> {
    let tribe = state.tribes.get(&player_id)?;
    get_capital_city(state, player_id).or_else(|| tribe.cities.iter().min_by_key(|c| c.idx))
}

/// Get the number of units in a city
pub fn get_city_unit_count(state: &GameState, city: &crate::states::CityState) -> i32 {
    let mut count = 0;
    for tribe in state.tribes.values() {
        for unit in &tribe.units {
            if let Some(home) = &unit.home_coords {
                if home.idx == city.idx {
                    count += 1;
                }
            }
        }
    }
    count
}

/// Calculate a valid position for a forced spawn to push an occupying unit to.
pub fn calculate_pushable_position(state: &GameState, unit: &UnitState) -> Option<i32> {
    if state.settings.facing { pushed_by_facing(state, unit) } else { pushed_by_last_move(state, unit) }
}

/// mlhcorapi fork (Polytopia-Bot plan 50): the way a pushed unit goes, as in the game (polytopia-sim's `push_occupant`):
/// the way it faces, or the opposite way for another player's unit, then the neighbouring directions in turn, to the
/// first tile that it can step onto. A ship at sea keeps the first free land tile for last (T3's engine and
/// polybots-engine; polytopia-sim makes no difference between land and water).
pub fn pushed_by_facing(state: &GameState, unit: &UnitState) -> Option<i32> {
    let size = state.settings.size;
    let base = crate::actions::facing::chain(state, unit).unwrap_or(
        if unit.owner == state.settings.current_player_turn_id { unit.direction } else { (unit.direction + 4) % 8 },
    );
    let water = |idx: i32| {
        state.tiles.get(&idx).is_some_and(|t| matches!(t.terrain_type, TerrainType::Water | TerrainType::Ocean))
    };
    let at_sea = has_skill(unit, SkillType::Carry) && water(unit.coords.idx);
    let mut landing = None;
    for step in [0, -1, 1, -2, 2, -3, 3, 4] {
        let (dx, dy) = crate::actions::facing::DIRECTIONS[(base + step).rem_euclid(8) as usize];
        let (nx, ny) = (unit.coords.x + dx, unit.coords.y + dy);
        if !is_in_bounds(nx, ny, size) {
            continue;
        }
        let idx = ny * size + nx;
        if at_sea && landing.is_none() && !water(idx) && get_true_unit_at(state, idx).is_none() {
            landing = Some(idx);
        } else if crate::moves::pushed_can_reach(state, unit, idx) {
            return Some(idx);
        }
    }
    landing.filter(|&idx| crate::moves::pushed_can_reach(state, unit, idx))
}

/// The rule from before the facings were kept: the last move's direction, or a ranged unit's last target.
pub fn pushed_by_last_move(state: &GameState, unit: &UnitState) -> Option<i32> {
    // Clockwise in the isometric view, starting at screen north.
    const DIRECTIONS: [(i32, i32); 8] = [
        (1, 1),
        (1, 0),
        (1, -1),
        (0, -1),
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, 1),
    ];
    const SEARCH_ORDER: [i32; 8] = [0, -1, 1, -2, 2, -3, 3, 4];

    let size = state.settings.size;
    let Coords { x, y, .. } = unit.coords;
    let facing = unit
        .last_attack_coords
        .filter(|_| get_unit_setting(unit.unit_type).range > 1)
        .map(|target| ((target.x - x).signum(), (target.y - y).signum()))
        .or_else(|| {
            unit.prev_coords.is_valid().then(|| {
                ((x - unit.prev_coords.x).signum(), (y - unit.prev_coords.y).signum())
            })
        })
        .filter(|&direction| direction != (0, 0));

    let preferred = if let Some((dx, dy)) = facing {
        if unit.owner == state.settings.current_player_turn_id {
            (dx, dy)
        } else {
            (-dx, -dy)
        }
    } else {
        // Twice the center coordinate preserves the midpoint on even-sized boards.
        let dx = (size - 1 - 2 * x).signum();
        let dy = (size - 1 - 2 * y).signum();
        if (dx, dy) == (0, 0) { (-1, -1) } else { (dx, dy) }
    };

    let first = DIRECTIONS.iter().position(|&offset| offset == preferred)? as i32;
    for step in SEARCH_ORDER {
        let (dx, dy) = DIRECTIONS[(first + step).rem_euclid(8) as usize];
        let (nx, ny) = (x + dx, y + dy);
        if is_in_bounds(nx, ny, size) {
            let idx = ny * size + nx;
            if is_steppable_for_push(state, unit, idx) {
                return Some(idx);
            }
        }
    }

    None
}

/// Where the old rule lets a pushed unit go; the new one asks a step's own rules (`moves::pushed_can_reach`).
pub fn is_steppable_for_push(state: &GameState, unit: &UnitState, idx: i32) -> bool {
    // Every occupant blocks the push, including unseen units.
    if get_true_unit_at(state, idx).is_some() {
        return false;
    }

    // Rules v123 (Polytopia-Bot plan 11, row D5): never onto the city of a peace partner or of a player in a cool-down,
    // and an Infiltrate unit never onto another player's city (T3's `military::push_step`).
    if let Some(city) = get_city_at(state, idx)
        && city.owner != 0
        && city.owner != unit.owner
        && (is_protected(state, unit.owner, city.owner) || has_skill(unit, SkillType::Infiltrate))
    {
        return false;
    }

    // Terrain validity
    let settings = crate::settings::units::get_unit_setting(unit.unit_type);
    let tile = match state.tiles.get(&idx) {
        Some(t) => t,
        None => return false,
    };
    let tech = &state.tribes.get(&unit.owner).unwrap().tech_vanilla;

    if settings.skills.contains(&SkillType::Fly) {
        return true;
    }

    match tile.terrain_type {
        TerrainType::Water | TerrainType::Ocean => {
            let has_bridge = get_structure_type_at(state, idx) == Some(StructureType::Bridge);
            let has_port = get_structure_type_at(state, idx) == Some(StructureType::Port);
            let is_our_port = has_port && tile.owner == unit.owner;
            if !settings.skills.contains(&SkillType::Float)
                && !tile.is_algae()
                && !has_bridge
                && !is_our_port
            {
                return false;
            }
        }
        TerrainType::Mountain => {
            let tribe_type = state.tribes.get(&unit.owner).unwrap().tribe_type;
            let climbing = crate::settings::technology::resolve_tech_for_tribe(
                TechnologyType::Climbing,
                tribe_type,
            );
            if !has_technology(&tech, climbing) {
                return false;
            }
        }
        _ => {
            if settings.skills.contains(&SkillType::Water) && !tile.is_flooded() {
                return false;
            }
        }
    }

    true
}

/// Convert tile index to coords
pub fn idx_to_coords(idx: i32, size: i32) -> (i32, i32) {
    (idx % size, idx / size)
}

/// Get the tech cost based on number of cities and tier
pub fn get_tech_cost(tribe: &TribeState, tech: TechnologyType) -> i32 {
    let tier = crate::settings::technology::technology_setting(tech)
        .tier
        .unwrap_or(1);
    let cities_count = tribe.cities.len() as i32;
    // Literacy comes with Philosophy, and for Cymanti with Mysticism (Rules v123, plan 11 amendment 3).
    let has_philo = [TechnologyType::Philosophy, TechnologyType::Mysticism]
        .into_iter()
        .any(|t| crate::settings::technology::has_technology(&tribe.tech_vanilla, t));
    crate::settings::technology::get_tech_cost(cities_count, tier, has_philo)
}

/// Calculate the detailed tribe score as per Polytopia rules
pub fn calculate_detailed_tribe_score(state: &GameState, player_id: PlayerId) -> i32 {
    let tribe = match state.tribes.get(&player_id) {
        Some(t) => t,
        None => return 0,
    };

    let mut score = 0;

    // Cities carry their level, population and parks; territory and the
    // structures standing on it are scored by tile ownership, which is what
    // the incremental path moves. Both halves are `score::` helpers shared
    // with the capture/claim paths so they cannot disagree (#40).
    for city in &tribe.cities {
        score += crate::score::get_city_transfer_score(city);
    }
    for (&idx, tile) in &state.tiles {
        if tile.owner == player_id {
            score += crate::score::get_tile_score(state, idx);
        }
    }

    // Rules v123 (plan 11, row E8): a city's score counts its progress, not its population, so Luxidoor's level-3
    // starting capital (population 5, progress 0) needs no correction any more (it was −25 here).

    // 5 per revealed tile (explored by our explorers)
    let explored_count = state
        .tiles
        .values()
        .filter(|t| t.explorers.contains(&player_id))
        .count() as i32;
    score += explored_count * 5;

    // 5 per star of unit cost
    for unit in &tribe.units {
        score += crate::score::get_unit_score(unit);
    }

    // 100 per tech tier
    for tech in &tribe.tech_vanilla {
        let tier = crate::settings::technology::technology_setting(tech.tech_type)
            .tier
            .unwrap_or(1);
        score += 100 * tier;
    }

    score
}

/// Sync all tribes' scores based on current state
pub fn sync_scores(state: &mut GameState) {
    let ids: Vec<PlayerId> = state.tribes.keys().cloned().collect();
    for id in ids {
        let score = calculate_detailed_tribe_score(state, id);
        if let Some(tribe) = state.tribes.get_mut(&id) {
            tribe.score = score;
        }
    }
}

/// Get the star exchange rate based on score
pub fn get_star_exchange(state: &GameState, player_id: PlayerId) -> i32 {
    let score = state.tribes.get(&player_id).map(|t| t.score).unwrap_or(0);
    // Modern formula (v >= 83)
    // C#: 1 + Math.Min((int)Math.Ceiling(score / 1000f), 5) * 2;
    let multiplier = if score <= 0 {
        0
    } else {
        ((score - 1) / 1000 + 1).min(5)
    };
    // Rules v123 (Polytopia-Bot plan 11, row V4): in a two-player game, meeting player 1 (the first to move) pays 2
    // stars more (the game's "should add away stars").
    let away = if state.tribes.len() == 2 && player_id == crate::game::STARTING_OWNER_ID {
        2
    } else {
        0
    };
    1 + 2 * multiplier + away
}

/// Calculate a combat preview between an attacker and defender unit.
/// Returns (attacker_damage_dealt, attacker_damage_taken, defender_dies, attacker_dies)
pub fn calculate_combat_preview(
    state: &GameState,
    attacker_idx: i32,
    defender_idx: i32,
) -> Option<CombatPreview> {
    let attacker = get_unit_at(state, attacker_idx)?;
    let defender = get_enemy_at(state, defender_idx, attacker.owner)?;

    let atk_atk = get_unit_attack(state, attacker);
    let atk_health = attacker.health;
    let atk_max = get_unit_max_health(attacker);

    let def_def = get_unit_defense(defender);
    let def_health = defender.health;
    let def_max = get_unit_max_health(defender);
    let defense_bonus = get_defense_bonus(state, defender);

    let result = crate::actions::units::calculate_combat(
        atk_atk,
        atk_health,
        atk_max,
        def_def,
        def_health,
        def_max,
        defense_bonus,
    );

    let damage_to_defender = result.attack_damage;
    let damage_to_attacker = result.defense_damage;
    let defender_dies = def_health - damage_to_defender <= 0.0;
    let attacker_dies = atk_health - damage_to_attacker <= 0.0;

    Some(CombatPreview {
        attacker_tile: attacker_idx,
        defender_tile: defender_idx,
        damage_to_defender,
        damage_to_attacker,
        defender_dies,
        attacker_dies,
    })
}

/// Combat preview result for UI display
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombatPreview {
    pub attacker_tile: i32,
    pub defender_tile: i32,
    pub damage_to_defender: f32,
    pub damage_to_attacker: f32,
    pub defender_dies: bool,
    pub attacker_dies: bool,
}

use std::collections::HashMap;

/// Phase 4: Expansion Analysis Result
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpansionAnalysis {
    pub tile_values: HashMap<i32, f32>,
    pub threats: Vec<Threat>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Threat {
    pub target_tile: i32,
    pub threat_level: f32,   // 0.0 to 1.0 (1.0 = lethal)
    pub attackers: Vec<i32>, // tile indices of attackers
}

pub fn analyze_expansion(state: &GameState, player_id: PlayerId) -> ExpansionAnalysis {
    let mut tile_values = HashMap::new();
    let mut threats = Vec::new();

    let tribe = match state.tribes.get(&player_id) {
        Some(t) => t,
        None => {
            return ExpansionAnalysis {
                tile_values,
                threats,
            };
        }
    };

    // 1. Expansion Analysis
    // Identify tiles adjacent to our territory or units that are valuable
    for tile in state.tiles.values() {
        if tile.owner == player_id {
            continue; // Already owned
        }

        // Anti-Cheat: Must have explored the tile to know its value
        if !tile.explorers.contains(&player_id) {
            continue;
        }

        // Simple check for adjacency to our territory/units
        // This is expensive if we do it for all tiles.
        // Optimization: Only check tiles near our cities/units.
        // For now, iterate all tiles but fast-fail if far? No, map is small enough (256-400 tiles).

        let mut value = 0.0;

        // Resource Value
        if let Some(res_opt) = state.resources.get(&tile.coords.idx) {
            if let Some(res) = res_opt {
                match res.resource_type {
                    ResourceType::Fruit | ResourceType::Game | ResourceType::Fish => value += 1.0,
                    ResourceType::Crop | ResourceType::AquaCrop => value += 1.5,
                    ResourceType::Metal => value += 2.0,
                    // Whale/Gold not in enum
                    _ => {}
                }
            }
        }

        // Village/Structure Value
        if let Some(struct_type) = get_structure_type_at(state, tile.coords.idx) {
            match struct_type {
                StructureType::Village => value += 5.0,
                StructureType::Ruin => value += 3.0,
                StructureType::Port => value += 2.0,
                _ => {}
            }
        }

        // Enemy City Value
        if tile.capital_of > 0 && tile.owner != player_id {
            value += 8.0;
        }

        // Territory Connection Value (Adjacency)
        let adj_indices = get_adjacent_indices(state, tile.coords.idx, 1);
        let mut is_adj = false;
        for adj_idx in &adj_indices {
            if let Some(adj_tile) = state.tiles.get(adj_idx) {
                if adj_tile.owner == player_id {
                    value += 1.0;
                    is_adj = true;
                }
            }
        }

        if value > 0.0 && is_adj {
            tile_values.insert(tile.coords.idx, value);
        }
    }

    // 2. Threat Analysis
    // Iterate over our units and check for enemy threats
    for unit in &tribe.units {
        let u_idx = unit.coords.idx;
        let mut attackers = Vec::new();
        let mut max_damage = 0.0;

        // Find all enemies
        for (other_id, other_tribe) in &state.tribes {
            if *other_id == player_id {
                continue;
            }

            for enemy in &other_tribe.units {
                // Anti-Cheat: Enemy unit is only a threat if visible
                if !state.tiles[&enemy.coords.idx]
                    .explorers
                    .contains(&player_id)
                {
                    continue;
                }

                // Approximate Threat: Distance <= Move + Range (Chebyshev for grid movement)
                let dist = unit.coords.chebyshev_distance_to(&enemy.coords);
                let enemy_settings = get_unit_setting(enemy.unit_type);
                let threat_range = enemy_settings.movement + enemy_settings.range;

                if dist <= threat_range {
                    // Potential attacker
                    // Calculate simplified damage
                    let atk = get_unit_attack(state, enemy);
                    let def = get_unit_defense(unit);

                    // Polytopia simplified non-retaliation calculation
                    let dmg = (atk / (atk + def)) * atk * 4.5;

                    max_damage += dmg;
                    attackers.push(enemy.coords.idx);
                }
            }
        }

        if !attackers.is_empty() {
            let threat_level = (max_damage / unit.health as f32).min(1.0);
            threats.push(Threat {
                target_tile: u_idx,
                threat_level,
                attackers,
            });
        }
    }

    ExpansionAnalysis {
        tile_values,
        threats,
    }
}
