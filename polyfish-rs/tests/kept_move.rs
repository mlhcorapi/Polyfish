// Added in the mlhcorapi/Polyfish fork, 2026-12-22 (Polytopia-Bot plan 13, S17): one action's legality and move without
// the legal list.
//! `Game::kept_move` answers for one action what the whole list says: for every action of the list, and for actions
//! that are not in it (stale ones from earlier states of the same game, and the list's own with a tile, unit, building,
//! technology or reward changed). Simulating it gives the child, stamp included, that the list's move gives.

use polyfish::research::{self, MatchConfig, Opponent};
use polyfish::types::MapType;
use polyfish::{Action, ActionError, Game, MapSize, TribeType, TurnRotation};
use std::collections::{BTreeMap, HashSet};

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

/// The step that ends nearest to another player's unit or city.
fn closest_step(game: &Game, actions: &[Action]) -> Option<Action> {
    let (state, mover) = (&game.state, game.current_player_id());
    let size = state.settings.size;
    let targets: Vec<i32> = state
        .tribes
        .iter()
        .filter(|(id, _)| **id != mover)
        .flat_map(|(_, t)| t.units.iter().map(|u| u.coords.idx).chain(t.cities.iter().map(|c| c.idx)))
        .collect();
    let distance = |i: i32| {
        targets.iter().map(|t| (i % size - t % size).abs().max((i / size - t / size).abs())).min().unwrap_or(0)
    };
    let steps = actions.iter().filter_map(|a| match a {
        Action::Step { source, target } if distance(*target) < distance(*source) => Some((distance(*target), a)),
        _ => None,
    });
    steps.min_by_key(|(d, _)| *d).map(|(_, a)| a.clone())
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
    let mut all = Tally::default();
    // Four threads, twelve games each.
    std::thread::scope(|scope| {
        let parts: Vec<_> = (0..4).map(|part| scope.spawn(move || compare_games((part..48).step_by(4)))).collect();
        for part in parts {
            let t = part.join().unwrap();
            for (into, from) in [(&mut all.legal, t.legal), (&mut all.illegal, t.illegal)] {
                for (k, n) in from {
                    *into.entry(k).or_default() += n;
                }
            }
            all.waiting += t.waiting;
            all.offers += t.offers;
        }
    });
    let Tally { legal, illegal, waiting, offers } = all;
    eprintln!("legal {legal:?}\nillegal {illegal:?}\nstates without End Turn {waiting}, peace offers {offers}");
    for k in ["step", "attack", "capture", "build", "research", "summon", "ability", "reward", "harvest", "end turn"] {
        assert!(legal.get(k).is_some_and(|&n| n > 50), "too few legal {k} actions: {legal:?}");
        assert!(illegal.get(k).is_some_and(|&n| n > 50), "too few illegal {k} actions: {illegal:?}");
    }
    assert!(waiting > 100, "only {waiting} states without End Turn");
    assert!(offers > 20, "only {offers} waiting peace offers");
}

/// What a comparison met: legal and illegal actions by kind, states without End Turn, waiting peace offers.
#[derive(Default)]
struct Tally {
    legal: BTreeMap<&'static str, usize>,
    illegal: BTreeMap<&'static str, usize>,
    waiting: usize,
    offers: usize,
}

fn compare_games(games: impl Iterator<Item = usize>) -> Tally {
    let Tally { mut legal, mut illegal, mut waiting, mut offers } = Tally::default();
    for g in games {
        let mut game = game(g);
        // A third of the games have peace offers, whose answers come before every other action.
        if g % 3 == 0 {
            game.state.settings.peace_offers = true;
            game.restamp();
        }
        let mut rng = Rng(0x9E6C_63D0_876A_3F6B ^ (g as u64 + 1));
        let mut seen: Vec<Action> = Vec::new();
        for ply in 0..140 {
            // In those games an offer waits now and then, as if the other player had just made it.
            if g % 3 == 0 && ply % 12 == 11 {
                let mover = game.current_player_id();
                let other = *game.state.tribes.keys().find(|id| **id != mover).unwrap();
                let relations = &mut game.state.tribes.get_mut(&mover).unwrap().relations;
                if let Some(relation) = relations.get_mut(&other) {
                    relation.has_offered_peace = true;
                    offers += 1;
                }
                game.restamp();
            }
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
            // The child, twice (twice from one answer), against the list's move and a fresh simulation.
            for _ in 0..3 {
                let index = rng.below(actions.len());
                let action = &actions[index];
                if *action == Action::Resign {
                    continue;
                }
                let rotation = if rng.below(2) == 0 { TurnRotation::SamePlayer } else { TurnRotation::NextPlayer };
                let alone = game.kept_move(action);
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
            // Walk on: End Turn one time in eight, else an attack or a capture if there is one, else mostly a step
            // towards the other player's nearest unit or city, so that the armies meet.
            let pick = |of: &dyn Fn(&Action) -> bool| actions.iter().find(|a| of(a)).cloned();
            let fight = pick(&|a| matches!(a, Action::Attack { .. } | Action::Capture { .. }));
            let step = match (rng.below(8), fight) {
                (0, _) if actions.contains(&Action::EndTurn) => Action::EndTurn,
                (1..=5, Some(fight)) => fight,
                (1..=5, None) => closest_step(&game, &actions).unwrap_or_else(|| actions[rng.below(actions.len())].clone()),
                _ => actions[rng.below(actions.len())].clone(),
            };
            if step != Action::Resign {
                let _ = game.play(&step);
            }
        }
    }
    Tally { legal, illegal, waiting, offers }
}

/// No list holds an action twice (the stamp of a child names its move by its action).
#[test]
fn an_action_names_one_move() {
    for g in 0..32 {
        let mut game = game(100 + g);
        let mut rng = Rng(0x1234_5678_9ABC_DEF1 ^ (g as u64 + 1));
        for _ply in 0..140 {
            let kept = game.kept_decision();
            let mut seen = HashSet::new();
            for m in kept.moves() {
                assert!(seen.insert(Action::from_move(m.as_ref()).unwrap()), "game {g}: {m:?} is listed twice");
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
}
