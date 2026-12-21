//! Rules v123 (Polytopia-Bot plan 11, rows D1 to D6): diplomacy's state changes, after T3's `diplomacy.rs` (game
//! version 123). Change marked as ours under the licence: this file is new in the Polytopia-Bot fork.
//!
//! Each player keeps a relation to every other: peace (`state == 1`), an embassy it has with the other
//! (`embassy_level > 0`), a peace offer the other has sent it (`has_offered_peace`), the cool-down after a broken peace
//! (`truce_breaker`, with `last_peace_broken_turn`) and its last hostile action against the other (`last_hostile_turn`).

use crate::actions::{UndoCallback, chain_undos, noop_undo};
use crate::states::{DiplomacyRelationState, GameState, PlayerId};

/// Applies `change` to `player`'s relation to `other`, creating the relation if `create` is set and it does not exist
/// (without it, a missing relation is left alone). The undo restores the relation as it was.
pub fn update_relation(
    state: &mut GameState,
    player: PlayerId,
    other: PlayerId,
    create: bool,
    change: impl FnOnce(&mut DiplomacyRelationState),
) -> UndoCallback {
    let Some(tribe) = state.tribes.get_mut(&player) else {
        return noop_undo();
    };
    let old = tribe.relations.get(&other).cloned();
    if old.is_none() && !create {
        return noop_undo();
    }
    change(tribe.relations.entry(other).or_default());
    Box::new(move |s: &mut GameState| {
        if let Some(t) = s.tribes.get_mut(&player) {
            match old {
                Some(relation) => {
                    if let Some(current) = t.relations.get_mut(&other) {
                        *current = relation;
                    }
                }
                None => {
                    t.relations.shift_remove(&other);
                }
            }
        }
    })
}

/// A player still in the game (not killed, not resigned).
pub fn is_alive(state: &GameState, player: PlayerId) -> bool {
    state
        .tribes
        .get(&player)
        .is_some_and(|t| t.killed_turn == 0 && t.resigned_turn == 0)
}

/// The mover's hostile action against `victim` (T3's `diplomacy::hostile`, the game's "modify diplomacy relations from
/// attack"): the embassies between the two end, both ways, and the two are at war until the start of the mover's next
/// turn ([`crate::functions::is_at_war`]). Nothing for no player, for the mover itself, or for a player not in the game's
/// list.
pub fn hostile(state: &mut GameState, victim: PlayerId) -> UndoCallback {
    let mover = state.settings.current_player_turn_id;
    if victim <= 0 || victim == mover || !state.tribes.contains_key(&victim) {
        return noop_undo();
    }
    let turn = state.settings.turn;
    chain_undos(vec![
        update_relation(state, mover, victim, true, |r| {
            r.embassy_level = 0;
            r.last_hostile_turn = Some(turn);
        }),
        update_relation(state, victim, mover, false, |r| r.embassy_level = 0),
    ])
}

/// Every embassy with `host` ends (T3's `capture`, when a capital is taken from its holder).
pub fn end_embassies_with(state: &mut GameState, host: PlayerId) -> UndoCallback {
    let builders: Vec<PlayerId> = state
        .tribes
        .iter()
        .filter(|(_, t)| t.relations.get(&host).is_some_and(|r| r.embassy_level > 0))
        .map(|(&id, _)| id)
        .collect();
    chain_undos(
        builders
            .into_iter()
            .map(|builder| update_relation(state, builder, host, false, |r| r.embassy_level = 0))
            .collect(),
    )
}

/// What an embassy costs `builder`: 4 stars, plus 2 for each embassy it already has (T3's `embassy_cost`, the game's
/// "get embassy cost for player").
pub fn embassy_cost(state: &GameState, builder: PlayerId) -> i32 {
    let count = state.tribes.get(&builder).map_or(0, |t| {
        t.relations
            .iter()
            .filter(|(other, r)| **other != builder && r.embassy_level > 0)
            .count() as i32
    });
    4 + 2 * count
}

/// The other players in turn order after `player`, wrapping around (T3's `block_seat`).
pub fn others_in_turn_order(state: &GameState, player: PlayerId) -> Vec<PlayerId> {
    let mut ids: Vec<PlayerId> = state
        .tribes
        .keys()
        .copied()
        .filter(|&id| id != player)
        .collect();
    ids.sort_unstable_by_key(|&id| (id < player, id));
    ids
}

/// The player whose peace offer the mover must answer before anything else, if any: of the offers waiting for it, the
/// one from the nearest player after it in turn order still in the game (T3's `pending_sender`).
pub fn pending_peace_sender(state: &GameState) -> Option<PlayerId> {
    let mover = state.settings.current_player_turn_id;
    let tribe = state.tribes.get(&mover)?;
    others_in_turn_order(state, mover).into_iter().find(|&q| {
        tribe.relations.get(&q).is_some_and(|r| r.has_offered_peace) && is_alive(state, q)
    })
}

/// The start of `owner`'s turn, for diplomacy (T3's `diplomacy::start_turn`, the game's "check diplomacy"): offers from
/// players no longer in the game are dropped, and each cool-down of `owner`'s ends on its own clock, towards a player
/// before it in turn order once the break is in an earlier turn, towards one after it once the break is two turns back.
pub fn start_turn(state: &mut GameState, owner: PlayerId) -> UndoCallback {
    let turn = state.settings.turn;
    let Some(tribe) = state.tribes.get(&owner) else {
        return noop_undo();
    };
    let mut changes: Vec<(PlayerId, bool, bool)> = Vec::new();
    for (&q, r) in tribe.relations.iter() {
        if q == owner {
            continue;
        }
        let drop_offer = r.has_offered_peace && !is_alive(state, q);
        let broken = r.last_peace_broken_turn;
        let end_cool_down = r.truce_breaker != 0
            && ((q < owner && broken < turn) || (q > owner && broken + 1 < turn));
        if drop_offer || end_cool_down {
            changes.push((q, drop_offer, end_cool_down));
        }
    }
    chain_undos(
        changes
            .into_iter()
            .map(|(q, drop_offer, end_cool_down)| {
                update_relation(state, owner, q, false, |r| {
                    if drop_offer {
                        r.has_offered_peace = false;
                    }
                    if end_cool_down {
                        r.truce_breaker = 0;
                    }
                })
            })
            .collect(),
    )
}

/// The end of `owner`'s turn, for diplomacy (T3's `core::end_turn`): each of its cool-downs ends, so the breaker of a
/// peace is free again from its next turn and the other side's cool-down lasts through its own turn.
pub fn end_turn(state: &mut GameState, owner: PlayerId) -> UndoCallback {
    let others: Vec<PlayerId> = state.tribes.get(&owner).map_or_else(Vec::new, |t| {
        t.relations
            .iter()
            .filter(|(_, r)| r.truce_breaker != 0)
            .map(|(&q, _)| q)
            .collect()
    });
    chain_undos(
        others
            .into_iter()
            .map(|q| update_relation(state, owner, q, false, |r| r.truce_breaker = 0))
            .collect(),
    )
}
