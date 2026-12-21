//! Rules v123, Elyrion (Polytopia-Bot plan 11 amendment 3, phase 6).
//!
//! Each rule is checked on one hand-made position together with a control on the other side of its condition.
//! polytopia-sim (`Kenzim/polytopia-sim` `a272e23`, rules data v28) is the special tribes' reference.

use polyfish::Action;
use polyfish::actions::city::claim_territory;
use polyfish::actions::structure::create_structure;
use polyfish::coords::Coords;
use polyfish::game::Game;
use polyfish::moves::abilities::EnchantAnimalMove;
use polyfish::settings::get_unit_setting;
use polyfish::states::{CityState, GameState, ResourceState, TechnologyState, TileState, TribeState, UnitState};
use polyfish::types::{ResourceType, StructureType, TechnologyType, TerrainType, TribeType, UnitType};

const SIZE: i32 = 7;

fn idx(x: i32, y: i32) -> i32 {
    y * SIZE + x
}

fn tech(t: TechnologyType) -> TechnologyState {
    TechnologyState {
        tech_type: t,
        discovered: true,
        discovered_turn: 0,
    }
}

/// A 7×7 board of explored fields at game version 123. Player 1 (Elyrion) has its capital at (1, 1) and player 2
/// (Bardur) at (5, 5), each a level 1 city on a Village with the 3×3 territory around it; both know Basic, Elyrion
/// Forest Magic too, and each holds 100 stars; they have met. Row 3 is neutral.
fn board() -> GameState {
    let mut state = GameState::default();
    state.settings.size = SIZE;
    state.settings.version = polyfish::research::RULES_VERSION;
    state.settings._fow = true;
    state.settings.turn = 5;
    for i in 0..SIZE * SIZE {
        let mut tile = TileState::default();
        tile.coords = Coords::from_index(i, SIZE);
        tile.terrain_type = TerrainType::Field;
        tile.explorers.insert(1);
        tile.explorers.insert(2);
        state.tiles.insert(i, tile);
    }
    for (id, tribe_type, capital) in [
        (1, TribeType::Elyrion, idx(1, 1)),
        (2, TribeType::Bardur, idx(5, 5)),
    ] {
        let mut tribe = TribeState::default();
        tribe.id = id;
        tribe.tribe_type = tribe_type;
        tribe.stars = 100;
        tribe.tech_vanilla = vec![tech(TechnologyType::Basic)];
        if tribe_type == TribeType::Elyrion {
            tribe.tech_vanilla.push(tech(TechnologyType::ForestMagic));
        }
        tribe.starting_tile_coords = Coords::from_index(capital, SIZE);
        // The two have met, so no meeting stars come with the first action.
        tribe.known_players.insert(3 - id);
        state.tribes.insert(id, tribe);
        add_city(&mut state, id, capital);
    }
    state.settings.current_player_turn_id = 1;
    state
}

/// A level 1 capital of `owner` on a Village at `at`, with the 3×3 territory around it.
fn add_city(state: &mut GameState, owner: i32, at: i32) {
    let _ = create_structure(state, at, StructureType::Village, 1);
    state.tribes.get_mut(&owner).unwrap().cities.push(CityState {
        idx: at,
        owner,
        level: 1,
        production: 1,
        ..CityState::default()
    });
    state.tiles.get_mut(&at).unwrap().capital_of = owner;
    let (x, y) = (at % SIZE, at / SIZE);
    let area: Vec<i32> = (-1..=1)
        .flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
        .filter(|&(tx, ty)| (0..SIZE).contains(&tx) && (0..SIZE).contains(&ty))
        .map(|(tx, ty)| idx(tx, ty))
        .collect();
    let mover = state.settings.current_player_turn_id;
    state.settings.current_player_turn_id = owner;
    let _ = claim_territory(state, &area, at, true);
    state.settings.current_player_turn_id = mover;
}

/// A unit of `owner` at `at` with full health, its owner cached on the tile.
fn unit(state: &mut GameState, owner: i32, at: i32, kind: UnitType) -> &mut UnitState {
    state.tiles.get_mut(&at).unwrap()._unit_owner_id = Some(owner);
    let health = get_unit_setting(kind).health;
    let created_turn = state.settings.turn;
    let units = &mut state.tribes.get_mut(&owner).unwrap().units;
    units.push(UnitState {
        owner,
        unit_type: kind,
        health,
        created_turn,
        coords: Coords::from_index(at, SIZE),
        ..UnitState::default()
    });
    units.last_mut().unwrap()
}

fn unit_at(state: &GameState, at: i32) -> Option<&UnitState> {
    state.tribes.values().flat_map(|t| t.units.iter()).find(|u| u.coords.idx == at)
}

fn game(state: GameState) -> Game {
    let mut game = Game::new();
    game.state = state;
    game
}

fn steps_from(state: &GameState, from: i32) -> Vec<i32> {
    game(state.clone())
        .legal_actions()
        .into_iter()
        .filter_map(|a| match a {
            Action::Step { source, target } if source == from => Some(target),
            _ => None,
        })
        .collect()
}

/// A flying unit stops in an enemy's zone of control (polytopia-sim checks the zone of control before Fly). A Baby
/// Dragon (2 moves) at (0, 4) reaches (2, 6) and (2, 2) only through (1, 5) and (1, 3), both beside an enemy Warrior
/// at (2, 4); without the Warrior it reaches them.
#[test]
fn flying_units_stop_in_a_zone_of_control() {
    for (enemy, reached) in [(true, false), (false, true)] {
        let mut state = board();
        unit(&mut state, 1, idx(0, 4), UnitType::BabyDragon);
        if enemy {
            unit(&mut state, 2, idx(2, 4), UnitType::Warrior);
        }
        let steps = steps_from(&state, idx(0, 4));
        assert!(steps.contains(&idx(1, 5)) && steps.contains(&idx(1, 3)), "{steps:?}");
        assert_eq!(steps.contains(&idx(2, 6)), reached, "enemy {enemy}: {steps:?}");
        assert_eq!(steps.contains(&idx(2, 2)), reached, "enemy {enemy}: {steps:?}");
    }
}

/// A unit that grows and lands more than two turns after it was made grows up at once, for free (polytopia-sim's
/// `disembark`). A Raft carrying a Dragon Egg made 3 turns ago lands as a Baby Dragon made now; one made 2 turns ago
/// lands as an egg.
#[test]
fn a_growing_unit_landing_late_grows_up() {
    for (age, grown) in [(3, true), (2, false)] {
        let mut state = board();
        state.tiles.get_mut(&idx(0, 3)).unwrap().terrain_type = TerrainType::Water;
        let turn = state.settings.turn;
        let raft = unit(&mut state, 1, idx(0, 3), UnitType::Raft);
        raft.passenger_type = Some(UnitType::DragonEgg);
        raft.created_turn = turn - age;
        let stars = state.tribes[&1].stars;
        let mut g = game(state);
        let land = Action::Step {
            source: idx(0, 3),
            target: idx(1, 3),
        };
        assert!(g.legal_actions().contains(&land), "the raft can land");
        g.play(&land).expect("landing");
        let landed = unit_at(&g.state, idx(1, 3)).expect("the landed unit");
        let (kind, created) = if grown {
            (UnitType::BabyDragon, turn)
        } else {
            (UnitType::DragonEgg, turn - age)
        };
        assert_eq!((landed.unit_type, landed.created_turn), (kind, created), "age {age}");
        assert_eq!(g.state.tribes[&1].stars, stars, "growing up is free");
    }
}

/// Units grow up at the end of their owner's turn once their age reaches the growth rate (3 for a Dragon Egg), not
/// on board, and an egg one turn short stays an egg.
#[test]
fn units_grow_up_at_the_end_of_their_turn() {
    for (age, grown) in [(3, true), (2, false)] {
        let mut state = board();
        let turn = state.settings.turn;
        unit(&mut state, 1, idx(3, 3), UnitType::DragonEgg).created_turn = turn - age;
        let mut g = game(state);
        g.play(&Action::EndTurn).expect("end turn");
        let kind = unit_at(&g.state, idx(3, 3)).expect("the unit").unit_type;
        let expected = if grown { UnitType::BabyDragon } else { UnitType::DragonEgg };
        assert_eq!(kind, expected, "age {age}");
    }
}

/// Enchant Animal costs 3 stars, uses up the game and makes a Polytaur with no home city (polytopia-sim's v28 cost,
/// a consumed build, and `trained_unit_home` off a city tile). With 2 stars it is not offered.
#[test]
fn enchant_animal_uses_up_the_game() {
    for (stars, offered) in [(3, true), (2, false)] {
        let mut state = board();
        let at = idx(2, 2);
        state.resources.insert(at, Some(ResourceState { resource_type: ResourceType::Game }));
        state.tribes.get_mut(&1).unwrap().stars = stars;
        let unseen = idx(3, 1);
        state.tiles.get_mut(&unseen).unwrap().explorers.remove(&1);
        let enchant = Action::from_move(&EnchantAnimalMove::new(at)).expect("move identity");
        let mut g = game(state);
        assert_eq!(g.legal_actions().contains(&enchant), offered, "{stars} stars");
        if !offered {
            continue;
        }
        g.play(&enchant).expect("enchant");
        assert_eq!(g.state.tribes[&1].stars, 0);
        assert!(g.state.resources.get(&at).and_then(|r| r.as_ref()).is_none(), "the game is used up");
        let polytaur = unit_at(&g.state, at).expect("the Polytaur");
        assert_eq!(polytaur.unit_type, UnitType::Polytaur);
        assert_eq!(polytaur.home_coords, None);
        // The new unit looks around, as a trained one does (polytopia-sim's `spawn_unit`).
        assert!(g.state.tiles[&unseen].explorers.contains(&1), "the Polytaur explores");
    }
}

/// A Sanctuary's level moves by the check round the tile that changed, not by a build elsewhere on the map
/// (polytopia-sim's surrounding-area check). A Sanctuary at (0, 0) stands at level 0 though the game at (1, 0) would
/// give it 1. A Lumber Hut built at (2, 2), two tiles away, leaves it at 0; one built at (0, 1), beside it, levels it.
#[test]
fn a_sanctuary_is_levelled_only_by_changes_beside_it() {
    for (at, levelled) in [(idx(2, 2), false), (idx(0, 1), true)] {
        let mut state = board();
        state.tribes.get_mut(&1).unwrap().tech_vanilla.push(tech(TechnologyType::Forestry));
        let sanctuary = idx(0, 0);
        let _ = create_structure(&mut state, sanctuary, StructureType::Sanctuary, 0);
        state.resources.insert(idx(1, 0), Some(ResourceState { resource_type: ResourceType::Game }));
        state.tiles.get_mut(&at).unwrap().terrain_type = TerrainType::Forest;
        let build = Action::Build {
            target: at,
            structure: StructureType::LumberHut,
        };
        let mut g = game(state);
        assert!(g.legal_actions().contains(&build), "{build:?} is offered");
        let _undo = g.play(&build).expect("the build");
        let level = g.state.structures[&sanctuary].as_ref().expect("the Sanctuary").level;
        assert_eq!(level, i32::from(levelled), "build at {at}");
    }
}
