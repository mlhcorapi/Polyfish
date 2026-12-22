// Added in the mlhcorapi/Polyfish fork, 2026-12-22 (Polytopia-Bot plan 13, S26): simulations taken back.
//! `Game::try_kept` gives the child `simulate_kept` gives, and `Game::take_back` gives the state back, the order of its
//! maps and its stamp included, so that one copy of a state tries every action of its list in turn. A state changed since the trial is refused,
//! and shadow mode catches a write the stamp missed.

use polyfish::research::{self, MatchConfig, Opponent};
use polyfish::types::MapType;
use polyfish::{Action, ActionError, Game, MapSize, TribeType, TurnRotation};
use std::panic::AssertUnwindSafe;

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

fn game(i: usize) -> Game {
    let size = if i % 3 == 2 { MapSize::Small } else { MapSize::Tiny };
    research::new_match_on(
        size,
        MAPS[i % MAPS.len()],
        [TRIBES[i % TRIBES.len()], TRIBES[(i * 7 + 5) % TRIBES.len()]],
        957_001 + i as i64,
        MatchConfig::new(Opponent::Human, 2),
    )
}

/// The whole state as text: the order of every list and map counts.
fn text(game: &Game) -> String {
    serde_json::to_string(&game.state).unwrap()
}

/// The tiles credited as explored in this simulation line, which the text leaves out.
fn credited(game: &Game) -> Vec<(i32, i32)> {
    let sets = game.state.settings._sim_explored.iter();
    let mut out: Vec<(i32, i32)> = sets.flat_map(|(id, tiles)| tiles.iter().map(|t| (*id, *t))).collect();
    out.sort_unstable();
    out
}

/// xorshift64*: the test's own seeded chooser.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % n as u64) as usize
    }
}

/// Tries every action of the state on one copy of it, a few actions deep in a simulation line first.
fn try_all(real: &Game, rng: &mut Rng) -> (usize, usize) {
    let mut root = research::observation(real, real.current_player_id());
    for _ in 0..rng.below(4) {
        let kept = root.kept_decision();
        let last = kept.moves().len() - 1; // Resign
        if last == 0 || root.is_game_over() {
            break;
        }
        let _ = root.simulate_kept(&kept, rng.below(last), TurnRotation::SamePlayer).unwrap();
    }
    if root.is_game_over() {
        return (0, 0);
    }
    let kept = root.kept_decision();
    let (before, before_credited, stamp) = (text(&root), credited(&root), root.stamp());
    let (mut tried, mut explored) = (0, 0);
    let mut one = root.clone();
    for index in 0..kept.moves().len() {
        let action = Action::from_move(kept.moves()[index].as_ref()).unwrap();
        if action == Action::Resign {
            continue;
        }
        let rotation = if rng.below(4) == 0 { TurnRotation::NextPlayer } else { TurnRotation::SamePlayer };
        let mut fresh = root.clone();
        let _ = fresh.simulate_kept(&kept, index, rotation).unwrap();
        let trial = one.try_kept(&kept, index, rotation).unwrap();
        assert_eq!(trial.parent(), stamp);
        assert_eq!(one.stamp(), fresh.stamp(), "{action:?} names its child as a simulation does");
        assert!(text(&one) == text(&fresh), "{action:?} on a state that tried others before gives another child");
        assert_eq!(credited(&one), credited(&fresh), "{action:?}: tiles credited");
        explored += usize::from(credited(&one) != before_credited);
        one.take_back(trial, &root).unwrap();
        assert_eq!(one.stamp(), stamp, "{action:?} taken back gives the state its name again");
        assert!(text(&one) == before, "{action:?} taken back leaves another state");
        assert_eq!(credited(&one), before_credited, "{action:?} taken back: tiles credited");
        assert!(kept.is_current(&one));
        tried += 1;
    }
    (tried, explored)
}

#[test]
fn a_trial_taken_back_leaves_the_state_as_it_was() {
    let (tried, explored) = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..4usize)
            .map(|part| {
                scope.spawn(move || {
                    let mut sum = (0, 0);
                    for g in (part..32).step_by(4) {
                        let mut game = game(g);
                        let mut rng = Rng(0x9E6C_63D0_876A_3F6B ^ (g as u64 + 1));
                        for ply in 0..120 {
                            if game.is_game_over() {
                                break;
                            }
                            if ply % 6 == 5 {
                                let (t, e) = try_all(&game, &mut rng);
                                sum = (sum.0 + t, sum.1 + e);
                            }
                            let actions = game.legal_actions();
                            let action = actions[rng.below(actions.len().max(2) - 1)].clone(); // Resign is last
                            let _ = game.play(&action).unwrap();
                        }
                    }
                    sum
                })
            })
            .collect();
        parts.into_iter().map(|p| p.join().unwrap()).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    });
    eprintln!("{tried} trials, {explored} of them credited new tiles");
    assert!(tried > 5_000, "only {tried} trials");
    assert!(explored > 500, "only {explored} trials credited new tiles");
}

#[test]
fn a_changed_state_is_refused_and_shadow_mode_catches_a_missed_write() {
    let original = research::observation(&game(1), 1);
    let mut game = original.clone();
    let kept = original.kept_decision();
    let trial = game.try_kept(&kept, 0, TurnRotation::SamePlayer).unwrap();
    assert_eq!(game.try_kept(&kept, 0, TurnRotation::SamePlayer).err(), Some(ActionError::StaleDecision));
    let changed = text(&game);
    let mut other = original.clone();
    other.restamp();
    assert_eq!(game.take_back(trial, &other).err(), Some(ActionError::StaleDecision));
    let mut game = original.clone();
    let trial = game.try_kept(&kept, 0, TurnRotation::SamePlayer).unwrap();
    game.restamp();
    assert_eq!(game.take_back(trial, &original).err(), Some(ActionError::StaleDecision));
    assert!(text(&game) == changed, "a refused trial changes nothing");

    // A write past the stamp: shadow mode panics, and an unchanged state passes.
    let original = research::observation(&self::game(2), 1);
    let mut game = original.clone();
    let kept = original.kept_decision();
    polyfish::game::set_shadow(true);
    let trial = game.try_kept(&kept, 0, TurnRotation::SamePlayer).unwrap();
    game.take_back(trial, &original).unwrap();
    let trial = game.try_kept(&kept, 0, TurnRotation::SamePlayer).unwrap();
    game.state.tribes.get_mut(&1).unwrap().kills += 1;
    let caught = std::panic::catch_unwind(AssertUnwindSafe(|| game.take_back(trial, &original)));
    polyfish::game::set_shadow(false);
    let message = *caught.expect_err("shadow mode panics").downcast::<String>().unwrap();
    assert!(message.starts_with("shadow: a trial taken back left another state"), "{message}");
}
