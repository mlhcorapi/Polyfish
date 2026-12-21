//! Rules v123, fourth slice (Polytopia-Bot plan 11, phase 4): diplomacy, captures and the tribes' starts.
//!
//! Each rule is checked on one hand-made position together with a control: the same position on the other side of the
//! rule's condition, so a test fails if the rule is applied everywhere as well as when it is applied nowhere.
//! T3's engine (game version 123) is the reference; the row ids are plan 11's.

use polyfish::Action;
use polyfish::actions::city::claim_territory;
use polyfish::actions::structure::create_structure;
use polyfish::coords::Coords;
use polyfish::functions::{get_city_production, get_total_production};
use polyfish::game::Game;
use polyfish::mapgen::{MapGenSettings, generate};
use polyfish::settings::get_unit_setting;
use polyfish::states::{
    CityState, DiplomacyRelationState, GameState, TechnologyState, TileState, TribeState, UnitState,
};
use polyfish::types::{
    AbilityType, CityRewardType, MapSize, MapType, StructureType, TechnologyType, TerrainType,
    TribeType, UnitType,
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
/// each a level 1 city on a Village with the 3×3 territory around it; both know only Basic, hold 100 stars and have
/// met. Row 3 is neutral.
fn board() -> GameState {
    let mut state = GameState::default();
    state.settings.size = SIZE;
    state.settings.version = 123;
    state.settings._fow = true;
    state.settings.turn = 5;
    state.settings._max_tribe_count = 2;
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
        tribe.known_players.insert(3 - id);
        tribe
            .relations
            .insert(3 - id, DiplomacyRelationState::default());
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

fn relation(state: &mut GameState, from: i32, to: i32) -> &mut DiplomacyRelationState {
    state
        .tribes
        .get_mut(&from)
        .unwrap()
        .relations
        .entry(to)
        .or_default()
}

fn peace(state: &mut GameState) {
    for (a, b) in [(1, 2), (2, 1)] {
        relation(state, a, b).state = 1;
    }
}

fn game(state: GameState) -> Game {
    let mut game = Game::new();
    game.state = state;
    game
}

fn legal(state: &GameState) -> Vec<Action> {
    game(state.clone()).legal_actions()
}

/// The legal diplomacy actions of the mover, as (ability, source, target).
fn diplomacy(state: &GameState) -> Vec<(AbilityType, Option<i32>, Option<i32>)> {
    legal(state)
        .into_iter()
        .filter_map(|a| match a {
            Action::Ability {
                source,
                target,
                ability,
            } if matches!(
                ability,
                AbilityType::BreakPeace
                    | AbilityType::PeaceRequestResponse
                    | AbilityType::EstablishEmbassy
                    | AbilityType::PeaceTreaty
                    | AbilityType::DestroyEmbassy
            ) =>
            {
                Some((ability, source, target))
            }
            _ => None,
        })
        .collect()
}

fn find(state: &GameState, ability: AbilityType) -> Option<Action> {
    legal(state)
        .into_iter()
        .find(|a| matches!(a, Action::Ability { ability: found, .. } if *found == ability))
}

fn attack(from: i32, to: i32) -> Action {
    Action::Attack {
        source: from,
        target: to,
    }
}

fn step(from: i32, to: i32) -> Action {
    Action::Step {
        source: from,
        target: to,
    }
}

fn capture_at(state: &GameState, at: i32) -> Action {
    legal(state)
        .into_iter()
        .find(|a| matches!(a, Action::Capture { source, .. } if *source == at))
        .expect("a capture")
}

/// C1: a captured capital stays its original owner's capital. Control: the captor's own capital stays its own.
#[test]
fn c1_a_captured_capital_stays_its_owners() {
    let mut state = board();
    state.settings.win_by_capital = false;
    unit(&mut state, 1, idx(5, 5), UnitType::Warrior);
    add_city(&mut state, 2, idx(5, 1), false);
    let action = capture_at(&state, idx(5, 5));
    let mut game = game(state);
    let _undo = game.play(&action).unwrap();
    assert_eq!(game.state.tribes[&1].cities.len(), 2);
    assert_eq!(game.state.tiles[&idx(5, 5)].capital_of, 2);
    assert_eq!(game.state.tiles[&idx(1, 1)].capital_of, 1);
}

/// C3: a Cloak infiltrating a level 2 city is used up, places 2 Daggers and makes the city riot (no income) until the
/// end of its owner's turn. Control: a level 1 city gets 1 Dagger.
#[test]
fn c3_infiltration() {
    for (level, daggers) in [(2, 2), (1, 1)] {
        let mut state = board();
        let city = idx(5, 5);
        {
            let c = &mut state.tribes.get_mut(&2).unwrap().cities[0];
            c.level = level;
            c.rewards = vec![CityRewardType::Workshop; (level - 1) as usize];
        }
        unit(&mut state, 1, idx(4, 4), UnitType::Cloak);
        let mut game = game(state);
        let _undo = game.play(&attack(idx(4, 4), city)).unwrap();
        let mine: Vec<&UnitState> = game.state.tribes[&1].units.iter().collect();
        assert!(unit_at(&game.state, idx(4, 4)).is_none_or(|u| u.unit_type != UnitType::Cloak));
        assert_eq!(
            mine.iter()
                .filter(|u| u.unit_type == UnitType::Dagger)
                .count(),
            daggers,
            "level {level}"
        );
        let target = &game.state.tribes[&2].cities[0];
        assert!(target.riot);
        assert_eq!(get_city_production(&game.state, target), 0);
        // the riot ends at the end of player 2's turn
        let _end = game.play(&Action::EndTurn).unwrap();
        assert!(game.state.tribes[&2].cities[0].riot);
        let _end = game.play(&Action::EndTurn).unwrap();
        assert!(!game.state.tribes[&2].cities[0].riot);
    }
}

/// C5: the captor of a level 3 city whose rewards were never chosen gets no reward for them: the levels are filled
/// with `None`. Control: rewards already chosen are kept.
#[test]
fn c5_unchosen_rewards_stay_with_the_city() {
    for chosen in [false, true] {
        let mut state = board();
        let city = idx(5, 1);
        add_city(&mut state, 2, city, false);
        {
            let c = state.tribes.get_mut(&2).unwrap().cities.last_mut().unwrap();
            c.level = 3;
            if chosen {
                c.rewards = vec![CityRewardType::Workshop, CityRewardType::CityWall];
            }
        }
        unit(&mut state, 1, city, UnitType::Warrior);
        let action = capture_at(&state, city);
        let mut game = game(state);
        let _undo = game.play(&action).unwrap();
        let captured = game.state.tribes[&1]
            .cities
            .iter()
            .find(|c| c.idx == city)
            .unwrap();
        let expected = if chosen {
            vec![CityRewardType::Workshop, CityRewardType::CityWall]
        } else {
            vec![CityRewardType::None, CityRewardType::None]
        };
        assert_eq!(captured.rewards, expected);
        assert!(
            !legal(&game.state)
                .iter()
                .any(|a| matches!(a, Action::Reward { .. })),
            "chosen {chosen}"
        );
    }
}

/// D1: with the game setting on, Strategy lets a player offer peace once; the other then has the offer. Control: with
/// the setting off (the default) there is no offer.
#[test]
fn d1_peace_offers_need_the_setting_and_strategy() {
    for setting in [true, false] {
        let mut state = board();
        state.settings.peace_offers = setting;
        give(&mut state, 1, &[TechnologyType::Strategy]);
        let offer = find(&state, AbilityType::PeaceTreaty);
        assert_eq!(offer.is_some(), setting);
        if let Some(offer) = offer {
            let mut game = game(state);
            let _undo = game.play(&offer).unwrap();
            assert!(
                game.state.tribes[&2]
                    .relations
                    .get(&1)
                    .unwrap()
                    .has_offered_peace
            );
            // no second offer while one waits
            assert!(find(&game.state, AbilityType::PeaceTreaty).is_none());
        }
    }
    // without Strategy, no offer even with the setting on
    let mut state = board();
    state.settings.peace_offers = true;
    assert!(find(&state, AbilityType::PeaceTreaty).is_none());
}

/// D2: a waiting offer is answered before anything else: decline, accept (with the setting on) or resign. Accepting
/// makes peace both ways. Control: with the setting off it can only be declined.
#[test]
fn d2_a_waiting_offer_is_answered_first() {
    for setting in [true, false] {
        let mut state = board();
        state.settings.peace_offers = setting;
        relation(&mut state, 1, 2).has_offered_peace = true;
        unit(&mut state, 1, idx(2, 3), UnitType::Warrior);
        let actions = legal(&state);
        let answers: Vec<Option<i32>> = actions
            .iter()
            .filter_map(|a| match a {
                Action::Ability {
                    ability: AbilityType::PeaceRequestResponse,
                    target,
                    ..
                } => Some(*target),
                _ => None,
            })
            .collect();
        let expected = if setting {
            vec![Some(0), Some(1)]
        } else {
            vec![Some(0)]
        };
        assert_eq!(answers, expected);
        assert_eq!(actions.len(), answers.len() + 1, "{actions:?}");
        assert!(actions.contains(&Action::Resign));
        if setting {
            let accept = Action::Ability {
                source: Some(2),
                target: Some(1),
                ability: AbilityType::PeaceRequestResponse,
            };
            let mut game = game(state);
            let _undo = game.play(&accept).unwrap();
            assert_eq!(game.state.tribes[&1].relations.get(&2).unwrap().state, 1);
            assert_eq!(game.state.tribes[&2].relations.get(&1).unwrap().state, 1);
            assert!(
                !game.state.tribes[&1]
                    .relations
                    .get(&2)
                    .unwrap()
                    .has_offered_peace
            );
            assert!(legal(&game.state).contains(&Action::EndTurn));
        }
    }
}

/// D3: an embassy costs 4 stars plus 2 per embassy already held, is a relation (the capital stays a city), needs
/// Diplomacy, and explores the host's capital and the tiles around it; there is no destroy action. Control: without
/// Diplomacy, or without the stars, there is none.
#[test]
fn d3_embassies_are_relations() {
    let mut state = board();
    give(&mut state, 1, &[TechnologyType::Diplomacy]);
    for t in [idx(4, 4), idx(5, 5), idx(6, 6)] {
        state.tiles.get_mut(&t).unwrap().explorers.remove(&1);
    }
    let embassy = find(&state, AbilityType::EstablishEmbassy).expect("an embassy");
    assert_eq!(
        embassy,
        Action::Ability {
            source: Some(2),
            target: Some(idx(5, 5)),
            ability: AbilityType::EstablishEmbassy
        }
    );
    let mut game = game(state.clone());
    let _undo = game.play(&embassy).unwrap();
    let s = &game.state;
    assert_eq!(s.tribes[&1].stars, 96);
    assert_eq!(s.tribes[&1].relations.get(&2).unwrap().embassy_level, 1);
    assert_eq!(
        polyfish::functions::get_structure_at(s, idx(5, 5)).map(|st| st.structure_type),
        Some(StructureType::Village)
    );
    for t in [idx(4, 4), idx(5, 5), idx(6, 6)] {
        assert!(s.tiles[&t].explorers.contains(&1));
    }
    assert!(find(s, AbilityType::DestroyEmbassy).is_none());
    assert!(find(s, AbilityType::EstablishEmbassy).is_none());
    assert_eq!(polyfish::actions::diplomacy::embassy_cost(s, 1), 6);

    // controls
    let mut poor = state.clone();
    poor.tribes.get_mut(&1).unwrap().stars = 3;
    assert!(find(&poor, AbilityType::EstablishEmbassy).is_none());
    assert!(find(&board(), AbilityType::EstablishEmbassy).is_none());
}

/// D3: the host of a new embassy meets its builder (and gains the meeting's stars). Control: a host that has met the
/// builder already gains nothing.
#[test]
fn d3_the_host_meets_the_builder() {
    for met in [false, true] {
        let mut state = board();
        give(&mut state, 1, &[TechnologyType::Diplomacy]);
        if !met {
            let host = state.tribes.get_mut(&2).unwrap();
            host.known_players.clear();
            host.relations.clear();
        }
        let embassy = find(&state, AbilityType::EstablishEmbassy).unwrap();
        let mut game = game(state);
        let _undo = game.play(&embassy).unwrap();
        let host = &game.state.tribes[&2];
        assert!(host.known_players.contains(&1));
        assert_eq!(host.stars > 100, !met, "met {met}");
    }
}

/// D3: a hostile action (here an attack) ends the embassies between the two, both ways. Control: a step that is not
/// onto the other's city keeps them.
#[test]
fn d3_an_attack_ends_embassies() {
    for hostile in [true, false] {
        let mut state = board();
        relation(&mut state, 1, 2).embassy_level = 1;
        relation(&mut state, 2, 1).embassy_level = 1;
        unit(&mut state, 1, idx(3, 3), UnitType::Warrior);
        unit(&mut state, 2, idx(4, 3), UnitType::Warrior);
        let action = if hostile {
            attack(idx(3, 3), idx(4, 3))
        } else {
            step(idx(3, 3), idx(2, 3))
        };
        let mut game = game(state);
        let _undo = game.play(&action).unwrap();
        let s = &game.state;
        assert_eq!(
            s.tribes[&1].relations.get(&2).unwrap().embassy_level,
            if hostile { 0 } else { 1 }
        );
        assert_eq!(
            s.tribes[&2].relations.get(&1).unwrap().embassy_level,
            if hostile { 0 } else { 1 }
        );
        assert_eq!(polyfish::functions::is_at_war(s, 1, 2), hostile);
    }
}

/// D3: ending a move on another player's city is a hostile action. Control: ending it next to the city is not.
#[test]
fn d3_stopping_on_a_city_is_hostile() {
    for onto in [true, false] {
        let mut state = board();
        relation(&mut state, 1, 2).embassy_level = 1;
        unit(&mut state, 1, idx(4, 4), UnitType::Warrior);
        let to = if onto { idx(5, 5) } else { idx(5, 4) };
        let mut game = game(state);
        let _undo = game.play(&step(idx(4, 4), to)).unwrap();
        assert_eq!(
            game.state.tribes[&1]
                .relations
                .get(&2)
                .unwrap()
                .embassy_level,
            if onto { 0 } else { 1 }
        );
    }
}

/// D4: breaking peace disbands the breaker's units in the other's territory (no refund, counted as casualties),
/// exhausts its other units, starts a cool-down that protects both sides, and does not end the turn. Control: the
/// units outside that territory stay.
#[test]
fn d4_breaking_peace() {
    let mut state = board();
    peace(&mut state);
    unit(&mut state, 1, idx(5, 4), UnitType::Warrior);
    unit(&mut state, 1, idx(2, 3), UnitType::Warrior);
    unit(&mut state, 2, idx(3, 3), UnitType::Warrior);
    let stars = state.tribes[&1].stars;
    let action = find(&state, AbilityType::BreakPeace).expect("break peace");
    let mut game = game(state);
    let _undo = game.play(&action).unwrap();
    let s = &game.state;
    assert!(unit_at(s, idx(5, 4)).is_none());
    let kept = unit_at(s, idx(2, 3)).unwrap();
    assert!(kept.moved && kept.attacked);
    assert_eq!(s.tribes[&1].stars, stars);
    assert_eq!(s.tribes[&1].casualties, 1);
    assert_eq!(s.settings.current_player_turn_id, 1);
    for (a, b) in [(1, 2), (2, 1)] {
        let r = &s.tribes[&a].relations.get(&b).unwrap();
        assert_eq!(
            (r.state, r.truce_breaker, r.last_peace_broken_turn),
            (0, 1, 5)
        );
    }
    assert!(polyfish::functions::is_protected(s, 1, 2));
    assert!(polyfish::functions::is_protected(s, 2, 1));

    // the breaker's cool-down ends with its turn; the other side's lasts through its own turn
    let _end = game.play(&Action::EndTurn).unwrap();
    assert!(!polyfish::functions::is_in_cool_down(&game.state, 1, 2));
    assert!(polyfish::functions::is_in_cool_down(&game.state, 2, 1));
    let _end = game.play(&Action::EndTurn).unwrap();
    assert!(!polyfish::functions::is_in_cool_down(&game.state, 2, 1));
}

/// D5: the cool-down protects as peace does: no attack, no capture, no splash. Control: without it, all three.
#[test]
fn d5_the_cool_down_protects() {
    for cool_down in [true, false] {
        let mut state = board();
        if cool_down {
            for (a, b) in [(1, 2), (2, 1)] {
                let r = relation(&mut state, a, b);
                r.truce_breaker = 2;
                r.last_peace_broken_turn = 5;
            }
        }
        unit(&mut state, 1, idx(3, 3), UnitType::Warrior);
        unit(&mut state, 2, idx(4, 3), UnitType::Warrior);
        unit(&mut state, 1, idx(5, 5), UnitType::Warrior);
        let actions = legal(&state);
        assert_eq!(actions.contains(&attack(idx(3, 3), idx(4, 3))), !cool_down);
        assert_eq!(
            actions
                .iter()
                .any(|a| matches!(a, Action::Capture { source, .. } if *source == idx(5, 5))),
            !cool_down
        );
    }
}

/// D5: splash spares a peace partner's units. Control: a neutral player's units are hit.
#[test]
fn d5_splash_spares_a_peace_partner() {
    for at_peace in [true, false] {
        let mut state = board();
        state.tribes.insert(3, {
            let mut t = TribeState::default();
            t.id = 3;
            t.tribe_type = TribeType::Oumaji;
            t.tech_vanilla = vec![tech(TechnologyType::Basic)];
            t
        });
        if at_peace {
            relation(&mut state, 1, 2).state = 1;
            relation(&mut state, 2, 1).state = 1;
        }
        // player 1's Bomber hits player 3's unit at (4, 3); player 2's unit stands next to it at (5, 3)
        state.tiles.get_mut(&idx(2, 3)).unwrap().terrain_type = TerrainType::Water;
        unit(&mut state, 1, idx(2, 3), UnitType::Bomber).passenger_type = Some(UnitType::Warrior);
        unit(&mut state, 3, idx(4, 3), UnitType::Warrior);
        unit(&mut state, 2, idx(5, 3), UnitType::Warrior);
        state.tribes.get_mut(&1).unwrap().known_players.insert(3);
        let mut game = game(state);
        let _undo = game.play(&attack(idx(2, 3), idx(4, 3))).unwrap();
        let health = unit_at(&game.state, idx(5, 3)).map(|u| u.health);
        assert_eq!(health == Some(10.0), at_peace, "{health:?}");
    }
}

/// D6: an embassy pays its builder 2 stars a turn (4 at peace) and its host 2 (4) in its capital's work, nothing while
/// the two are at war. Control: no embassy, no income.
#[test]
fn d6_embassy_income() {
    for (embassy, at_peace, at_war, pay) in [
        (true, false, false, 2),
        (true, true, false, 4),
        (true, false, true, 0),
        (false, false, false, 0),
    ] {
        let mut state = board();
        if embassy {
            relation(&mut state, 1, 2).embassy_level = 1;
        }
        if at_peace {
            peace(&mut state);
        }
        if at_war {
            relation(&mut state, 2, 1).last_hostile_turn = Some(5);
        }
        let builder = get_total_production(&state, &state.tribes[&1].cities);
        let host = get_city_production(&state, &state.tribes[&2].cities[0]);
        // a level 1 capital makes 2 on its own
        assert_eq!(
            (builder, host),
            (2 + pay, 2 + pay),
            "{embassy} {at_peace} {at_war}"
        );
    }
}

/// D6: the builder's share stops while another player's unit stands on the host's capital. Control: one of the host's
/// own units does not stop it.
#[test]
fn d6_a_siege_stops_the_builders_share() {
    for (owner, pay) in [(1, 0), (2, 2)] {
        let mut state = board();
        relation(&mut state, 1, 2).embassy_level = 1;
        unit(&mut state, owner, idx(5, 5), UnitType::Warrior);
        assert_eq!(
            get_total_production(&state, &state.tribes[&1].cities),
            2 + pay
        );
    }
}

/// M4: no unit stops on the city of a player in the cool-down after a broken peace. Control: without the cool-down it
/// may.
#[test]
fn m4_no_stop_on_a_cool_down_partners_city() {
    for cool_down in [true, false] {
        let mut state = board();
        if cool_down {
            relation(&mut state, 1, 2).truce_breaker = 2;
        }
        unit(&mut state, 1, idx(4, 4), UnitType::Warrior);
        assert_eq!(
            legal(&state).contains(&step(idx(4, 4), idx(5, 5))),
            !cool_down
        );
    }
}

/// D5 (found by the rules gate with peace offers on): a peace partner's Port lets a land unit embark as its own does.
/// Controls: without peace, or without Fishing, the Port is closed.
#[test]
fn d5_a_peace_partners_port_serves() {
    for (at_peace, fishing) in [(true, true), (false, true), (true, false)] {
        let mut state = board();
        if at_peace {
            peace(&mut state);
        }
        if fishing {
            give(&mut state, 1, &[TechnologyType::Fishing]);
        }
        let port = idx(4, 4);
        state.tiles.get_mut(&port).unwrap().terrain_type = TerrainType::Water;
        let _ = create_structure(&mut state, port, StructureType::Port, 1);
        unit(&mut state, 1, idx(3, 3), UnitType::Warrior);
        let embark = step(idx(3, 3), port);
        let offered = legal(&state).contains(&embark);
        assert_eq!(
            offered,
            at_peace && fishing,
            "peace {at_peace}, Fishing {fishing}"
        );
        if offered {
            let mut game = game(state);
            let _undo = game.play(&embark).unwrap();
            let boat = unit_at(&game.state, port).unwrap();
            assert_eq!(
                (boat.unit_type, boat.passenger_type),
                (UnitType::Raft, Some(UnitType::Warrior))
            );
        }
    }
}

/// D5 (found by the rules gate with peace offers on): a peace partner's territory heals as the unit's own, by Recover
/// (4) and by resting through the turn (4). Control: without peace it heals as foreign land (2).
#[test]
fn d5_a_peace_partners_land_heals() {
    for at_peace in [true, false] {
        let mut state = board();
        if at_peace {
            peace(&mut state);
        }
        unit(&mut state, 1, idx(4, 4), UnitType::Warrior).health = 4.0;
        unit(&mut state, 1, idx(4, 5), UnitType::Warrior).health = 4.0;
        let healed = if at_peace { 8.0 } else { 6.0 };
        let recover = Action::Ability {
            source: Some(idx(4, 4)),
            target: None,
            ability: AbilityType::Recover,
        };
        let mut game = game(state);
        let _undo = game.play(&recover).unwrap();
        assert_eq!(
            unit_at(&game.state, idx(4, 4)).unwrap().health,
            healed,
            "Recover"
        );
        let _end = game.play(&Action::EndTurn).unwrap();
        assert_eq!(
            unit_at(&game.state, idx(4, 5)).unwrap().health,
            healed,
            "resting"
        );
    }
}

/// Found by the rules gate with peace offers on: a boat whose kill lands its passenger (the advance disembarks it) is
/// done for the turn, even a Rider, which has Escape (T3's `military::attack`). Control: the same Rider attacking from
/// land keeps its Escape move.
#[test]
fn an_advance_that_lands_a_passenger_ends_the_turn() {
    for boat in [true, false] {
        let mut state = board();
        let (from, target) = (idx(3, 2), idx(3, 3));
        if boat {
            state.tiles.get_mut(&from).unwrap().terrain_type = TerrainType::Water;
            unit(&mut state, 1, from, UnitType::Rammership).passenger_type = Some(UnitType::Rider);
        } else {
            unit(&mut state, 1, from, UnitType::Rider);
        }
        unit(&mut state, 2, target, UnitType::Warrior).health = 1.0;
        let mut game = game(state);
        let _undo = game.play(&attack(from, target)).unwrap();
        let rider = unit_at(&game.state, target).expect("the attacker advanced");
        assert_eq!(rider.unit_type, UnitType::Rider);
        assert_eq!((rider.moved, rider.attacked), (boat, true), "boat {boat}");
    }
}

/// Found by the rules gate: a pushed unit does not stomp; the same unit arriving by its own move does.
#[test]
fn a_pushed_unit_does_not_stomp() {
    for pushed in [true, false] {
        let mut state = board();
        let water: Vec<i32> = (0..SIZE).map(|x| idx(x, 3)).collect();
        for t in &water {
            state.tiles.get_mut(t).unwrap().terrain_type = TerrainType::Water;
        }
        give(&mut state, 1, &[TechnologyType::Sailing]);
        unit(&mut state, 1, idx(2, 3), UnitType::Juggernaut);
        unit(&mut state, 2, idx(4, 4), UnitType::Warrior);
        let _undo =
            polyfish::actions::units::step_unit_as(&mut state, 1, 0, idx(3, 3), true, pushed);
        assert_eq!(unit_at(&state, idx(4, 4)).unwrap().health == 10.0, pushed);
    }
}

/// T5: every tribe's start unit has full health, so Quetzali's Defender and Vengir's Swordsman start at 15. Control:
/// Imperius's Warrior starts at 10.
#[test]
fn t5_start_units_at_full_health() {
    let state = generate(MapGenSettings {
        size: MapSize::Tiny,
        map_type: MapType::Drylands,
        tribes: vec![TribeType::Quetzali, TribeType::Vengir],
        seed: 7,
        version: 123,
        symmetric: false,
    });
    let start = |id: i32| {
        let u = &state.tribes[&id].units[0];
        (u.unit_type, u.health)
    };
    assert_eq!(start(1), (UnitType::Defender, 15.0));
    assert_eq!(start(2), (UnitType::Swordsman, 15.0));
    let control = generate(MapGenSettings {
        size: MapSize::Tiny,
        map_type: MapType::Drylands,
        tribes: vec![TribeType::Imperius, TribeType::Vengir],
        seed: 7,
        version: 123,
        symmetric: false,
    });
    let u = &control.tribes[&1].units[0];
    assert_eq!((u.unit_type, u.health), (UnitType::Warrior, 10.0));
}
