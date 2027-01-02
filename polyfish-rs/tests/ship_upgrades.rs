//! mlhcorapi fork (Polytopia-Bot plan 24, sections 18.7 and 18.9): what people's recorded games showed about ships.
//!
//! - A ship that moved and is then upgraded may still attack, if it becomes one with Dash (a Scoutship or a Rammership). Our
//!   engine marks a unit that moved without Dash as having attacked, and the upgrade kept that mark.
//! - Taking back a landing with which a unit grows up gives the ship back. The unit's type was put over the ship's.

use polyfish::actions::structure::create_structure;
use polyfish::actions::units::{push_unit, spawn_unit};
use polyfish::functions::get_true_unit_at;
use polyfish::game::Game;
use polyfish::states::{CityState, GameState, TechnologyState, TileState, TribeState, UnitState};
use polyfish::types::{AbilityType, CityRewardType, StructureType, TechnologyType, TerrainType, TribeType, UnitEffect, UnitType};
use polyfish::{Action, Coords, TurnRotation};

const SIZE: i32 = 11;

fn at(x: i32, y: i32) -> i32 {
    y * SIZE + x
}

/// 11×11 explored tiles, land to the left of column 4 and water from there on. Player 1's capital at (1, 5) owns the whole left half,
/// player 2 stands at (9, 9). Player 1 knows everything that makes ships, and it is its turn.
fn board() -> Game {
    let mut game = Game::new();
    let state = &mut game.state;
    state.settings.size = SIZE;
    state.settings._fow = false;
    state.settings.version = 123;
    state.settings.turn = 6;
    state.settings.current_player_turn_id = 1;
    for idx in 0..SIZE * SIZE {
        let (x, land) = (idx % SIZE, idx % SIZE < 4 || idx == at(9, 9));
        state.tiles.insert(
            idx,
            TileState {
                coords: Coords::from_index(idx, SIZE),
                terrain_type: if land { TerrainType::Field } else { TerrainType::Water },
                explorers: [1, 2].into_iter().collect(),
                owner: (x < 7) as i32,
                ruling_city_coords: (x < 7).then(|| Coords::from_index(at(1, 5), SIZE)),
                ..TileState::default()
            },
        );
    }
    for (id, tribe_type, idx) in [(1, TribeType::Imperius, at(1, 5)), (2, TribeType::Elyrion, at(9, 9))] {
        let tile = state.tiles.get_mut(&idx).unwrap();
        (tile.capital_of, tile.owner, tile.ruling_city_coords) = (id, id, Some(tile.coords));
        let rewards = vec![CityRewardType::Workshop];
        let city = CityState { idx, owner: id, level: 2, production: 3, rewards, ..CityState::default() };
        let tech = |tech_type| TechnologyState { tech_type, discovered: true, discovered_turn: 0 };
        use TechnologyType as T;
        let tech_vanilla = [T::Fishing, T::Sailing, T::Navigation, T::Ramming, T::Climbing].map(tech).to_vec();
        state.tribes.insert(id, TribeState { id, tribe_type, stars: 50, cities: vec![city], tech_vanilla, ..TribeState::default() });
    }
    game.post_load();
    game
}

/// A unit on the board, ready to act.
fn put(game: &mut Game, owner: i32, kind: UnitType, idx: i32) {
    let _ = spawn_unit(&mut game.state, owner, kind, idx, false);
    let unit = game.state.tribes.get_mut(&owner).unwrap().units.last_mut().unwrap();
    (unit.moved, unit.attacked) = (false, false);
    if kind == UnitType::Raft {
        unit.passenger_type = Some(UnitType::Warrior);
    }
}

fn on(state: &GameState, idx: i32) -> UnitState {
    *get_true_unit_at(state, idx).unwrap_or_else(|| panic!("no unit on {idx}"))
}

fn step(source: i32, target: i32) -> Action {
    Action::Step { source, target }
}

fn upgrade(source: i32, unit: UnitType) -> Action {
    Action::Upgrade { source, unit }
}

fn attacks(game: &Game, source: i32) -> bool {
    game.legal_actions().iter().any(|a| matches!(a, Action::Attack { source: s, .. } if *s == source))
}

/// Plays the actions one on top of the other, each of them legal; looks at the result; and takes them back one by one.
fn played(game: &mut Game, actions: &[Action], look: &dyn Fn(&mut Game)) {
    let Some((first, rest)) = actions.split_first() else { return look(game) };
    assert!(game.legal_actions().contains(first), "{first:?} is not legal");
    let before = serde_json::to_value(&game.state).unwrap();
    let undo = game.simulate(first, TurnRotation::SamePlayer).unwrap();
    played(game, rest, look);
    undo(&mut game.state);
    assert_eq!(before, serde_json::to_value(&game.state).unwrap(), "{first:?} was not taken back");
}

#[test]
fn a_ship_that_moved_may_attack_as_what_it_is_upgraded_to() {
    for (kind, can) in [(UnitType::Scoutship, true), (UnitType::Rammership, true), (UnitType::Bomber, false)] {
        let mut game = board();
        put(&mut game, 1, UnitType::Raft, at(4, 5));
        put(&mut game, 2, UnitType::Raft, at(6, 5));
        played(&mut game, &[step(at(4, 5), at(5, 5))], &|g| {
            let u = on(&g.state, at(5, 5));
            assert_eq!((u.moved, u.attacked, u.stepped), (true, true, true));
            assert!(!attacks(g, at(5, 5)), "a Raft never attacks");
        });
        played(&mut game, &[step(at(4, 5), at(5, 5)), upgrade(at(5, 5), kind)], &|g| {
            assert_eq!(attacks(g, at(5, 5)), can, "{kind:?}");
            let u = on(&g.state, at(5, 5));
            assert_eq!((u.attacked, u.stepped), (!can, !can), "a ship that can't attack any more is marked so");
            assert!(!g.legal_actions().iter().any(|a| matches!(a, Action::Step { source, .. } if *source == at(5, 5))), "it has moved");
        });
        // Once, and without a move before it as ever (a Bomber may attack then).
        if can {
            let hit = Action::Attack { source: at(5, 5), target: at(6, 5) };
            played(&mut game, &[step(at(4, 5), at(5, 5)), upgrade(at(5, 5), kind), hit], &|g| {
                assert!(!attacks(g, at(5, 5)), "one attack a turn");
            });
        }
        let mut game = board();
        put(&mut game, 1, UnitType::Raft, at(5, 5));
        put(&mut game, 2, UnitType::Raft, at(6, 5));
        played(&mut game, &[upgrade(at(5, 5), kind)], &|g| assert!(attacks(g, at(5, 5))));
    }
}

/// A unit that boarded this turn, one that rested and one that was frozen have no attack left, whatever the ship becomes.
#[test]
fn other_marks_stay_through_an_upgrade() {
    let mut game = board();
    let port = at(4, 5);
    let _ = create_structure(&mut game.state, port, StructureType::Port, 1);
    put(&mut game, 1, UnitType::Warrior, at(3, 5));
    put(&mut game, 2, UnitType::Raft, at(5, 5));
    played(&mut game, &[step(at(3, 5), port), upgrade(port, UnitType::Rammership)], &|g| {
        let u = on(&g.state, port);
        assert_eq!((u.attacked, u.stepped), (true, false));
        assert!(!attacks(g, port), "it boarded this turn");
    });

    let mut game = board();
    put(&mut game, 1, UnitType::Raft, at(5, 5));
    put(&mut game, 2, UnitType::Raft, at(6, 5));
    game.state.tribes.get_mut(&1).unwrap().units[0].health = 5.0;
    let rest = Action::Ability { source: Some(at(5, 5)), target: None, ability: AbilityType::Recover };
    played(&mut game, &[rest, upgrade(at(5, 5), UnitType::Rammership)], &|g| assert!(!attacks(g, at(5, 5)), "it rested"));

    let mut game = board();
    put(&mut game, 1, UnitType::Raft, at(4, 5));
    let _ = game.play(&step(at(4, 5), at(5, 5))).unwrap();
    let undo = polyfish::actions::freeze::freeze_unit(&mut game.state, 2, at(5, 5));
    let u = on(&game.state, at(5, 5));
    assert!(u.effects.contains(&UnitEffect::Frozen));
    assert_eq!((u.attacked, u.stepped), (true, false));
    undo(&mut game.state);
    assert!(on(&game.state, at(5, 5)).stepped);
}

/// A Skate unit without Dash has only moved while it stays on ice. A step that ends off the ice spends its attack, also if the unit then
/// freezes the water under it, as a Mooni does on a bridge.
#[test]
fn a_skater_that_leaves_the_ice_has_no_attack_left() {
    let (fortress, mooni) = (UnitType::IceFortress, UnitType::Mooni);
    for (kind, target, only_moved) in [(fortress, at(6, 5), true), (fortress, at(5, 6), false), (mooni, at(6, 5), true), (mooni, at(4, 5), false)] {
        let mut game = board();
        for (idx, terrain) in [(at(5, 5), TerrainType::Ice), (at(6, 5), TerrainType::Ice), (at(5, 6), TerrainType::Field), (at(4, 5), TerrainType::Water)] {
            game.state.tiles.get_mut(&idx).unwrap().terrain_type = terrain;
        }
        let _ = create_structure(&mut game.state, at(4, 5), StructureType::Bridge, 1);
        put(&mut game, 1, kind, at(5, 5));
        played(&mut game, &[step(at(5, 5), target)], &|g| {
            let u = on(&g.state, target);
            assert_eq!((u.moved, u.attacked, u.stepped), (true, true, only_moved));
        });
    }
}

/// The mark is gone when its owner's next turn begins, and a saved game keeps it in between.
#[test]
fn the_mark_lasts_one_turn_and_is_saved() {
    let mut game = board();
    put(&mut game, 1, UnitType::Raft, at(4, 5));
    assert!(!serde_json::to_string(&game.state).unwrap().contains("stepped"), "not written while false");
    let _ = game.play(&step(at(4, 5), at(5, 5))).unwrap();
    let read = Game::from_json(&game.to_json().unwrap()).unwrap();
    assert!(on(&read.state, at(5, 5)).stepped);
    let _ = game.play(&Action::EndTurn).unwrap();
    let _ = game.play(&Action::EndTurn).unwrap();
    let u = on(&game.state, at(5, 5));
    assert_eq!((u.moved, u.attacked, u.stepped), (false, false, false));
}

/// A push leaves the marks as they are, but for a unit that it puts aboard.
#[test]
fn a_push_keeps_the_mark_unless_the_unit_boards() {
    let mut game = board();
    put(&mut game, 1, UnitType::Raft, at(4, 5));
    let _ = game.play(&step(at(4, 5), at(5, 5))).unwrap();
    let _ = push_unit(&mut game.state, at(5, 5)).unwrap();
    let raft = game.state.tribes[&1].units[0];
    assert!(raft.coords.idx != at(5, 5) && raft.stepped && raft.attacked);

    // A Defender walks and is pushed into a port: that uses it up for good.
    let mut game = board();
    for i in 0..SIZE * SIZE {
        if i % SIZE == 4 {
            let _ = create_structure(&mut game.state, i, StructureType::Port, 1);
        } else if i % SIZE < 4 && i % SIZE > 1 && i != at(3, 5) {
            game.state.tiles.get_mut(&i).unwrap().terrain_type = TerrainType::Water;
        }
    }
    put(&mut game, 1, UnitType::Defender, at(3, 5));
    let u = &mut game.state.tribes.get_mut(&1).unwrap().units[0];
    (u.moved, u.attacked, u.stepped) = (true, true, true);
    let _ = push_unit(&mut game.state, at(3, 5)).unwrap();
    let raft = game.state.tribes[&1].units[0];
    assert_eq!((raft.unit_type, raft.attacked, raft.stepped), (UnitType::Raft, true, false));
}

#[test]
fn a_landing_with_which_a_unit_grows_up_is_taken_back() {
    for ship in [UnitType::Raft, UnitType::Scoutship, UnitType::Rammership, UnitType::Bomber] {
        let mut game = board();
        put(&mut game, 1, ship, at(4, 5));
        let turn = game.state.settings.turn;
        let u = &mut game.state.tribes.get_mut(&1).unwrap().units[0];
        (u.passenger_type, u.created_turn) = (Some(UnitType::DragonEgg), turn - 3);
        played(&mut game, &[step(at(4, 5), at(3, 5))], &|g| {
            assert_eq!(on(&g.state, at(3, 5)).unit_type, UnitType::BabyDragon);
        });
    }
}
