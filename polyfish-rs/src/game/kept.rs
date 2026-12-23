// Added in the mlhcorapi/Polyfish fork, 2026-12-20 (Polytopia-Bot plan 13, S1 and S2): state stamps, kept
// decisions and shadow mode, so that a search can keep a state's legal list instead of rebuilding it.
// Modified 2026-12-22 (Polytopia-Bot plan 13, S17): `KeptMove`, one action's legality and move without the list; a
// child's stamp names the move by its action, not by its index, so both ways reach the same stamp.
// Modified 2026-12-22 (Polytopia-Bot plan 13, S26): `Trial`, a simulation taken back with the state's own name.
// Modified 2026-12-23 (Polytopia-Bot plan 13, S31): each thread numbers fresh stamps by itself.
//! Keeping a legal list between calls.
//!
//! [`Game::simulate`] builds the whole legal list to find the action it applies, and every legality check builds it
//! again. A search that holds a state's list can apply moves from it with [`Game::simulate_kept`] instead, without a
//! rebuild, as Polyfish's own agents do with the crate-internal `simulate_generated`.
//!
//! **Stamps.** Every [`GameState`] carries a 128-bit [`StateStamp`] that names its content for this process. It is
//! never serialized, never shown by `Debug` (it prints the same text for every stamp), and a clone keeps it:
//! - a state made by `GameState::default()` or deserialized is *unnamed* ([`StateStamp::UNNAMED`], a constant, so
//!   the map generator never reaches the numbers below: the fork's Aeneas proofs of it allow no atomics). The
//!   engine's own constructors ([`Game::new`], [`Game::from_json`], [`Game::post_load`], `research::observation`)
//!   and [`Game::decision`] name it; a list kept from an unnamed state is never current, so [`Game::simulate_kept`]
//!   refuses it;
//! - [`Game::restamp`] draws a fresh stamp, one that no other state of this process has had;
//! - simulating a move from a list ([`Game::simulate`], [`Decision::simulate_index`], [`Game::simulate_kept`]) gives
//!   the child the stamp `hash(parent stamp, the move's action, the rotation)`: the same path from the same root always
//!   gives the same stamp, and copies that took the same path share it. Were an action twice in a list, both moves
//!   would have to be the same move; no list the tests make holds one twice, and shadow mode checks it;
//! - every other change made through [`Game`] (`play`, the crate-internal `simulate_generated`, every undo returned
//!   by `play` and `simulate`, [`Game::clone_for_mcts`]) draws a fresh stamp.
//!
//! Writes straight to `game.state` cannot be seen: a caller that writes the state and then wants to keep lists calls
//! [`Game::restamp`]. [`shadow`] mode catches a write that was missed.
//!
//! **One move** (plan 13, S17). [`Game::kept_move`] answers for one action what a kept list would: whether it is legal,
//! and the move it names, from the generators of its kind alone (`moves::one`). [`Game::simulate_kept_move`] applies it,
//! with the same child, stamp included, as simulating it from the list.
//!
//! **Trials** (plan 13, S26). A search that scores every action of a state one ply deep needs each child only until it is
//! scored. On one copy of the state, [`Game::try_kept`] simulates a move of the kept list and [`Game::take_back`] undoes
//! it and gives the copy the state's stamp back, so that the same list serves the next move without another copy. An
//! undo restores every value, but a building or resource it puts back goes to the end of its map: `take_back` puts such
//! a map's order right from the state itself, so that nothing can depend on what was tried before. An undo made any
//! other way still draws a fresh stamp. In shadow mode the copy is compared with the state, field for field.
//!
//! **Shadow mode** (after polybots-engine's `shadow`): a process-wide switch, off by default. While it is on, every
//! [`Game::simulate_kept`] also builds the list in full and compares it with the kept one, move for move and in order,
//! and panics with a message that starts `shadow:` at the first difference. Every [`Game::kept_move`] is compared with
//! the full list in the same way. It costs at least a full build per call, so it is for tests and gates, not for
//! counted runs.

use super::{Action, ActionError, Game, TurnRotation};
use crate::actions::UndoCallback;
use crate::moves::Move;
use crate::states::GameState;
use std::cell::Cell;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The content name of a game state for this process (see the module documentation).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct StateStamp(u128);

/// The blocks of numbers that threads have taken for fresh stamps.
static BLOCKS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The number of this thread's next fresh stamp: its block in the upper half, the place in the block in the lower.
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// A number no other call in this process returns. A search takes one or more per simulated move, so with one counter
/// for the process every running game would write the same cache line tens of thousands of times a second and wait for
/// the others to let go of it. So each thread takes a block of numbers for itself, and another when that is used up.
#[inline]
fn next_number() -> u64 {
    NEXT.with(|next| {
        let mut n = next.get();
        // Place 0 of a block is never given out: it means that a block has to be taken.
        if n as u32 == 0 {
            n = ((BLOCKS.fetch_add(1, Ordering::Relaxed) + 1) << 32) | 1;
        }
        next.set(n + 1);
        n
    })
}

const K1: u64 = 0x9E37_79B9_7F4A_7C15;
const K2: u64 = 0xD1B5_4A32_D192_ED03;
const K3: u64 = 0x8CB9_2BA7_2F3D_8DD7;

#[inline]
fn mix64(mut z: u64) -> u64 {
    // SplitMix64's finalizer.
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn mix128(lo: u64, hi: u64, x: u64) -> u128 {
    let a = mix64(lo ^ mix64(hi ^ x ^ K1));
    let b = mix64(hi ^ mix64(lo ^ x ^ K2) ^ K3);
    ((b as u128) << 64) | a as u128
}

impl StateStamp {
    /// The stamp of a state no one has named yet (see the module documentation). Never current for a kept list.
    pub const UNNAMED: StateStamp = StateStamp(0);

    /// Whether this is [`StateStamp::UNNAMED`].
    #[inline]
    pub fn is_unnamed(self) -> bool {
        self.0 == 0
    }

    /// A stamp no other state of this process has had.
    pub fn fresh() -> Self {
        let n = next_number();
        // Roots are hashed with a tag no child index reaches (children use index < 2^32).
        StateStamp(mix128(n, !0, u64::MAX))
    }

    /// The stamp of the state reached from this one by the move at `index` of its list, under `rotation`.
    #[inline]
    pub fn child(self, action: &Action, rotation: TurnRotation) -> Self {
        let mut hasher = StampHasher { lo: self.0 as u64, hi: (self.0 >> 64) as u64 };
        hasher.write_u64(match rotation {
            TurnRotation::NextPlayer => 1,
            TurnRotation::SamePlayer => 2,
        });
        action.hash(&mut hasher);
        StateStamp(((hasher.hi as u128) << 64) | hasher.lo as u128)
    }

    /// The stamp as a number (for tables and telemetry).
    pub fn value(self) -> u128 {
        self.0
    }
}

/// Feeds an action's fields to [`mix128`], word by word, from the parent's stamp.
struct StampHasher {
    lo: u64,
    hi: u64,
}

impl Hasher for StampHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(word));
        }
        self.write_u64(bytes.len() as u64);
    }

    #[inline]
    fn write_u64(&mut self, x: u64) {
        let mixed = mix128(self.lo, self.hi, x);
        self.lo = mixed as u64;
        self.hi = (mixed >> 64) as u64;
    }

    #[inline]
    fn write_u8(&mut self, x: u8) {
        self.write_u64(x as u64);
    }

    #[inline]
    fn write_u32(&mut self, x: u32) {
        self.write_u64(x as u64);
    }

    #[inline]
    fn write_i32(&mut self, x: i32) {
        self.write_u64(x as u32 as u64);
    }

    #[inline]
    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }

    fn finish(&self) -> u64 {
        self.lo ^ self.hi
    }
}

/// Unnamed: a constant, so that `GameState::default()` (which the verified map generator calls) draws nothing.
impl Default for StateStamp {
    fn default() -> Self {
        StateStamp::UNNAMED
    }
}

/// The same text for every stamp, so that `Debug` of equal states stays equal.
impl std::fmt::Debug for StateStamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StateStamp")
    }
}

static SHADOW: AtomicBool = AtomicBool::new(false);

/// Turn shadow mode on or off for the whole process.
pub fn set_shadow(on: bool) {
    SHADOW.store(on, Ordering::Relaxed);
}

/// Whether shadow mode is on.
#[inline]
pub fn shadow() -> bool {
    SHADOW.load(Ordering::Relaxed)
}

/// A state's legal list, built once and kept with the state's stamp. Cheap to clone (shared).
#[derive(Clone)]
pub struct KeptDecision {
    inner: Arc<KeptInner>,
}

struct KeptInner {
    stamp: StateStamp,
    moves: Vec<Box<dyn Move>>,
}

/// One action's answer from a state's legal list, made without the list and kept with the state's stamp
/// ([`Game::kept_move`]; plan 13, S17).
pub struct KeptMove {
    stamp: StateStamp,
    /// The list's moves with this action: none, or one (more than one is refused as ambiguous).
    moves: Vec<Box<dyn Move>>,
}

/// A simulation made to be taken back ([`Game::try_kept`], [`Game::take_back`]; plan 13, S26).
#[must_use = "the state stays the child until the trial is taken back"]
pub struct Trial {
    undo: UndoCallback,
    parent: StateStamp,
    child: StateStamp,
}

impl Trial {
    /// The stamp of the state it was made from, which taking it back restores.
    pub fn parent(&self) -> StateStamp {
        self.parent
    }
}

impl KeptMove {
    /// Whether the action is in the legal list.
    pub fn is_legal(&self) -> bool {
        !self.moves.is_empty()
    }

    /// The stamp of the state it was asked of.
    pub fn stamp(&self) -> StateStamp {
        self.stamp
    }
}

impl KeptDecision {
    /// The moves in engine order, Resign last where it is legal (as [`crate::Decision::moves`]).
    pub fn moves(&self) -> &[Box<dyn Move>] {
        &self.inner.moves
    }

    /// The stamp of the state the list was built from.
    pub fn stamp(&self) -> StateStamp {
        self.inner.stamp
    }

    /// Whether `game` is still the state this list was built from (its stamp is unchanged). Never for a list kept
    /// from an unnamed state.
    pub fn is_current(&self, game: &Game) -> bool {
        !self.inner.stamp.is_unnamed() && self.inner.stamp == game.state._stamp
    }

    /// Builds `game`'s list in full and compares it with this one, move for move and in order. `Err` names the first
    /// difference and starts with `shadow:`.
    pub fn verify(&self, game: &Game) -> Result<(), String> {
        let fresh = game.decision_moves();
        let kept = self.moves();
        for (i, (a, b)) in kept.iter().zip(fresh.iter()).enumerate() {
            let (a, b) = (format!("{a:?}"), format!("{b:?}"));
            if a != b {
                return Err(format!(
                    "shadow: kept move {i} is {a}, a fresh build has {b} (kept {} moves, fresh {})",
                    kept.len(),
                    fresh.len()
                ));
            }
        }
        if kept.len() != fresh.len() {
            return Err(format!(
                "shadow: kept {} moves, a fresh build has {}",
                kept.len(),
                fresh.len()
            ));
        }
        Ok(())
    }
}

impl Game {
    /// This state's stamp.
    pub fn stamp(&self) -> StateStamp {
        self.state._stamp
    }

    /// Gives this state a fresh stamp: call it after writing `self.state` directly, before keeping lists of it.
    pub fn restamp(&mut self) {
        self.state._stamp = StateStamp::fresh();
    }

    /// Names an unnamed state (a fresh stamp); a named one keeps its stamp.
    #[inline]
    pub fn name_if_unnamed(&mut self) {
        if self.state._stamp.is_unnamed() {
            self.restamp();
        }
    }

    /// Builds the current legal list once and keeps it with this state's stamp ([`Game::decision`]'s list). The list
    /// of an unnamed state is never current: name it first ([`Game::name_if_unnamed`]).
    pub fn kept_decision(&self) -> KeptDecision {
        KeptDecision {
            inner: Arc::new(KeptInner {
                stamp: self.state._stamp,
                moves: self.decision_moves(),
            }),
        }
    }

    /// Simulates the move at `index` of `kept`, which must be this state's list: as
    /// [`crate::Decision::simulate_index`] on a fresh decision, without building the list again. Refuses a list kept
    /// from another state with [`ActionError::StaleDecision`]. Undo in reverse order on this game's state.
    pub fn simulate_kept(
        &mut self,
        kept: &KeptDecision,
        index: usize,
        rotation: TurnRotation,
    ) -> Result<UndoCallback, ActionError> {
        if !kept.is_current(self) {
            return Err(ActionError::StaleDecision);
        }
        if self.state.settings._game_over {
            return Err(ActionError::GameOver);
        }
        if shadow() {
            if let Err(message) = kept.verify(self) {
                panic!("{message}");
            }
        }
        let selected = kept.moves().get(index).ok_or(ActionError::IllegalAction)?;
        self.simulate_named(selected.as_ref(), kept.stamp(), rotation)
    }

    /// [`Game::simulate_kept`], to be taken back with [`Game::take_back`] (plan 13, S26). The child is the same, stamp
    /// included; a refusal leaves the state as [`Game::simulate_kept`] leaves it.
    pub fn try_kept(
        &mut self,
        kept: &KeptDecision,
        index: usize,
        rotation: TurnRotation,
    ) -> Result<Trial, ActionError> {
        let undo = self.simulate_kept(kept, index, rotation)?;
        Ok(Trial { undo, parent: kept.stamp(), child: self.state._stamp })
    }

    /// Undoes `trial`, the last change made to this state, which then equals `original`, the state it is a copy of:
    /// every value (a simulation's undo restores them), the order of every map, and the stamp, so that lists kept from
    /// `original` are current again. Refuses with [`ActionError::StaleDecision`], and changes nothing, when this state is
    /// not the one the trial left or `original` is not the one it started from.
    ///
    /// # Panics
    /// In shadow mode, when the state does not equal `original`.
    pub fn take_back(&mut self, trial: Trial, original: &Game) -> Result<(), ActionError> {
        if self.state._stamp != trial.child || original.state._stamp != trial.parent {
            return Err(ActionError::StaleDecision);
        }
        (trial.undo)(&mut self.state);
        self.state._stamp = trial.parent;
        // What an undo puts back into these two maps goes to their end.
        if !self.state.structures.keys().eq(original.state.structures.keys()) {
            self.state.structures.clone_from(&original.state.structures);
        }
        if !self.state.resources.keys().eq(original.state.resources.keys()) {
            self.state.resources.clone_from(&original.state.resources);
        }
        if shadow()
            && let Some(field) = difference(&original.state, &self.state)
        {
            panic!("shadow: a trial taken back left another state ({field})");
        }
        Ok(())
    }

    /// Whether `action` is legal in this state, and the move it names, without building the list (plan 13, S17): what
    /// [`Game::kept_decision`]'s list says of it. Like a kept list, it is current while the state's stamp is unchanged.
    ///
    /// # Panics
    /// In shadow mode, when it differs from the full list.
    pub fn kept_move(&self, action: &Action) -> KeptMove {
        let moves = if self.state.settings._game_over {
            Vec::new()
        } else {
            // Resign is not in the generated list (`None`): the whole list answers for it.
            crate::moves::one::matching_moves(&self.state, action).unwrap_or_else(|| self.matching_in_full(action))
        };
        if shadow() {
            let (one, full) = (format!("{moves:?}"), self.matching_in_full(action));
            assert!(one == format!("{full:?}"), "shadow: {action:?} alone gives {one}, the full list has {full:?}");
            let same = |pair: &[Box<dyn Move>]| format!("{:?}", pair[0]) == format!("{:?}", pair[1]);
            assert!(full.windows(2).all(same), "shadow: {action:?} names different moves: {full:?}");
        }
        KeptMove { stamp: self.state._stamp, moves }
    }

    /// The moves of the full list with this action.
    fn matching_in_full(&self, action: &Action) -> Vec<Box<dyn Move>> {
        let mut moves = self.decision_moves();
        moves.retain(|m| Action::from_move(m.as_ref()).is_ok_and(|a| a == *action));
        moves
    }

    /// Simulates the one move of `kept`, which must be this state's (plan 13, S17): the same child, stamp included, and
    /// the same refusals as [`Game::simulate`] of its action. Undo in reverse order on this game's state.
    pub fn simulate_kept_move(
        &mut self,
        kept: &KeptMove,
        rotation: TurnRotation,
    ) -> Result<UndoCallback, ActionError> {
        if kept.stamp.is_unnamed() || kept.stamp != self.state._stamp {
            return Err(ActionError::StaleDecision);
        }
        if self.state.settings._game_over {
            return Err(ActionError::GameOver);
        }
        let selected = match kept.moves.as_slice() {
            [] => return Err(ActionError::IllegalAction),
            [one] => one,
            _ => return Err(ActionError::AmbiguousAction),
        };
        if shadow() {
            let action = Action::from_move(selected.as_ref()).expect("generated move has an action identity");
            let full = self.matching_in_full(&action);
            assert!(
                format!("{:?}", kept.moves) == format!("{full:?}"),
                "shadow: the kept move {selected:?} is {full:?} in a fresh build"
            );
        }
        self.simulate_named(selected.as_ref(), kept.stamp, rotation)
    }

    /// Simulates `selected`, a move of the state named `parent`, and gives the child its stamp.
    fn simulate_named(
        &mut self,
        selected: &dyn Move,
        parent: StateStamp,
        rotation: TurnRotation,
    ) -> Result<UndoCallback, ActionError> {
        let undo = self
            .simulate_generated_with_rotation(selected, Some(rotation))
            .ok_or(ActionError::ExecutionFailed)?;
        let action = Action::from_move(selected).expect("generated move has an action identity");
        self.state._stamp = parent.child(&action, rotation);
        Ok(undo)
    }
}

/// The first difference between two states: the serialized text (every field, and the order of every list and map),
/// then the fields it leaves out, except the stamp. An empty set of tiles credited in a simulation equals none.
fn difference(a: &GameState, b: &GameState) -> Option<&'static str> {
    let text = |s: &GameState| serde_json::to_string(s).expect("a game state serializes");
    if text(a) != text(b) {
        return Some("a serialized field");
    }
    let credited = |s: &GameState| {
        let sets = s.settings._sim_explored.iter().filter(|(_, tiles)| !tiles.is_empty());
        let mut all: Vec<(i32, Vec<i32>)> = sets.map(|(id, tiles)| (*id, tiles.iter().copied().collect())).collect();
        all.iter_mut().for_each(|(_, tiles)| tiles.sort_unstable());
        all.sort_unstable();
        all
    };
    if credited(a) != credited(b) {
        return Some("settings._sim_explored");
    }
    let hidden = |s: &GameState| s.tiles.values().map(|t| t._settlement_hidden_ruler).collect::<Vec<_>>();
    let frozen = |s: &GameState| s._settlement_frozen.as_ref().map(Arc::as_ptr);
    if a._settlement_view != b._settlement_view || frozen(a) != frozen(b) || hidden(a) != hidden(b) {
        return Some("the settlement view");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_fresh_stamps_are_equal() {
        // Four threads, each past the end of a block.
        let draw = || {
            let mut drawn: Vec<u64> = (0..1000).map(|_| next_number()).collect();
            NEXT.with(|next| next.set(next.get() | 0xFFFF_FF00));
            drawn.extend((0..1000).map(|_| next_number()));
            drawn
        };
        let threads: Vec<_> = (0..4).map(|_| std::thread::spawn(draw)).collect();
        let mut all: Vec<u64> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
        assert_eq!(all.len(), 8000);
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 8000);
        assert!(all.iter().all(|n| *n as u32 != 0));
        assert_ne!(StateStamp::fresh(), StateStamp::fresh());
        assert!(!StateStamp::fresh().is_unnamed());
    }

    #[test]
    fn an_action_named_twice_is_refused() {
        let mut game = Game::new();
        let mut twice = game.kept_move(&Action::EndTurn);
        let mut other = game.kept_move(&Action::EndTurn);
        twice.moves = vec![Box::new(crate::moves::EndTurnMove), Box::new(crate::moves::EndTurnMove)];
        assert!(twice.is_legal());
        assert_eq!(
            game.simulate_kept_move(&twice, TurnRotation::SamePlayer).err(),
            Some(ActionError::AmbiguousAction)
        );
        other.stamp = StateStamp::UNNAMED;
        assert_eq!(
            game.simulate_kept_move(&other, TurnRotation::SamePlayer).err(),
            Some(ActionError::StaleDecision)
        );
    }
}
