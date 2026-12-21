//! Structure settings

use crate::types::{ResourceType, StructureType, TerrainType, TribeType};
use std::{collections::HashSet, sync::LazyLock};
use strum::IntoEnumIterator;

/// Structure configuration
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StructureSetting {
    pub cost: Option<i32>,
    pub terrain_types: HashSet<TerrainType>,
    pub adjacent_types: HashSet<StructureType>,
    pub resource_type: Option<ResourceType>,
    pub limited_per_city: bool,
    pub limited_per_tribe: bool,
    pub reward_pop: i32,
    pub reward_stars: i32,
    pub reward_score: i32,
    pub tribe_type: Option<TribeType>,
}

/// Helper macro to create terrain sets
macro_rules! terrains {
    ($($t:expr),* $(,)?) => {{
        let mut set = HashSet::new();
        $(set.insert($t);)*
        set
    }};
}

/// Helper macro to create adjacent structure sets
macro_rules! adjacent {
    ($($s:expr),* $(,)?) => {{
        let mut set = HashSet::new();
        $(set.insert($s);)*
        set
    }};
}

/// Single source of truth for structures that have a `StructureSetting` but no working
/// in-game effect. Movegen skips them and `BuildMove::execute` rejects them with this
/// reason, so an unimplemented structure can never be silently paid for.
///
/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): none is left. The Outpost was the last; its routes over ice
/// (range 5) are in `actions::connection`, so it is built as polytopia-sim builds it (5 stars, on ice, one population).
pub fn unimplemented_reason(struct_type: StructureType) -> Option<&'static str> {
    let _ = struct_type;
    None
}

/// Get structure settings by type
/// The building a tribe has in place of `structure`, or `None` when the tribe has no such building. Rules v123
/// (Polytopia-Bot plan 11 amendment 3): polytopia-sim's `improvement_overrides` (rules data v28); Cymanti builds Fungi
/// for the Farm, Clathrus for the Market, Algae for the Port and Mycelium for the Road, and has no Bridge. Polaris builds
/// the Ice Bank for the Market and has no Port (no technology of its tree unlocks one, so it never embarks).
pub fn tribe_structure(structure: StructureType, tribe: TribeType) -> Option<StructureType> {
    use StructureType as S;
    match (tribe, structure) {
        (TribeType::Polaris, S::Market) => Some(S::IceBank),
        (TribeType::Polaris, S::Port) => None,
        (TribeType::Cymanti, S::Farm) => Some(S::Fungi),
        (TribeType::Cymanti, S::Market) => Some(S::Clathrus),
        (TribeType::Cymanti, S::Port) => Some(S::Algae),
        (TribeType::Cymanti, S::Road) => Some(S::Mycelium),
        (TribeType::Cymanti, S::Bridge) => None,
        _ => Some(structure),
    }
}

pub fn get_structure_setting(struct_type: StructureType) -> &'static StructureSetting {
    static TABLE: LazyLock<Vec<Option<StructureSetting>>> = LazyLock::new(|| {
        let max = StructureType::iter().map(|kind| kind as usize).max().unwrap();
        let mut settings = vec![None; max + 1];
        for kind in StructureType::iter() {
            settings[kind as usize] = Some(build_structure_setting(kind));
        }
        settings
    });
    TABLE[struct_type as usize].as_ref().unwrap()
}

fn build_structure_setting(struct_type: StructureType) -> StructureSetting {
    match struct_type {
        StructureType::None
        | StructureType::Village
        | StructureType::Ruin
        | StructureType::Lighthouse => StructureSetting::default(),

        // StructureType::Spores => StructureSetting {
        //     resource_type: Some(ResourceType::Spores),
        //     terrain_types: terrains![TerrainType::Forest],
        //     tribe_type: Some(TribeType::Cymanti),
        //     ..Default::default()
        // },
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): Algae, Mycelium and Clathrus as polytopia-sim's rules
        // data (v28). Algae is a discrete build: an effect and fruit, no building and no population
        // (`actions::structure::build_algae`). Mycelium: Field, Forest or wetland, one per city. Clathrus: any terrain
        // but wetland forest, next to an own Fungi, one per city, paying a star per own Fungi beside it. Before, Algae
        // was a building giving 1 population, Mycelium went on water and mountains, and Clathrus went on water next to
        // Algae.
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): polytopia-sim's rules data v28. The Aquafarm is
        // Aquarion's farm, on Aqua Crop (a resource building, `settings::resources`); the Atoll is its router (water,
        // ocean or wetland; routes over them, range 3, `actions::connection`); the Canal floods a field or a forest under
        // an own unit (`actions::structure::build_canal`) and Fertilize puts crop on wetland in place of Burn Forest
        // (`actions::structure::build_fertilize`); neither leaves a building.
        StructureType::Aquafarm => StructureSetting {
            cost: Some(5),
            reward_pop: 2,
            resource_type: Some(ResourceType::AquaCrop),
            tribe_type: Some(TribeType::Aquarion),
            ..Default::default()
        },
        StructureType::Atoll => StructureSetting {
            cost: Some(5),
            terrain_types: terrains![TerrainType::Water, TerrainType::Ocean, TerrainType::Wetland],
            tribe_type: Some(TribeType::Aquarion),
            ..Default::default()
        },
        StructureType::Canal => StructureSetting {
            cost: Some(0),
            terrain_types: terrains![TerrainType::Field, TerrainType::Forest],
            tribe_type: Some(TribeType::Aquarion),
            ..Default::default()
        },
        StructureType::Fertilize => StructureSetting {
            cost: Some(5),
            terrain_types: terrains![TerrainType::Wetland],
            tribe_type: Some(TribeType::Aquarion),
            ..Default::default()
        },
        StructureType::Algae => StructureSetting {
            cost: Some(5),
            terrain_types: terrains![TerrainType::Water, TerrainType::Ocean],
            tribe_type: Some(TribeType::Cymanti),
            ..Default::default()
        },
        StructureType::Mycelium => StructureSetting {
            cost: Some(5),
            terrain_types: terrains![TerrainType::Field, TerrainType::Forest, TerrainType::Wetland],
            limited_per_city: true,
            tribe_type: Some(TribeType::Cymanti),
            ..Default::default()
        },
        StructureType::Clathrus => StructureSetting {
            cost: Some(5),
            reward_stars: 1,
            terrain_types: terrains![
                TerrainType::Field,
                TerrainType::Forest,
                TerrainType::Wetland,
                TerrainType::Water,
                TerrainType::Ocean,
                TerrainType::Mountain,
                TerrainType::Ice
            ],
            adjacent_types: adjacent![StructureType::Fungi],
            limited_per_city: true,
            tribe_type: Some(TribeType::Cymanti),
            ..Default::default()
        },

        StructureType::Road => StructureSetting {
            cost: Some(3), // THIS IS ARGUABLY VERY UH.. IDK BACKWARDS INCOMPATIBLE
            // LEAVING IT AT 2 FOR NOW, UNTIL DYNAMICALLY SET WITH VERSION COMPATIBILITY
            // CHANGED TO 3 FOR TRAINING
            // Rules v123 (Polytopia-Bot plan 11, row B2): Field and Forest only (Wetland and Mangrove dropped).
            terrain_types: terrains![TerrainType::Field, TerrainType::Forest],
            ..Default::default()
        },
        StructureType::Bridge => StructureSetting {
            cost: Some(5),
            terrain_types: terrains![TerrainType::Water],
            ..Default::default()
        },
        StructureType::Temple => StructureSetting {
            cost: Some(20),
            reward_pop: 1,
            terrain_types: terrains![TerrainType::Field],
            ..Default::default()
        },
        StructureType::Market => StructureSetting {
            cost: Some(5),
            reward_stars: 1,
            terrain_types: terrains![TerrainType::Field],
            adjacent_types: adjacent![
                StructureType::Sawmill,
                StructureType::Windmill,
                StructureType::Forge
            ],
            limited_per_city: true,
            ..Default::default()
        },

        StructureType::Farm => StructureSetting {
            cost: Some(5),
            reward_pop: 2,
            resource_type: Some(ResourceType::Crop),
            terrain_types: terrains![TerrainType::Field],
            ..Default::default()
        },
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): next to a Farm or an Aquafarm (polytopia-sim's rules
        // data v28), and it grows with both.
        StructureType::Windmill => StructureSetting {
            cost: Some(5),
            terrain_types: terrains![TerrainType::Field],
            adjacent_types: adjacent![StructureType::Farm, StructureType::Aquafarm],
            limited_per_city: true,
            reward_pop: 1,
            ..Default::default()
        },
        StructureType::Embassy => StructureSetting {
            cost: Some(5),
            ..Default::default()
        },

        StructureType::Mine => StructureSetting {
            cost: Some(5),
            reward_pop: 2,
            resource_type: Some(ResourceType::Metal),
            terrain_types: terrains![TerrainType::Mountain],
            ..Default::default()
        },
        StructureType::Forge => StructureSetting {
            cost: Some(5),
            reward_pop: 2,
            // Update: Forge can now be built on forest tiles (previously required clearing)
            terrain_types: terrains![TerrainType::Field, TerrainType::Forest],
            adjacent_types: adjacent![StructureType::Mine],
            limited_per_city: true,
            ..Default::default()
        },
        StructureType::MountainTemple => StructureSetting {
            cost: Some(20),
            reward_pop: 1,
            terrain_types: terrains![TerrainType::Mountain],
            ..Default::default()
        },

        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): on water or wetland (flooded land; polytopia-sim's
        // rules data v28). Before, on water only.
        StructureType::Port => StructureSetting {
            cost: Some(7),
            reward_pop: 1,
            terrain_types: terrains![TerrainType::Water, TerrainType::Wetland],
            ..Default::default()
        },
        StructureType::WaterTemple => StructureSetting {
            cost: Some(20),
            reward_pop: 1,
            terrain_types: terrains![TerrainType::Water, TerrainType::Ocean],
            ..Default::default()
        },

        StructureType::LumberHut => StructureSetting {
            cost: Some(3),
            reward_pop: 1,
            terrain_types: terrains![TerrainType::Forest],
            ..Default::default()
        },
        StructureType::Sawmill => StructureSetting {
            cost: Some(5),
            reward_pop: 1,
            terrain_types: terrains![TerrainType::Field],
            adjacent_types: adjacent![StructureType::LumberHut],
            limited_per_city: true,
            ..Default::default()
        },
        StructureType::ForestTemple => StructureSetting {
            cost: Some(15),
            reward_pop: 1,
            terrain_types: terrains![TerrainType::Forest],
            ..Default::default()
        },

        StructureType::Outpost => StructureSetting {
            cost: Some(5),
            reward_pop: 1,
            tribe_type: Some(TribeType::Polaris),
            terrain_types: terrains![TerrainType::Ice],
            ..Default::default()
        },
        StructureType::IceTemple => StructureSetting {
            cost: Some(20),
            reward_pop: 1,
            tribe_type: Some(TribeType::Polaris),
            terrain_types: terrains![TerrainType::Ice],
            ..Default::default()
        },
        StructureType::IceBank => StructureSetting {
            cost: Some(20),
            tribe_type: Some(TribeType::Polaris),
            terrain_types: terrains![TerrainType::Field, TerrainType::Ice],
            limited_per_tribe: true,
            ..Default::default()
        },

        // Elyrion. Income and animal spawning are implemented; the build-time
        // "must be adjacent to a wild animal" requirement is not enforced.
        StructureType::Sanctuary => StructureSetting {
            cost: Some(5),
            reward_stars: 1,
            tribe_type: Some(TribeType::Elyrion),
            terrain_types: terrains![
                TerrainType::Field,
                TerrainType::Forest,
                TerrainType::Mountain
            ],
            limited_per_city: true,
            ..Default::default()
        },

        StructureType::Fungi => StructureSetting {
            cost: Some(5),
            reward_pop: 1,
            tribe_type: Some(TribeType::Cymanti),
            terrain_types: terrains![TerrainType::Field],
            resource_type: Some(ResourceType::Spores),
            ..Default::default()
        },

        // Monuments
        StructureType::AltarOfPeace
        | StructureType::TowerOfWisdom
        | StructureType::GrandBazaar
        | StructureType::EmperorsTomb
        | StructureType::GateOfPower
        | StructureType::ParkOfFortune
        | StructureType::EyeOfGod
        | StructureType::ChurchOfConverts => StructureSetting {
            reward_pop: 3,
            reward_score: 400,
            // Rules v123 (Polytopia-Bot plan 11, row B7): Field, Water and Ice (Forest out, Ice in).
            terrain_types: terrains![TerrainType::Field, TerrainType::Water, TerrainType::Ice],
            ..Default::default()
        },
    }
}


#[cfg(test)]
mod cached_settings_tests {
    use super::*;

    #[test]
    fn cached_settings_match_release_definitions() {
        for kind in StructureType::iter() {
            assert_eq!(get_structure_setting(kind), &build_structure_setting(kind), "{kind:?}");
        }
    }
}
