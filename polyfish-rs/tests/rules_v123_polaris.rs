//! Rules v123, Polaris (Polytopia-Bot plan 11 amendment 3, phase 6).
//!
//! Each rule is checked on one hand-made position together with a control on the other side of its condition.
//! polytopia-sim (`Kenzim/polytopia-sim` `a272e23`, rules data v28, its `docs/polaris.md` and `docs/freezing.md`) is
//! the special tribes' reference.

use polyfish::Action;
use polyfish::actions::city::claim_territory;
use polyfish::actions::freeze::ice_bank_level;
use polyfish::actions::structure::create_structure;
use polyfish::coords::Coords;
use polyfish::game::Game;
use polyfish::settings::get_unit_setting;
use polyfish::states::{CityState, GameState, TechnologyState, TileState, TribeState, UnitState};
use polyfish::types::{
    AbilityType, StructureType, TechnologyType, TerrainType, TribeType, UnitEffect, UnitType,
};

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

/// A 7×7 board of explored fields at game version 123. Player 1 (Polaris) has its capital at (1, 1) and player 2
/// (Bardur) at (5, 5), each a level 1 city on a Village with the 3×3 territory around it; Polaris knows Basic and
/// Frostwork (its start), Bardur Basic, and each holds 100 stars; they have met. Row 3 is neutral.
fn board() -> GameState {
    let mut state = GameState::default();
    state.settings.size = SIZE;
    state.settings.version = polyfish::research::RULES_VERSION;
    state.settings._fow = true;
    state.settings.turn = 5;
    state.settings._max_tribe_count = 2;
    for i in 0..SIZE * SIZE {
        let mut tile = TileState::default();
        tile.coords = Coords::from_index(i, SIZE);
        tile.terrain_type = TerrainType::Field;
        tile.explorers.insert(1);
        tile.explorers.insert(2);
        state.tiles.insert(i, tile);
    }
    for (id, tribe_type, capital, techs) in [
        (1, TribeType::Polaris, idx(1, 1), vec![TechnologyType::Basic, TechnologyType::Frostwork]),
        (2, TribeType::Bardur, idx(5, 5), vec![TechnologyType::Basic]),
    ] {
        let mut tribe = TribeState::default();
        tribe.id = id;
        tribe.tribe_type = tribe_type;
        tribe.stars = 100;
        tribe.tech_vanilla = techs.into_iter().map(tech).collect();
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

fn terrain(state: &mut GameState, at: i32, terrain: TerrainType) {
    state.tiles.get_mut(&at).unwrap().terrain_type = terrain;
}

/// Row 3 (neutral) turned to ice.
fn ice_row(state: &mut GameState) {
    for x in 0..SIZE {
        terrain(state, idx(x, 3), TerrainType::Ice);
    }
}

fn know(state: &mut GameState, owner: i32, t: TechnologyType) {
    state.tribes.get_mut(&owner).unwrap().tech_vanilla.push(tech(t));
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

fn legal(state: &GameState) -> Vec<Action> {
    game(state.clone()).legal_actions()
}

fn steps_from(state: &GameState, from: i32) -> Vec<i32> {
    legal(state)
        .into_iter()
        .filter_map(|a| match a {
            Action::Step { source, target } if source == from => Some(target),
            _ => None,
        })
        .collect()
}

fn ability_offered(state: &GameState, from: i32, ability: AbilityType) -> bool {
    legal(state)
        .iter()
        .any(|a| matches!(a, Action::Ability { source: Some(s), ability: b, .. } if *s == from && *b == ability))
}

fn play(state: GameState, action: Action) -> Game {
    let mut g = game(state);
    assert!(g.legal_actions().contains(&action), "{action:?} is offered");
    let _undo = g.play(&action).expect("the action");
    g
}

fn research_offered(state: &GameState, t: TechnologyType) -> bool {
    legal(state).contains(&Action::Research { technology: t })
}

/// Frostwork leads to Sledding and Ice Fishing; Sledding to Polar Warfare and Ice Fishing to Polarism (polytopia-sim's
/// `tech_overrides`). Polaris is offered neither Fishing's old children nor Polarism straight from Frostwork, as before.
#[test]
fn frostwork_leads_to_sledding_and_ice_fishing() {
    let state = board();
    assert!(research_offered(&state, TechnologyType::Sledding));
    assert!(research_offered(&state, TechnologyType::IceFishing));
    assert!(!research_offered(&state, TechnologyType::Polarism));
    assert!(!research_offered(&state, TechnologyType::PolarWarfare));
    for t in [TechnologyType::Ramming, TechnologyType::Sailing, TechnologyType::Fishing] {
        assert!(!research_offered(&state, t), "{t:?}");
    }
    let mut sledding = board();
    know(&mut sledding, 1, TechnologyType::Sledding);
    assert!(research_offered(&sledding, TechnologyType::PolarWarfare));
    assert!(!research_offered(&sledding, TechnologyType::Polarism));
    let mut fishing = board();
    know(&mut fishing, 1, TechnologyType::IceFishing);
    assert!(research_offered(&fishing, TechnologyType::Polarism));
    assert!(!research_offered(&fishing, TechnologyType::PolarWarfare));
}

/// A Gaami freezes the area round it when it has neither moved nor attacked (polytopia-sim's `can_freeze_area`): the
/// water next to it turns to Ice of the Polaris climate, and the enemy Warrior next to it is frozen and spent. The
/// control is the same Gaami after a move, which is not offered the freeze.
#[test]
fn freeze_area_freezes_water_and_enemy_units_round_an_unmoved_unit() {
    for moved in [false, true] {
        let mut state = board();
        terrain(&mut state, idx(3, 3), TerrainType::Water);
        unit(&mut state, 1, idx(2, 3), UnitType::Gaami).moved = moved;
        unit(&mut state, 2, idx(2, 4), UnitType::Warrior);
        assert_eq!(ability_offered(&state, idx(2, 3), AbilityType::FreezeArea), !moved, "moved {moved}");
        if moved {
            continue;
        }
        let g = play(
            state,
            Action::Ability {
                source: Some(idx(2, 3)),
                target: None,
                ability: AbilityType::FreezeArea,
            },
        );
        let water = &g.state.tiles[&idx(3, 3)];
        assert_eq!((water.terrain_type, water.climate), (TerrainType::Ice, TribeType::Polaris));
        let warrior = unit_at(&g.state, idx(2, 4)).expect("the Warrior");
        assert!(warrior.effects.contains(&UnitEffect::Frozen));
        assert_eq!((warrior.moved, warrior.attacked), (true, true));
    }
}

/// A Mooni's step freezes round the tile it reaches (Autofreeze, polytopia-sim's move), but a Mooni trained in a city
/// freezes nothing (polytopia-sim's `do_train`; before, training froze the square round the city).
#[test]
fn a_moonis_step_freezes_round_it_but_training_one_does_not() {
    let mut state = board();
    ice_row(&mut state);
    terrain(&mut state, idx(4, 2), TerrainType::Water);
    unit(&mut state, 1, idx(2, 3), UnitType::Mooni);
    let g = play(
        state,
        Action::Step {
            source: idx(2, 3),
            target: idx(3, 3),
        },
    );
    assert_eq!(g.state.tiles[&idx(4, 2)].terrain_type, TerrainType::Ice, "water beside the new tile");

    let mut state = board();
    terrain(&mut state, idx(2, 2), TerrainType::Water);
    let g = play(
        state,
        Action::Summon {
            target: idx(1, 1),
            unit: UnitType::Mooni,
        },
    );
    assert_eq!(unit_at(&g.state, idx(1, 1)).map(|u| u.unit_type), Some(UnitType::Mooni));
    assert_eq!(g.state.tiles[&idx(2, 2)].terrain_type, TerrainType::Water, "training freezes nothing");
}

/// A frozen unit thaws when its owner ends a turn (polytopia-sim's `thaw_units`), not before: at its owner's turn start
/// it is still frozen and spent. Player 1 freezes a Bardur Warrior; player 1 ends its turn, and at player 2's turn the
/// Warrior is frozen and offered no step; player 2 ends its turn and the Warrior thaws.
#[test]
fn a_frozen_unit_thaws_when_its_owner_ends_its_turn() {
    let mut state = board();
    unit(&mut state, 1, idx(2, 3), UnitType::Gaami);
    unit(&mut state, 2, idx(2, 4), UnitType::Warrior);
    let mut g = play(
        state,
        Action::Ability {
            source: Some(idx(2, 3)),
            target: None,
            ability: AbilityType::FreezeArea,
        },
    );
    let _ = g.play(&Action::EndTurn).expect("player 1 ends its turn");
    assert_eq!(g.state.settings.current_player_turn_id, 2);
    let warrior = unit_at(&g.state, idx(2, 4)).expect("the Warrior");
    assert!(warrior.effects.contains(&UnitEffect::Frozen), "still frozen in its owner's turn");
    assert!(steps_from(&g.state, idx(2, 4)).is_empty(), "a frozen unit does not move");
    let _ = g.play(&Action::EndTurn).expect("player 2 ends its turn");
    let warrior = unit_at(&g.state, idx(2, 4)).expect("the Warrior");
    assert!(!warrior.effects.contains(&UnitEffect::Frozen), "thawed at its owner's turn end");
}

/// An Ice Archer's hit freezes the unit it hit, if it survived, and takes no hit back (polytopia-sim's attack command and
/// `can_defender_retaliate`). The control is an Archer in its place, which freezes nothing and takes the Warrior's hit.
#[test]
fn the_ice_archers_hit_freezes_a_survivor_and_takes_no_hit_back() {
    for kind in [UnitType::IceArcher, UnitType::Archer] {
        let mut state = board();
        unit(&mut state, 1, idx(2, 3), kind);
        unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
        let g = play(
            state,
            Action::Attack {
                source: idx(2, 3),
                target: idx(3, 3),
            },
        );
        let ice = kind == UnitType::IceArcher;
        let warrior = unit_at(&g.state, idx(3, 3)).expect("the Warrior survives");
        assert_eq!(warrior.effects.contains(&UnitEffect::Frozen), ice, "{kind:?}");
        assert_eq!((warrior.moved, warrior.attacked), (ice, ice), "{kind:?}");
        let archer = unit_at(&g.state, idx(2, 3)).expect("the archer");
        assert_eq!(archer.health == get_unit_setting(kind).health, ice, "{kind:?} health {}", archer.health);
    }
}

/// A frozen defender does not hit back (polytopia-sim's `can_defender_retaliate`). A Bardur Warrior hits a Polaris
/// Warrior; when the Polaris Warrior is frozen the attacker keeps its health, otherwise it takes the hit back.
#[test]
fn a_frozen_defender_does_not_hit_back() {
    for frozen in [true, false] {
        let mut state = board();
        state.settings.current_player_turn_id = 2;
        let defender = unit(&mut state, 1, idx(3, 3), UnitType::Warrior);
        if frozen {
            defender.effects.insert(UnitEffect::Frozen);
        }
        unit(&mut state, 2, idx(3, 4), UnitType::Warrior);
        let g = play(
            state,
            Action::Attack {
                source: idx(3, 4),
                target: idx(3, 3),
            },
        );
        let attacker = unit_at(&g.state, idx(3, 4)).expect("the attacker");
        assert_eq!(attacker.health == 10.0, frozen, "frozen {frozen}: health {}", attacker.health);
    }
}

/// Break Ice turns every breakable ice tile of the square round the unit to Ocean, or to Water when land that is not ice
/// lies beside it on a side (polytopia-sim's `do_break_ice`); the unit's own tile breaks only under a swimmer, a flyer
/// or a hidden unit. A Warrior of Polaris at (2, 3) on the ice row breaks (1, 3) and (3, 3), each with a field above,
/// to Water; its own tile and (4, 3) stay ice. A Gaami (Autofreeze) is never offered Break Ice.
#[test]
fn break_ice_breaks_the_square_round_the_unit() {
    let mut state = board();
    ice_row(&mut state);
    unit(&mut state, 1, idx(2, 3), UnitType::Warrior);
    let g = play(
        state.clone(),
        Action::Ability {
            source: Some(idx(2, 3)),
            target: None,
            ability: AbilityType::BreakIce,
        },
    );
    for (x, broken) in [(1, true), (2, false), (3, true), (4, false)] {
        let expected = if broken { TerrainType::Water } else { TerrainType::Ice };
        assert_eq!(g.state.tiles[&idx(x, 3)].terrain_type, expected, "x {x}");
    }
    let warrior = unit_at(&g.state, idx(2, 3)).expect("the Warrior");
    assert_eq!((warrior.moved, warrior.attacked), (true, true), "the unit is spent");

    // Ocean where no land is beside the tile on a side: a 3×3 of ice inside water below the Polaris capital.
    let mut open = board();
    for y in 2..=4 {
        for x in 0..=4 {
            terrain(&mut open, idx(x, y), TerrainType::Water);
        }
    }
    for y in 2..=4 {
        for x in 1..=3 {
            terrain(&mut open, idx(x, y), TerrainType::Ice);
        }
    }
    unit(&mut open, 1, idx(2, 3), UnitType::Warrior);
    let g = play(
        open,
        Action::Ability {
            source: Some(idx(2, 3)),
            target: None,
            ability: AbilityType::BreakIce,
        },
    );
    // (1, 3) has water and ice on its sides; (2, 2) has the field (2, 1) above it.
    assert_eq!(g.state.tiles[&idx(1, 3)].terrain_type, TerrainType::Ocean, "no land beside it");
    assert_eq!(g.state.tiles[&idx(2, 2)].terrain_type, TerrainType::Water, "a field beside it");

    let mut gaami = board();
    ice_row(&mut gaami);
    unit(&mut gaami, 1, idx(2, 3), UnitType::Gaami);
    assert!(!ability_offered(&gaami, idx(2, 3), AbilityType::BreakIce), "Autofreeze never breaks ice");
}

/// The Ice Bank's level is one for every 20 frozen tiles on the map, at most 30 (polytopia-sim's ice bank): a frozen
/// tile is Ice, or land of the Polaris climate; water of the Polaris climate is not frozen.
#[test]
fn the_ice_banks_level_counts_frozen_tiles() {
    let mut state = board();
    // 19 Ice tiles.
    for i in 0..19 {
        terrain(&mut state, i, TerrainType::Ice);
    }
    assert_eq!(ice_bank_level(&state), 0);
    // Water of the Polaris climate does not count.
    terrain(&mut state, 30, TerrainType::Water);
    state.tiles.get_mut(&30).unwrap().climate = TribeType::Polaris;
    assert_eq!(ice_bank_level(&state), 0);
    // Land of the Polaris climate does.
    state.tiles.get_mut(&31).unwrap().climate = TribeType::Polaris;
    assert_eq!(ice_bank_level(&state), 1);
    assert_eq!(
        polyfish::settings::structures::tribe_structure(StructureType::Market, TribeType::Polaris),
        Some(StructureType::IceBank)
    );
    assert_eq!(polyfish::settings::structures::tribe_structure(StructureType::Port, TribeType::Polaris), None);
}

/// A skater moves its own movement on ice (Battle Sled 3), with no bonus for standing on ice, and a step off the ice
/// ends its move (polytopia-sim's `movement_points` and movement cost). From (0, 3) on the ice row it reaches (3, 3)
/// but not (4, 3), and the field (1, 4) but nothing beyond it.
#[test]
fn a_skater_moves_its_own_movement_on_ice_and_stops_off_it() {
    let mut state = board();
    ice_row(&mut state);
    unit(&mut state, 1, idx(0, 3), UnitType::BattleSled);
    let steps = steps_from(&state, idx(0, 3));
    assert!(steps.contains(&idx(3, 3)), "{steps:?}");
    assert!(!steps.contains(&idx(4, 3)), "{steps:?}");
    assert!(steps.contains(&idx(1, 4)), "{steps:?}");
    assert!(!steps.contains(&idx(1, 5)), "{steps:?}");
}

/// Polarism gives Glide: a step onto ice costs 0.9 for a unit that does not skate (polytopia-sim's movement cost), so a
/// Warrior on the ice row reaches two ice tiles; without Polarism it reaches one.
#[test]
fn glide_lets_a_warrior_cross_two_ice_tiles() {
    for polarism in [true, false] {
        let mut state = board();
        ice_row(&mut state);
        if polarism {
            know(&mut state, 1, TechnologyType::IceFishing);
            know(&mut state, 1, TechnologyType::Polarism);
        }
        unit(&mut state, 1, idx(0, 3), UnitType::Warrior);
        let steps = steps_from(&state, idx(0, 3));
        assert!(steps.contains(&idx(1, 3)), "{steps:?}");
        assert_eq!(steps.contains(&idx(2, 3)), polarism, "polarism {polarism}: {steps:?}");
    }
}

/// A Port on frozen water is plain ice: an enemy's may be entered, and a land unit stepping onto it does not board
/// (polytopia-sim's port checks ask for water). The control is the same enemy Port on water, which a land unit may not
/// enter.
#[test]
fn a_port_on_ice_is_plain_ice() {
    for frozen in [true, false] {
        let mut state = board();
        ice_row(&mut state);
        if !frozen {
            terrain(&mut state, idx(3, 3), TerrainType::Water);
        }
        let _ = create_structure(&mut state, idx(3, 3), StructureType::Port, 1);
        state.tiles.get_mut(&idx(3, 3)).unwrap().owner = 2;
        unit(&mut state, 1, idx(2, 3), UnitType::Warrior);
        let steps = steps_from(&state, idx(2, 3));
        assert_eq!(steps.contains(&idx(3, 3)), frozen, "frozen {frozen}: {steps:?}");
        if frozen {
            let g = play(
                state,
                Action::Step {
                    source: idx(2, 3),
                    target: idx(3, 3),
                },
            );
            let warrior = unit_at(&g.state, idx(3, 3)).expect("the Warrior");
            assert_eq!(warrior.unit_type, UnitType::Warrior, "nothing boards on ice");
        }
    }
}

/// A unit with attack 0 (the Mooni) attacks only with Convert or Infiltrate (polytopia-sim's attack options), so a
/// Mooni beside a Bardur Warrior is offered no attack; a Battle Sled in its place is.
#[test]
fn a_mooni_offers_no_attack() {
    for kind in [UnitType::Mooni, UnitType::BattleSled] {
        let mut state = board();
        ice_row(&mut state);
        unit(&mut state, 1, idx(2, 3), kind);
        unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
        let attacks = legal(&state)
            .iter()
            .any(|a| matches!(a, Action::Attack { source, .. } if *source == idx(2, 3)));
        assert_eq!(attacks, kind == UnitType::BattleSled, "{kind:?}");
    }
}

/// An Ice Bank is unique to its player (polytopia-sim's ability `unique`), and every build sets every bank to the level
/// the frozen tiles give (`check_ice_bank_levels` after `Command::Build`); found by the registered special set. With
/// Trade and 19 Ice tiles, a bank built at (0, 0) starts at level 0 and is not offered again at (2, 0); a 20th Ice tile
/// leaves it at 0 until a Road is built, which raises it to 1.
#[test]
fn an_ice_bank_is_unique_and_every_build_relevels_it() {
    let mut state = board();
    know(&mut state, 1, TechnologyType::Roads);
    know(&mut state, 1, TechnologyType::Trade);
    // 19 Ice tiles from (0, 3) on, none of them a capital.
    let tiles: Vec<i32> = (idx(0, 3)..SIZE * SIZE).filter(|&i| i != idx(5, 5)).take(20).collect();
    for &i in &tiles[..19] {
        terrain(&mut state, i, TerrainType::Ice);
    }
    let bank = |target: i32| Action::Build { target, structure: StructureType::IceBank };
    assert!(legal(&state).contains(&bank(idx(2, 0))));
    let mut g = play(state, bank(idx(0, 0)));
    assert_eq!(g.state.structures[&idx(0, 0)].as_ref().unwrap().level, 0);
    assert!(!g.legal_actions().contains(&bank(idx(2, 0))), "one Ice Bank per player");
    terrain(&mut g.state, tiles[19], TerrainType::Ice);
    assert_eq!(ice_bank_level(&g.state), 1);
    assert_eq!(g.state.structures[&idx(0, 0)].as_ref().unwrap().level, 0);
    let g = play(g.state, Action::Build { target: idx(2, 2), structure: StructureType::Road });
    assert_eq!(g.state.structures[&idx(0, 0)].as_ref().unwrap().level, 1);
}

/// Polarism takes Aquatism's place in Polaris's tree but unlocks no defence bonus (polytopia-sim's tech data: only
/// Aquatism's `defence_bonus_unlocks` names water); found by the registered special set. A Polaris unit on water with
/// Polarism defends at 1.0; a Bardur unit on water with Aquatism at 1.5.
#[test]
fn polarism_gives_no_defence_bonus_on_water() {
    let mut state = board();
    terrain(&mut state, idx(2, 3), TerrainType::Water);
    terrain(&mut state, idx(4, 3), TerrainType::Water);
    know(&mut state, 1, TechnologyType::Polarism);
    know(&mut state, 2, TechnologyType::Aquatism);
    unit(&mut state, 1, idx(2, 3), UnitType::Warrior);
    unit(&mut state, 2, idx(4, 3), UnitType::Warrior);
    let bonus = |at: i32| polyfish::functions::get_defense_bonus(&state, unit_at(&state, at).unwrap());
    assert_eq!(bonus(idx(2, 3)), 1.0);
    assert_eq!(bonus(idx(4, 3)), 1.5);
}
