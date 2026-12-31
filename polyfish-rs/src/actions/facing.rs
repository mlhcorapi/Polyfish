//! mlhcorapi fork (Polytopia-Bot plan 50): the way every unit faces, as in the game, after polytopia-sim's `apply.rs`.
//! Kept only while `settings.facing` is on.

use super::UndoCallback;
use crate::states::{GameState, PlayerId, UnitState};

/// The direction deltas, indexed by facing: SW, W, NW, N, NE, E, SE, S; 8 is none.
pub(crate) const DIRECTIONS: [(i32, i32); 8] = [(-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1)];

/// The nearest of the eight directions to a vector (`direction_from_vector`).
pub(crate) fn of_vector(dx: i32, dy: i32) -> i32 {
    let mut best = 0;
    let mut dir = 0;
    for (d, &(ex, ey)) in DIRECTIONS.iter().enumerate() {
        let weight = if ex * ex + ey * ey == 1 { 0x571 } else { 0x3d9 };
        let value = (ex * dx + ey * dy) * weight;
        if value > best {
            best = value;
            dir = d as i32;
        }
    }
    dir
}

/// The facing from `from` to `to` (`direction_of`).
pub(crate) fn between(size: i32, from: i32, to: i32) -> i32 {
    let (dx, dy) = (to % size - from % size, to / size - from / size);
    if dx.abs().max(dy.abs()) < 2 {
        return DIRECTIONS.iter().position(|&d| d == (dx, dy)).map_or(8, |d| d as i32);
    }
    of_vector(dx, dy)
}

fn toward_the_middle(size: i32, at: i32) -> i32 {
    of_vector(size / 2 - at % size, size / 2 - at / size)
}

/// How a new unit on `at` faces: the middle of the map, or not at all while the facings are not kept.
pub fn of_new_unit(state: &GameState, at: i32) -> i32 {
    if state.settings.facing { toward_the_middle(state.settings.size, at) } else { 0 }
}

/// The first of the tiles hit round a unit, in the game's order: from west to east, and from south to north in a column.
pub(crate) fn first_hit(state: &GameState, tiles: impl Iterator<Item = i32>) -> Option<i32> {
    let size = state.settings.size;
    tiles.min_by_key(|i| (i % size, i / size))
}

/// Turn a unit, with its undo.
pub(crate) fn turn(state: &mut GameState, owner: PlayerId, unit_idx: usize, direction: i32) -> UndoCallback {
    let Some(unit) = state.tribes.get_mut(&owner).and_then(|t| t.units.get_mut(unit_idx)) else {
        return Box::new(|_| {});
    };
    let old = std::mem::replace(&mut unit.direction, direction);
    if old == direction {
        return Box::new(|_| {});
    }
    Box::new(move |s: &mut GameState| {
        if let Some(u) = s.tribes.get_mut(&owner).and_then(|t| t.units.get_mut(unit_idx)) {
            u.direction = old;
        }
    })
}

/// Turn the unit on `at`, if there is one.
pub(crate) fn turn_at(state: &mut GameState, at: i32, direction: i32) -> UndoCallback {
    let found = state.tiles.get(&at).and_then(|t| t._unit_owner_id).and_then(|owner| {
        let i = state.tribes.get(&owner)?.units.iter().position(|u| u.coords.idx == at)?;
        Some((owner, i))
    });
    match found {
        Some((owner, i)) => turn(state, owner, i, direction),
        None => Box::new(|_| {}),
    }
}

/// Turn the units on two tiles to each other.
pub(crate) fn face_each_other(state: &mut GameState, a: i32, b: i32) -> UndoCallback {
    let size = state.settings.size;
    let undos = vec![turn_at(state, a, between(size, a, b)), turn_at(state, b, between(size, b, a))];
    super::chain_undos(undos)
}

/// The facing of a pushed unit that is part of a tail: towards its follower, its leader, or between the two.
pub(crate) fn chain(state: &GameState, unit: &UnitState) -> Option<i32> {
    let size = state.settings.size;
    let units = &state.tribes.get(&unit.owner)?.units;
    let toward = |i: usize| units.get(i).map_or(0, |u| between(size, unit.coords.idx, u.coords.idx));
    match (unit.child_unit_idx, unit.parent_unit_idx) {
        (Some(f), Some(l)) => {
            let (a, b) = (toward(l), toward(f));
            let delta = |d: i32| DIRECTIONS[(d % 8) as usize];
            let sum = (delta(a).0 + delta(b).0, delta(a).1 + delta(b).1);
            Some(if sum == (0, 0) { (a + 2) % 8 } else { of_vector(sum.0, sum.1) })
        }
        (Some(f), None) => Some(toward(f)),
        (None, Some(l)) => Some(toward(l)),
        (None, None) => None,
    }
}

/// Switch the rule on for a new match: its start units face the middle of the map.
pub fn keep(state: &mut GameState) {
    state.settings.facing = true;
    let size = state.settings.size;
    for unit in state.tribes.values_mut().flat_map(|t| &mut t.units) {
        unit.direction = toward_the_middle(size, unit.coords.idx);
    }
}
