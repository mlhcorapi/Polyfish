//! Rules v123, second slice (Polytopia-Bot plan 11, phase 2): building, monuments, temples, income, connections and
//! city score.
//!
//! Each rule is checked on one hand-made position together with a control: the same position on the other side of the
//! rule's condition, so a test fails if the rule is applied everywhere as well as when it is applied nowhere.
//! T3's engine (game version 123) is the reference; the row ids are plan 11's.

use polyfish::Action;
use polyfish::actions::city::{add_population, claim_territory, start_level_ups};
use polyfish::actions::connection::update_capital_connections;
use polyfish::actions::structure::{build_structure, create_structure, refresh_production_levels};
use polyfish::coords::Coords;
use polyfish::functions::{get_city_production, get_market_income, get_total_production};
use polyfish::game::Game;
use polyfish::moves::generate_legal_moves;
use polyfish::score::get_city_score;
use polyfish::settings::tasks::{check_task_for, remember_monuments};
use polyfish::states::{
    CityState, GameState, ResourceState, TechnologyState, TileState, TribeState, UnitState,
};
use polyfish::types::{
    AbilityType, ResourceType, StructureType, TaskType, TechnologyType, TerrainType, TribeType,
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

/// A 7×7 board of explored fields. Player 1 (Imperius) has its capital at (1, 1) and player 2 (Bardur) at (5, 5),
/// each a level 1 city on a Village with the 3×3 territory around it; both know only Basic and hold 100 stars.
fn board() -> GameState {
    let mut state = GameState::default();
    state.settings.size = SIZE;
    state.settings.version = 115;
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
        (1, TribeType::Imperius, idx(1, 1)),
        (2, TribeType::Bardur, idx(5, 5)),
    ] {
        let mut tribe = TribeState::default();
        tribe.id = id;
        tribe.tribe_type = tribe_type;
        tribe.stars = 100;
        tribe.tech_vanilla = vec![tech(TechnologyType::Basic)];
        tribe.starting_tile_coords = Coords::from_index(capital, SIZE);
        state.tribes.insert(id, tribe);
        add_city(&mut state, id, capital, true);
    }
    state.settings.current_player_turn_id = 1;
    state
}

/// A level 1 city of `owner` on a Village at `at`, with the 3×3 territory around it.
fn add_city(state: &mut GameState, owner: i32, at: i32, capital: bool) {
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
    if capital {
        state.tiles.get_mut(&at).unwrap().capital_of = owner;
    }
    let (x, y) = (at % SIZE, at / SIZE);
    let mut area = Vec::new();
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (tx, ty) = (x + dx, y + dy);
            if (0..SIZE).contains(&tx) && (0..SIZE).contains(&ty) {
                area.push(idx(tx, ty));
            }
        }
    }
    let mover = state.settings.current_player_turn_id;
    state.settings.current_player_turn_id = owner;
    let _ = claim_territory(state, &area, at, true);
    state.settings.current_player_turn_id = mover;
}

fn give(state: &mut GameState, player: i32, techs: &[TechnologyType]) {
    let tribe = state.tribes.get_mut(&player).unwrap();
    for &t in techs {
        tribe.tech_vanilla.push(tech(t));
    }
}

fn unit(state: &mut GameState, owner: i32, at: i32, kind: UnitType) {
    state.tiles.get_mut(&at).unwrap()._unit_owner_id = Some(owner);
    state.tribes.get_mut(&owner).unwrap().units.push(UnitState {
        owner,
        unit_type: kind,
        health: 10.0,
        coords: Coords::from_index(at, SIZE),
        ..UnitState::default()
    });
}

fn legal(state: &GameState) -> Vec<Action> {
    generate_legal_moves(state)
        .iter()
        .map(|m| Action::from_move(m.as_ref()).unwrap())
        .collect()
}

fn offers_build(state: &GameState, at: i32, structure: StructureType) -> bool {
    legal(state).contains(&Action::Build {
        target: at,
        structure,
    })
}

fn offers_destroy(state: &GameState, at: i32) -> bool {
    legal(state).iter().any(|a| {
        matches!(a, Action::Ability { ability: AbilityType::Destroy, target, source }
            if *target == Some(at) || (target.is_none() && *source == Some(at)))
    })
}

fn city<'a>(state: &'a GameState, at: i32) -> &'a CityState {
    state
        .tribes
        .values()
        .flat_map(|t| t.cities.iter())
        .find(|c| c.idx == at)
        .unwrap()
}

/// B1: a village already has a road, so none is built on it; a neutral field next to it takes one.
#[test]
fn b1_no_road_on_a_village() {
    let mut state = board();
    give(&mut state, 1, &[TechnologyType::Roads]);
    let village = idx(3, 3);
    let _ = create_structure(&mut state, village, StructureType::Village, 1);
    assert!(!offers_build(&state, village, StructureType::Road));
    // Control: the neutral field beside it.
    assert!(offers_build(&state, idx(3, 2), StructureType::Road));
}

/// B1 (unchanged, checked): Destroy never offers a city's own Village.
#[test]
fn b1_destroy_skips_the_city_tile() {
    let mut state = board();
    give(&mut state, 1, &[TechnologyType::Chivalry]);
    let _ = create_structure(&mut state, idx(2, 1), StructureType::Farm, 1);
    assert!(!offers_destroy(&state, idx(1, 1)));
    // Control: a Farm in the same territory.
    assert!(offers_destroy(&state, idx(2, 1)));
}

/// B2: roads go on Field and Forest only (no Wetland).
#[test]
fn b2_roads_on_field_and_forest_only() {
    let mut state = board();
    give(&mut state, 1, &[TechnologyType::Roads]);
    let at = idx(3, 2);
    state.tiles.get_mut(&at).unwrap().terrain_type = TerrainType::Wetland;
    assert!(!offers_build(&state, at, StructureType::Road));
    // Control: the same tile as Forest, then Field.
    state.tiles.get_mut(&at).unwrap().terrain_type = TerrainType::Forest;
    assert!(offers_build(&state, at, StructureType::Road));
    state.tiles.get_mut(&at).unwrap().terrain_type = TerrainType::Field;
    assert!(offers_build(&state, at, StructureType::Road));
}

/// B3: a bridge can go on neutral water spanning land, read from the true terrain.
#[test]
fn b3_bridges_on_neutral_water() {
    let mut state = board();
    give(
        &mut state,
        1,
        &[TechnologyType::Riding, TechnologyType::Roads],
    );
    // Neutral water at (3, 3) with land north and south: a north-south span.
    let at = idx(3, 3);
    state.tiles.get_mut(&at).unwrap().terrain_type = TerrainType::Water;
    for side in [idx(2, 3), idx(4, 3)] {
        state.tiles.get_mut(&side).unwrap().terrain_type = TerrainType::Water;
    }
    assert!(offers_build(&state, at, StructureType::Bridge));
    // Control: water to the south leaves no span.
    state.tiles.get_mut(&idx(3, 4)).unwrap().terrain_type = TerrainType::Water;
    assert!(!offers_build(&state, at, StructureType::Bridge));
}

/// B3: inside the borders, the far side is read from the true terrain, not from what the player has seen.
#[test]
fn b3_bridge_span_reads_true_terrain() {
    let mut state = board();
    give(
        &mut state,
        1,
        &[TechnologyType::Riding, TechnologyType::Roads],
    );
    // Own water at (1, 2) with land at (1, 1) (the capital) and water at (1, 3), which player 1 has not explored.
    let at = idx(1, 2);
    state.tiles.get_mut(&at).unwrap().terrain_type = TerrainType::Water;
    state.tiles.get_mut(&idx(1, 3)).unwrap().terrain_type = TerrainType::Water;
    state
        .tiles
        .get_mut(&idx(1, 3))
        .unwrap()
        .explorers
        .remove(&1);
    for side in [idx(0, 2), idx(2, 2)] {
        state.tiles.get_mut(&side).unwrap().terrain_type = TerrainType::Water;
    }
    assert!(
        !offers_build(&state, at, StructureType::Bridge),
        "the fogged tile is water"
    );
    // Control: true land there gives the span.
    state.tiles.get_mut(&idx(1, 3)).unwrap().terrain_type = TerrainType::Field;
    assert!(offers_build(&state, at, StructureType::Bridge));
}

/// B4: a Lighthouse cannot be destroyed.
#[test]
fn b4_no_destroying_a_lighthouse() {
    let mut state = board();
    give(&mut state, 1, &[TechnologyType::Chivalry]);
    let _ = create_structure(&mut state, idx(0, 0), StructureType::Lighthouse, 0);
    let _ = create_structure(&mut state, idx(2, 0), StructureType::Farm, 1);
    assert!(!offers_destroy(&state, idx(0, 0)));
    assert!(offers_destroy(&state, idx(2, 0)), "control: a Farm");
}

/// B5: Destroy comes with Chivalry, not Free Spirit, and never takes a bridge with a unit on it.
#[test]
fn b5_destroy_needs_chivalry() {
    let mut state = board();
    let farm = idx(2, 1);
    let _ = create_structure(&mut state, farm, StructureType::Farm, 1);
    give(&mut state, 1, &[TechnologyType::FreeSpirit]);
    assert!(
        !offers_destroy(&state, farm),
        "Free Spirit no longer allows Destroy"
    );
    give(&mut state, 1, &[TechnologyType::Chivalry]);
    assert!(offers_destroy(&state, farm), "control: Chivalry does");

    let bridge = idx(0, 2);
    state.tiles.get_mut(&bridge).unwrap().terrain_type = TerrainType::Water;
    let _ = create_structure(&mut state, bridge, StructureType::Bridge, 1);
    assert!(offers_destroy(&state, bridge), "an empty bridge");
    unit(&mut state, 2, bridge, UnitType::Warrior);
    assert!(
        !offers_destroy(&state, bridge),
        "a bridge with a unit on it"
    );
}

/// B7: monuments go on Field, Water and Ice, not Forest.
#[test]
fn b7_monument_terrain() {
    let mut state = board();
    state
        .tribes
        .get_mut(&1)
        .unwrap()
        .earned_monuments
        .insert(StructureType::AltarOfPeace);
    let at = idx(2, 1);
    state.tiles.get_mut(&at).unwrap().terrain_type = TerrainType::Forest;
    assert!(!offers_build(&state, at, StructureType::AltarOfPeace));
    for terrain in [TerrainType::Field, TerrainType::Water, TerrainType::Ice] {
        state.tiles.get_mut(&at).unwrap().terrain_type = terrain;
        assert!(
            offers_build(&state, at, StructureType::AltarOfPeace),
            "{terrain:?}"
        );
    }
}

/// B8: a monument standing in your territory (a captured one) no longer blocks your own; having built it does.
#[test]
fn b8_only_your_own_monument_blocks() {
    let mut state = board();
    state
        .tribes
        .get_mut(&1)
        .unwrap()
        .earned_monuments
        .insert(StructureType::AltarOfPeace);
    // Player 2's Altar, standing in player 1's territory (captured with its city).
    let _ = create_structure(&mut state, idx(0, 0), StructureType::AltarOfPeace, 1);
    state
        .tribes
        .get_mut(&1)
        .unwrap()
        .built_unique_improvements
        .remove(&StructureType::AltarOfPeace);
    state
        .tribes
        .get_mut(&2)
        .unwrap()
        .built_unique_improvements
        .insert(StructureType::AltarOfPeace);
    assert!(offers_build(&state, idx(2, 1), StructureType::AltarOfPeace));
    // Control: built by player 1.
    state
        .tribes
        .get_mut(&1)
        .unwrap()
        .built_unique_improvements
        .insert(StructureType::AltarOfPeace);
    assert!(!offers_build(
        &state,
        idx(2, 1),
        StructureType::AltarOfPeace
    ));
}

/// B9: an earned monument stays earned when its condition is lost (Emperor's Tomb: Trade and 100 stars).
#[test]
fn b9_earned_monuments_stay() {
    let mut state = board();
    give(&mut state, 1, &[TechnologyType::Trade]);
    state.tribes.get_mut(&1).unwrap().stars = 99;
    assert!(!check_task_for(&state, 1, TaskType::Wealth), "99 stars");
    state.tribes.get_mut(&1).unwrap().stars = 100;
    assert!(
        check_task_for(&state, 1, TaskType::Wealth),
        "100 stars and Trade"
    );
    let undo = remember_monuments(&mut state);
    assert!(
        state.tribes[&1]
            .earned_monuments
            .contains(&StructureType::EmperorsTomb)
    );
    // Monuments cost nothing; with 0 stars the condition is lost.
    state.tribes.get_mut(&1).unwrap().stars = 0;
    assert!(!check_task_for(&state, 1, TaskType::Wealth));
    assert!(
        offers_build(&state, idx(2, 1), StructureType::EmperorsTomb),
        "earned before, condition now lost"
    );
    undo(&mut state);
    assert!(
        !state.tribes[&1]
            .earned_monuments
            .contains(&StructureType::EmperorsTomb),
        "undo forgets it"
    );
    // Control: never earned, so not offered.
    assert!(!offers_build(
        &state,
        idx(2, 1),
        StructureType::EmperorsTomb
    ));
}

/// B9: Tower of Wisdom needs every technology of the tribe's tree, not 25 of them.
#[test]
fn b9_tower_of_wisdom_needs_the_whole_tree() {
    use polyfish::settings::technology::get_researchable_techs;
    let mut state = board();
    // Research everything Imperius can reach.
    loop {
        let next = get_researchable_techs(&state.tribes[&1].tech_vanilla, TribeType::Imperius);
        if next.is_empty() {
            break;
        }
        give(&mut state, 1, &next);
    }
    assert!(check_task_for(&state, 1, TaskType::Genius));
    // Control: one technology short.
    let tribe = state.tribes.get_mut(&1).unwrap();
    let last = tribe.tech_vanilla.pop().unwrap();
    assert!(
        !check_task_for(&state, 1, TaskType::Genius),
        "without {:?}",
        last.tech_type
    );
}

/// B10: Grow Forest removes the tile's resource.
#[test]
fn b10_grow_forest_clears_the_resource() {
    let mut state = board();
    give(&mut state, 1, &[TechnologyType::Spiritualism]);
    let at = idx(2, 1);
    state.resources.insert(
        at,
        Some(ResourceState {
            resource_type: ResourceType::Crop,
        }),
    );
    let control = idx(2, 2);
    let mut game = Game::new();
    game.state = state;
    let grow = |at: i32| Action::Ability {
        source: None,
        target: Some(at),
        ability: AbilityType::GrowForest,
    };
    let actions = game.legal_actions();
    assert!(actions.contains(&grow(at)), "{actions:?}");
    let _ = game.play(&grow(at)).unwrap();
    assert_eq!(game.state.tiles[&at].terrain_type, TerrainType::Forest);
    assert!(game.state.resources.get(&at).cloned().flatten().is_none());
    // Control: growing a forest on a tile with no resource leaves the resource map alone.
    let before = game.state.resources.len();
    let _ = game.play(&grow(control)).unwrap();
    assert_eq!(game.state.tiles[&control].terrain_type, TerrainType::Forest);
    assert_eq!(game.state.resources.len(), before);
}

/// B11: Star Fishing is refused on a tile with a structure (a port over the starfish).
#[test]
fn b11_no_star_fishing_under_a_port() {
    let mut state = board();
    give(
        &mut state,
        1,
        &[
            TechnologyType::Fishing,
            TechnologyType::Sailing,
            TechnologyType::Navigation,
        ],
    );
    let at = idx(3, 3);
    state.tiles.get_mut(&at).unwrap().terrain_type = TerrainType::Ocean;
    state.resources.insert(
        at,
        Some(ResourceState {
            resource_type: ResourceType::Starfish,
        }),
    );
    unit(&mut state, 1, at, UnitType::Raft);
    let fishes = |s: &GameState| {
        legal(s)
            .iter()
            .any(|a| matches!(a, Action::Capture { source, .. } if *source == at))
    };
    assert!(fishes(&state), "control: open starfish");
    let _ = create_structure(&mut state, at, StructureType::Port, 1);
    assert!(!fishes(&state));
}

/// B12: a temple gains a level every 2 turns (it was 3).
#[test]
fn b12_temples_grow_every_two_turns() {
    use polyfish::actions::process_start_turn_effects;
    let mut state = board();
    let at = idx(2, 1);
    let _ = create_structure(&mut state, at, StructureType::Temple, 1);
    state
        .structures
        .get_mut(&at)
        .unwrap()
        .as_mut()
        .unwrap()
        .founded = 1;
    for (turn, level) in [(2, 1), (3, 2), (4, 2), (5, 3), (7, 4), (9, 5), (12, 5)] {
        state.settings.turn = turn;
        let _ = process_start_turn_effects(&mut state, 1);
        let got = state.structures[&at].as_ref().unwrap().level;
        assert_eq!(got, level, "turn {turn}");
    }
}

/// B13 and E1: a Market pays its owner the levels of the same owner's adjacent Sawmills, Windmills and Forges (at
/// most 8), on its own: a siege stops the city's income, not the market's.
#[test]
fn b13_e1_market_income_and_siege() {
    let mut state = board();
    let market = idx(1, 0);
    let _ = create_structure(&mut state, market, StructureType::Market, 1);
    let _ = create_structure(&mut state, idx(0, 0), StructureType::Sawmill, 3);
    let _ = create_structure(&mut state, idx(2, 0), StructureType::Windmill, 0);
    assert_eq!(get_market_income(&state, 1), 4, "3 + max(0, 1)");
    // Control: a Forge of another owner beside it does not count.
    let _ = create_structure(&mut state, idx(0, 1), StructureType::Forge, 2);
    state.tiles.get_mut(&idx(0, 1)).unwrap().owner = 2;
    assert_eq!(get_market_income(&state, 1), 4);
    state.tiles.get_mut(&idx(0, 1)).unwrap().owner = 1;
    assert_eq!(get_market_income(&state, 1), 6);
    // The cap.
    let _ = create_structure(&mut state, idx(0, 0), StructureType::Sawmill, 7);
    assert_eq!(get_market_income(&state, 1), 8);

    let capital = state.tribes[&1].cities[0].clone();
    let total = |s: &GameState| get_total_production(s, &s.tribes[&1].cities);
    assert_eq!(get_city_production(&state, &capital), 2);
    assert_eq!(total(&state), 10);
    // E1: an enemy unit on the city, hidden or not, stops the city's income; the market still pays.
    unit(&mut state, 2, capital.idx, UnitType::Warrior);
    assert_eq!(get_city_production(&state, &capital), 0);
    assert_eq!(total(&state), 8);
    // Control: our own unit there is no siege.
    state.tribes.get_mut(&2).unwrap().units.clear();
    unit(&mut state, 1, capital.idx, UnitType::Warrior);
    assert_eq!(get_city_production(&state, &capital), 2);
}

/// B13: market income uses the producers' stored levels, refreshed at the owner's turn start.
#[test]
fn b13_stored_levels_refresh_at_turn_start() {
    let mut state = board();
    let _ = create_structure(&mut state, idx(1, 0), StructureType::Market, 1);
    let sawmill = idx(0, 0);
    let _ = build_structure(&mut state, sawmill, StructureType::Sawmill);
    assert_eq!(
        state.structures[&sawmill].as_ref().unwrap().level,
        0,
        "no Lumber Hut yet"
    );
    // A Lumber Hut built beside it this turn is counted from the next turn start (the build syncs the stored level).
    let _ = build_structure(&mut state, idx(0, 1), StructureType::LumberHut);
    assert_eq!(state.structures[&sawmill].as_ref().unwrap().level, 1);
    assert_eq!(get_market_income(&state, 1), 1);
    // Control: another owner's turn start leaves player 1's levels alone.
    state
        .structures
        .get_mut(&sawmill)
        .unwrap()
        .as_mut()
        .unwrap()
        .level = 0;
    let _ = refresh_production_levels(&mut state, 2);
    assert_eq!(state.structures[&sawmill].as_ref().unwrap().level, 0);
    let _ = refresh_production_levels(&mut state, 1);
    assert_eq!(state.structures[&sawmill].as_ref().unwrap().level, 1);
}

/// E2 and E3: a city that loses population keeps its level; its progress goes negative and its own income drops by
/// 1 per population below, down to 0; the market is untouched.
#[test]
fn e2_e3_lost_population_keeps_the_level() {
    let mut state = board();
    let capital = idx(1, 1);
    let _ = add_population(&mut state, capital, 2);
    assert_eq!(
        (city(&state, capital).level, city(&state, capital).progress),
        (2, 0)
    );
    let _ = create_structure(&mut state, idx(1, 0), StructureType::Market, 1);
    let _ = create_structure(&mut state, idx(0, 0), StructureType::Sawmill, 2);
    let undo = add_population(&mut state, capital, -1);
    let c = city(&state, capital).clone();
    assert_eq!((c.level, c.progress, c.population), (2, -1, 1));
    // Level 2: production 2 (1 and the level-up's 1) and the capital's 1, less 1.
    assert_eq!(get_city_production(&state, &c), 2);
    assert_eq!(get_market_income(&state, 1), 2);
    undo(&mut state);
    // Control: no loss, no cut.
    assert_eq!(get_city_production(&state, city(&state, capital)), 3);
}

/// E3: a city of the player not moving does not level up until its owner's turn starts.
#[test]
fn e3_level_ups_wait_for_the_owner() {
    let mut state = board();
    let theirs = idx(5, 5);
    // Player 1 moves; player 2's city gains 2 population (a connection, say).
    let _ = add_population(&mut state, theirs, 2);
    assert_eq!(
        (city(&state, theirs).level, city(&state, theirs).progress),
        (1, 2)
    );
    // Player 2's turn starts.
    state.settings.current_player_turn_id = 2;
    let _ = start_level_ups(&mut state, 2);
    assert_eq!(
        (city(&state, theirs).level, city(&state, theirs).progress),
        (2, 0)
    );
    // Control: the mover's own city levels up at once.
    state.settings.current_player_turn_id = 1;
    let ours = idx(1, 1);
    let _ = add_population(&mut state, ours, 2);
    assert_eq!(
        (city(&state, ours).level, city(&state, ours).progress),
        (2, 0)
    );
}

/// E5: cities connect over roads, through any city or village tile, and over bridges; a road chain ending next to
/// a city links only through the city.
#[test]
fn e5_connections_follow_t3() {
    let mut state = board();
    let second = idx(1, 5);
    add_city(&mut state, 1, second, false);
    // Roads (1, 2) and (1, 4); (1, 3) is water with a bridge.
    for r in [idx(1, 2), idx(1, 4)] {
        state.tiles.get_mut(&r).unwrap().has_road = true;
    }
    state.tiles.get_mut(&idx(1, 3)).unwrap().terrain_type = TerrainType::Water;
    let _ = update_capital_connections(&mut state, 1);
    assert!(
        !city(&state, second).connected_to_capital,
        "control: the water gap"
    );
    // Building the bridge updates the connections: +1 population to the city and to the capital.
    let before = (
        city(&state, idx(1, 1)).population,
        city(&state, second).population,
    );
    let undo = create_structure(&mut state, idx(1, 3), StructureType::Bridge, 1);
    assert!(city(&state, second).connected_to_capital);
    assert_eq!(city(&state, second).population, before.1 + 1);
    assert_eq!(city(&state, idx(1, 1)).population, before.0 + 1);
    undo(&mut state);
    assert!(!city(&state, second).connected_to_capital, "undo");
    assert_eq!(city(&state, idx(1, 1)).population, before.0);

    // A neutral village links two road chains.
    let _ = create_structure(&mut state, idx(1, 3), StructureType::Village, 1);
    state.tiles.get_mut(&idx(1, 3)).unwrap().terrain_type = TerrainType::Field;
    let _ = update_capital_connections(&mut state, 1);
    assert!(
        city(&state, second).connected_to_capital,
        "through the village"
    );
}

/// E5: an enemy's tile blocks a connection; a neutral one does not.
#[test]
fn e5_enemy_tiles_block() {
    let mut state = board();
    let second = idx(4, 1);
    add_city(&mut state, 1, second, false);
    // (2, 1) is in both territories; (3, 1) lies between and is neutral at first... make it explicit.
    state.tiles.get_mut(&idx(3, 1)).unwrap().owner = 0;
    for r in [idx(2, 1), idx(3, 1)] {
        state.tiles.get_mut(&r).unwrap().has_road = true;
    }
    let _ = update_capital_connections(&mut state, 1);
    assert!(
        city(&state, second).connected_to_capital,
        "control: a neutral road"
    );
    state.tiles.get_mut(&idx(3, 1)).unwrap().owner = 2;
    let _ = update_capital_connections(&mut state, 1);
    assert!(
        !city(&state, second).connected_to_capital,
        "player 2's road tile"
    );
}

/// E6: units whose home city is captured lose their home.
#[test]
fn e6_units_lose_a_captured_home() {
    let mut state = board();
    // Player 2's second city at (4, 2), which player 1 captures; player 2 keeps its capital.
    let theirs = idx(4, 2);
    add_city(&mut state, 2, theirs, false);
    for (at, home) in [(idx(5, 3), theirs), (idx(5, 4), idx(5, 5))] {
        state.tiles.get_mut(&at).unwrap()._unit_owner_id = Some(2);
        state.tribes.get_mut(&2).unwrap().units.push(UnitState {
            owner: 2,
            unit_type: UnitType::Warrior,
            health: 10.0,
            coords: Coords::from_index(at, SIZE),
            home_coords: Some(Coords::from_index(home, SIZE)),
            ..UnitState::default()
        });
    }
    unit(&mut state, 1, theirs, UnitType::Warrior);
    let mut game = Game::new();
    game.state = state;
    let capture = game
        .legal_actions()
        .into_iter()
        .find(|a| matches!(a, Action::Capture { source, .. } if *source == theirs))
        .expect("the capture is legal");
    let undo = game.play(&capture).unwrap();
    let homes: Vec<_> = game.state.tribes[&2]
        .units
        .iter()
        .map(|u| u.home_coords.map(|c| c.idx))
        .collect();
    assert_eq!(
        homes,
        vec![None, Some(idx(5, 5))],
        "control: the unit homed at the capital keeps its home"
    );
    undo(&mut game.state);
    assert_eq!(
        game.state.tribes[&2].units[0].home_coords.map(|c| c.idx),
        Some(theirs)
    );
}

/// E7: with Meditation the Pacifist counter grows by 1 a turn; a turn with an attack ends at 1, not 0.
#[test]
fn e7_pacifist_counter() {
    let mut state = board();
    give(&mut state, 1, &[TechnologyType::Meditation]);
    state.tribes.get_mut(&1).unwrap().pacifist_turns = 3;
    let mut game = Game::new();
    game.state = state.clone();
    let _ = game.play(&Action::EndTurn).unwrap();
    assert_eq!(
        game.state.tribes[&1].pacifist_turns, 4,
        "control: a quiet turn"
    );
    let mut game = Game::new();
    game.state = state.clone();
    game.state.tribes.get_mut(&1).unwrap().attacked_this_turn = true;
    let _ = game.play(&Action::EndTurn).unwrap();
    assert_eq!(
        game.state.tribes[&1].pacifist_turns, 1,
        "a turn with an attack"
    );
}

/// E7: a damaging attack marks the turn as one with an attack; a conversion no longer does.
#[test]
fn e7_only_damage_resets() {
    let mut state = board();
    give(
        &mut state,
        1,
        &[TechnologyType::Philosophy, TechnologyType::Meditation],
    );
    unit(&mut state, 1, idx(3, 3), UnitType::Warrior);
    unit(&mut state, 1, idx(3, 2), UnitType::MindBender);
    unit(&mut state, 2, idx(3, 4), UnitType::Warrior);
    unit(&mut state, 2, idx(2, 3), UnitType::Warrior);
    let mut game = Game::new();
    game.state = state;
    let actions = game.legal_actions();
    let convert = Action::Attack {
        source: idx(3, 2),
        target: idx(2, 3),
    };
    assert!(actions.contains(&convert), "{actions:?}");
    let _ = game.play(&convert).unwrap();
    assert!(
        !game.state.tribes[&1].attacked_this_turn,
        "control: a conversion"
    );
    let attack = Action::Attack {
        source: idx(3, 3),
        target: idx(3, 4),
    };
    let _ = game.play(&attack).unwrap();
    assert!(
        game.state.tribes[&1].attacked_this_turn,
        "a damaging attack"
    );
}

/// E8: a city scores 50 × (level + 1) + 5 × progress (+250 per Park), and negative progress costs 100 more per
/// population, never below 0. A change scores the difference.
#[test]
fn e8_city_score() {
    let c = |level, progress| CityState {
        level,
        progress,
        ..CityState::default()
    };
    assert_eq!(get_city_score(&c(1, 0)), 100);
    assert_eq!(get_city_score(&c(2, 1)), 155);
    assert_eq!(get_city_score(&c(2, -1)), 150 - 5 - 100);
    assert_eq!(get_city_score(&c(1, -2)), 0, "never below 0");
    let mut state = board();
    let before = state.tribes[&1].score;
    let _ = add_population(&mut state, idx(1, 1), 2);
    // Level 1, progress 0 → level 2, progress 0: 100 → 150.
    assert_eq!(state.tribes[&1].score - before, 50);
}
