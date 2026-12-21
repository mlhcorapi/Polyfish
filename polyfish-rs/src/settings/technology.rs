// Modified in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 13, S10): `resolve_tech_for_tribe` reads a
// table built once from the same scan.
//! Technology settings and tech tree

use crate::{
    settings::units::get_unit_setting,
    types::{
        AbilityType, StructureType, TaskType, TechnologyType, TerrainType, TribeType, UnitType,
    },
};

/// Technology configuration
#[derive(Debug, Clone, Default)]
pub struct TechnologySetting {
    pub tier: Option<i32>,
    pub requires: Option<TechnologyType>,
    pub replaces_tech: Option<TechnologyType>,
    pub tribe_type: Option<TribeType>,
    pub next: Vec<TechnologyType>,
    pub unlocks_structure: Option<StructureType>,
    pub unlocks_special_structures: Vec<StructureType>,
    pub unlocks_task: Vec<TaskType>,
    pub unlocks_ability: Option<AbilityType>,
    pub unlocks_unit: Option<UnitType>,
    pub unlocks_special_units: Vec<UnitType>,
    pub unlocks_other: i32,
    pub explicit_cost: Option<i32>,
    pub unlocks_terrain: Option<TerrainType>,
}

/// Get technology settings by type
pub fn get_technology_setting(tech_type: TechnologyType) -> TechnologySetting {
    technology_setting(tech_type).clone()
}

/// Borrow the immutable rule data used by move generation and application.
#[inline]
pub(crate) fn technology_setting(tech_type: TechnologyType) -> &'static TechnologySetting {
    static SETTINGS: std::sync::LazyLock<[Option<TechnologySetting>; 256]> =
        std::sync::LazyLock::new(|| {
            std::array::from_fn(|id| TechnologyType::from_repr(id as i8).map(make_slotted_setting))
        });
    SETTINGS[tech_type as u8 as usize].as_ref().expect("known technology type")
}

/// [`make_technology_setting`], with a replacing technology's tier, and so its price and score, taken from the slot it
/// fills when it names none. Rules v123 (Polytopia-Bot plan 11 amendment 3): a special technology costs what its slot
/// costs (polytopia-sim prices a technology by its tier in the tribe's tree; Recycling was tier 1, the game's 3).
fn make_slotted_setting(tech_type: TechnologyType) -> TechnologySetting {
    let mut setting = make_technology_setting(tech_type);
    if setting.tier.is_none()
        && let Some(slot) = setting.replaces_tech
    {
        setting.tier = make_technology_setting(slot).tier;
    }
    setting
}

fn make_technology_setting(tech_type: TechnologyType) -> TechnologySetting {
    use TechnologyType::*;

    match tech_type {
        BeyondComprehension => TechnologySetting::default(),

        Basic => TechnologySetting {
            tier: Some(0),
            next: vec![Riding, Organization, Climbing, Fishing, Hunting],
            unlocks_unit: Some(UnitType::Warrior),
            unlocks_special_units: vec![UnitType::MermaidWarrior],
            unlocks_task: vec![
                TaskType::Explorer,
                TaskType::Killer,
                TaskType::Network,
                TaskType::Metropolis,
            ],
            ..Default::default()
        },

        Riding => TechnologySetting {
            tier: Some(1),
            next: vec![FreeSpirit, Roads],
            unlocks_unit: Some(UnitType::Rider),
            unlocks_special_units: vec![UnitType::Hexapod, UnitType::Amphibian],
            ..Default::default()
        },
        Roads => TechnologySetting {
            tier: Some(2),
            requires: Some(Riding),
            next: vec![Trade],
            unlocks_structure: Some(StructureType::Road),
            unlocks_special_structures: vec![StructureType::Bridge, StructureType::Mycelium],
            ..Default::default()
        },
        Trade => TechnologySetting {
            tier: Some(3),
            requires: Some(Roads),
            unlocks_structure: Some(StructureType::Market),
            unlocks_special_structures: vec![StructureType::Clathrus],
            unlocks_task: vec![TaskType::Wealth],
            ..Default::default()
        },
        FreeSpirit => TechnologySetting {
            tier: Some(2),
            requires: Some(Riding),
            unlocks_structure: Some(StructureType::Temple),
            unlocks_ability: Some(AbilityType::Disband),
            next: vec![Chivalry],
            ..Default::default()
        },
        Chivalry => TechnologySetting {
            tier: Some(3),
            requires: Some(FreeSpirit),
            unlocks_unit: Some(UnitType::Knight),
            unlocks_special_units: vec![UnitType::Tridention],
            unlocks_ability: Some(AbilityType::Destroy),
            ..Default::default()
        },

        Organization => TechnologySetting {
            tier: Some(1),
            next: vec![Strategy, Farming],
            ..Default::default()
        },
        Farming => TechnologySetting {
            tier: Some(2),
            requires: Some(Organization),
            next: vec![Construction],
            unlocks_structure: Some(StructureType::Farm),
            unlocks_special_structures: vec![StructureType::Fungi],
            ..Default::default()
        },
        Construction => TechnologySetting {
            tier: Some(3),
            requires: Some(Farming),
            unlocks_structure: Some(StructureType::Windmill),
            unlocks_special_structures: vec![StructureType::Fertilize],
            unlocks_ability: Some(AbilityType::BurnForest),
            explicit_cost: Some(2),
            ..Default::default()
        },
        Strategy => TechnologySetting {
            tier: Some(2),
            requires: Some(Organization),
            next: vec![Diplomacy],
            unlocks_unit: Some(UnitType::Defender),
            unlocks_special_units: vec![UnitType::Kiton, UnitType::MermaidDefender],
            ..Default::default()
        },
        Diplomacy => TechnologySetting {
            tier: Some(3),
            requires: Some(Strategy),
            unlocks_unit: Some(UnitType::Cloak),
            unlocks_special_units: vec![UnitType::Moth, UnitType::MermaidCloak],
            unlocks_structure: Some(StructureType::Embassy),
            unlocks_other: 1, // capital vision
            ..Default::default()
        },

        Climbing => TechnologySetting {
            tier: Some(1),
            next: vec![Mining, Meditation],
            unlocks_terrain: Some(TerrainType::Mountain),
            unlocks_other: 1, // pacifist
            ..Default::default()
        },
        Mining => TechnologySetting {
            tier: Some(2),
            requires: Some(Climbing),
            next: vec![Smithery],
            unlocks_structure: Some(StructureType::Mine),
            ..Default::default()
        },
        Smithery => TechnologySetting {
            tier: Some(3),
            requires: Some(Mining),
            unlocks_structure: Some(StructureType::Forge),
            unlocks_unit: Some(UnitType::Swordsman),
            unlocks_special_units: vec![UnitType::Mantis, UnitType::MermaidSwordsman],
            ..Default::default()
        },
        Meditation => TechnologySetting {
            tier: Some(2),
            requires: Some(Climbing),
            next: vec![Philosophy],
            unlocks_task: vec![TaskType::Pacifist],
            // Rules v123 (Polytopia-Bot plan 11, row T1): the Mountain Temple comes with Meditation.
            unlocks_structure: Some(StructureType::MountainTemple),
            ..Default::default()
        },
        Philosophy => TechnologySetting {
            tier: Some(3),
            requires: Some(Meditation),
            unlocks_unit: Some(UnitType::MindBender),
            unlocks_special_units: vec![UnitType::Siren],
            unlocks_other: 1, // discount
            unlocks_task: vec![TaskType::Genius],
            ..Default::default()
        },

        Fishing => TechnologySetting {
            tier: Some(1),
            next: vec![Sailing, Ramming],
            unlocks_unit: Some(UnitType::Raft),
            unlocks_terrain: Some(TerrainType::Water),
            unlocks_structure: Some(StructureType::Port),
            ..Default::default()
        },
        Sailing => TechnologySetting {
            tier: Some(2),
            requires: Some(Fishing),
            next: vec![Navigation],
            unlocks_unit: Some(UnitType::Scoutship),
            unlocks_special_units: vec![UnitType::Raychi],
            unlocks_terrain: Some(TerrainType::Ocean),
            ..Default::default()
        },
        Navigation => TechnologySetting {
            tier: Some(3),
            requires: Some(Sailing),
            unlocks_unit: Some(UnitType::Bomber),
            unlocks_special_units: vec![UnitType::LivingIsland, UnitType::Jelly],
            ..Default::default()
        },
        Ramming => TechnologySetting {
            tier: Some(2),
            requires: Some(Fishing),
            next: vec![Aquatism],
            unlocks_unit: Some(UnitType::Rammership),
            unlocks_special_units: vec![UnitType::Boomchi],
            ..Default::default()
        },
        Aquatism => TechnologySetting {
            tier: Some(3),
            requires: Some(Ramming),
            unlocks_structure: Some(StructureType::WaterTemple),
            unlocks_other: 2, // water and ocean def
            ..Default::default()
        },

        Hunting => TechnologySetting {
            tier: Some(1),
            next: vec![Archery, Forestry],
            ..Default::default()
        },
        Archery => TechnologySetting {
            tier: Some(2),
            requires: Some(Hunting),
            next: vec![Spiritualism],
            unlocks_unit: Some(UnitType::Archer),
            unlocks_other: 1, // forest def
            unlocks_special_units: vec![UnitType::Phychi, UnitType::IceArcher, UnitType::MermaidArcher],
            ..Default::default()
        },
        Spiritualism => TechnologySetting {
            tier: Some(3),
            requires: Some(Archery),
            unlocks_structure: Some(StructureType::ForestTemple),
            unlocks_ability: Some(AbilityType::GrowForest),
            explicit_cost: Some(5),
            ..Default::default()
        },
        Forestry => TechnologySetting {
            tier: Some(2),
            requires: Some(Hunting),
            unlocks_structure: Some(StructureType::LumberHut),
            unlocks_ability: Some(AbilityType::ClearForest),
            unlocks_special_structures: vec![StructureType::Sanctuary],
            next: vec![Mathematics],
            ..Default::default()
        },
        Mathematics => TechnologySetting {
            tier: Some(3),
            requires: Some(Forestry),
            unlocks_structure: Some(StructureType::Sawmill),
            unlocks_unit: Some(UnitType::Catapult),
            unlocks_special_units: vec![UnitType::Exida, UnitType::Aquapult],
            ..Default::default()
        },

        // Polaris replacements. Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): the game's tree (polytopia-sim's
        // rules data v28, `tech_overrides`). Frostwork replaces Fishing and leads to Sledding (in Aquaculture's place,
        // which no other tribe has; here Ramming's slot, tier 2) and Ice Fishing (in Sailing's place). Sledding leads to
        // Polar Warfare (Navigation's place), Ice Fishing to Polarism (Aquatism's place), so their parents are named.
        // Polaris has no Port, Ramming, Sailing, Navigation or Aquatism. Before, Frostwork led straight to Polarism,
        // Sledding and Ice Fishing came after Fishing (which Polaris never has), and Polar Warfare after Sailing.
        Frostwork => TechnologySetting {
            replaces_tech: Some(Fishing),
            tribe_type: Some(TribeType::Polaris),
            next: vec![Sledding, IceFishing],
            unlocks_unit: Some(UnitType::Mooni),
            unlocks_special_structures: vec![StructureType::Outpost],
            ..Default::default()
        },
        Sledding => TechnologySetting {
            replaces_tech: Some(Ramming),
            tribe_type: Some(TribeType::Polaris),
            requires: Some(Frostwork),
            next: vec![PolarWarfare],
            unlocks_unit: Some(UnitType::BattleSled),
            ..Default::default()
        },
        // Ice Fishing unlocks the Fishing harvest (`settings::resources::harvest_tech`).
        IceFishing => TechnologySetting {
            replaces_tech: Some(Sailing),
            tribe_type: Some(TribeType::Polaris),
            requires: Some(Frostwork),
            next: vec![Polarism],
            ..Default::default()
        },
        // Polar Warfare unlocks Starfishing for Polaris, as Navigation does for other tribes.
        PolarWarfare => TechnologySetting {
            replaces_tech: Some(Navigation),
            tribe_type: Some(TribeType::Polaris),
            requires: Some(Sledding),
            unlocks_unit: Some(UnitType::IceFortress),
            ..Default::default()
        },
        // Polarism gives Glide (a step onto ice costs 0.9 for a unit that does not skate, `moves::path_step_cost`) and,
        // unlike Aquatism, no defence bonus on water.
        Polarism => TechnologySetting {
            replaces_tech: Some(Aquatism),
            tribe_type: Some(TribeType::Polaris),
            requires: Some(IceFishing),
            unlocks_structure: Some(StructureType::IceTemple),
            ..Default::default()
        },

        // Cymanti replacements. Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): the game's tree
        // (polytopia-sim's rules data v28, `tech_overrides`): Shock replaces Chivalry, Recycling Construction, Rituals
        // Meditation and Mysticism Philosophy. Sailing, Ramming, Navigation and Diplomacy stay, and the units they
        // unlock are Cymanti's (`is_unit_replaced_for_tribe`); the Port, Farm, Market, Road and Bridge are replaced by
        // the tribe's own buildings (`settings::structures::tribe_structure`). Hydrology, Oceantology and Synergy are in
        // no tribe's tree.
        Recycling => TechnologySetting {
            replaces_tech: Some(Construction),
            tribe_type: Some(TribeType::Cymanti),
            ..Default::default()
        },
        Hydrology => TechnologySetting {
            tribe_type: Some(TribeType::Cymanti),
            ..Default::default()
        },
        Rituals => TechnologySetting {
            replaces_tech: Some(Meditation),
            tribe_type: Some(TribeType::Cymanti),
            next: vec![Philosophy],
            unlocks_unit: Some(UnitType::Shaman),
            unlocks_task: vec![TaskType::Converter],
            ..Default::default()
        },
        Mysticism => TechnologySetting {
            replaces_tech: Some(Philosophy),
            tribe_type: Some(TribeType::Cymanti),
            unlocks_structure: Some(StructureType::MountainTemple),
            unlocks_other: 1, // Literacy
            unlocks_task: vec![TaskType::Genius],
            ..Default::default()
        },
        ShockTactics => TechnologySetting {
            replaces_tech: Some(Chivalry),
            tribe_type: Some(TribeType::Cymanti),
            unlocks_unit: Some(UnitType::Doomux),
            ..Default::default()
        },
        Oceantology => TechnologySetting {
            tribe_type: Some(TribeType::Cymanti),
            ..Default::default()
        },
        Synergy => TechnologySetting {
            tribe_type: Some(TribeType::Cymanti),
            ..Default::default()
        },

        // Aquarion replacements. Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): the game's tree
        // (polytopia-sim's rules data v28, `tech_overrides`). Aqua Fishing replaces Fishing and leads to Marine Life (in
        // Sailing's place) and Aquaculture (in Ramming's place); Waterways replaces Roads and Spearing Chivalry. Free
        // Spirit stays. Aqua Base is a starting technology, in no slot: it gives the Pontoon (a building that needs a
        // field may stand on water, `moves::build`) and movement on water. Aquarion has no Port, Raft, Scout Ship,
        // Rammer, Knight, Road or Bridge. Before, Waterways was tier 1 with no buildings, Free Diving replaced Free
        // Spirit and gave the ocean, and Aquarion started with Riding.
        AquaBase => TechnologySetting {
            tier: Some(0),
            tribe_type: Some(TribeType::Aquarion),
            unlocks_terrain: Some(TerrainType::Water),
            ..Default::default()
        },
        // Aqua Fishing unlocks the Fishing harvest (`settings::resources::harvest_tech`) and nothing else.
        AquaFishing => TechnologySetting {
            replaces_tech: Some(Fishing),
            tribe_type: Some(TribeType::Aquarion),
            next: vec![MarineLife, Aquaculture],
            ..Default::default()
        },
        MarineLife => TechnologySetting {
            replaces_tech: Some(Sailing),
            tribe_type: Some(TribeType::Aquarion),
            requires: Some(AquaFishing),
            next: vec![Navigation],
            unlocks_unit: Some(UnitType::Shark),
            unlocks_terrain: Some(TerrainType::Ocean),
            ..Default::default()
        },
        Aquaculture => TechnologySetting {
            replaces_tech: Some(Ramming),
            tribe_type: Some(TribeType::Aquarion),
            requires: Some(AquaFishing),
            next: vec![Aquatism],
            unlocks_structure: Some(StructureType::Atoll),
            unlocks_special_structures: vec![StructureType::Aquafarm],
            ..Default::default()
        },
        // Waterways unlocks the Canal and Bubble (`actions::units`).
        Waterways => TechnologySetting {
            replaces_tech: Some(Roads),
            tribe_type: Some(TribeType::Aquarion),
            requires: Some(Riding),
            next: vec![Trade],
            unlocks_structure: Some(StructureType::Canal),
            ..Default::default()
        },
        Spearing => TechnologySetting {
            replaces_tech: Some(Chivalry),
            tribe_type: Some(TribeType::Aquarion),
            requires: Some(FreeSpirit),
            unlocks_unit: Some(UnitType::Tridention),
            unlocks_ability: Some(AbilityType::Destroy),
            ..Default::default()
        },
        // In no tribe's tree (the game's data lists it, no tribe's `tech_overrides` uses it). Still tagged Aquarion's, as
        // before, so it stays out of the standard tree that tribe-free settings make up; nothing leads to it.
        FreeDiving => TechnologySetting {
            tribe_type: Some(TribeType::Aquarion),
            ..Default::default()
        },

        // Elyrion replacement
        ForestMagic => TechnologySetting {
            replaces_tech: Some(Hunting),
            tribe_type: Some(TribeType::Elyrion),
            next: vec![Archery, Forestry],
            ..Default::default()
        },
    }
}

/// Get the tech cost based on number of cities
pub fn get_tech_cost(num_cities: i32, tier: i32, has_philosophy: bool) -> i32 {
    // Polytopia official: 4 + (cities * tier)
    let cost = 4 + (num_cities * tier);
    if has_philosophy {
        // Literacy: the game multiplies by 0.66666f (rules v123, Polytopia-Bot plan 11, row T3)
        ((cost as f32) * 0.66666f32).ceil() as i32
    } else {
        cost
    }
}

/// Check if a technology is researched by a tribe
pub fn has_technology(tech_list: &[crate::states::TechnologyState], tech: TechnologyType) -> bool {
    tech_list
        .iter()
        .any(|t| t.tech_type == tech && t.discovered)
}

/// Helper to find which technology unlocks a specific unit
pub fn get_tech_unlocking_unit(unit_type: UnitType) -> Option<TechnologyType> {
    use strum::IntoEnumIterator;
    for tech in TechnologyType::iter() {
        let settings = technology_setting(tech);
        if settings.unlocks_unit == Some(unit_type)
            || settings.unlocks_special_units.contains(&unit_type)
        {
            return Some(tech);
        }
    }
    None
}

/// Resolve technology replacement for a specific tribe
///
/// The answers come from a table built once by [`scan_tech_for_tribe`] (Polytopia-Bot plan 13, S10): the scan ran on
/// every call, after every action (the monument check) and in every research list.
pub fn resolve_tech_for_tribe(tech: TechnologyType, tribe: TribeType) -> TechnologyType {
    const TRIBES: usize = 32;
    static TABLE: std::sync::LazyLock<Vec<[TechnologyType; TRIBES]>> =
        std::sync::LazyLock::new(|| {
            use strum::IntoEnumIterator;
            let tribes: Vec<TribeType> = TribeType::iter().collect();
            assert!(
                tribes.iter().all(|t| (*t as u8 as usize) < TRIBES),
                "a tribe id past the table"
            );
            (0..256)
                .map(|id| {
                    let mut row = [TechnologyType::default(); TRIBES];
                    if let Some(tech) = TechnologyType::from_repr(id as u8 as i8) {
                        for &tribe in &tribes {
                            row[tribe as u8 as usize] = scan_tech_for_tribe(tech, tribe);
                        }
                    }
                    row
                })
                .collect()
        });
    TABLE[tech as u8 as usize][tribe as u8 as usize]
}

/// The scan behind [`resolve_tech_for_tribe`]: the first technology, in declaration order, that replaces `tech` for
/// `tribe`, else `tech`.
fn scan_tech_for_tribe(tech: TechnologyType, tribe: TribeType) -> TechnologyType {
    use strum::IntoEnumIterator;
    for candidate_tech in TechnologyType::iter() {
        let settings = technology_setting(candidate_tech);
        if settings.replaces_tech == Some(tech) && settings.tribe_type == Some(tribe) {
            return candidate_tech;
        }
    }

    tech
}

/// Get a list of technologies that are currently researchable by a tribe
///
/// Rules v123 (Polytopia-Bot plan 11, row T2): the technologies a tribe could research now, in its own tree only:
/// a child or a parent of a technology it has (the set the research moves offer, and the game's unlockable techs).
/// Before, every technology of every tribe was scanned, so ruins could give one tribe another tribe's technology
/// (Waterways, for example), and a replaced technology could be listed twice. Sorted by id, so the ruins' draw does
/// not depend on iteration order.
pub fn get_researchable_techs(
    tech_list: &[crate::states::TechnologyState],
    tribe_type: TribeType,
) -> Vec<TechnologyType> {
    let mut researchable = Vec::new();
    for entry in tech_list {
        for next in crate::moves::research::research_neighbors(entry.tech_type, tribe_type) {
            if next == TechnologyType::Basic || next == TechnologyType::BeyondComprehension {
                continue;
            }
            if !has_technology(tech_list, next) && !researchable.contains(&next) {
                researchable.push(next);
            }
        }
    }
    researchable.sort_by_key(|t| *t as i8);
    researchable
}

/// Get all units unlocked by a technology for a specific tribe
pub fn get_unlocked_units(tech_type: TechnologyType, tribe: TribeType) -> Vec<UnitType> {
    let settings = technology_setting(tech_type);
    let mut units = Vec::new();

    // 1. Filter out techs that belong to other special tribes
    if let Some(tech_tribe) = settings.tribe_type {
        if tech_tribe != tribe {
            return units;
        }
    }

    // 2. Add the standard unit if it exists and isn't replaced for this tribe
    if let Some(u) = settings.unlocks_unit {
        if !is_unit_replaced_for_tribe(u, tribe) {
            units.push(u);
        }
    }

    // 3. Add any special units that belong to this tribe
    for &u in &settings.unlocks_special_units {
        if get_unit_setting(u).tribe_type == tribe {
            units.push(u);
        }
    }

    units
}

/// The unit `tribe` gets in place of the regular `unit`: polytopia-sim's `tribe_unit_name` over the rules' `unit_overrides`
/// (rules v123, Polytopia-Bot plan 11 amendment 3). The ruins' veteran Swordsman, Rammer and its Warrior use it.
pub fn tribe_unit(unit: UnitType, tribe: TribeType) -> UnitType {
    use TribeType as T;
    use UnitType as U;
    match (tribe, unit) {
        (T::Aquarion, U::Warrior) => U::MermaidWarrior,
        (T::Aquarion, U::Archer) => U::MermaidArcher,
        (T::Aquarion, U::Swordsman) => U::MermaidSwordsman,
        (T::Aquarion, U::Defender) => U::MermaidDefender,
        (T::Aquarion, U::Cloak) => U::MermaidCloak,
        (T::Aquarion, U::Dagger) => U::MermaidDagger,
        (T::Aquarion, U::Bomber) => U::Jelly,
        (T::Aquarion, U::Rammership) => U::Shark,
        (T::Aquarion, U::Catapult) => U::Aquapult,
        (T::Aquarion, U::MindBender) => U::Siren,
        (T::Aquarion, U::Rider) => U::Amphibian,
        (T::Aquarion, U::Giant) => U::Crab,
        (T::Cymanti, U::Archer) => U::Phychi,
        (T::Cymanti, U::Bomber) => U::LivingIsland,
        (T::Cymanti, U::Catapult) => U::Exida,
        (T::Cymanti, U::Cloak) => U::Moth,
        (T::Cymanti, U::Dagger) | (T::Cymanti, U::Pirate) => U::InsectEgg,
        (T::Cymanti, U::Defender) => U::Kiton,
        (T::Cymanti, U::Giant) => U::Centipede,
        (T::Cymanti, U::Knight) => U::Doomux,
        (T::Cymanti, U::MindBender) => U::Shaman,
        (T::Cymanti, U::Rammership) => U::Boomchi,
        (T::Cymanti, U::Rider) => U::Hexapod,
        (T::Cymanti, U::Scoutship) => U::Raychi,
        (T::Cymanti, U::Swordsman) => U::Mantis,
        (T::Nature, U::Giant) => U::DragonEgg,
        (T::Polaris, U::Archer) => U::IceArcher,
        (T::Polaris, U::Giant) => U::Gaami,
        (_, u) => u,
    }
}

/// Check if a standard unit type is replaced for a specific tribe
pub fn is_unit_replaced_for_tribe(unit: UnitType, tribe: TribeType) -> bool {
    use TribeType as T;
    use UnitType as U;

    match tribe {
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): polytopia-sim's `unit_overrides`, the ships and the
        // Cloak included (Scout Ship to Raychi, Rammer to Boomchi, Bomber to Living Island, Cloak to Moth).
        T::Cymanti => matches!(
            unit,
            U::Rider
                | U::Defender
                | U::Knight
                | U::Swordsman
                | U::Catapult
                | U::MindBender
                | U::Giant
                | U::Archer
                | U::Scoutship
                | U::Rammership
                | U::Bomber
                | U::Cloak
                | U::Dagger
                | U::Pirate
        ),
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): polytopia-sim's `unit_overrides` (the Mermaid units,
        // the Jelly for the Bomber, the Shark for the Rammer, the Siren for the Mind Bender, the Aquapult for the
        // Catapult, the Amphibian for the Rider and the Crab for the Giant). Before, only the Rider, Knight and Giant.
        T::Aquarion => matches!(
            unit,
            U::Warrior
                | U::Archer
                | U::Swordsman
                | U::Defender
                | U::Cloak
                | U::Dagger
                | U::Bomber
                | U::Rammership
                | U::Catapult
                | U::MindBender
                | U::Rider
                | U::Knight
                | U::Giant
        ),
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): polytopia-sim's `unit_overrides`, the Ice Archer for
        // the Archer and the Gaami for the Giant. Polaris trains Mind Benders and Catapults (before, it could not).
        T::Polaris => matches!(unit, U::Giant | U::Archer),
        T::Nature => matches!(unit, U::Giant), // Elyrion
        _ => false,
    }
}
