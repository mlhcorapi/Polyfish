use crate::coords::Coords;
use crate::states::{PlayerId, UnitState};
use crate::types::{TribeType, UnitType};

pub(super) fn starting_unit(tribe: TribeType, owner: PlayerId, coords: Coords) -> UnitState {
    let unit_type = match tribe {
        TribeType::Hoodrick => UnitType::Archer,
        TribeType::Vengir => UnitType::Swordsman,
        TribeType::Oumaji => UnitType::Rider,
        TribeType::Quetzali => UnitType::Defender,
        TribeType::AiMo => UnitType::MindBender,
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, decision B): the game's Mermaid Warrior (an Amphibian before).
        TribeType::Aquarion => UnitType::MermaidWarrior,
        TribeType::Polaris => UnitType::Mooni,
        TribeType::Cymanti => UnitType::Shaman,
        _ => UnitType::Warrior,
    };
    let mut unit = UnitState::default();
    unit.owner = owner;
    unit.unit_type = unit_type;
    unit.coords = coords;
    unit.prev_coords = coords;
    unit.home_coords = Some(coords);
    // Rules v123 (Polytopia-Bot plan 11, row T5): a start unit has its full health (T3's `tribes::start`): 15 for
    // Quetzali's Defender and Vengir's Swordsman, the default 10 for every other. Written as a literal so the
    // starting-unit proof (verification/aeneas/geometry/StartingUnit.lean) can read it; the test
    // `mapgen_starting_units` checks it against `get_unit_max_health` for every tribe.
    if matches!(unit_type, UnitType::Defender | UnitType::Swordsman) {
        unit.health = 15.0;
    }
    unit
}
