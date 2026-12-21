//! Rules v123, Aquarion (Polytopia-Bot plan 11 amendment 3, phase 6).
//!
//! Each rule is checked on one hand-made position together with a control on the other side of its condition.
//! polytopia-sim (`Kenzim/polytopia-sim` `a272e23`, rules data v28) is the special tribes' reference.

use polyfish::Action;
use polyfish::actions::city::claim_territory;
use polyfish::actions::structure::create_structure;
use polyfish::coords::Coords;
use polyfish::game::Game;
use polyfish::settings::get_unit_setting;
use polyfish::states::{CityState, GameState, TechnologyState, TileState, TribeState, UnitState};
use polyfish::types::{
    AbilityType, StructureType, TechnologyType, TerrainType, TileEffect, TribeType, UnitEffect,
    UnitType,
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

/// A 7×7 board of explored fields at game version 123. Player 1 (Aquarion) has its capital at (1, 1) and player 2
/// (Bardur) at (5, 5), each a level 1 city on a Village with the 3×3 territory around it; Aquarion knows Basic and
/// Aqua Base (its start), Bardur Basic, and each holds 100 stars; they have met. Row 3 is neutral.
fn board() -> GameState {
    let mut state = GameState::default();
    state.settings.size = SIZE;
    state.settings.version = polyfish::research::RULES_VERSION;
    state.settings._fow = true;
    state.settings.turn = 5;
    state.settings._max_tribe_count = 2;
    state.settings.seed = 896_072;
    for i in 0..SIZE * SIZE {
        let mut tile = TileState::default();
        tile.coords = Coords::from_index(i, SIZE);
        tile.terrain_type = TerrainType::Field;
        tile.explorers.insert(1);
        tile.explorers.insert(2);
        state.tiles.insert(i, tile);
    }
    for (id, tribe_type, capital, techs) in [
        (
            1,
            TribeType::Aquarion,
            idx(1, 1),
            vec![TechnologyType::Basic, TechnologyType::AquaBase],
        ),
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
    state
        .tribes
        .get_mut(&owner)
        .unwrap()
        .cities
        .push(CityState {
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

fn flood(state: &mut GameState, at: i32) {
    state
        .tiles
        .get_mut(&at)
        .unwrap()
        .effects
        .insert(TileEffect::Flooded);
}

fn flooded(state: &GameState, at: i32) -> bool {
    state.tiles[&at].effects.contains(&TileEffect::Flooded)
}

fn know(state: &mut GameState, owner: i32, t: TechnologyType) {
    state
        .tribes
        .get_mut(&owner)
        .unwrap()
        .tech_vanilla
        .push(tech(t));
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
    state
        .tribes
        .values()
        .flat_map(|t| t.units.iter())
        .find(|u| u.coords.idx == at)
}

fn game(state: GameState) -> Game {
    let mut game = Game::new();
    game.state = state;
    game
}

fn legal(state: &GameState) -> Vec<Action> {
    game(state.clone()).legal_actions()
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

fn ability_offered(state: &GameState, from: i32, ability: AbilityType) -> bool {
    legal(state)
        .iter()
        .any(|a| matches!(a, Action::Ability { source: Some(s), ability: b, .. } if *s == from && *b == ability))
}

/// The capture (of a village or a ruin) offered to the unit at `at`, if any.
fn capture_at(state: &GameState, at: i32) -> Option<Action> {
    legal(state)
        .into_iter()
        .find(|a| matches!(a, Action::Capture { source, .. } if *source == at))
}

/// Aquarion's tree replaces Fishing with Aqua Fishing (polytopia-sim's `tech_overrides`): with Basic and Aqua Base it is
/// offered Aqua Fishing and not Fishing. The control is Bardur, offered Fishing and not Aqua Fishing.
#[test]
fn aquarion_researches_aqua_fishing_in_place_of_fishing() {
    let state = board();
    assert!(research_offered(&state, TechnologyType::AquaFishing));
    assert!(!research_offered(&state, TechnologyType::Fishing));
    let mut bardur = board();
    bardur.settings.current_player_turn_id = 2;
    assert!(research_offered(&bardur, TechnologyType::Fishing));
    assert!(!research_offered(&bardur, TechnologyType::AquaFishing));
}

/// A Crab floods the land tile its step reaches (Autoflood, polytopia-sim's `flood_tile_action`); a Mermaid Warrior's
/// step floods nothing.
#[test]
fn a_crabs_step_floods_the_tile_it_reaches() {
    for (kind, floods) in [(UnitType::Crab, true), (UnitType::MermaidWarrior, false)] {
        let mut state = board();
        unit(&mut state, 1, idx(1, 3), kind);
        let g = play(
            state,
            Action::Step {
                source: idx(1, 3),
                target: idx(2, 3),
            },
        );
        assert_eq!(flooded(&g.state, idx(2, 3)), floods, "{kind:?}");
    }
}

/// A city that Aquarion captures is flooded; one that another tribe captures is drained (polytopia-sim's capture).
#[test]
fn a_capture_floods_for_aquarion_and_drains_for_others() {
    for (player, kind, floods) in [
        (1, UnitType::MermaidWarrior, true),
        (2, UnitType::Warrior, false),
    ] {
        let mut state = board();
        state.settings.current_player_turn_id = player;
        let _ = create_structure(&mut state, idx(3, 3), StructureType::Village, 1);
        if !floods {
            flood(&mut state, idx(3, 3));
        }
        unit(&mut state, player, idx(3, 3), kind);
        let capture = capture_at(&state, idx(3, 3)).expect("the village capture");
        let g = play(state, capture);
        assert_eq!(flooded(&g.state, idx(3, 3)), floods, "player {player}");
    }
}

/// An Aquapult's Drench attack is offered on an empty explored field in range and floods it (polytopia-sim's attack
/// options and `flood_tile_action`); a Catapult is offered no attack on an empty tile.
#[test]
fn an_aquapults_drench_floods_an_empty_tile_in_range() {
    let mut state = board();
    terrain(&mut state, idx(1, 3), TerrainType::Water);
    unit(&mut state, 1, idx(1, 3), UnitType::Aquapult);
    let drench = Action::Attack {
        source: idx(1, 3),
        target: idx(4, 3),
    };
    assert!(!flooded(&state, idx(4, 3)));
    let g = play(state, drench);
    assert!(flooded(&g.state, idx(4, 3)), "the drenched field");

    let mut state = board();
    unit(&mut state, 1, idx(1, 3), UnitType::Catapult);
    assert!(
        !legal(&state)
            .iter()
            .any(|a| matches!(a, Action::Attack { source, .. } if *source == idx(1, 3))),
        "a Catapult attacks no empty tile"
    );
}

/// A Jelly's tentacles cover the tiles round it (polytopia-sim's `update_tentacles`), and an enemy that steps onto one
/// is hit (`tentacle_hit`); one that steps to a tile out of the Jelly's reach is not.
#[test]
fn a_jellys_tentacles_hit_an_enemy_stepping_next_to_it() {
    for (target, hit) in [(idx(3, 3), true), (idx(5, 3), false)] {
        let mut state = board();
        terrain(&mut state, idx(2, 2), TerrainType::Water);
        unit(&mut state, 1, idx(2, 2), UnitType::Jelly);
        let _ = polyfish::actions::tentacles::update_tentacles(&mut state);
        assert_eq!(
            state.tiles[&target].effects.contains(&TileEffect::Tentacle),
            hit,
            "Tentacle tile {target}"
        );
        state.settings.current_player_turn_id = 2;
        unit(&mut state, 2, idx(4, 3), UnitType::Warrior);
        let g = play(
            state,
            Action::Step {
                source: idx(4, 3),
                target,
            },
        );
        let warrior = unit_at(&g.state, target).expect("the Warrior");
        assert_eq!(
            warrior.health < get_unit_setting(UnitType::Warrior).health,
            hit,
            "step to {target}"
        );
    }
}

/// A unit that has neither moved nor attacked may clear the flood under it when its tribe cannot flood (polytopia-sim
/// above version 115). The controls: the same Warrior after a move, and an unmoved Aquarion unit.
#[test]
fn an_unmoved_unit_of_another_tribe_clears_a_flood() {
    let mut state = board();
    state.settings.current_player_turn_id = 2;
    flood(&mut state, idx(3, 3));
    unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
    assert!(ability_offered(&state, idx(3, 3), AbilityType::Drain));
    let g = play(
        state.clone(),
        Action::Ability {
            source: Some(idx(3, 3)),
            target: None,
            ability: AbilityType::Drain,
        },
    );
    assert!(!flooded(&g.state, idx(3, 3)), "drained");

    let mut moved = state;
    moved.tribes.get_mut(&2).unwrap().units[0].moved = true;
    assert!(
        !ability_offered(&moved, idx(3, 3), AbilityType::Drain),
        "after a move"
    );

    let mut aquarion = board();
    flood(&mut aquarion, idx(3, 3));
    unit(&mut aquarion, 1, idx(3, 3), UnitType::MermaidWarrior);
    assert!(
        !ability_offered(&aquarion, idx(3, 3), AbilityType::Drain),
        "Aquarion"
    );
}

/// An Amphibious unit of a tribe that knows Waterways gets a Bubble when it steps onto a flooded tile (polytopia-sim's
/// `check_bubble_step`); without Waterways it does not.
#[test]
fn waterways_gives_a_bubble_on_a_flooded_tile() {
    for waterways in [true, false] {
        let mut state = board();
        if waterways {
            know(&mut state, 1, TechnologyType::Waterways);
        }
        flood(&mut state, idx(2, 3));
        unit(&mut state, 1, idx(1, 3), UnitType::MermaidWarrior);
        let g = play(
            state,
            Action::Step {
                source: idx(1, 3),
                target: idx(2, 3),
            },
        );
        let mermaid = unit_at(&g.state, idx(2, 3)).expect("the Mermaid Warrior");
        assert_eq!(
            mermaid.effects.contains(&UnitEffect::Bubble),
            waterways,
            "Waterways {waterways}"
        );
    }
}

/// Aquarion examining a ruin on open ocean founds a Lost City (polytopia-sim's `found_lost_city`, above version 119):
/// the ruin's tile becomes a flooded field with a city of Aquarion's, and the four tiles beside it turn to shallow
/// water. The control is Bardur examining the same ruin, which founds no city.
#[test]
fn aquarion_founds_a_lost_city_on_an_ocean_ruin() {
    for (player, kind, founds) in [
        (1, UnitType::MermaidWarrior, true),
        (2, UnitType::Warrior, false),
    ] {
        let mut state = board();
        state.settings.current_player_turn_id = player;
        for x in 3..SIZE {
            for y in 0..=3 {
                terrain(&mut state, idx(x, y), TerrainType::Ocean);
            }
        }
        let ruin = idx(5, 2);
        let _ = create_structure(&mut state, ruin, StructureType::Ruin, 1);
        unit(&mut state, player, ruin, kind);
        let capture = capture_at(&state, ruin).expect("the ruin");
        let g = play(state, capture);
        let cities: Vec<i32> = g.state.tribes[&player]
            .cities
            .iter()
            .map(|c| c.idx)
            .collect();
        assert_eq!(cities.contains(&ruin), founds, "player {player}");
        if founds {
            assert_eq!(g.state.tiles[&ruin].terrain_type, TerrainType::Field);
            assert!(flooded(&g.state, ruin));
            for n in [idx(4, 2), idx(6, 2), idx(5, 1), idx(5, 3)] {
                assert_eq!(
                    g.state.tiles[&n].terrain_type,
                    TerrainType::Water,
                    "beside the city: {n}"
                );
            }
            assert_eq!(
                g.state.tiles[&idx(4, 1)].terrain_type,
                TerrainType::Ocean,
                "a diagonal stays ocean"
            );
        }
    }
}

/// Cymanti's Converter task (Rituals and three conversions) unlocks the Altar of Peace, the game's monument id 23
/// (polytopia-sim's task `convert`), not a building of its own; two conversions do not.
#[test]
fn the_converter_task_unlocks_the_altar_of_peace() {
    for (conversions, unlocked) in [(3, true), (2, false)] {
        let mut state = board();
        let cymanti = state.tribes.get_mut(&1).unwrap();
        cymanti.tribe_type = TribeType::Cymanti;
        cymanti.conversions = conversions;
        know(&mut state, 1, TechnologyType::Rituals);
        let builds: Vec<StructureType> = legal(&state)
            .into_iter()
            .filter_map(|a| match a {
                Action::Build { structure, .. } => Some(structure),
                _ => None,
            })
            .collect();
        assert_eq!(
            builds.contains(&StructureType::AltarOfPeace),
            unlocked,
            "{conversions} conversions"
        );
        assert!(!builds.contains(&StructureType::ChurchOfConverts));
    }
}
