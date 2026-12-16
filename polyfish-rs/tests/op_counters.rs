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
