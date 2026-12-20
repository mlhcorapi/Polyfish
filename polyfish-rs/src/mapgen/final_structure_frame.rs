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
        TribeType::Aquarion => UnitType::Amphibian,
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
    // Rules v123 (Polytopia-Bot plan 11, row T5): the start unit has its full health, so Quetzali's Defender and
    // Vengir's Swordsman start at 15 (T3's `tribes::start`); every other start unit has 10 either way.
    unit.health = crate::functions::get_unit_max_health(&unit);
    unit
}
