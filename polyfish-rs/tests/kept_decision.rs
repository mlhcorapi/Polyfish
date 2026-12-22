// Added in the mlhcorapi/Polyfish fork, 2026-12-20 (Polytopia-Bot plan 13, S1 and S2): kept decisions and stamps.
//! A kept list is the list a fresh decision builds, move for move; `simulate_kept` does what `simulate` does; a list
//! kept from another state is refused; stamps never reach a save; shadow mode catches a write the stamp missed.

use polyfish::research::{self, MatchConfig, Opponent};
use polyfish::types::MapType;
use polyfish::{Action, ActionError, Game, MapSize, TribeType, TurnRotation};
use std::panic::AssertUnwindSafe;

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

/// xorshift64*: the tests' own seeded chooser.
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

/// Game `i`: every regular tribe once as the first player, against another regular tribe, on each map type in turn.
fn game(i: usize) -> Game {
    research::new_match_on(
        MapSize::Tiny,
        MAPS[i % MAPS.len()],
        [REGULAR[i], REGULAR[(i * 5 + 3) % REGULAR.len()]],
        930_001 + i as i64,
        MatchConfig::new(Opponent::Human, 2),
    )
}

fn json(game: &Game) -> serde_json::Value {
    serde_json::to_value(&game.state).unwrap()
}

/// Search moves: the kept list without Resign, as indices.
fn search_indices(game: &Game, kept: &polyfish::KeptDecision) -> Vec<usize> {
    let _ = game;
    kept.moves()
        .iter()
        .enumerate()
        .filter(|(_, m)| Action::from_move(m.as_ref()).unwrap() != Action::Resign)
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn kept_lists_equal_fresh_decisions_and_simulate_as_simulate_does() {
    polyfish::game::set_shadow(true);
    let mut checked = 0usize;
    for g in 0..REGULAR.len() {
        let mut game = game(g);
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (g as u64 + 1));
        for _ply in 0..160 {
            if game.is_game_over() {
                break;
            }
            let kept = game.kept_decision();
            kept.verify(&game).unwrap();
            let fresh: Vec<Action> = game.legal_actions();
            let from_kept: Vec<Action> = kept
                .moves()
                .iter()
                .map(|m| Action::from_move(m.as_ref()).unwrap())
                .collect();
            assert_eq!(from_kept, fresh, "game {g}: kept list's actions");
            assert!(kept.is_current(&game));
            assert!(kept.is_current(&game.clone()), "a clone keeps the stamp");

            let indices = search_indices(&game, &kept);
            let index = indices[rng.below(indices.len())];
            let action = from_kept[index].clone();
            let unique = from_kept.iter().filter(|a| **a == action).count() == 1;
            for rotation in [TurnRotation::SamePlayer, TurnRotation::NextPlayer] {
                let mut a = game.clone();
                let mut b = game.clone();
                a.simulate_kept(&kept, index, rotation).unwrap();
                if unique {
                    b.simulate(&action, rotation).unwrap();
                    assert_eq!(json(&a), json(&b), "game {g}: {action:?} by kept list and by action");
                    assert_eq!(a.stamp(), b.stamp(), "game {g}: same path, same stamp");
                }
                assert_ne!(a.stamp(), game.stamp());
                assert!(!kept.is_current(&a));
                assert_eq!(
                    a.simulate_kept(&kept, index, rotation).err(),
                    Some(ActionError::StaleDecision)
                );
                // The child's list, kept, is its fresh list too.
                if !a.is_game_over() {
                    a.kept_decision().verify(&a).unwrap();
                }
            }

            // Two copies taking different moves get different stamps.
            if indices.len() > 1 {
                let other = indices[(indices.iter().position(|&i| i == index).unwrap() + 1) % indices.len()];
                let mut a = game.clone();
                let mut c = game.clone();
                a.simulate_kept(&kept, index, TurnRotation::SamePlayer).unwrap();
                c.simulate_kept(&kept, other, TurnRotation::SamePlayer).unwrap();
                assert_ne!(a.stamp(), c.stamp());
            }

            // An undone simulation is a new state for the stamp, and its old list is refused.
            let mut u = game.clone();
            let undo = u.simulate_kept(&kept, index, TurnRotation::SamePlayer).unwrap();
            undo(&mut u.state);
            assert!(!kept.is_current(&u));
            assert_eq!(
                u.simulate_kept(&kept, index, TurnRotation::SamePlayer).err(),
                Some(ActionError::StaleDecision)
            );

            // Walk on with a committed move: mostly the chosen one, End Turn one time in six.
            let step = if rng.below(6) == 0 && fresh.contains(&Action::EndTurn) {
                Action::EndTurn
            } else {
                action
            };
            let before = game.stamp();
            if game.play(&step).is_ok() {
                assert_ne!(game.stamp(), before, "a committed move gives a fresh stamp");
                assert!(!kept.is_current(&game));
            }
            checked += 1;
        }
    }
    assert!(checked > 1_000, "only {checked} positions checked");
}

#[test]
fn stamps_never_reach_a_save() {
    let mut game = game(0);
    let action = game.legal_actions().into_iter().next().unwrap();
    let _ = game.simulate(&action, TurnRotation::SamePlayer).unwrap();
    let text = game.to_json().unwrap();
    assert!(!text.contains("_stamp"));
    let loaded = Game::from_json(&text).unwrap();
    assert_ne!(loaded.stamp(), game.stamp(), "a loaded game is a new state for the stamp");
    assert_eq!(json(&loaded), json(&Game::from_json(&text).unwrap()));
    let debug_a = format!("{:?}", game.state._stamp);
    let debug_b = format!("{:?}", loaded.state._stamp);
    assert_eq!(debug_a, debug_b, "Debug prints the same text for every stamp");
}

#[test]
fn observations_and_restamps_are_new_states() {
    let game = game(1);
    let kept = game.kept_decision();
    let mut copy = game.clone();
    copy.restamp();
    assert!(!kept.is_current(&copy));
    assert_eq!(
        copy.simulate_kept(&kept, 0, TurnRotation::SamePlayer).err(),
        Some(ActionError::StaleDecision)
    );
    let mcts = game.clone_for_mcts(game.current_player_id());
    assert!(!kept.is_current(&mcts));
}

#[test]
fn default_states_are_unnamed_until_the_engine_names_them() {
    use polyfish::{GameState, StateStamp};
    // A default state draws nothing (the map generator's proofs allow no atomics) and is unnamed.
    assert!(GameState::default()._stamp.is_unnamed());
    assert_eq!(StateStamp::default(), StateStamp::UNNAMED);
    // The engine's constructors name their states, each with its own name.
    let a = Game::new();
    let b = Game::new();
    assert!(!a.stamp().is_unnamed() && !b.stamp().is_unnamed() && a.stamp() != b.stamp());
    let game = game(2);
    assert!(!game.stamp().is_unnamed());
    let view = research::observation(&game, game.current_player_id());
    assert!(!view.stamp().is_unnamed() && view.stamp() != game.stamp());
    let loaded = Game::from_json(&game.to_json().unwrap()).unwrap();
    assert!(!loaded.stamp().is_unnamed());
    // A state written in directly is unnamed: its kept list is never current, and `simulate_kept` refuses it.
    let mut raw = Game::new();
    raw.state = game.state.clone();
    raw.state._stamp = StateStamp::UNNAMED;
    let kept = raw.kept_decision();
    assert!(kept.stamp().is_unnamed() && !kept.is_current(&raw));
    assert_eq!(
        raw.simulate_kept(&kept, 0, TurnRotation::SamePlayer).err(),
        Some(ActionError::StaleDecision)
    );
    // `name_if_unnamed` names it once; then its list is current and a path stamp follows from the name.
    raw.name_if_unnamed();
    let named = raw.stamp();
    assert!(!named.is_unnamed());
    raw.name_if_unnamed();
    assert_eq!(raw.stamp(), named, "a named state keeps its name");
    let kept = raw.kept_decision();
    assert!(kept.is_current(&raw));
    let first = polyfish::Action::from_move(kept.moves()[0].as_ref()).unwrap();
    let _undo = raw.simulate_kept(&kept, 0, TurnRotation::SamePlayer).unwrap();
    assert_eq!(raw.stamp(), named.child(&first, TurnRotation::SamePlayer));
    // `decision` names an unnamed state before its children take path stamps.
    let mut raw = Game::new();
    raw.state = game.state.clone();
    raw.state._stamp = StateStamp::UNNAMED;
    let action = raw.legal_actions().into_iter().next().unwrap();
    let _undo = raw.simulate(&action, TurnRotation::SamePlayer).unwrap();
    assert!(!raw.stamp().is_unnamed());
}

#[test]
fn shadow_mode_catches_a_write_the_stamp_missed() {
    polyfish::game::set_shadow(true);
    let mut game = game(2);
    let kept = game.kept_decision();
    // A write straight to the state, without `restamp`: the current player loses its first unit.
    let pov = game.current_player_id();
    game.state.tribes.get_mut(&pov).unwrap().units.remove(0);
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let _ = game.simulate_kept(&kept, 0, TurnRotation::SamePlayer);
    }));
    let message = result.expect_err("shadow mode must stop a stale list");
    let text = message
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| message.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(text.starts_with("shadow:"), "{text}");
}
