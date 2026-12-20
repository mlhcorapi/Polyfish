//! Rules v123, third slice (Polytopia-Bot plan 11, phase 3): units and movement.
//!
//! Each rule is checked on one hand-made position together with a control: the same position on the other side of the
//! rule's condition, so a test fails if the rule is applied everywhere as well as when it is applied nowhere.
//! T3's engine (game version 123) is the reference; the row ids are plan 11's.

use polyfish::Action;
use polyfish::actions::city::claim_territory;
use polyfish::actions::structure::create_structure;
use polyfish::actions::units::{calculate_combat, disband_unit};
use polyfish::coords::Coords;
use polyfish::game::Game;
use polyfish::moves::compute_shortest_path;
use polyfish::settings::get_unit_setting;
use polyfish::states::{
    CityState, DiplomacyRelationState, GameState, TechnologyState, TileState, TribeState, UnitState,
};
use polyfish::types::{
    AbilityType, SkillType, StructureType, TechnologyType, TerrainType, TribeType, UnitEffect,
    UnitType,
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

/// A 7×7 board of explored fields. Player 1 (Imperius) has its capital at (1, 1) and player 2 (Bardur) at (5, 5),
/// each a level 1 city on a Village with the 3×3 territory around it; both know only Basic and hold 100 stars. Row 3
/// is neutral.
fn board() -> GameState {
    let mut state = GameState::default();
    state.settings.size = SIZE;
    state.settings.version = 115;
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
        (1, TribeType::Imperius, idx(1, 1)),
        (2, TribeType::Bardur, idx(5, 5)),
    ] {
        let mut tribe = TribeState::default();
        tribe.id = id;
        tribe.tribe_type = tribe_type;
        tribe.stars = 100;
        tribe.tech_vanilla = vec![tech(TechnologyType::Basic)];
        tribe.starting_tile_coords = Coords::from_index(capital, SIZE);
        state.tribes.insert(id, tribe);
        add_city(&mut state, id, capital, true);
    }
    state.settings.current_player_turn_id = 1;
    state
}

/// A level 1 city of `owner` on a Village at `at`, with the 3×3 territory around it.
fn add_city(state: &mut GameState, owner: i32, at: i32, capital: bool) {
    let _ = create_structure(state, at, StructureType::Village, 1);
    state
        .tribes
        .get_mut(&owner)
        .unwrap()
        .cities
        .push(CityState {
            idx: at,
            owner,
            level: 1,
            production: 1,
            ..CityState::default()
        });
    if capital {
        state.tiles.get_mut(&at).unwrap().capital_of = owner;
    }
    let (x, y) = (at % SIZE, at / SIZE);
    let mut area = Vec::new();
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (tx, ty) = (x + dx, y + dy);
            if (0..SIZE).contains(&tx) && (0..SIZE).contains(&ty) {
                area.push(idx(tx, ty));
            }
        }
    }
    let mover = state.settings.current_player_turn_id;
    state.settings.current_player_turn_id = owner;
    let _ = claim_territory(state, &area, at, true);
    state.settings.current_player_turn_id = mover;
}

fn give(state: &mut GameState, player: i32, techs: &[TechnologyType]) {
    let tribe = state.tribes.get_mut(&player).unwrap();
    for &t in techs {
        tribe.tech_vanilla.push(tech(t));
    }
}

/// A unit of `owner` at `at` with full health (unless changed after), its owner cached on the tile.
fn unit(state: &mut GameState, owner: i32, at: i32, kind: UnitType) -> &mut UnitState {
    state.tiles.get_mut(&at).unwrap()._unit_owner_id = Some(owner);
    let health = get_unit_setting(kind).health;
    let units = &mut state.tribes.get_mut(&owner).unwrap().units;
    units.push(UnitState {
        owner,
        unit_type: kind,
        health,
        coords: Coords::from_index(at, SIZE),
        ..UnitState::default()
    });
    units.last_mut().unwrap()
}

fn unit_at(state: &GameState, at: i32) -> Option<&UnitState> {
    state
        .tribes
        .values()
        .flat_map(|t| t.units.iter())
        .find(|u| u.coords.idx == at)
}

fn water(state: &mut GameState, tiles: &[i32]) {
    for t in tiles {
        state.tiles.get_mut(t).unwrap().terrain_type = TerrainType::Water;
    }
}

/// Every tile off row 3 becomes water, except the two capitals: a corridor (0, 3) to (6, 3).
fn corridor(state: &mut GameState) {
    let others: Vec<i32> = (0..SIZE * SIZE)
        .filter(|&i| i / SIZE != 3 && i != idx(1, 1) && i != idx(5, 5))
        .collect();
    water(state, &others);
}

fn peace(state: &mut GameState) {
    for (a, b) in [(1, 2), (2, 1)] {
        state.tribes.get_mut(&a).unwrap().relations.insert(
            b,
            DiplomacyRelationState {
                state: 1,
                ..DiplomacyRelationState::default()
            },
        );
    }
}

fn game(state: GameState) -> Game {
    let mut game = Game::new();
    game.state = state;
    game
}

fn offers(state: &GameState, action: &Action) -> bool {
    game(state.clone()).legal_actions().contains(action)
}

fn step(from: i32, to: i32) -> Action {
    Action::Step {
        source: from,
        target: to,
    }
}

fn attack(from: i32, to: i32) -> Action {
    Action::Attack {
        source: from,
        target: to,
    }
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

/// U1: a Cloak (and a Dinghy) is Stiff: it does not hit back. A Warrior does.
#[test]
fn u1_cloaks_do_not_hit_back() {
    for (defender, survives) in [(UnitType::Cloak, true), (UnitType::Warrior, false)] {
        let mut state = board();
        unit(&mut state, 1, idx(2, 3), UnitType::Warrior).health = 1.0;
        unit(&mut state, 2, idx(3, 3), defender);
        let mut game = game(state);
        let _undo = game.play(&attack(idx(2, 3), idx(3, 3))).unwrap();
        assert_eq!(
            unit_at(&game.state, idx(2, 3)).is_some(),
            survives,
            "{defender:?}"
        );
    }
    assert!(
        get_unit_setting(UnitType::Dinghy)
            .skills
            .contains(&SkillType::Stiff)
    );
}

/// U2: a defender hits back only if its owner has explored the attacker's tile.
#[test]
fn u2_hit_back_needs_the_attackers_tile_explored() {
    for (explored, health) in [(true, 8.0), (false, 10.0)] {
        let mut state = board();
        unit(&mut state, 1, idx(1, 3), UnitType::Archer);
        unit(&mut state, 2, idx(3, 3), UnitType::Archer);
        if !explored {
            state
                .tiles
                .get_mut(&idx(1, 3))
                .unwrap()
                .explorers
                .remove(&2);
        }
        let mut game = game(state);
        let _undo = game.play(&attack(idx(1, 3), idx(3, 3))).unwrap();
        assert_eq!(
            unit_at(&game.state, idx(1, 3)).unwrap().health,
            health,
            "explored {explored}"
        );
    }
}

/// U3: a boat that kills gets no kill for itself (its passenger keeps what it had); a land unit does. The player's
/// kill count grows either way.
#[test]
fn u3_no_kill_for_a_boat() {
    for (boat, kills) in [(true, 0), (false, 1)] {
        let mut state = board();
        let from = idx(2, 3);
        if boat {
            water(&mut state, &[from]);
            let u = unit(&mut state, 1, from, UnitType::Rammership);
            u.passenger_type = Some(UnitType::Warrior);
        } else {
            unit(&mut state, 1, from, UnitType::Warrior);
        }
        unit(&mut state, 2, idx(3, 3), UnitType::Warrior).health = 1.0;
        let mut game = game(state);
        let _undo = game.play(&attack(from, idx(3, 3))).unwrap();
        let mine = &game.state.tribes[&1];
        assert_eq!(mine.kills, 1);
        assert_eq!(mine.units.len(), 1);
        assert_eq!(mine.units[0].kills, kills, "boat {boat}");
    }
}

/// U4: promotion on a boat is judged by the passenger: a Warrior with 3 kills on a Raft can be promoted; a Juggernaut
/// (Static, no separate passenger) cannot.
#[test]
fn u4_promotion_on_a_boat_follows_the_passenger() {
    for (passenger, kind, offered) in [
        (Some(UnitType::Warrior), UnitType::Raft, true),
        (None, UnitType::Juggernaut, false),
    ] {
        let mut state = board();
        water(&mut state, &[idx(3, 3)]);
        let u = unit(&mut state, 1, idx(3, 3), kind);
        u.passenger_type = passenger;
        u.kills = 3;
        let promote = Action::Ability {
            source: Some(idx(3, 3)),
            target: None,
            ability: AbilityType::Promote,
        };
        assert_eq!(offers(&state, &promote), offered, "{kind:?}");
    }
}

/// U5: a boat never uses its passenger's Dash (a moved Bomber carrying a Warrior cannot attack) or Escape (a
/// Rammership carrying a Rider stays moved after attacking); a land Warrior and Rider do.
#[test]
fn u5_boats_do_not_use_their_passengers_skills() {
    // Dash
    for boat in [true, false] {
        let mut state = board();
        let from = idx(2, 3);
        let u = if boat {
            water(&mut state, &[from]);
            let u = unit(&mut state, 1, from, UnitType::Bomber);
            u.passenger_type = Some(UnitType::Warrior);
            u
        } else {
            unit(&mut state, 1, from, UnitType::Warrior)
        };
        u.moved = true;
        unit(&mut state, 2, idx(3, 3), UnitType::Defender);
        assert_eq!(
            offers(&state, &attack(from, idx(3, 3))),
            !boat,
            "Dash, boat {boat}"
        );
    }
    // Escape
    for boat in [true, false] {
        let mut state = board();
        let from = idx(2, 3);
        if boat {
            water(&mut state, &[from]);
            unit(&mut state, 1, from, UnitType::Rammership).passenger_type = Some(UnitType::Rider);
        } else {
            unit(&mut state, 1, from, UnitType::Rider);
        }
        unit(&mut state, 2, idx(3, 3), UnitType::Defender);
        let mut game = game(state);
        let _undo = game.play(&attack(from, idx(3, 3))).unwrap();
        assert_eq!(
            unit_at(&game.state, from).unwrap().moved,
            boat,
            "Escape, boat {boat}"
        );
    }
}

/// U6: after a kill, a Knight can attack again only if another enemy is in reach from its new tile.
#[test]
fn u6_persist_needs_another_target() {
    for other in [true, false] {
        let mut state = board();
        unit(&mut state, 1, idx(1, 3), UnitType::Knight);
        unit(&mut state, 2, idx(2, 3), UnitType::Warrior).health = 1.0;
        if other {
            unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
        }
        let mut game = game(state);
        let _undo = game.play(&attack(idx(1, 3), idx(2, 3))).unwrap();
        let knight = unit_at(&game.state, idx(2, 3)).expect("the Knight advanced");
        assert_eq!(knight.attacked, !other, "another target {other}");
    }
}

/// U7: when a player loses their last city, each of their units is disbanded with its refund paid to them, and none
/// counts as a casualty. A player with another city keeps their units.
#[test]
fn u7_a_player_without_cities_has_their_units_disbanded() {
    for last in [true, false] {
        let mut state = board();
        if !last {
            add_city(&mut state, 2, idx(5, 1), false);
        }
        unit(&mut state, 1, idx(5, 5), UnitType::Warrior);
        unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
        unit(&mut state, 2, idx(3, 4), UnitType::Rider);
        let stars = state.tribes[&2].stars;
        let mut game = game(state);
        let capture = game
            .legal_actions()
            .into_iter()
            .find(|a| matches!(a, Action::Capture { source, .. } if *source == idx(5, 5)))
            .expect("the capture is legal");
        let _undo = game.play(&capture).unwrap();
        let theirs = &game.state.tribes[&2];
        if last {
            assert!(theirs.units.is_empty());
            assert_eq!(theirs.stars, stars + 1 + 1, "half of 2 and half of 3");
            assert_eq!(theirs.casualties, 0);
        } else {
            assert_eq!(theirs.units.len(), 2, "control: another city");
        }
    }
}

/// U8: a Mind Bender's attack converts: the unit changes sides with its health and veteran status, gets the
/// converter's capital as its home, and its score moves to the converter. The Mind Bender takes no hit back and is
/// done for the turn.
#[test]
fn u8_mind_bender_converts() {
    let mut state = board();
    unit(&mut state, 1, idx(2, 3), UnitType::MindBender);
    let u = unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
    u.veteran = true;
    u.health = 12.0;
    u.home_coords = Some(Coords::from_index(idx(5, 5), SIZE));
    let (score1, score2) = (state.tribes[&1].score, state.tribes[&2].score);
    let mut game = game(state);
    let _undo = game.play(&attack(idx(2, 3), idx(3, 3))).unwrap();
    let converted = unit_at(&game.state, idx(3, 3)).unwrap();
    assert_eq!(converted.owner, 1);
    assert_eq!((converted.health, converted.veteran), (12.0, true));
    assert_eq!(converted.home_coords.map(|c| c.idx), Some(idx(1, 1)));
    assert!(converted.moved && converted.attacked);
    assert_eq!(game.state.tribes[&2].units.len(), 0);
    assert_eq!(
        game.state.tribes[&1].score - score1,
        10,
        "5 × the Warrior's cost"
    );
    assert_eq!(score2 - game.state.tribes[&2].score, 10);
    let bender = unit_at(&game.state, idx(2, 3)).unwrap();
    assert_eq!(bender.health, 10.0, "no hit back");
    assert!(bender.moved && bender.attacked);
    assert_eq!(game.state.tribes[&1].kills, 0, "no kill");
}

/// U8 and U11: a converted Pirate gets the converter's capital as its home; a converted Dagger (Independent) gets
/// none.
#[test]
fn u11_a_converted_pirate_gets_a_home() {
    for (kind, home) in [
        (UnitType::Pirate, Some(idx(1, 1))),
        (UnitType::Dagger, None),
    ] {
        let mut state = board();
        if kind == UnitType::Pirate {
            water(&mut state, &[idx(3, 3)]);
        }
        unit(&mut state, 1, idx(2, 3), UnitType::MindBender);
        unit(&mut state, 2, idx(3, 3), kind);
        let mut game = game(state);
        let _undo = game.play(&attack(idx(2, 3), idx(3, 3))).unwrap();
        let converted = unit_at(&game.state, idx(3, 3)).unwrap();
        assert_eq!(converted.owner, 1);
        assert_eq!(converted.home_coords.map(|c| c.idx), home, "{kind:?}");
    }
    assert_eq!(get_unit_setting(UnitType::Dinghy).cost, 8);
    assert!(
        !get_unit_setting(UnitType::Pirate)
            .skills
            .contains(&SkillType::Independent)
    );
}

/// U10: disbanding pays back half the full cost, rounded down: the boat's own cost plus the unit on board. A Dinghy
/// pays back 4 and a Pirate 1. A disbanded unit is no casualty.
#[test]
fn u10_disband_refund() {
    for (kind, passenger, refund) in [
        (UnitType::Bomber, Some(UnitType::Warrior), 8), // (15 + 2) / 2
        (UnitType::Raft, Some(UnitType::Knight), 4),    // (0 + 8) / 2
        (UnitType::Dinghy, None, 4),
        (UnitType::Pirate, None, 1),
        (UnitType::Warrior, None, 1), // control: a land unit, as before
    ] {
        let mut state = board();
        unit(&mut state, 1, idx(3, 3), kind).passenger_type = passenger;
        let stars = state.tribes[&1].stars;
        let undo = disband_unit(&mut state, 1, 0).unwrap();
        assert_eq!(state.tribes[&1].stars - stars, refund, "{kind:?}");
        assert_eq!(state.tribes[&1].casualties, 0);
        undo(&mut state);
        assert_eq!(state.tribes[&1].stars, stars);
        assert_eq!(state.tribes[&1].units.len(), 1);
    }
}

/// U13: an attack target must be on a tile the attacker's owner has explored.
#[test]
fn u13_attack_targets_must_be_explored() {
    for explored in [true, false] {
        let mut state = board();
        unit(&mut state, 1, idx(1, 3), UnitType::Archer);
        unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
        if !explored {
            state
                .tiles
                .get_mut(&idx(3, 3))
                .unwrap()
                .explorers
                .remove(&1);
        }
        assert_eq!(offers(&state, &attack(idx(1, 3), idx(3, 3))), explored);
    }
}

/// U14: a Giant boarding at a port becomes a Juggernaut and stomps the enemy units next to it; a Giant stepping onto
/// land does not stomp.
#[test]
fn u14_a_giant_boarding_stomps() {
    for embark in [true, false] {
        let mut state = board();
        give(&mut state, 1, &[TechnologyType::Fishing]);
        let port = idx(3, 3);
        water(&mut state, &[port]);
        state.tiles.get_mut(&port).unwrap().owner = 1;
        let _ = create_structure(&mut state, port, StructureType::Port, 1);
        unit(&mut state, 1, idx(2, 3), UnitType::Giant);
        let (to, enemy) = if embark {
            (port, idx(4, 3))
        } else {
            (idx(2, 4), idx(2, 5))
        };
        unit(&mut state, 2, enemy, UnitType::Warrior);
        let mut game = game(state);
        let _undo = game.play(&step(idx(2, 3), to)).unwrap();
        let mover = unit_at(&game.state, to).unwrap();
        let hurt = unit_at(&game.state, enemy).is_none_or(|u| u.health < 10.0);
        assert_eq!(mover.unit_type == UnitType::Juggernaut, embark);
        assert_eq!(hurt, embark, "embark {embark}");
    }
}

/// U15: a tile held by a hidden enemy is a move target; the move reveals the unit and the mover stays, keeping its
/// move. A visible enemy's tile is no move target.
#[test]
fn u15_moving_onto_a_hidden_unit_reveals_it() {
    for hidden in [true, false] {
        let mut state = board();
        unit(&mut state, 1, idx(2, 3), UnitType::Warrior);
        let cloak = unit(&mut state, 2, idx(3, 3), UnitType::Cloak);
        if hidden {
            cloak.effects.insert(UnitEffect::Invisible);
        }
        let mv = step(idx(2, 3), idx(3, 3));
        assert_eq!(offers(&state, &mv), hidden);
        if hidden {
            let mut game = game(state);
            let _undo = game.play(&mv).unwrap();
            let cloak = unit_at(&game.state, idx(3, 3)).unwrap();
            assert_eq!(cloak.owner, 2);
            assert!(!cloak.effects.contains(&UnitEffect::Invisible));
            let warrior = unit_at(&game.state, idx(2, 3)).unwrap();
            assert!(
                !warrior.moved && !warrior.attacked,
                "the mover keeps its move"
            );
        }
    }
}

/// U16: a boat carrying a Mind Bender cannot Heal Others; a Mind Bender on land can.
#[test]
fn u16_a_boat_does_not_heal() {
    for boat in [true, false] {
        let mut state = board();
        let at = idx(3, 3);
        if boat {
            water(&mut state, &[at]);
            unit(&mut state, 1, at, UnitType::Raft).passenger_type = Some(UnitType::MindBender);
        } else {
            unit(&mut state, 1, at, UnitType::MindBender);
        }
        unit(&mut state, 1, idx(2, 3), UnitType::Warrior).health = 5.0;
        let heal = Action::Ability {
            source: Some(at),
            target: None,
            ability: AbilityType::HealOthers,
        };
        assert_eq!(offers(&state, &heal), !boat, "boat {boat}");
    }
}

/// U17: splash damage is half the attack's damage, rounded down to a whole point. The main target takes the full
/// damage.
#[test]
fn u17_splash_is_floored() {
    let mut state = board();
    water(&mut state, &[idx(1, 3)]);
    unit(&mut state, 1, idx(1, 3), UnitType::Bomber).passenger_type = Some(UnitType::Warrior);
    unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
    unit(&mut state, 2, idx(4, 3), UnitType::Defender);
    let splash = calculate_combat(3.0, 10.0, 10.0, 3.0, 15.0, 15.0, 1.0).splash_damage;
    assert_eq!(
        splash, 3.5,
        "the splash this position gives before rounding"
    );
    let mut game = game(state);
    let _undo = game.play(&attack(idx(1, 3), idx(3, 3))).unwrap();
    assert_eq!(unit_at(&game.state, idx(4, 3)).unwrap().health, 12.0);
    assert_eq!(
        unit_at(&game.state, idx(3, 3)).unwrap().health,
        2.0,
        "control: the main target"
    );
}

/// M1: entering a forest ends the move unless the step runs from a road to a road; a road on the forest tile alone is
/// not enough.
#[test]
fn m1_a_forest_needs_a_road_to_road_step() {
    for road_at_start in [true, false] {
        let mut state = board();
        corridor(&mut state);
        let (x, f, g) = (idx(1, 3), idx(2, 3), idx(3, 3));
        state.tiles.get_mut(&f).unwrap().terrain_type = TerrainType::Forest;
        for t in [f, g] {
            state.tiles.get_mut(&t).unwrap().has_road = true;
        }
        state.tiles.get_mut(&x).unwrap().has_road = road_at_start;
        unit(&mut state, 1, x, UnitType::Rider);
        let targets = steps_from(&state, x);
        assert!(targets.contains(&f));
        assert_eq!(
            targets.contains(&g),
            road_at_start,
            "road at the start {road_at_start}"
        );
    }
}

/// M2: a hiding unit may pass a tile held by another player's unit, but not stop there; a Rider may not pass.
#[test]
fn m2_hiding_units_pass_other_units() {
    for kind in [UnitType::Cloak, UnitType::Rider] {
        let mut state = board();
        corridor(&mut state);
        unit(&mut state, 1, idx(1, 3), kind);
        unit(&mut state, 2, idx(2, 3), UnitType::Warrior);
        let targets = steps_from(&state, idx(1, 3));
        assert!(
            !targets.contains(&idx(2, 3)),
            "{kind:?} never stops on the unit"
        );
        assert_eq!(
            targets.contains(&idx(3, 3)),
            kind == UnitType::Cloak,
            "{kind:?}"
        );
    }
}

/// M3: any unit may pass a peace partner's unit, but not stop there.
#[test]
fn m3_units_pass_a_peace_partners_units() {
    for at_peace in [true, false] {
        let mut state = board();
        corridor(&mut state);
        if at_peace {
            peace(&mut state);
        }
        unit(&mut state, 1, idx(1, 3), UnitType::Rider);
        unit(&mut state, 2, idx(2, 3), UnitType::Warrior);
        let targets = steps_from(&state, idx(1, 3));
        assert!(!targets.contains(&idx(2, 3)));
        assert_eq!(
            targets.contains(&idx(3, 3)),
            at_peace,
            "at peace {at_peace}"
        );
    }
}

/// M4: a Cloak never stops on an opponent's city; no unit stops on a peace partner's city. A Warrior may stop on an
/// opponent's city.
#[test]
fn m4_where_units_may_stop() {
    for (kind, at_peace, offered) in [
        (UnitType::Warrior, false, true),
        (UnitType::Cloak, false, false),
        (UnitType::Warrior, true, false),
    ] {
        let mut state = board();
        if at_peace {
            peace(&mut state);
        }
        unit(&mut state, 1, idx(4, 4), kind);
        assert_eq!(
            offers(&state, &step(idx(4, 4), idx(5, 5))),
            offered,
            "{kind:?}, at peace {at_peace}"
        );
    }
}

/// M5: without Fishing, a north-south bridge cannot be entered from the east or west; a diagonal step onto it is
/// allowed, and with Fishing the side step is too.
#[test]
fn m5_bridges_are_entered_along_their_span() {
    for (from, fishing, offered) in [
        (idx(2, 3), false, false),
        (idx(2, 2), false, true),
        (idx(2, 3), true, true),
    ] {
        let mut state = board();
        let bridge = idx(3, 3);
        water(&mut state, &[bridge]);
        let _ = create_structure(&mut state, bridge, StructureType::Bridge, 1);
        if fishing {
            give(&mut state, 1, &[TechnologyType::Fishing]);
        }
        unit(&mut state, 1, from, UnitType::Warrior);
        assert_eq!(
            offers(&state, &step(from, bridge)),
            offered,
            "from {from}, Fishing {fishing}"
        );
    }
}

/// M7: a boat on a bridge can land its passenger in place; the boat's part of the score goes. Not on plain water.
#[test]
fn m7_disembark_in_place() {
    for on_bridge in [true, false] {
        let mut state = board();
        let at = idx(3, 3);
        water(&mut state, &[at]);
        if on_bridge {
            let _ = create_structure(&mut state, at, StructureType::Bridge, 1);
        }
        unit(&mut state, 1, at, UnitType::Bomber).passenger_type = Some(UnitType::Warrior);
        let disembark = Action::Ability {
            source: Some(at),
            target: None,
            ability: AbilityType::Disembark,
        };
        assert_eq!(offers(&state, &disembark), on_bridge);
        if on_bridge {
            let score = state.tribes[&1].score;
            let mut game = game(state);
            let undo = game.play(&disembark).unwrap();
            let landed = unit_at(&game.state, at).unwrap();
            assert_eq!(
                (landed.unit_type, landed.passenger_type),
                (UnitType::Warrior, None)
            );
            assert!(landed.moved && landed.attacked);
            assert_eq!(game.state.tribes[&1].score - score, 5 * (2 - 17));
            undo(&mut game.state);
            assert_eq!(
                unit_at(&game.state, at).unwrap().unit_type,
                UnitType::Bomber
            );
            assert_eq!(game.state.tribes[&1].score, score);
        }
    }
}

/// V8: a move of several tiles follows T3's path search. To (3, 3), two tiles east, it goes straight through (2, 3),
/// where Polyfish's search went through (2, 2). To (3, 4) both searches take (2, 4).
#[test]
fn v8_paths_follow_t3s_search() {
    let mut state = board();
    unit(&mut state, 1, idx(1, 3), UnitType::Rider);
    let rider = state.tribes[&1].units[0].clone();
    assert_eq!(
        compute_shortest_path(&state, &rider, idx(3, 3)),
        Some(vec![idx(2, 3), idx(3, 3)])
    );
    assert_eq!(
        compute_shortest_path(&state, &rider, idx(3, 4)),
        Some(vec![idx(2, 4), idx(3, 4)]),
        "control: the same in both searches"
    );
}
