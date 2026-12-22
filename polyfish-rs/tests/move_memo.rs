// Added in the mlhcorapi/Polyfish fork, 2026-12-22 (Polytopia-Bot plan 13, S15): move memos of kept lists.
//! Simulating a move from a kept list a second time reads the path and the explored check that the first time kept;
//! the child is the child a fresh simulation reaches, field for field, and undoing it restores the state. A first pass
//! runs with shadow mode off, so the memos' answers are used as they are; a second with it on, which compares every
//! answer used with a fresh computation.

use polyfish::research::{self, MatchConfig, Opponent};
use polyfish::types::MapType;
use polyfish::{Action, Game, MapSize, TribeType, TurnRotation};

const TRIBES: [TribeType; 16] = [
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
    TribeType::Polaris,
    TribeType::Cymanti,
    TribeType::Aquarion,
    TribeType::Elyrion,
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
    let size = if i % 3 == 2 { MapSize::Small } else { MapSize::Tiny };
    research::new_match_on(
        size,
        MAPS[i % MAPS.len()],
        [TRIBES[i % TRIBES.len()], TRIBES[(i * 7 + 5) % TRIBES.len()]],
        952_001 + i as i64,
        MatchConfig::new(Opponent::Human, 2),
    )
}

fn json(game: &Game) -> serde_json::Value {
    serde_json::to_value(&game.state).unwrap()
}

/// Without shadow mode the memos' answers are used as they are; with it, each answer used is also compared with a
/// fresh computation (a panic that starts `shadow:`). The two passes run one after the other: shadow mode is
/// process-wide.
#[test]
fn a_memo_gives_the_child_a_fresh_simulation_gives() {
    polyfish::game::set_shadow(false);
    pass(0..24, 20_000);
    polyfish::game::set_shadow(true);
    pass(24..32, 5_000);
    polyfish::game::set_shadow(false);
}

fn pass(games: std::ops::Range<usize>, at_least: usize) {
    let (mut repeats, mut steps, mut paths) = (0usize, 0usize, 0usize);
    let mut changes = [0usize; 3];
    for g in games {
        let mut game = game(g);
        let mut rng = Rng(0xC2B2_AE3D_27D4_EB4F ^ (g as u64 + 1));
        for _ply in 0..120 {
            if game.is_game_over() {
                break;
            }
            let kept = game.kept_decision();
            let actions: Vec<Action> = kept
                .moves()
                .iter()
                .map(|m| Action::from_move(m.as_ref()).unwrap())
                .collect();
            // Every step (they search paths), and a few other moves.
            let mut indices: Vec<usize> = (0..actions.len())
                .filter(|&i| matches!(actions[i], Action::Step { .. }))
                .collect();
            for _ in 0..4 {
                let i = rng.below(actions.len());
                if actions[i] != Action::Resign && !indices.contains(&i) {
                    indices.push(i);
                }
            }
            let before = json(&game);
            for &index in &indices {
                let action = &actions[index];
                let unique = actions.iter().filter(|a| *a == action).count() == 1;
                let rotation = if rng.below(2) == 0 { TurnRotation::SamePlayer } else { TurnRotation::NextPlayer };
                // The first simulation fills the memo, the second reads it.
                let mut first = game.clone();
                let undo_first = first.simulate_kept(&kept, index, rotation).unwrap();
                let mut second = game.clone();
                let undo_second = second.simulate_kept(&kept, index, rotation).unwrap();
                assert_eq!(json(&first), json(&second), "game {g}: {action:?} from the memo");
                assert_eq!(first.stamp(), second.stamp());
                if unique {
                    let mut fresh = game.clone();
                    fresh.simulate(action, rotation).unwrap();
                    assert_eq!(json(&second), json(&fresh), "game {g}: {action:?} from the memo and fresh");
                }
                undo_second(&mut second.state);
                assert_eq!(json(&second), before, "game {g}: undoing {action:?} simulated from the memo");
                undo_first(&mut first.state);
                repeats += 1;
                steps += usize::from(matches!(action, Action::Step { .. }));
            }
            let (memos, with_path) = kept.memo_counts();
            assert_eq!(memos, indices.len(), "game {g}: one memo per simulated move");
            paths += with_path;
            for (total, n) in changes.iter_mut().zip(kept.memo_changes()) {
                *total += n;
            }
            // Walk on: a random move, End Turn one time in five.
            let step = if indices.is_empty() || (rng.below(5) == 0 && actions.contains(&Action::EndTurn)) {
                Action::EndTurn
            } else {
                actions[indices[rng.below(indices.len())]].clone()
            };
            let _ = game.play(&step);
        }
    }
    eprintln!("repeated simulations {repeats}, of steps {steps}, memos with a path {paths}, changes {changes:?}");
    assert!(repeats > at_least, "only {repeats} repeated simulations");
    assert!(steps > at_least / 2 && paths * 10 > steps * 9, "steps {steps}, memos with a path {paths}");
}
