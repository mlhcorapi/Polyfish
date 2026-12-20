// Added in the mlhcorapi/Polyfish fork, 2026-12-16: checks the `op-counters` feature.
#![cfg(feature = "op-counters")]

use polyfish::research::{MatchConfig, Opponent, fitness, new_match};
use polyfish::types::{MapSize, TribeType};
use polyfish::{Action, TurnRotation, op_counters};

#[test]
fn counters_count_generations_plays_and_simulates() {
    let mut game = new_match(
        MapSize::Tiny,
        [TribeType::Imperius, TribeType::Imperius],
        7,
        MatchConfig::new(Opponent::Human, 1),
    );
    op_counters::reset();
    assert_eq!(op_counters::snapshot(), op_counters::OpCounts::default());

    let before = op_counters::snapshot();
    let _ = game.legal_actions();
    let after = op_counters::snapshot().since(&before);
    assert_eq!(after.legal_generations, 1);
    assert_eq!(after.plays + after.simulates, 0);

    let mut sim = game.clone();
    let before = op_counters::snapshot();
    let undo = sim
        .simulate(&Action::EndTurn, TurnRotation::SamePlayer)
        .expect("end turn is legal");
    let after = op_counters::snapshot().since(&before);
    assert_eq!(after.simulates, 1);
    assert_eq!(after.plays, 0);
    undo(&mut sim.state);

    let before = op_counters::snapshot();
    let _undo = game.play(&Action::EndTurn).expect("end turn is legal");
    let after = op_counters::snapshot().since(&before);
    assert_eq!(after.plays, 1);
    assert_eq!(after.simulates, 0);

    // fitness is public and finite on a live game.
    assert!(fitness(&game, 1).is_finite());
}

// Added 2026-12-20 (Polytopia-Bot plan 13, amendment 2): list building's families, timed only while switched on.
#[test]
fn families_cover_every_listed_move_only_while_switched_on() {
    let mut game = new_match(
        MapSize::Tiny,
        [TribeType::Imperius, TribeType::Bardur],
        11,
        MatchConfig::new(Opponent::Human, 1),
    );
    op_counters::reset();
    op_counters::set_families(false);
    op_counters::set_profile(true);
    let _ = game.legal_moves();
    op_counters::set_profile(false);
    assert_eq!(op_counters::family_moves(), [0; op_counters::FAMILIES]);
    assert_eq!(op_counters::family_nanos(), [0; op_counters::FAMILIES]);

    // Several plies, so units, cities and research all list moves. Only the lists built here are profiled.
    let mut setup = 0u64;
    for _ in 0..12 {
        op_counters::set_families(true);
        op_counters::set_profile(true);
        let before = op_counters::family_moves();
        let moves = game.legal_moves();
        let after = op_counters::family_moves();
        op_counters::set_profile(false);
        op_counters::set_families(false);
        let added: u64 = (0..op_counters::FAMILIES).map(|f| after[f] - before[f]).sum();
        assert_eq!(added, moves.len() as u64, "every listed move falls in one family");
        setup += after[op_counters::F_SETUP] - before[op_counters::F_SETUP];
        let pick = if moves.len() > 1 { 1 } else { 0 };
        let action = Action::from_move(moves[pick].as_ref()).expect("an identity");
        game.play(&action).expect("a listed move plays");
    }
    assert!(setup >= 1, "End Turn is listed in the setup family");
    let laps = op_counters::family_laps();
    assert_eq!(laps[op_counters::F_REWARDS], 12, "one rewards lap per list");
    // A list of rewards (a city's level-up choice) ends after them.
    assert!((1..=12).contains(&laps[op_counters::F_SETUP]));
    assert_eq!(laps[op_counters::F_CAPTURES], laps[op_counters::F_STEPS], "four laps per unit");
    let nanos = op_counters::family_nanos();
    assert!(nanos.iter().sum::<u64>() > 0);
    assert!(nanos.iter().sum::<u64>() <= op_counters::nanos()[op_counters::LEGAL]);
}
