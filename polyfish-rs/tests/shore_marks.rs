//! The shore lines (Polytopia-Bot plan 24, section 3.4): explored shallow water shows on each side whether its
//! neighbour is land, explored or not, and a player's observation carries that; bridges on it follow the true terrain.
//! And a hidden Cloak is no longer remembered (Polytopia-Bot's audit of the networks, fault 15).

use polyfish::moves::generate_legal_moves;
use polyfish::research::{MatchConfig, Opponent, new_match_on, observation};
use polyfish::states::{GameState, TechnologyState, TileState, TribeState, UnitState};
use polyfish::types::{
    MapSize, MapType, ShoreMark, StructureType, TechnologyType, TerrainType, TribeType, UnitEffect,
    UnitType,
};
use polyfish::{Action, Coords, Game};
use rand::{Rng, SeedableRng, rngs::StdRng};

const WET: [TerrainType; 2] = [TerrainType::Water, TerrainType::Ocean];

/// A board drawn from its top row (north, the largest y) down: `L` land, `S` shallow water, `O` ocean; lower case is
/// not explored by player 1. Player 1 knows Roads and can pay for bridges.
fn board(rows: &[&str]) -> Game {
    let size = rows.len() as i32;
    let mut state = GameState::default();
    state.settings.size = size;
    state.settings.version = 123;
    state.settings._fow = true;
    state.settings.turn = 5;
    state.settings.current_player_turn_id = 1;
    for (row, line) in rows.iter().rev().enumerate() {
        for (x, letter) in line.chars().enumerate() {
            let at = row as i32 * size + x as i32;
            let mut tile = TileState {
                coords: Coords::from_index(at, size),
                terrain_type: match letter.to_ascii_uppercase() {
                    'S' => TerrainType::Water,
                    'O' => TerrainType::Ocean,
                    _ => TerrainType::Field,
                },
                ..TileState::default()
            };
            if letter.is_ascii_uppercase() {
                tile.explorers.insert(1);
            }
            state.tiles.insert(at, tile);
        }
    }
    for (id, tribe_type) in [(1, TribeType::Imperius), (2, TribeType::Bardur)] {
        let known = [TechnologyType::Basic, TechnologyType::Riding, TechnologyType::Roads];
        state.tribes.insert(
            id,
            TribeState {
                id,
                tribe_type,
                stars: 100,
                tech_vanilla: known
                    .map(|tech_type| TechnologyState { tech_type, discovered: true, discovered_turn: 0 })
                    .to_vec(),
                ..TribeState::default()
            },
        );
    }
    Game { state }
}

/// The marks of player 1's observation, drawn as the board: `L`, `W` or `.`.
fn marks(game: &Game) -> Vec<String> {
    let seen = observation(game, 1);
    let size = game.state.settings.size;
    let letter = |at: i32| match seen.state.tiles[&at].shore {
        ShoreMark::Land => 'L',
        ShoreMark::Water => 'W',
        ShoreMark::None => '.',
    };
    (0..size).rev().map(|y| (0..size).map(|x| letter(y * size + x)).collect()).collect()
}

fn bridges(game: &Game) -> Vec<i32> {
    let mut at: Vec<i32> = generate_legal_moves(&game.state)
        .iter()
        .filter_map(|m| match Action::from_move(m.as_ref()) {
            Ok(Action::Build { target, structure: StructureType::Bridge }) => Some(target),
            _ => None,
        })
        .collect();
    at.sort_unstable();
    at
}

#[test]
fn shallow_water_shows_the_ground_beside_it_and_ocean_does_not() {
    let game = board(&[
        "lllll", //
        "losol", //
        "llSll", //
        "loooo", //
        "llOll",
    ]);
    // The shallow tile (2, 2) shows water north and south of it, land west and east. The ocean tile (2, 0) shows
    // nothing, though a map of the game has no land beside it.
    assert_eq!(marks(&game), [".....", "..W..", ".L.L.", "..W..", "....."]);
    // The true state carries no marks, and neither does an explored tile.
    assert!(game.state.tiles.values().all(|t| t.shore.is_none()));
    let seen = observation(&game, 1);
    assert!(seen.state.tiles.values().filter(|t| t.explorers.contains(&1)).all(|t| t.shore.is_none()));
}

#[test]
fn the_side_of_the_corner_tile_is_never_drawn_from_the_north() {
    // (0, 0) is hidden. From (0, 1) the game draws no edge on it; from (1, 0) it does.
    assert_eq!(marks(&board(&["lll", "Sll", "lll"])), ["L..", ".L.", "..."]);
    assert_eq!(marks(&board(&["lll", "lll", "lSl"])), ["...", ".L.", "L.L"]);
}

#[test]
fn a_bridge_is_offered_only_where_the_shore_lines_show_land_on_both_sides() {
    // The far side is hidden land: the bridge can be built, on the board and on the observation.
    let game = board(&["OOOOO", "OOOOO", "OLSlO", "OOOOO", "OOOOO"]);
    assert_eq!(bridges(&game), [12]);
    assert_eq!(bridges(&observation(&game, 1)), [12]);
    // Hidden water there: no bridge. Before the marks the observation offered one, and the game refused it.
    for hidden in ["OLSsO", "OLSoO"] {
        let game = board(&["OOOOO", "OOOOO", hidden, "OOOOO", "OOOOO"]);
        assert_eq!(bridges(&game), [] as [i32; 0]);
        assert_eq!(bridges(&observation(&game, 1)), [] as [i32; 0]);
    }
}

#[test]
fn marks_are_saved_only_where_there_are_any() {
    let seen = observation(&board(&["LLL", "LSl", "LLL"]), 1);
    let text = serde_json::to_string(&seen.state).unwrap();
    assert_eq!(text.matches("\"shore\"").count(), 1);
    let back: GameState = serde_json::from_str(&text).unwrap();
    assert_eq!(back.tiles[&5].shore, ShoreMark::Land);
    let seen = observation(&board(&["LLL", "LLl", "LLL"]), 1);
    assert!(!serde_json::to_string(&seen.state).unwrap().contains("shore"));
}

#[test]
fn a_tile_is_as_large_as_before() {
    // States are copied tile by tile all the time (Polytopia-Bot plan 13), so the mark must fit into the padding: 71 bytes of
    // fields before it, in 72.
    let t = TileState::default();
    let fields = [
        size_of_val(&t.coords), size_of_val(&t.ruling_city_coords), size_of_val(&t._settlement_hidden_ruler),
        size_of_val(&t.terrain_type), size_of_val(&t.explorers), size_of_val(&t.has_road), size_of_val(&t.has_route),
        size_of_val(&t.had_route), size_of_val(&t.capital_of), size_of_val(&t.skin_type), size_of_val(&t.climate),
        size_of_val(&t.owner), size_of_val(&t.effects), size_of_val(&t._unit_owner_id),
    ];
    let before = fields.iter().sum::<usize>().next_multiple_of(align_of::<TileState>());
    assert_eq!((size_of::<TileState>(), before), (72, 72));
}

/// On generated maps of every type, with a random part explored: every mark is the truth; every side of explored
/// shallow water has one (but for the undrawn one); and the observation offers exactly the true board's bridges.
#[test]
fn marks_and_bridges_agree_with_the_true_board() {
    let types = [MapType::Drylands, MapType::Lakes, MapType::Continents, MapType::Archipelago, MapType::WaterWorld, MapType::Pangea];
    let (mut marked, mut offered) = (0, 0);
    for (k, map) in types.into_iter().enumerate() {
        for seed in 0..12 {
            let tribes = [TribeType::Bardur, TribeType::Bardur];
            let size = if seed % 2 == 0 { MapSize::Tiny } else { MapSize::Normal };
            let mut game = new_match_on(size, map, tribes, 1 + seed, MatchConfig::new(Opponent::Expert, 1));
            let mut rng = StdRng::seed_from_u64(1000 * k as u64 + seed as u64);
            let share = rng.random_range(0.1..0.9);
            for tile in game.state.tiles.values_mut() {
                if rng.random_bool(share) {
                    tile.explorers.insert(1);
                }
            }
            let tribe = game.state.tribes.get_mut(&1).unwrap();
            tribe.stars = 100;
            for tech_type in [TechnologyType::Riding, TechnologyType::Roads] {
                tribe.tech_vanilla.push(TechnologyState { tech_type, discovered: true, discovered_turn: 0 });
            }
            let (truth, seen) = (&game.state, observation(&game, 1));
            let w = truth.settings.size;
            let sees = |at: i32| truth.tiles[&at].explorers.contains(&1);
            for (&at, tile) in &seen.state.tiles {
                let wet = WET.contains(&truth.tiles[&at].terrain_type);
                let (x, y) = (at % w, at / w);
                let shallow = |x: i32, y: i32| {
                    (0..w).contains(&x)
                        && (0..w).contains(&y)
                        && sees(y * w + x)
                        && truth.tiles[&(y * w + x)].terrain_type == TerrainType::Water
                };
                let shown = !sees(at)
                    && (shallow(x - 1, y) || shallow(x + 1, y) || shallow(x, y - 1) || (at != 0 && shallow(x, y + 1)));
                let want = match (shown, wet) {
                    (false, _) => ShoreMark::None,
                    (true, true) => ShoreMark::Water,
                    (true, false) => ShoreMark::Land,
                };
                assert_eq!(tile.shore, want, "{map:?}, seed {seed}, tile {at}");
                marked += shown as usize;
            }
            let (on_board, on_view) = (bridges(&game), bridges(&seen));
            // (0, 1) reads the corner (0, 0), whose side is not drawn.
            let but_corner = |b: Vec<i32>| b.into_iter().filter(|&at| at != w || sees(0)).collect::<Vec<_>>();
            offered += on_view.len();
            assert_eq!(but_corner(on_board), but_corner(on_view), "{map:?}, seed {seed}");
        }
    }
    assert!(marked > 500 && offered > 50, "{marked} marks and {offered} bridges are too few to say anything");
}

#[test]
fn a_hidden_cloak_is_remembered_where_it_was_last_seen() {
    let mut game = board(&["LLLLL", "LLLLL", "LLLLL", "LLLLL", "LLLLL"]);
    for id in [1, 2] {
        for tile in game.state.tiles.values_mut() {
            tile.explorers.insert(id);
        }
    }
    let unit = |unit_type, at: i32| UnitState {
        owner: 2,
        unit_type,
        health: 5.0,
        coords: Coords::from_index(at, 5),
        prev_coords: Coords::from_index(at, 5),
        ..UnitState::default()
    };
    game.state.tribes.get_mut(&2).unwrap().units = vec![unit(UnitType::Cloak, 6), unit(UnitType::Warrior, 8)];
    game.state.settings._are_you_sure = true;
    let _ = polyfish::memory::observe_all(&mut game.state);
    let remembered = |g: &Game| {
        let mut at: Vec<i32> = g.state.tribes[&1].memory_units.iter().map(|(&at, _)| at).collect();
        at.sort_unstable();
        at
    };
    assert_eq!(remembered(&game), [6, 8]);
    // Both move one tile up; the Cloak hides on the way.
    for u in &mut game.state.tribes.get_mut(&2).unwrap().units {
        u.prev_coords = u.coords;
        u.coords = Coords::from_index(u.coords.idx + 5, 5);
    }
    game.state.tribes.get_mut(&2).unwrap().units[0].effects.insert(UnitEffect::Invisible);
    let undo = polyfish::memory::observe_all(&mut game.state);
    assert_eq!(remembered(&game), [6, 13], "the Cloak where it was last seen, the Warrior where it is");
    undo(&mut game.state);
    assert_eq!(remembered(&game), [6, 8]);
}
