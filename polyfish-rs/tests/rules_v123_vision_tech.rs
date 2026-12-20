//! Rules v123, first slice (Polytopia-Bot plan 11, phase 1): visibility, meeting, the tech tree and ruins.
//!
//! Each rule is checked on one hand-made position together with a control: the same position on the other side of the
//! rule's condition, so a test fails if the rule is applied everywhere as well as when it is applied nowhere.
//! T3's engine (game version 123) is the reference; the row ids are plan 11's.

use polyfish::Action;
use polyfish::actions::discovery::capital_vision;
use polyfish::actions::try_discover_other_tribes;
use polyfish::coords::Coords;
use polyfish::functions::{get_adjacent_indices, get_star_exchange, is_resource_visible_to_tribe};
use polyfish::game::Game;
use polyfish::mapgen::{MapGenSettings, generate};
use polyfish::research::{self, MatchConfig, Opponent};
use polyfish::settings::technology::{
    get_researchable_techs, get_tech_cost, get_technology_setting as technology_setting,
};
use polyfish::states::{TechnologyState, TribeState};
use polyfish::types::{
    MapSize, MapType, ResourceType, StructureType, TechnologyType, TerrainType, TribeType,
};

fn fixture(tribes: [TribeType; 2]) -> Game {
    research::new_match(
        MapSize::Tiny,
        tribes,
        42,
        MatchConfig::new(Opponent::Expert, 2),
    )
}

fn tech(t: TechnologyType) -> TechnologyState {
    TechnologyState {
        tech_type: t,
        discovered: true,
        discovered_turn: 0,
    }
}

fn set_techs(game: &mut Game, player: i32, techs: &[TechnologyType]) {
    let tribe = game.state.tribes.get_mut(&player).unwrap();
    tribe.tech_vanilla = std::iter::once(TechnologyType::Basic)
        .chain(techs.iter().copied())
        .map(tech)
        .collect();
}

/// V1: game and fish are always visible; crop and metal with any tech of their branch; starfish from Sailing.
#[test]
fn v1_resources_show_once_their_branch_is_open() {
    let mut game = fixture([TribeType::Imperius, TribeType::Bardur]);
    set_techs(&mut game, 1, &[]);
    let sees = |g: &Game, r| is_resource_visible_to_tribe(&g.state, r, 1, None);
    for r in [ResourceType::Fruit, ResourceType::Game, ResourceType::Fish] {
        assert!(sees(&game, r), "{r:?} is visible with no technology");
    }
    // Control: the three gated resources stay hidden without their technologies.
    for r in [
        ResourceType::Crop,
        ResourceType::Metal,
        ResourceType::Starfish,
    ] {
        assert!(!sees(&game, r), "{r:?} is hidden with no technology");
    }
    for (t, r) in [
        (TechnologyType::Organization, ResourceType::Crop),
        (TechnologyType::Farming, ResourceType::Crop),
        (TechnologyType::Construction, ResourceType::Crop),
        (TechnologyType::Climbing, ResourceType::Metal),
        (TechnologyType::Mining, ResourceType::Metal),
        (TechnologyType::Smithery, ResourceType::Metal),
        (TechnologyType::Sailing, ResourceType::Starfish),
        (TechnologyType::Navigation, ResourceType::Starfish),
    ] {
        set_techs(&mut game, 1, &[t]);
        assert!(sees(&game, r), "{r:?} is visible with {t:?}");
    }
    // Control: Fishing alone does not show starfish (it unlocks no Star Fishing).
    set_techs(&mut game, 1, &[TechnologyType::Fishing]);
    assert!(!sees(&game, ResourceType::Starfish));
}

/// A two-player Tiny game where player 2's units are gone and player 1 has not explored player 2's capital.
fn unmet_with_hidden_capital() -> (Game, i32) {
    let mut game = fixture([TribeType::Imperius, TribeType::Bardur]);
    game.state.tribes.get_mut(&2).unwrap().units.clear();
    let capital = game.state.tribes[&2].cities[0].idx;
    game.state
        .tiles
        .get_mut(&capital)
        .unwrap()
        .explorers
        .remove(&1);
    game.state.tribes.get_mut(&1).unwrap().known_players.clear();
    (game, capital)
}

/// V3: a tribe is met by seeing one of its cities on an explored tile, not only one of its units.
#[test]
fn v3_seeing_a_city_meets_its_tribe() {
    let (mut game, capital) = unmet_with_hidden_capital();
    // Control: the capital is not explored, no unit is in sight: nobody is met.
    let _ = try_discover_other_tribes(&mut game.state);
    assert!(game.state.tribes[&1].known_players.is_empty());

    game.state
        .tiles
        .get_mut(&capital)
        .unwrap()
        .explorers
        .insert(1);
    let stars = game.state.tribes[&1].stars;
    let reward = get_star_exchange(&game.state, 2);
    let undo = try_discover_other_tribes(&mut game.state);
    assert!(game.state.tribes[&1].known_players.contains(&2));
    assert_eq!(game.state.tribes[&1].stars, stars + reward);
    undo(&mut game.state);
    assert!(game.state.tribes[&1].known_players.is_empty());
    assert_eq!(game.state.tribes[&1].stars, stars);
}

/// V4: in a two-player game, meeting player 1 pays 2 stars more than the score rule.
#[test]
fn v4_meeting_player_one_in_a_two_player_game_pays_two_more() {
    let (mut game, _) = unmet_with_hidden_capital();
    for (score, base) in [(0, 1), (1, 3), (1000, 3), (1001, 5), (3500, 9), (9000, 11)] {
        game.state.tribes.get_mut(&1).unwrap().score = score;
        game.state.tribes.get_mut(&2).unwrap().score = score;
        assert_eq!(
            get_star_exchange(&game.state, 1),
            base + 2,
            "player 1 at score {score}"
        );
        // Control: meeting player 2 pays the score rule only.
        assert_eq!(
            get_star_exchange(&game.state, 2),
            base,
            "player 2 at score {score}"
        );
    }
    // Control: with a third tribe the game is no longer a two-player game.
    game.state.tribes.insert(
        3,
        TribeState {
            id: 3,
            ..Default::default()
        },
    );
    game.state.tribes.get_mut(&1).unwrap().score = 1500;
    assert_eq!(get_star_exchange(&game.state, 1), 5);
}

/// V5: nothing is explored at the start of a turn. A tile next to player 2's unit that player 2 has not explored stays
/// unexplored through player 1's End Turn, and a save loaded mid-game keeps its explored tiles.
#[test]
fn v5_turn_start_explores_nothing() {
    let mut game = fixture([TribeType::Imperius, TribeType::Bardur]);
    let unit = game.state.tribes[&2].units[0].coords.idx;
    let near = get_adjacent_indices(&game.state, unit, 1)[0];
    game.state
        .tiles
        .get_mut(&near)
        .unwrap()
        .explorers
        .remove(&2);
    assert_eq!(game.state.settings.current_player_turn_id, 1);
    let score = game.state.tribes[&2].score;
    let _ = game.play(&Action::EndTurn).unwrap();
    assert_eq!(game.state.settings.current_player_turn_id, 2);
    assert!(!game.state.tiles[&near].explorers.contains(&2));
    assert_eq!(game.state.tribes[&2].score, score);

    // A save loaded mid-game keeps exactly its explored tiles.
    let json = serde_json::to_string(&game.state).unwrap();
    let loaded = Game::from_json(&json).unwrap();
    let explored = |g: &Game, p: i32| -> Vec<i32> {
        let mut v: Vec<i32> = g
            .state
            .tiles
            .iter()
            .filter(|(_, t)| t.explorers.contains(&p))
            .map(|(i, _)| *i)
            .collect();
        v.sort_unstable();
        v
    };
    for p in [1, 2] {
        assert_eq!(
            explored(&loaded, p),
            explored(&game, p),
            "player {p}'s explored tiles after a load"
        );
    }

    // Control: a new game still gets its starting vision around each unit.
    let mut fresh = Game::new();
    fresh.state = generate(MapGenSettings {
        size: MapSize::Tiny,
        map_type: MapType::Drylands,
        tribes: vec![TribeType::Imperius, TribeType::Bardur],
        seed: 42,
        ..MapGenSettings::default()
    });
    fresh.post_load();
    let unit = fresh.state.tribes[&2].units[0].coords.idx;
    for idx in get_adjacent_indices(&fresh.state, unit, 1) {
        assert!(
            fresh.state.tiles[&idx].explorers.contains(&2),
            "tile {idx} next to the start unit"
        );
    }
}

/// V7: with Diplomacy, the capital tiles of every met tribe are explored, after every action and at the start of the
/// mover's turn.
#[test]
fn v7_diplomacy_shows_the_capitals_of_met_tribes() {
    let (mut game, capital) = unmet_with_hidden_capital();
    game.state.settings._are_you_sure = true;
    // Control 1: met, but no Diplomacy: nothing is explored.
    game.state
        .tribes
        .get_mut(&1)
        .unwrap()
        .known_players
        .insert(2);
    let _ = capital_vision(&mut game.state);
    assert!(!game.state.tiles[&capital].explorers.contains(&1));
    // Control 2: Diplomacy, but not met.
    set_techs(&mut game, 1, &[TechnologyType::Diplomacy]);
    game.state.tribes.get_mut(&1).unwrap().known_players.clear();
    let _ = capital_vision(&mut game.state);
    assert!(!game.state.tiles[&capital].explorers.contains(&1));
    // Diplomacy and met: the capital is explored and scored like any explored tile.
    game.state
        .tribes
        .get_mut(&1)
        .unwrap()
        .known_players
        .insert(2);
    let score = game.state.tribes[&1].score;
    let _ = capital_vision(&mut game.state);
    assert!(game.state.tiles[&capital].explorers.contains(&1));
    assert_eq!(game.state.tribes[&1].score, score + 5);
    game.state.settings._are_you_sure = false;

    // The engine checks it when a turn starts: player 2, with Diplomacy, sees player 1's capital after player 1 ends.
    let mut game = fixture([TribeType::Imperius, TribeType::Bardur]);
    let capital = game.state.tribes[&1].cities[0].idx;
    game.state
        .tiles
        .get_mut(&capital)
        .unwrap()
        .explorers
        .remove(&2);
    game.state
        .tribes
        .get_mut(&2)
        .unwrap()
        .known_players
        .insert(1);
    let mut control = Game {
        state: game.state.clone(),
    };
    set_techs(&mut game, 2, &[TechnologyType::Diplomacy]);
    let _ = game.play(&Action::EndTurn).unwrap();
    assert!(game.state.tiles[&capital].explorers.contains(&2));
    let _ = control.play(&Action::EndTurn).unwrap();
    assert!(!control.state.tiles[&capital].explorers.contains(&2));
}

/// T1: the Mountain Temple comes with Meditation, not Philosophy.
#[test]
fn t1_mountain_temple_comes_with_meditation() {
    assert_eq!(
        technology_setting(TechnologyType::Meditation).unlocks_structure,
        Some(StructureType::MountainTemple)
    );
    assert_ne!(
        technology_setting(TechnologyType::Philosophy).unlocks_structure,
        Some(StructureType::MountainTemple)
    );

    let mut game = fixture([TribeType::Imperius, TribeType::Bardur]);
    let capital = game.state.tribes[&1].cities[0].idx;
    let size = game.state.settings.size;
    let target = get_adjacent_indices(&game.state, capital, 1)
        .into_iter()
        .find(|i| {
            game.state.tiles[i].owner == 1
                && game.state.structures.get(i).is_none_or(|s| s.is_none())
                && polyfish::functions::get_unit_at(&game.state, *i).is_none()
        })
        .expect("an empty tile in the capital's territory");
    game.state.tiles.get_mut(&target).unwrap().terrain_type = TerrainType::Mountain;
    game.state.resources.shift_remove(&target);
    game.state.tribes.get_mut(&1).unwrap().stars = 50;
    let temple = Action::Build {
        target,
        structure: StructureType::MountainTemple,
    };
    let legal = |g: &Game| g.legal_actions().contains(&temple);
    set_techs(
        &mut game,
        1,
        &[TechnologyType::Climbing, TechnologyType::Meditation],
    );
    assert!(
        legal(&game),
        "Meditation unlocks the Mountain Temple at {:?}",
        Coords::from_index(target, size)
    );
    // Control: Philosophy without Meditation does not.
    set_techs(
        &mut game,
        1,
        &[TechnologyType::Climbing, TechnologyType::Philosophy],
    );
    assert!(!legal(&game));
}

/// T2: ruins give a technology from the tribe's own tree only: a child or a parent of one it has.
#[test]
fn t2_ruins_offer_only_the_tribe_s_own_tree() {
    let basic = |extra: &[TechnologyType]| -> Vec<TechnologyState> {
        std::iter::once(TechnologyType::Basic)
            .chain(extra.iter().copied())
            .map(tech)
            .collect()
    };
    let list = get_researchable_techs(&basic(&[TechnologyType::Fishing]), TribeType::Imperius);
    for t in &list {
        assert!(
            technology_setting(*t)
                .tribe_type
                .is_none_or(|owner| owner == TribeType::Imperius),
            "{t:?} belongs to another tribe"
        );
    }
    assert!(list.contains(&TechnologyType::Sailing));
    assert!(!list.contains(&TechnologyType::Fishing));
    let mut sorted = list.clone();
    sorted.sort_by_key(|t| *t as i8);
    sorted.dedup();
    assert_eq!(list, sorted, "sorted by id, no repeats");
    // Control: the parent of a technology the tribe has is offered (Ai-Mo starts with Philosophy, not Meditation).
    let aimo = get_researchable_techs(&basic(&[TechnologyType::Philosophy]), TribeType::AiMo);
    assert!(aimo.contains(&TechnologyType::Meditation));
}

/// T3: Literacy multiplies the research price by 0.66666, then rounds up.
#[test]
fn t3_literacy_multiplies_by_0_66666() {
    // 4 + 23 x 2 = 50: 50 x 0.66666 = 33.33 -> 34 (0.66 gave 33.0 -> 33).
    assert_eq!(get_tech_cost(23, 2, true), 34);
    // Control: without Literacy the price is unchanged, and 49 rounds to 33 under both factors.
    assert_eq!(get_tech_cost(23, 2, false), 50);
    assert_eq!(get_tech_cost(15, 3, true), 33);
}
