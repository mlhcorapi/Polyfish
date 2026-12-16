//! Regression test: undoing a second temple must not erase the first temple
//! from the tribe's `built_unique_improvements` (mlhcorapi fork).

use polyfish::actions::structure::create_structure;
use polyfish::research::{self, MatchConfig, Opponent};
use polyfish::states::{GameState, TechnologyState};
use polyfish::{
    Action, Game, MapSize, StructureType, TechnologyType, TerrainType, TribeType, TurnRotation,
};

fn match_game() -> Game {
    research::new_match(
        MapSize::Tiny,
        [TribeType::Imperius, TribeType::Bardur],
        42,
        MatchConfig::new(Opponent::Human, 2),
    )
}

/// Two empty tiles in player 1's capital territory, turned to bare Field.
fn two_temple_sites(state: &mut GameState) -> (i32, i32) {
    let city = state.tribes[&1].cities[0].clone();
    let mut sites = city
        ._territory
        .iter()
        .copied()
        .filter(|&idx| idx != city.idx && !matches!(state.structures.get(&idx), Some(Some(_))));
    let (a, b) = (sites.next().unwrap(), sites.next().unwrap());
    for idx in [a, b] {
        state.resources.shift_remove(&idx);
        state.tiles.get_mut(&idx).unwrap().terrain_type = TerrainType::Field;
    }
    (a, b)
}

#[test]
fn undoing_a_second_temple_keeps_the_first_in_the_record() {
    let mut state = match_game().state;
    let (a, b) = two_temple_sites(&mut state);

    let first = create_structure(&mut state, a, StructureType::Temple, 1);
    drop(first); // committed
    let before = serde_json::to_value(&state).unwrap();

    let second = create_structure(&mut state, b, StructureType::Temple, 1);
    second(&mut state);

    assert!(
        state.tribes[&1]
            .built_unique_improvements
            .contains(&StructureType::Temple),
        "undo of the second temple removed the first temple's entry"
    );
    assert_eq!(serde_json::to_value(&state).unwrap(), before);
}

#[test]
fn undoing_the_only_temple_still_clears_the_record() {
    let mut state = match_game().state;
    let (a, _) = two_temple_sites(&mut state);
    let before = serde_json::to_value(&state).unwrap();

    let only = create_structure(&mut state, a, StructureType::Temple, 1);
    assert!(
        state.tribes[&1]
            .built_unique_improvements
            .contains(&StructureType::Temple)
    );
    only(&mut state);

    assert!(
        !state.tribes[&1]
            .built_unique_improvements
            .contains(&StructureType::Temple)
    );
    assert_eq!(serde_json::to_value(&state).unwrap(), before);
}

/// The same bug through the public search API: play one temple, simulate a
/// second, undo it, and the state must equal the state before the simulate.
#[test]
fn simulated_second_temple_undoes_exactly() {
    let mut game = match_game();
    let (a, b) = two_temple_sites(&mut game.state);
    {
        let tribe = game.state.tribes.get_mut(&1).unwrap();
        tribe.stars = 100;
        for tech_type in [TechnologyType::Riding, TechnologyType::FreeSpirit] {
            tribe.tech_vanilla.push(TechnologyState {
                tech_type,
                discovered: true,
                discovered_turn: 0,
            });
        }
    }

    let build = |target| Action::Build {
        target,
        structure: StructureType::Temple,
    };
    drop(game.play(&build(a)).expect("first temple is legal"));
    let before = serde_json::to_value(&game.state).unwrap();

    for rotation in [TurnRotation::SamePlayer, TurnRotation::NextPlayer] {
        let undo = game
            .simulate(&build(b), rotation)
            .expect("second temple is legal");
        undo(&mut game.state);
        assert_eq!(
            serde_json::to_value(&game.state).unwrap(),
            before,
            "{rotation:?}"
        );
    }
}
