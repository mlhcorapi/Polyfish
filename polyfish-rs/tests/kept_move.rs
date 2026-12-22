// Added in the mlhcorapi/Polyfish fork, 2026-12-22 (Polytopia-Bot plan 13, S17): one action's legality and move without
// the legal list.
//! `Game::kept_move` answers for one action what the whole list says: for every action of the list, and for actions
//! that are not in it (stale ones from earlier states of the same game, and the list's own with a tile, unit, building,
//! technology or reward changed). Simulating it gives the child, stamp included, that the list's move gives.

use polyfish::research::{self, MatchConfig, Opponent};
use polyfish::types::MapType;
use polyfish::{Action, ActionError, Game, MapSize, TribeType, TurnRotation};
use std::collections::HashSet;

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
        953_001 + i as i64,
        MatchConfig::new(Opponent::Human, 2),
    )
}

fn json(game: &Game) -> serde_json::Value {
    serde_json::to_value(&game.state).unwrap()
}

/// Actions near `action` that may or may not be legal.
fn variants(action: &Action, other: &Action, rng: &mut Rng) -> Vec<Action> {
    let shift = |i: i32, rng: &mut Rng| i + [-12, -11, -10, -1, 1, 10, 11, 12][rng.below(8)];
    let mut out = Vec::new();
    match (action, other) {
        (Action::Step { source, target }, _) => {
            out.push(Action::Step { source: *source, target: shift(*target, rng) });
            out.push(Action::Step { source: shift(*source, rng), target: *target });
            out.push(Action::Attack { source: *source, target: *target });
            out.push(Action::Capture { source: *source, reward: None, revealed_tiles: None, technology: None });
        }
        (Action::Attack { source, target }, _) => {
            out.push(Action::Attack { source: *source, target: shift(*target, rng) });
            out.push(Action::Step { source: *source, target: *target });
        }
        (Action::Build { target, .. }, Action::Build { structure, .. }) => {
            out.push(Action::Build { target: *target, structure: *structure });
            out.push(Action::Harvest { target: *target });
        }
        (Action::Build { target, structure }, _) => {
            out.push(Action::Build { target: shift(*target, rng), structure: *structure });
        }
        (Action::Summon { target, unit }, _) => {
            out.push(Action::Upgrade { source: *target, unit: *unit });
            out.push(Action::Summon { target: shift(*target, rng), unit: *unit });
        }
        (Action::Upgrade { source, unit }, _) => out.push(Action::Summon { target: *source, unit: *unit }),
        (Action::Ability { source, target, .. }, Action::Ability { ability, .. }) => {
            out.push(Action::Ability { source: *source, target: *target, ability: *ability });
        }
        (Action::Ability { source, target, ability }, _) => {
            out.push(Action::Ability { source: *target, target: *source, ability: *ability });
        }
        (Action::Harvest { target }, _) => out.push(Action::Harvest { target: shift(*target, rng) }),
        (Action::Reward { target, reward, .. }, _) => {
            out.push(Action::Reward { target: shift(*target, rng), reward: *reward, revealed_tiles: None });
            out.push(Action::Reward { target: *target, reward: *reward, revealed_tiles: Some(vec![1]) });
        }
        _ => {}
    }
    out
}

fn kind(action: &Action) -> &'static str {
    match action {
        Action::Step { .. } => "step",
        Action::Attack { .. } => "attack",
        Action::Capture { .. } => "capture",
        Action::Build { .. } => "build",
        Action::Research { .. } => "research",
        Action::Summon { .. } => "summon",
        Action::Upgrade { .. } => "upgrade",
        Action::Ability { .. } => "ability",
        Action::Reward { .. } => "reward",
        Action::Harvest { .. } => "harvest",
        Action::EndTurn => "end turn",
        Action::Resign => "resign",
    }
}

#[test]
fn one_action_alone_is_what_the_list_says() {
    let mut legal = std::collections::BTreeMap::<&str, usize>::new();
    let mut illegal = std::collections::BTreeMap::<&str, usize>::new();
    let (mut ambiguous, mut waiting) = (0usize, 0usize);
    for g in 0..48 {
        let mut game = game(g);
        // A third of the games have peace offers, whose answers come before every other action.
        if g % 3 == 0 {
            game.state.settings.peace_offers = true;
            game.restamp();
        }
        let mut rng = Rng(0x9E6C_63D0_876A_3F6B ^ (g as u64 + 1));
        let mut seen: Vec<Action> = Vec::new();
        for _ply in 0..140 {
            let kept = game.kept_decision();
            let actions: Vec<Action> =
                kept.moves().iter().map(|m| Action::from_move(m.as_ref()).unwrap()).collect();
            if actions.is_empty() {
                break;
            }
            waiting += usize::from(!actions.contains(&Action::EndTurn));
            let listed: HashSet<&Action> = actions.iter().collect();
            for action in &listed {
                assert!(game.kept_move(action).is_legal(), "game {g}: {action:?} is in the list");
                *legal.entry(kind(action)).or_default() += 1;
            }
            // Actions from earlier states, and changed ones.
            let mut others: Vec<Action> = (0..12.min(seen.len())).map(|_| seen[rng.below(seen.len())].clone()).collect();
            for _ in 0..12 {
                let (a, b) = (&actions[rng.below(actions.len())], &actions[rng.below(actions.len())]);
                others.extend(variants(a, b, &mut rng));
            }
            others.extend([Action::EndTurn, Action::Resign]);
            for action in &others {
                let alone = game.kept_move(action);
                assert_eq!(alone.is_legal(), listed.contains(action), "game {g}: {action:?}");
                if !alone.is_legal() {
                    *illegal.entry(kind(action)).or_default() += 1;
                    let mut child = game.clone();
                    let refused = child.simulate_kept_move(&alone, TurnRotation::SamePlayer).err();
                    assert_eq!(refused, Some(ActionError::IllegalAction));
                }
            }
            // The child, twice (the second reads the memo), against the list's move and a fresh simulation.
            for _ in 0..3 {
                let index = rng.below(actions.len());
                let action = &actions[index];
                if *action == Action::Resign {
                    continue;
                }
                let rotation = if rng.below(2) == 0 { TurnRotation::SamePlayer } else { TurnRotation::NextPlayer };
                let alone = game.kept_move(action);
                if actions.iter().filter(|a| *a == action).count() > 1 {
                    let refused = game.clone().simulate_kept_move(&alone, rotation).err();
                    assert_eq!(refused, Some(ActionError::AmbiguousAction));
                    ambiguous += 1;
                    continue;
                }
                let mut listed_child = game.clone();
                listed_child.simulate_kept(&kept, index, rotation).unwrap();
                let mut fresh = game.clone();
                fresh.simulate(action, rotation).unwrap();
                assert_eq!(listed_child.stamp(), fresh.stamp());
                for time in ["first", "second"] {
                    let mut child = game.clone();
                    child.simulate_kept_move(&alone, rotation).unwrap();
                    assert_eq!(json(&child), json(&fresh), "game {g}: {action:?} alone, the {time} time");
                    assert_eq!(child.stamp(), fresh.stamp(), "game {g}: {action:?} names its child as the list does");
                    // It belongs to this state only.
                    let refused = child.simulate_kept_move(&alone, rotation).err();
                    assert_eq!(refused, Some(ActionError::StaleDecision));
                }
            }
            seen.extend(actions.iter().filter(|_| rng.below(4) == 0).cloned());
            // Walk on: a random move, End Turn one time in six.
            let step = if rng.below(6) == 0 && actions.contains(&Action::EndTurn) {
                Action::EndTurn
            } else {
                actions[rng.below(actions.len())].clone()
            };
            if step != Action::Resign {
                let _ = game.play(&step);
            }
        }
    }
    eprintln!("legal {legal:?}\nillegal {illegal:?}\nambiguous {ambiguous}, states without End Turn {waiting}");
    for k in ["step", "attack", "capture", "build", "research", "summon", "ability", "reward", "harvest", "end turn"] {
        assert!(legal.get(k).is_some_and(|&n| n > 20), "too few legal {k} actions: {legal:?}");
        assert!(illegal.get(k).is_some_and(|&n| n > 5), "too few illegal {k} actions: {illegal:?}");
    }
    assert!(waiting > 100, "only {waiting} states without End Turn");
}

/// Two moves with one action are the same move (the stamp of a child names its move by action).
#[test]
fn moves_with_one_action_are_the_same_move() {
    let mut twice = 0usize;
    for g in 0..32 {
        let mut game = game(100 + g);
        let mut rng = Rng(0x1234_5678_9ABC_DEF1 ^ (g as u64 + 1));
        for _ply in 0..140 {
            let kept = game.kept_decision();
            let mut by_action = std::collections::HashMap::<Action, String>::new();
            for m in kept.moves() {
                let text = format!("{m:?}");
                if let Some(first) = by_action.insert(Action::from_move(m.as_ref()).unwrap(), text.clone()) {
                    assert_eq!(first, text, "game {g}");
                    twice += 1;
                }
            }
            if kept.moves().is_empty() {
                break;
            }
            let action = Action::from_move(kept.moves()[rng.below(kept.moves().len())].as_ref()).unwrap();
            if action != Action::Resign {
                let _ = game.play(&action);
            }
        }
    }
    eprintln!("actions listed twice: {twice}");
}
