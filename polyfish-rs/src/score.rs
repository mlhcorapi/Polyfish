use crate::states::{CityState, GameState, StructureState, UnitState};
use crate::types::{CityRewardType, StructureType};

pub const CITY_BASE_SCORE: i32 = 100;
pub const CITY_LEVEL_UP_SCORE: i32 = 50;
pub const CITY_POPULATION_SCORE: i32 = 5;
pub const CITY_TERRITORY_SCORE: i32 = 20;

pub const CITY_PARK_SCORE: i32 = 250;
/// Rules v123 (plan 11, row E3): the extra cost of each point of progress below zero (game version 115 and later).
pub const CITY_NEGATIVE_PROGRESS_SCORE: i32 = 100;
pub const TEMPLE_LEVEL_SCORE: i32 = 100;
pub const UNIT_COST_SCORE: i32 = 5;

/// Rules v123 (Polytopia-Bot plan 11, rows E3 and E8): a city scores 50 × (level + 1) + 5 × progress, plus 250 per
/// Park; while its progress is below zero (it has lost population since its last level-up) each missing point costs
/// 100 more, and the city's score is never below 0 (T3's `economy::city_score`). A level-up from level L therefore
/// scores 50 − 5 × (L + 1) on top of the 5 per population; before, a city scored 100 + 50 × (level − 1) + 5 ×
/// population, so a level-up scored 5 × (L + 1) more.
pub fn get_city_score(city: &CityState) -> i32 {
    let parks = city
        .rewards
        .iter()
        .filter(|r| **r == CityRewardType::Park)
        .count() as i32;
    let score = CITY_POPULATION_SCORE * city.progress
        + CITY_LEVEL_UP_SCORE * (city.level + 1)
        + CITY_PARK_SCORE * parks;
    if city.progress < 0 {
        (score + CITY_NEGATIVE_PROGRESS_SCORE * city.progress).max(0)
    } else {
        score
    }
}

/// Score a structure contributes to the owner of the city holding its tile:
/// temples scale with level, everything else pays its flat `reward_score`.
pub fn get_structure_score(structure: &StructureState) -> i32 {
    match structure.structure_type {
        StructureType::Temple
        | StructureType::WaterTemple
        | StructureType::ForestTemple
        | StructureType::MountainTemple
        | StructureType::IceTemple => structure.level * TEMPLE_LEVEL_SCORE,
        other => crate::settings::structures::get_structure_setting(other).reward_score,
    }
}

/// The score a city carries with it: the city itself, its parks included ([`get_city_score`]). Territory
/// and the structures standing on it are scored by tile ownership instead, so
/// they move with `claim_territory` rather than with the city (#40).
pub fn get_city_transfer_score(city: &CityState) -> i32 {
    get_city_score(city)
}

/// Territory value of one tile to its owner: the tile itself plus any
/// structure standing on it. Ownership changes must move exactly this.
pub fn get_tile_score(state: &GameState, idx: i32) -> i32 {
    CITY_TERRITORY_SCORE
        + crate::functions::get_structure_at(state, idx)
            .map(get_structure_score)
            .unwrap_or(0)
}

/// A unit's contribution to its owner's score: 5 per star spent on it and on
/// any passenger it carries. Anything that retypes a unit in place must settle
/// the difference. Rules v123 (Polytopia-Bot plan 11, row U8): a converted unit
/// counts for its new owner like any other (T3); it used to count for nothing.
pub fn get_unit_score(unit: &UnitState) -> i32 {
    let cost = crate::settings::units::get_unit_setting(unit.unit_type).cost
        + unit
            .passenger_type
            .map(|p| crate::settings::units::get_unit_setting(p).cost)
            .unwrap_or(0);
    cost * UNIT_COST_SCORE
}

/// Per-tribe `tribe.score − calculate_detailed_tribe_score`, for every tribe
/// whose incrementally maintained score disagrees with the canonical
/// recompute. Empty means the reward/value currency is self-consistent (#40).
pub fn score_drift(state: &GameState) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = state
        .tribes
        .iter()
        .filter_map(|(&id, tribe)| {
            let delta = tribe.score - crate::functions::calculate_detailed_tribe_score(state, id);
            (delta != 0).then_some((id, delta))
        })
        .collect();
    out.sort_unstable();
    out
}

/// Largest absolute per-tribe score drift in `state`; 0 when consistent.
pub fn max_abs_score_drift(state: &GameState) -> i32 {
    score_drift(state)
        .into_iter()
        .map(|(_, d)| d.abs())
        .max()
        .unwrap_or(0)
}
