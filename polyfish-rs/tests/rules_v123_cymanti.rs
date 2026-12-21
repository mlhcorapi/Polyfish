//! Rules v123, Cymanti (Polytopia-Bot plan 11 amendment 3, phase 6).
//!
//! Each rule is checked on one hand-made position together with a control on the other side of its condition.
//! polytopia-sim (`Kenzim/polytopia-sim` `a272e23`, rules data v28) is the special tribes' reference.

use polyfish::Action;
use polyfish::actions::city::claim_territory;
use polyfish::actions::structure::create_structure;
use polyfish::coords::Coords;
use polyfish::game::Game;
use polyfish::settings::get_unit_setting;
use polyfish::states::{CityState, EndOfTurnAction, GameState, TechnologyState, TileState, TribeState, UnitState};
use polyfish::types::{
    AbilityType, StructureType, TechnologyType, TerrainType, TileEffect, TribeType, UnitEffect, UnitType,
};

const SIZE: i32 = 7;

fn idx(x: i32, y: i32) -> i32 {
    y * SIZE + x
}

fn tech(t: TechnologyType) -> TechnologyState {
    TechnologyState {
        tech_type: t,
        discovered: true,
        discovered_turn: 0,
    }
}

/// A 7×7 board of explored fields at game version 123. Player 1 (Cymanti) has its capital at (1, 1) and player 2
/// (Bardur) at (5, 5), each a level 1 city on a Village with the 3×3 territory around it; both know Basic, and each
/// holds 100 stars; they have met. Row 3 is neutral.
fn board() -> GameState {
    let mut state = GameState::default();
    state.settings.size = SIZE;
    state.settings.version = polyfish::research::RULES_VERSION;
    state.settings._fow = true;
    state.settings.turn = 5;
    for i in 0..SIZE * SIZE {
        let mut tile = TileState::default();
        tile.coords = Coords::from_index(i, SIZE);
        tile.terrain_type = TerrainType::Field;
        tile.explorers.insert(1);
        tile.explorers.insert(2);
        state.tiles.insert(i, tile);
    }
    for (id, tribe_type, capital) in [
        (1, TribeType::Cymanti, idx(1, 1)),
        (2, TribeType::Bardur, idx(5, 5)),
    ] {
        let mut tribe = TribeState::default();
        tribe.id = id;
        tribe.tribe_type = tribe_type;
        tribe.stars = 100;
        tribe.tech_vanilla = vec![tech(TechnologyType::Basic)];
        tribe.starting_tile_coords = Coords::from_index(capital, SIZE);
        // The two have met, so no meeting stars come with the first action.
        tribe.known_players.insert(3 - id);
        state.tribes.insert(id, tribe);
        add_city(&mut state, id, capital);
    }
    state.settings.current_player_turn_id = 1;
    state
}

/// A level 1 capital of `owner` on a Village at `at`, with the 3×3 territory around it.
fn add_city(state: &mut GameState, owner: i32, at: i32) {
    let _ = create_structure(state, at, StructureType::Village, 1);
    state.tribes.get_mut(&owner).unwrap().cities.push(CityState {
        idx: at,
        owner,
        level: 1,
        production: 1,
        ..CityState::default()
    });
    state.tiles.get_mut(&at).unwrap().capital_of = owner;
    let (x, y) = (at % SIZE, at / SIZE);
    let area: Vec<i32> = (-1..=1)
        .flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
        .filter(|&(tx, ty)| (0..SIZE).contains(&tx) && (0..SIZE).contains(&ty))
        .map(|(tx, ty)| idx(tx, ty))
        .collect();
    let mover = state.settings.current_player_turn_id;
    state.settings.current_player_turn_id = owner;
    let _ = claim_territory(state, &area, at, true);
    state.settings.current_player_turn_id = mover;
}

/// A unit of `owner` at `at` with full health, its owner cached on the tile.
fn unit(state: &mut GameState, owner: i32, at: i32, kind: UnitType) -> &mut UnitState {
    state.tiles.get_mut(&at).unwrap()._unit_owner_id = Some(owner);
    let health = get_unit_setting(kind).health;
    let created_turn = state.settings.turn;
    let units = &mut state.tribes.get_mut(&owner).unwrap().units;
    units.push(UnitState {
        owner,
        unit_type: kind,
        health,
        created_turn,
        coords: Coords::from_index(at, SIZE),
        ..UnitState::default()
    });
    units.last_mut().unwrap()
}

/// A Centipede of player 1 at `head` with one Segment behind it at `tail`, linked as a chain.
fn centipede(state: &mut GameState, head: i32, tail: i32) {
    unit(state, 1, head, UnitType::Centipede);
    unit(state, 1, tail, UnitType::Segment);
    let units = &mut state.tribes.get_mut(&1).unwrap().units;
    let (h, t) = (units.len() - 2, units.len() - 1);
    units[h].child_unit_idx = Some(t);
    units[t].parent_unit_idx = Some(h);
}

fn unit_at(state: &GameState, at: i32) -> Option<&UnitState> {
    state.tribes.values().flat_map(|t| t.units.iter()).find(|u| u.coords.idx == at)
}

fn game(state: GameState) -> Game {
    let mut game = Game::new();
    game.state = state;
    game
}

fn steps_from(state: &GameState, from: i32) -> Vec<i32> {
    game(state.clone())
        .legal_actions()
        .into_iter()
        .filter_map(|a| match a {
            Action::Step { source, target } if source == from => Some(target),
            _ => None,
        })
        .collect()
}

fn offers(state: &GameState, from: i32) -> (bool, bool, bool) {
    let actions = game(state.clone()).legal_actions();
    let attack = actions.iter().any(|a| matches!(a, Action::Attack { source, .. } if *source == from));
    let disband = actions.iter().any(|a| {
        matches!(a, Action::Ability { source: Some(s), ability: AbilityType::Disband, .. } if *s == from)
    });
    let capture = actions.iter().any(|a| matches!(a, Action::Capture { source, .. } if *source == from));
    (attack, disband, capture)
}

fn attack(state: GameState, source: i32, target: i32) -> Game {
    let mut g = game(state);
    let action = Action::Attack { source, target };
    assert!(g.legal_actions().contains(&action), "{action:?} is offered");
    let _undo = g.play(&action).expect("the attack");
    g
}

/// A tail segment (a unit with a leader) neither attacks, disbands nor captures (polytopia-sim's `attack_options`,
/// disband and `can_capture` need a unit with no leader). A Segment behind a Centipede, on a village and beside an
/// enemy Warrior, is offered none of them; a Segment with no leader is offered all three.
#[test]
fn a_tail_segment_neither_attacks_disbands_nor_captures() {
    for linked in [true, false] {
        let mut state = board();
        state.tribes.get_mut(&1).unwrap().tech_vanilla.push(tech(TechnologyType::FreeSpirit));
        let _ = create_structure(&mut state, idx(2, 3), StructureType::Village, 0);
        if linked {
            centipede(&mut state, idx(3, 3), idx(2, 3));
        } else {
            unit(&mut state, 1, idx(2, 3), UnitType::Segment);
        }
        unit(&mut state, 2, idx(2, 4), UnitType::Warrior);
        assert_eq!(offers(&state, idx(2, 3)), (!linked, !linked, !linked), "linked {linked}");
    }
}

/// A follower steps into its leader's old tile only when the leader's new tile is no longer next to it, and it keeps
/// its attack flag (polytopia-sim's `followers_follow` marks it moved only). The head steps from (2, 3) to (3, 3),
/// two tiles from the Segment at (1, 3), which follows; a step to (2, 4) stays beside it, and the Segment stays.
#[test]
fn a_follower_follows_only_when_left_behind() {
    for (to, follows) in [(idx(3, 3), true), (idx(2, 4), false)] {
        let mut state = board();
        centipede(&mut state, idx(2, 3), idx(1, 3));
        let mut g = game(state);
        let _undo = g.play(&Action::Step {
            source: idx(2, 3),
            target: to,
        })
        .expect("the head's step");
        let tail = if follows { idx(2, 3) } else { idx(1, 3) };
        let segment = unit_at(&g.state, tail).expect("the segment");
        assert_eq!(segment.unit_type, UnitType::Segment);
        assert_eq!((segment.moved, segment.attacked), (follows, false), "to {to}");
    }
}

/// When a Centipede dies, its follower becomes the new head: a Centipede made this turn, with the dead head's moved
/// and attacked flags, and its owner's score follows the new type (polytopia-sim's `kill_unit` and `upgrade_unit`).
/// A Bardur Warrior kills a used-up Centipede on 1 health; the Segment made 3 turns ago becomes a fresh Centipede.
/// The control is a Centipede on full health, which survives and leaves its Segment alone.
#[test]
fn a_dead_heads_follower_becomes_a_new_head() {
    for health in [1.0, 20.0] {
        let mut state = board();
        let turn = state.settings.turn;
        centipede(&mut state, idx(3, 3), idx(2, 3));
        {
            let units = &mut state.tribes.get_mut(&1).unwrap().units;
            let n = units.len();
            units[n - 2].health = health;
            units[n - 2].moved = true;
            units[n - 2].attacked = true;
            units[n - 1].created_turn = turn - 3;
        }
        unit(&mut state, 2, idx(4, 3), UnitType::Warrior);
        state.settings.current_player_turn_id = 2;
        // Each player's score as Polyfish's own recompute has it, so the check below sees only this attack.
        for (id, score) in polyfish::score::score_drift(&state) {
            state.tribes.get_mut(&id).unwrap().score -= score;
        }
        let g = attack(state, idx(4, 3), idx(3, 3));
        let tail = unit_at(&g.state, idx(2, 3)).expect("the follower");
        if health > 1.0 {
            assert_eq!((tail.unit_type, tail.created_turn), (UnitType::Segment, turn - 3));
            continue;
        }
        assert_eq!(tail.unit_type, UnitType::Centipede);
        assert_eq!(tail.created_turn, turn, "made this turn");
        assert_eq!((tail.moved, tail.attacked), (true, true), "the dead head's flags");
        assert_eq!(tail.health, 20.0, "a full Segment becomes a full Centipede");
        assert_eq!(tail.parent_unit_idx, None);
        assert!(polyfish::score::score_drift(&g.state).is_empty(), "{:?}", polyfish::score::score_drift(&g.state));
    }
}

/// A Centipede that kills grows a Segment at the end of its chain, on the first free tile behind it, facing away
/// from its attack (polytopia-sim's `eat`). It kills a Warrior at (3, 3) from (2, 3), advances, and the new Segment,
/// with no home and used up, stands at (2, 3); against a Defender, which survives, nothing grows.
#[test]
fn a_centipede_that_kills_grows_a_segment() {
    for kind in [UnitType::Warrior, UnitType::Defender] {
        let mut state = board();
        unit(&mut state, 1, idx(2, 3), UnitType::Centipede);
        unit(&mut state, 2, idx(3, 3), kind);
        let g = attack(state, idx(2, 3), idx(3, 3));
        let units = &g.state.tribes[&1].units;
        let segments: Vec<&UnitState> = units.iter().filter(|u| u.unit_type == UnitType::Segment).collect();
        if kind == UnitType::Defender {
            assert_eq!(unit_at(&g.state, idx(3, 3)).map(|u| u.owner), Some(2), "the Defender survives");
            assert!(segments.is_empty(), "nothing grows without a kill");
            continue;
        }
        let head = units.iter().position(|u| u.unit_type == UnitType::Centipede).expect("the head");
        assert_eq!(units[head].coords.idx, idx(3, 3), "the head advances");
        assert_eq!(segments.len(), 1);
        let segment = segments[0];
        assert_eq!(segment.coords.idx, idx(2, 3));
        assert_eq!(segment.parent_unit_idx, Some(head));
        assert_eq!(segment.home_coords, None, "no home city");
        assert!(segment.moved && segment.attacked, "used up");
    }
}

/// A unit that steps onto a Fungi is poisoned, unless it is Cymanti or flies (polytopia-sim's `check_step_on_poison`).
/// A Bardur Warrior steps onto a Fungi at (3, 3) and is poisoned; a Cymanti Shaman stepping there is not.
#[test]
fn stepping_onto_a_fungi_poisons_other_tribes() {
    for (owner, from, kind, poisoned) in [
        (2, idx(4, 4), UnitType::Warrior, true),
        (1, idx(2, 2), UnitType::Shaman, false),
    ] {
        let mut state = board();
        let _ = create_structure(&mut state, idx(3, 3), StructureType::Fungi, 1);
        unit(&mut state, owner, from, kind);
        state.settings.current_player_turn_id = owner;
        let mut g = game(state);
        let _undo = g.play(&Action::Step {
            source: from,
            target: idx(3, 3),
        })
        .expect("the step");
        let stepped = unit_at(&g.state, idx(3, 3)).expect("the unit");
        assert_eq!(stepped.effects.contains(&UnitEffect::Poison), poisoned, "{kind:?}");
    }
}

/// A poisoned unit with movement loses one move, but keeps at least one (polytopia-sim: max(m, 2) − 1). A poisoned
/// Rider (2 moves) at (3, 3) reaches only its neighbours; a healthy one reaches two tiles away.
#[test]
fn poison_takes_a_move_away() {
    for poisoned in [true, false] {
        let mut state = board();
        let rider = unit(&mut state, 1, idx(3, 3), UnitType::Rider);
        if poisoned {
            rider.effects.insert(UnitEffect::Poison);
        }
        let steps = steps_from(&state, idx(3, 3));
        assert!(steps.contains(&idx(4, 3)), "{steps:?}");
        assert_eq!(steps.contains(&idx(5, 3)), !poisoned, "poisoned {poisoned}: {steps:?}");
    }
}

/// Swarm gives Swift, one more move, to each own neighbour that is not Boosted, not Swift and not a tail segment, and
/// is offered only when there is one (polytopia-sim's `boost_options`). A Shaman at (3, 3) with a Warrior at (4, 3):
/// after Swarm the Warrior is Swift and reaches (6, 3); a Shaman alone is not offered Swarm.
#[test]
fn swarm_makes_neighbours_swift() {
    for neighbour in [true, false] {
        let mut state = board();
        unit(&mut state, 1, idx(3, 3), UnitType::Shaman);
        if neighbour {
            unit(&mut state, 1, idx(4, 3), UnitType::Warrior);
        }
        let swarm = Action::Ability {
            source: Some(idx(3, 3)),
            target: None,
            ability: AbilityType::Swarm,
        };
        let mut g = game(state);
        let offered = g.legal_actions().contains(&swarm);
        assert_eq!(offered, neighbour, "neighbour {neighbour}");
        if !offered {
            continue;
        }
        assert!(!steps_from(&g.state, idx(4, 3)).contains(&idx(6, 3)), "one move before");
        let _undo = g.play(&swarm).expect("swarm");
        assert!(unit_at(&g.state, idx(4, 3)).unwrap().effects.contains(&UnitEffect::Swift));
        assert!(steps_from(&g.state, idx(4, 3)).contains(&idx(6, 3)), "two moves after");
    }
}

/// At the end of its owner's turn a Mycelium heals each own unit beside it by 4 (polytopia-sim's
/// `end_of_turn_heals`), even one that moved. A Warrior on 5 health that has moved, beside a Mycelium at (2, 2), ends
/// the turn on 9; without the Mycelium it stays on 5.
#[test]
fn a_mycelium_heals_its_neighbours() {
    for mycelium in [true, false] {
        let mut state = board();
        if mycelium {
            let _ = create_structure(&mut state, idx(2, 2), StructureType::Mycelium, 1);
        }
        let warrior = unit(&mut state, 1, idx(2, 1), UnitType::Warrior);
        warrior.health = 5.0;
        warrior.moved = true;
        let mut g = game(state);
        let _undo = g.play(&Action::EndTurn).expect("end turn");
        let health = unit_at(&g.state, idx(2, 1)).unwrap().health;
        assert_eq!(health, if mycelium { 9.0 } else { 5.0 }, "mycelium {mycelium}");
    }
}

/// A Shaman's attack draws no hit back and converts the target that survives it (polytopia-sim's
/// `can_defender_retaliate` and `convert_by_attack`). A Shaman takes 2 from a Bardur Warrior, which joins player 1 on 8
/// health; a Cymanti Warrior making the same attack is hit back and the target stays Bardur.
#[test]
fn a_shamans_attack_converts() {
    for kind in [UnitType::Shaman, UnitType::Warrior] {
        let mut state = board();
        unit(&mut state, 1, idx(3, 3), kind);
        unit(&mut state, 2, idx(4, 3), UnitType::Warrior);
        let g = attack(state, idx(3, 3), idx(4, 3));
        let attacker = unit_at(&g.state, idx(3, 3)).expect("the attacker");
        let target = unit_at(&g.state, idx(4, 3)).expect("the target survives");
        if kind == UnitType::Shaman {
            assert_eq!(attacker.health, 10.0, "no hit back");
            assert_eq!((target.owner, target.health), (1, 8.0), "converted");
        } else {
            assert!(attacker.health < 10.0, "hit back");
            assert_eq!(target.owner, 2);
        }
    }
}

/// A Poison defender poisons its attacker only through a hit back that the attacker survives (polytopia-sim's
/// retaliation); before, any attack from next to it poisoned. A Warrior hit back by a Kiton is poisoned; a Warrior
/// that kills a Kiton on 1 health is not.
#[test]
fn a_poison_defender_poisons_through_its_hit_back() {
    for health in [15.0, 1.0] {
        let mut state = board();
        unit(&mut state, 1, idx(3, 3), UnitType::Warrior);
        unit(&mut state, 2, idx(4, 3), UnitType::Kiton).health = health;
        let g = attack(state, idx(3, 3), idx(4, 3));
        let attacker = g.state.tribes[&1].units.iter().find(|u| u.unit_type == UnitType::Warrior).unwrap();
        assert_eq!(attacker.effects.contains(&UnitEffect::Poison), health > 1.0, "Kiton on {health}");
    }
}

/// The unit hit by an attack loses Boosted, Swift and Bubble (polytopia-sim's `perform_attack`). A Swift and Boosted
/// Cymanti Warrior hit by a Bardur Archer loses both; an own Warrior beside it that is not hit keeps them.
#[test]
fn a_hit_clears_swift_and_boost() {
    let mut state = board();
    for at in [idx(3, 3), idx(2, 3)] {
        let warrior = unit(&mut state, 1, at, UnitType::Warrior);
        warrior.effects.insert(UnitEffect::Swift);
        warrior.effects.insert(UnitEffect::Boosted);
    }
    unit(&mut state, 2, idx(5, 3), UnitType::Archer);
    state.settings.current_player_turn_id = 2;
    let g = attack(state, idx(5, 3), idx(3, 3));
    let hit = unit_at(&g.state, idx(3, 3)).expect("the target survives");
    assert!(!hit.effects.contains(&UnitEffect::Swift) && !hit.effects.contains(&UnitEffect::Boosted));
    let spared = unit_at(&g.state, idx(2, 3)).unwrap();
    assert!(spared.effects.contains(&UnitEffect::Swift) && spared.effects.contains(&UnitEffect::Boosted));
}

/// A Creep unit stops in an enemy's zone of control (polytopia-sim lets only Sneak, Hide and invisible units pass).
/// A Centipede (2 moves, Creep) at (1, 3) reaches (3, 5) only through (2, 4), beside an enemy Warrior at (3, 4);
/// without the Warrior it reaches (3, 5).
#[test]
fn creep_units_stop_in_a_zone_of_control() {
    for enemy in [true, false] {
        let mut state = board();
        unit(&mut state, 1, idx(1, 3), UnitType::Centipede);
        if enemy {
            unit(&mut state, 2, idx(3, 4), UnitType::Warrior);
        }
        let steps = steps_from(&state, idx(1, 3));
        assert!(steps.contains(&idx(2, 4)), "{steps:?}");
        assert_eq!(steps.contains(&idx(3, 5)), !enemy, "enemy {enemy}: {steps:?}");
    }
}

/// A Poison attacker poisons only a target that survives the hit, so a unit it kills unpoisoned leaves no spores
/// (polytopia-sim's `perform_attack` poisons after the survival check). A Phychi kills a Warrior on 1 health and the
/// tile stays bare; a Warrior on full health survives and is poisoned.
#[test]
fn a_poison_attacker_poisons_survivors_only() {
    for health in [1.0, 10.0] {
        let mut state = board();
        unit(&mut state, 1, idx(3, 3), UnitType::Phychi);
        unit(&mut state, 2, idx(4, 3), UnitType::Warrior).health = health;
        let g = attack(state, idx(3, 3), idx(4, 3));
        let target = g.state.tribes[&2].units.iter().find(|u| u.unit_type == UnitType::Warrior);
        if health > 1.0 {
            assert!(target.expect("the survivor").effects.contains(&UnitEffect::Poison));
        } else {
            assert!(target.is_none(), "killed");
            assert!(g.state.resources.get(&idx(4, 3)).and_then(|r| r.as_ref()).is_none(), "no spores");
        }
    }
}

/// A Living Island leaves Algae, with no fruit, on every water tile of its way, the one it leaves included
/// (polytopia-sim's `algae_trail`); before, only on the tile it reached. On a row of water it moves from (1, 3) to
/// (3, 3) and all three tiles get Algae; a Raychi making the same move leaves none.
#[test]
fn a_living_island_leaves_an_algae_trail() {
    for kind in [UnitType::LivingIsland, UnitType::Raychi] {
        let mut state = board();
        for x in 0..SIZE {
            state.tiles.get_mut(&idx(x, 3)).unwrap().terrain_type = TerrainType::Water;
        }
        unit(&mut state, 1, idx(1, 3), kind);
        let mut g = game(state);
        let _undo = g
            .play(&Action::Step {
                source: idx(1, 3),
                target: idx(3, 3),
            })
            .expect("the move");
        for x in 1..=3 {
            let at = idx(x, 3);
            let algae = g.state.tiles[&at].effects.contains(&polyfish::types::TileEffect::Algae);
            assert_eq!(algae, kind == UnitType::LivingIsland, "{kind:?} at ({x}, 3)");
            assert!(g.state.resources.get(&at).and_then(|r| r.as_ref()).is_none(), "no fruit");
        }
    }
}

/// A capture spends the capturer's tail with it (polytopia-sim's `make_exhausted`). A Centipede on a village captures
/// it; its Segment is marked moved and attacked. Before, only the head was spent.
#[test]
fn a_capture_spends_the_capturers_tail() {
    let mut state = board();
    let _ = create_structure(&mut state, idx(2, 3), StructureType::Village, 0);
    centipede(&mut state, idx(2, 3), idx(1, 3));
    let capture = game(state.clone())
        .legal_actions()
        .into_iter()
        .find(|a| matches!(a, Action::Capture { source, .. } if *source == idx(2, 3)))
        .expect("the capture is offered");
    let mut g = game(state);
    let _undo = g.play(&capture).expect("the capture");
    let segment = unit_at(&g.state, idx(1, 3)).expect("the segment");
    assert_eq!((segment.moved, segment.attacked), (true, true));
}

/// A water-bound unit enters any tile with Algae, Ice included (polytopia-sim's wetland is a Flooded or Algae effect,
/// whatever the terrain; found by the registered special set). A Raychi on water at (0, 3) reaches the Ice at (1, 3)
/// with Algae on it; without the Algae it does not.
#[test]
fn a_water_unit_enters_ice_with_algae() {
    for algae in [true, false] {
        let mut state = board();
        state.tiles.get_mut(&idx(0, 3)).unwrap().terrain_type = TerrainType::Water;
        let ice = state.tiles.get_mut(&idx(1, 3)).unwrap();
        ice.terrain_type = TerrainType::Ice;
        if algae {
            ice.effects.insert(TileEffect::Algae);
        }
        unit(&mut state, 1, idx(0, 3), UnitType::Raychi);
        let steps = steps_from(&state, idx(0, 3));
        assert_eq!(steps.contains(&idx(1, 3)), algae, "algae {algae}: {steps:?}");
    }
}

/// A Creep unit's path goes round an enemy's zone of control too (polytopia-sim's movement cost checks the zone before
/// Creep; found by the registered special set, where the path decided what a Centipede explored). A Centipede at (1, 4)
/// going to (2, 2) passes (2, 3) with no enemy about, and (1, 3) with an enemy Warrior at (3, 3) beside (2, 3).
#[test]
fn a_creep_units_path_goes_round_a_zone_of_control() {
    for enemy in [true, false] {
        let mut state = board();
        unit(&mut state, 1, idx(1, 4), UnitType::Centipede);
        if enemy {
            unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
        }
        let centipede = unit_at(&state, idx(1, 4)).unwrap().clone();
        let path = polyfish::moves::compute_shortest_path(&state, &centipede, idx(2, 2));
        let via = if enemy { idx(1, 3) } else { idx(2, 3) };
        assert_eq!(path, Some(vec![via, idx(2, 2)]), "enemy {enemy}");
    }
}

/// A structure decomposed at the end of the turn re-levels its neighbours, as a Destroy does (polytopia-sim's
/// `do_destroy` ends with the surrounding-area check; found by the registered special set). A Clathrus at (1, 0) beside
/// one Fungi at (0, 0) is at level 1 and drops to 0 when that Fungi decomposes at the end of Cymanti's turn; when a Fungi
/// at (2, 2), not beside it, decomposes instead, it stays at 1.
#[test]
fn a_clathrus_drops_when_its_fungi_decomposes() {
    for beside in [true, false] {
        let mut state = board();
        let _ = create_structure(&mut state, idx(0, 0), StructureType::Fungi, 1);
        let _ = create_structure(&mut state, idx(2, 2), StructureType::Fungi, 1);
        let _ = create_structure(&mut state, idx(1, 0), StructureType::Clathrus, 1);
        let gone = if beside { idx(0, 0) } else { idx(2, 2) };
        state._end_of_turn_queue.push(EndOfTurnAction::Decompose {
            tile_index: gone,
            owner_id: 1,
        });
        let mut g = game(state);
        let _undo = g.play(&Action::EndTurn).expect("the end of the turn");
        assert!(g.state.structures.get(&gone).cloned().flatten().is_none(), "the Fungi is gone");
        let level = g.state.structures[&idx(1, 0)].as_ref().unwrap().level;
        assert_eq!(level, if beside { 0 } else { 1 }, "beside {beside}");
    }
}

/// A Poison attacker's splash only poisons the units round its target, with no damage (polytopia-sim's attack: a
/// splash attacker with Poison runs `poison_unit_action` on each neighbour; found by the registered special set). An
/// Exida at (1, 3) hits a Warrior at (3, 3), and the Warrior beside it at (4, 3) keeps its 10 health and is poisoned;
/// a Fire Dragon's splash in its place hurts that Warrior and does not poison it.
#[test]
fn an_exidas_splash_only_poisons() {
    for (kind, from) in [(UnitType::Exida, idx(1, 3)), (UnitType::FireDragon, idx(2, 3))] {
        let mut state = board();
        unit(&mut state, 1, from, kind);
        unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
        unit(&mut state, 2, idx(4, 3), UnitType::Warrior);
        let g = attack(state, from, idx(3, 3));
        let beside = unit_at(&g.state, idx(4, 3)).unwrap();
        let exida = kind == UnitType::Exida;
        assert_eq!(beside.health == 10.0, exida, "{kind:?}: health {}", beside.health);
        assert_eq!(beside.effects.contains(&UnitEffect::Poison), exida, "{kind:?}");
    }
}
