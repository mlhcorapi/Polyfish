//! Resource settings

use crate::types::{ResourceType, StructureType, TechnologyType, TribeType};

/// Resource configuration
#[derive(Debug, Clone, Default)]
pub struct ResourceSetting {
    pub cost: Option<i32>,
    pub tech_required: TechnologyType,
    pub struct_required: Option<StructureType>,
    pub visible_required: Vec<TechnologyType>,
    pub requires_capture: bool,
    pub reward_pop: i32,
    pub reward_stars: i32,
    pub tribe_type: Option<TribeType>,
}

/// The technology that unlocks harvesting or capturing `resource` for `tribe`: the setting's `tech_required`, except
/// that rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris; polytopia-sim's rules data v28) give Polaris the Fishing
/// improvement with Ice Fishing and Starfishing with Polar Warfare (Frostwork, in Fishing's place, unlocks neither).
pub fn harvest_tech(resource: ResourceType, tribe: TribeType) -> TechnologyType {
    let tech = get_resource_setting(resource).tech_required;
    match (tribe, tech) {
        (TribeType::Polaris, TechnologyType::Fishing) => TechnologyType::IceFishing,
        (TribeType::Polaris, TechnologyType::Navigation) => TechnologyType::PolarWarfare,
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): Aqua Fishing, in Fishing's place.
        (TribeType::Aquarion, TechnologyType::Fishing) => TechnologyType::AquaFishing,
        _ => tech,
    }
}

/// Get resource settings by type
pub fn get_resource_setting(resource_type: ResourceType) -> ResourceSetting {
    use ResourceType::*;
    use TechnologyType::*;

    match resource_type {
        None => ResourceSetting::default(),

        Game => ResourceSetting {
            cost: Some(2),
            tech_required: Hunting,
            reward_pop: 1,
            ..Default::default()
        },
        Crop => ResourceSetting {
            tech_required: Farming,
            struct_required: Some(StructureType::Farm),
            visible_required: vec![Organization, Farming, Construction],
            reward_pop: 2,
            ..Default::default()
        },
        Fish => ResourceSetting {
            cost: Some(2),
            tech_required: Fishing,
            reward_pop: 1,
            ..Default::default()
        },
        Metal => ResourceSetting {
            tech_required: Mining,
            struct_required: Some(StructureType::Mine),
            visible_required: vec![Climbing, Mining, Smithery],
            reward_pop: 2,
            ..Default::default()
        },
        Fruit => ResourceSetting {
            cost: Some(2),
            tech_required: Organization,
            reward_pop: 1,
            ..Default::default()
        },
        Spores => ResourceSetting {
            tech_required: Basic,
            struct_required: Some(StructureType::Fungi),
            reward_pop: 1,
            tribe_type: Some(TribeType::Cymanti),
            ..Default::default()
        },
        Starfish => ResourceSetting {
            tech_required: Navigation,
            visible_required: vec![Fishing, Sailing, Navigation],
            requires_capture: true,
            reward_stars: 8,
            ..Default::default()
        },
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): Aquarion's Aquafarm, from Aquaculture. Before, no
        // technology unlocked it.
        AquaCrop => ResourceSetting {
            tech_required: Aquaculture,
            struct_required: Some(StructureType::Aquafarm),
            visible_required: vec![AquaFishing, Aquaculture],
            reward_pop: 2,
            tribe_type: Some(TribeType::Aquarion),
            ..Default::default()
        },
    }
}
