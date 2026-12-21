// Added in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 13, S8).
//! `predict_explorer` on dense arrays predicts what the original (`predict_explorer_reference`) predicts: the same
//! path and the same revealed tiles (as a set; the original's order is a hash set's), from every player's view, on
//! every map type, both sizes the search uses, and along random games.

use polyfish::actions::discovery::{predict_explorer, predict_explorer_reference};
use polyfish::research::{self, MatchConfig, Opponent};
use polyfish::types::MapType;
use polyfish::{Action, Game, MapSize, TribeType};

const REGULAR: [TribeType; 12] = [
    TribeType::XinXi,
    TribeType::Imperius,
    TribeType::Bardur,
    TribeType::Oumaji,
    TribeType::Kickoo,
    TribeType::Hoodrick,
    TribeType::Luxidoor,
    TribeType::Vengir,
    TribeType::Zebasi,
    TribeType::AiMo,
    TribeType::Quetzali,
    TribeType::Yadakk,
];

const MAPS: [MapType; 6] = [
    MapType::Drylands,
    MapType::Lakes,
    MapType::Continents,
    MapType::Archipelago,
    MapType::WaterWorld,
    MapType::Pangea,
];

/// xorshift64*: the test's own seeded chooser.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn game(i: usize) -> Game {
    let size = if i % 2 == 0 {
        MapSize::Tiny
    } else {
        MapSize::Small
    };
    research::new_match_on(
        size,
        MAPS[i % MAPS.len()],
        [
            REGULAR[i % REGULAR.len()],
            REGULAR[(i * 5 + 3) % REGULAR.len()],
        ],
        940_001 + i as i64,
        MatchConfig::new(Opponent::Human, 2),
    )
}

/// Compares the two predictions from `start` in this state; returns the path's length.
fn compare(game: &Game, start: i32, at: &str) -> usize {
    let (path, mut revealed) = predict_explorer(&game.state, start);
    let (path_ref, mut revealed_ref) = predict_explorer_reference(&game.state, start);
    assert_eq!(path, path_ref, "{at}: path from {start}");
    let in_order = revealed.windows(2).all(|w| w[0] < w[1]);
    assert!(in_order, "{at}: revealed tiles in ascending order");
    revealed.sort_unstable();
    revealed_ref.sort_unstable();
    assert_eq!(revealed, revealed_ref, "{at}: revealed tiles from {start}");
    path.len()
}

#[test]
fn dense_prediction_equals_the_original() {
    let mut calls = 0usize;
    let mut steps = 0usize;
    let mut revealed_some = 0usize;
    for g in 0..24 {
        let mut game = game(g);
        let mut rng = Rng(0xD1B5_4A32_D192_ED03 ^ (g as u64 + 1));
        let tiles = game.state.settings.size * game.state.settings.size;
        for ply in 0..90 {
            if game.is_game_over() {
                break;
            }
            if ply % 6 == 0 {
                // Starts: the player's cities and units, and a few tiles anywhere.
                let me = game.state.settings.current_player_turn_id;
                let mut starts: Vec<i32> = Vec::new();
                if let Some(tribe) = game.state.tribes.get(&me) {
                    starts.extend(tribe.cities.iter().map(|c| c.idx));
                    starts.extend(tribe.units.iter().map(|u| u.coords.idx));
                }
                for _ in 0..4 {
                    starts.push(rng.below(tiles as usize) as i32);
                }
                for start in starts {
                    let at = format!("game {g} ply {ply}");
                    let len = compare(&game, start, &at);
                    steps += len.saturating_sub(1);
                    revealed_some += usize::from(len > 1);
                    calls += 1;
                }
            }
            let actions: Vec<Action> = game
                .legal_actions()
                .into_iter()
                .filter(|a| *a != Action::Resign)
                .collect();
            let action = actions[rng.below(actions.len())].clone();
            let _ = game.play(&action).unwrap();
        }
    }
    assert!(
        calls > 1000 && steps > 1000 && revealed_some > 100,
        "{calls} calls, {steps} steps, {revealed_some} moved"
    );
    eprintln!("{calls} predictions compared, {steps} explorer steps, {revealed_some} that moved");
}
