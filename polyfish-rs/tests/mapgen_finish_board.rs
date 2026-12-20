//! Polytopia-Bot change (plan 14): `mapgen::finish_board` seats players on a map made outside Polyfish's generator,
//! with the setup code Polyfish's generator ends with. These tests feed it maps from Polyfish's own generator, so the
//! expected board is known exactly.

use polyfish::Coords;
use polyfish::game::Game;
use polyfish::mapgen::{MapGenSettings, MapgenProfile, finish_board, generate};
use polyfish::states::{GameState, ResourceState, StructureState, TileState};
use polyfish::types::{MapSize, MapType, StructureType, TribeType};

type Parts = (
    Vec<TileState>,
    Vec<Option<StructureState>>,
    Vec<Option<ResourceState>>,
    Vec<Coords>,
);

fn settings(size: MapSize, map_type: MapType, tribes: &[TribeType], seed: i64) -> MapGenSettings {
    MapGenSettings {
        size,
        map_type,
        tribes: tribes.to_vec(),
        seed,
        version: 115,
        symmetric: false,
    }
}

/// A generated board's map, row-major, and its capitals in seat order.
fn parts(state: &GameState) -> Parts {
    let area = state.settings.size * state.settings.size;
    let tiles = (0..area)
        .map(|k| state.tiles.get(&k).expect("a tile").clone())
        .collect();
    let structures = (0..area)
        .map(|k| state.structures.get(&k).cloned().flatten())
        .collect();
    let resources = (0..area)
        .map(|k| state.resources.get(&k).cloned().flatten())
        .collect();
    let mut ids: Vec<_> = state.tribes.keys().copied().collect();
    ids.sort();
    let capitals = ids
        .iter()
        .map(|id| state.tribes[id].starting_tile_coords)
        .collect();
    (tiles, structures, resources, capitals)
}

fn json(state: &GameState) -> serde_json::Value {
    serde_json::to_value(state).expect("a state serializes")
}

#[test]
fn finish_board_seats_players_as_polyfish_generator_does() {
    let rosters: [&[TribeType]; 4] = [
        &[TribeType::Imperius, TribeType::Imperius],
        &[TribeType::Luxidoor, TribeType::Hoodrick],
        &[TribeType::Polaris, TribeType::Cymanti, TribeType::Aquarion],
        &[
            TribeType::Bardur,
            TribeType::Oumaji,
            TribeType::XinXi,
            TribeType::Vengir,
            TribeType::Elyrion,
            TribeType::Kickoo,
        ],
    ];
    let cases = [
        (MapSize::Tiny, MapType::Drylands),
        (MapSize::Small, MapType::Lakes),
        (MapSize::Normal, MapType::Continents),
        (MapSize::Large, MapType::Archipelago),
        (MapSize::Tiny, MapType::WaterWorld),
        (MapSize::Normal, MapType::Pangea),
    ];
    let mut checked = 0;
    for (r, tribes) in rosters.iter().enumerate() {
        for (c, &(size, map_type)) in cases.iter().enumerate() {
            if tribes.len() > 2 && size == MapSize::Tiny {
                continue;
            }
            let cfg = settings(size, map_type, tribes, 1000 + (r * 10 + c) as i64);
            let generated = generate(cfg.clone());
            let (tiles, structures, resources, capitals) = parts(&generated);
            let finished =
                finish_board(&cfg, tiles, structures, resources, &capitals).expect("a valid board");
            assert_eq!(finished.settings.mapgen_profile, MapgenProfile::Game);
            let mut expected = json(&generated);
            expected["settings"]["mapgenProfile"] = serde_json::json!("game");
            assert_eq!(json(&finished), expected, "roster {r}, case {c}");
            checked += 1;
        }
    }
    assert_eq!(checked, 20);
}

#[test]
fn a_game_board_loads_validates_and_round_trips() {
    for (size, map_type, tribes) in [
        (
            MapSize::Tiny,
            MapType::Drylands,
            vec![TribeType::Imperius, TribeType::Bardur],
        ),
        (
            MapSize::Normal,
            MapType::Lakes,
            vec![
                TribeType::Zebasi,
                TribeType::Yadakk,
                TribeType::AiMo,
                TribeType::Quetzali,
            ],
        ),
        (
            MapSize::Massive,
            MapType::WaterWorld,
            vec![TribeType::Polaris, TribeType::Cymanti],
        ),
    ] {
        let cfg = settings(size, map_type, &tribes, 7);
        let (tiles, structures, resources, capitals) = parts(&generate(cfg.clone()));
        let state =
            finish_board(&cfg, tiles, structures, resources, &capitals).expect("a valid board");
        // Polyfish's own profiles other than Legacy refuse these sizes, map types and player counts; Game does not.
        assert!(
            !MapgenProfile::DenseDrylands.supports(size.get_size(), map_type, tribes.len(), false)
                || tribes.len() == 2
        );
        state
            .validate_mapgen_profile()
            .expect("a Game board validates");
        let mut game = Game::new();
        game.state = state;
        game.post_load();
        let saved = game.to_json().expect("a game saves");
        let value: serde_json::Value = serde_json::from_str(&saved).expect("a save is JSON");
        assert_eq!(value["settings"]["mapgenProfile"], "game");
        let loaded = Game::from_json(&saved).expect("a Game board loads");
        let resaved: serde_json::Value =
            serde_json::from_str(&loaded.to_json().expect("a game saves")).unwrap();
        // Equal as JSON values (the text's key order can differ between two saves).
        assert_eq!(
            first_difference(&value, &resaved, ""),
            None,
            "{size:?} {map_type:?}"
        );
    }
}

#[test]
fn a_game_board_with_seven_seats_does_not_validate() {
    let cfg = settings(
        MapSize::Normal,
        MapType::Drylands,
        &[TribeType::Imperius; 2],
        3,
    );
    let (tiles, structures, resources, capitals) = parts(&generate(cfg.clone()));
    let mut state =
        finish_board(&cfg, tiles, structures, resources, &capitals).expect("a valid board");
    let extra = state.tribes[&1].clone();
    for id in 3..=7 {
        state.tribes.insert(id, extra.clone());
    }
    assert_eq!(state.tribes.len(), 7);
    assert!(state.validate_mapgen_profile().is_err());
}

#[test]
fn finish_board_refuses_inconsistent_input() {
    let cfg = settings(
        MapSize::Tiny,
        MapType::Drylands,
        &[TribeType::Imperius, TribeType::Bardur],
        11,
    );
    let good = parts(&generate(cfg.clone()));
    let run = |cfg: &MapGenSettings, p: Parts| finish_board(cfg, p.0, p.1, p.2, &p.3);
    assert!(run(&cfg, good.clone()).is_ok());

    let mut seven = cfg.clone();
    seven.tribes = vec![TribeType::Imperius; 7];
    assert!(run(&seven, good.clone()).is_err(), "more than 6 players");

    let mut symmetric = cfg.clone();
    symmetric.symmetric = true;
    assert!(run(&symmetric, good.clone()).is_err(), "symmetric");

    let mut p = good.clone();
    p.3.pop();
    assert!(run(&cfg, p).is_err(), "one capital short");

    let mut p = good.clone();
    p.0.pop();
    assert!(run(&cfg, p).is_err(), "one tile short");

    let mut p = good.clone();
    p.0.swap(0, 1);
    assert!(run(&cfg, p).is_err(), "tiles out of order");

    let mut p = good.clone();
    p.3[1] = p.3[0];
    assert!(run(&cfg, p).is_err(), "a shared capital");

    let mut p = good.clone();
    p.3[0] = Coords::from_index(0, 11);
    assert!(p.1[0].as_ref().map(|s| s.structure_type) != Some(StructureType::Village));
    assert!(run(&cfg, p).is_err(), "a capital without a village");

    let mut p = good.clone();
    p.3[0].idx += 1;
    assert!(run(&cfg, p).is_err(), "a capital with the wrong index");
}

#[test]
fn the_game_profile_serializes_as_game() {
    assert_eq!(
        serde_json::to_string(&MapgenProfile::Game).unwrap(),
        "\"game\""
    );
    let back: MapgenProfile = serde_json::from_str("\"game\"").unwrap();
    assert_eq!(back, MapgenProfile::Game);
    assert!(!MapgenProfile::Game.is_legacy());
    // The game's village rules: off the edge row, nothing within 2 tiles of a village or a capital.
    assert!(!MapgenProfile::Game.village_edge_allows(0, 11));
    assert!(MapgenProfile::Game.village_edge_allows(12, 11));
    assert_eq!(MapgenProfile::Game.settlement_spacing(false), 3);
    assert_eq!(MapgenProfile::Game.settlement_spacing(true), 3);
}

/// The path of the first difference between two JSON values, or `None`.
fn first_difference(a: &serde_json::Value, b: &serde_json::Value, path: &str) -> Option<String> {
    use serde_json::Value::*;
    match (a, b) {
        (Object(x), Object(y)) => {
            let mut keys: Vec<_> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            keys.into_iter().find_map(|k| match (x.get(k), y.get(k)) {
                (Some(va), Some(vb)) => first_difference(va, vb, &format!("{path}.{k}")),
                _ => Some(format!("{path}.{k}")),
            })
        }
        (Array(x), Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (va, vb))| first_difference(va, vb, &format!("{path}[{i}]"))),
        _ if a == b => None,
        _ => Some(path.to_string()),
    }
}
