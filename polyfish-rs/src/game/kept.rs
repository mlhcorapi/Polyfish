// Added in the mlhcorapi/Polyfish fork, 2026-12-20 (Polytopia-Bot plan 13, S1 and S2): state stamps, kept
// decisions and shadow mode, so that a search can keep a state's legal list instead of rebuilding it.
// Modified 2026-12-22 (Polytopia-Bot plan 13, S15): a kept list also keeps, per move simulated from it, the step's
// path, the explored check's answer and whether capital vision and the monument check changed anything, so that
// simulating the same move from the same state again reads them.
// Modified 2026-12-22 (Polytopia-Bot plan 13, S17): `KeptMove`, one action's legality and move without the list; a
// child's stamp names the move by its action, not by its index, so both ways reach the same stamp.
//! Keeping a legal list between calls.
//!
//! [`Game::simulate`] builds the whole legal list to find the action it applies, and every legality check builds it
//! again. A search that holds a state's list can apply moves from it with [`Game::simulate_kept`] instead, without a
//! rebuild, as Polyfish's own agents do with the crate-internal `simulate_generated`.
//!
//! **Stamps.** Every [`GameState`] carries a 128-bit [`StateStamp`] that names its content for this process. It is
//! never serialized, never shown by `Debug` (it prints the same text for every stamp), and a clone keeps it:
//! - a state made by `GameState::default()` or deserialized is *unnamed* ([`StateStamp::UNNAMED`], a constant, so
//!   the map generator never reaches the counter below: the fork's Aeneas proofs of it allow no atomics). The
//!   engine's own constructors ([`Game::new`], [`Game::from_json`], [`Game::post_load`], `research::observation`)
//!   and [`Game::decision`] name it; a list kept from an unnamed state is never current, so [`Game::simulate_kept`]
//!   refuses it;
//! - [`Game::restamp`] draws a fresh stamp from a process-wide counter;
//! - simulating a move from a list ([`Game::simulate`], [`Decision::simulate_index`], [`Game::simulate_kept`]) gives
//!   the child the stamp `hash(parent stamp, the move's action, the rotation)`: the same path from the same root always
//!   gives the same stamp, and copies that took the same path share it. Two moves of one list with the same action are
//!   the same move twice (Polaris's Break Ice), so they may share a stamp; shadow mode checks it;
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
//! **Shadow mode** (after polybots-engine's `shadow`): a process-wide switch, off by default. While it is on, every
//! [`Game::simulate_kept`] also builds the list in full and compares it with the kept one, move for move and in order,
//! and panics with a message that starts `shadow:` at the first difference. Every [`Game::kept_move`] is compared with
//! the full list in the same way. It costs at least a full build per call, so it is for tests and gates, not for
//! counted runs.
//!
//! **Move memos** (plan 13, S15). What a move's simulation computes from the state it starts from and the move alone
//! is the same every time that move is simulated from that state, and a stamp names the state. So a kept list keeps,
//! for each move simulated from it, such answers: the path of the step's unit (the first path search the move makes,
//! with its unit, start and target), the explored check of rules v123 row E5 (whether the move changed the number of
//! explorations), and whether capital vision and the monument check after the move changed anything. A later
//! [`Game::simulate_kept`] of the same move from the same state reads them instead of searching the path again,
//! walking the board twice, and making checks that it knows change nothing. While shadow mode is on, every answer read from a memo is
//! computed again and compared, and a difference panics with a message that starts `shadow:`.

use super::{Action, ActionError, Game, TurnRotation};
use crate::actions::UndoCallback;
use crate::moves::Move;
use crate::states::{GameState, PlayerId, UnitState};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The content name of a game state for this process (see the module documentation).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct StateStamp(u128);

static NEXT_ROOT: AtomicU64 = AtomicU64::new(1);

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
        let n = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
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
    /// The memos of the moves simulated from this list, by index (plan 13, S15). Few moves of a list are simulated,
    /// so a short list searched in order.
    memos: Mutex<Vec<(u32, MoveMemo)>>,
}

/// One action's answer from a state's legal list, made without the list and kept with the state's stamp
/// ([`Game::kept_move`]; plan 13, S17).
pub struct KeptMove {
    stamp: StateStamp,
    /// The list's moves with this action: none, one, or the same move more than once.
    moves: Vec<Box<dyn Move>>,
    memo: Mutex<Option<MoveMemo>>,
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

/// Plan 13, S15: what simulating one move from one state computed that depends only on that state and the move.
#[derive(Clone, Default)]
struct MoveMemo {
    /// The move's first path search: its unit (owner and index), start and target, and the path the step takes.
    path: Option<(PathKey, Vec<i32>)>,
    answers: MoveAnswers,
}

/// Plan 13, S15: the answers [`Game::simulate_generated_memo`] takes from a move memo, and leaves in it.
#[derive(Clone, Copy, Default)]
pub(crate) struct MoveAnswers {
    /// The explored check of rules v123 row E5: whether the move changed the number of (tile, explorer) pairs.
    pub(crate) explored: Option<bool>,
    /// Whether capital vision explored anything after the move.
    pub(crate) vision: Option<bool>,
    /// Whether any player earned a monument after the move.
    pub(crate) monuments: Option<bool>,
}

/// Plan 13, S15: runs `step` unless the memo knows that it changes nothing, and notes whether it changed anything. In
/// shadow mode it always runs, and an answer that differs from the memo's panics.
pub(crate) fn unless_known_noop(
    known: &mut Option<bool>,
    what: &str,
    step: impl FnOnce() -> Option<UndoCallback>,
) -> UndoCallback {
    if *known == Some(false) && !shadow() {
        return Box::new(|_| {});
    }
    let undo = step();
    let changed = undo.is_some();
    if shadow() {
        assert!(
            known.is_none_or(|k| k == changed),
            "shadow: the memo says {what} changes {known:?}, the step says {changed}"
        );
    }
    *known = Some(changed);
    undo.unwrap_or_else(|| Box::new(|_| {}))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PathKey {
    owner: PlayerId,
    unit: usize,
    from: i32,
    to: i32,
}

/// The path memo of the move being simulated by [`Game::simulate_kept`] on this thread: what the memo held, whether
/// the move has asked for its first path, and the path it found.
struct PathSlot {
    known: Option<(PathKey, Vec<i32>)>,
    asked: bool,
    found: Option<(PathKey, Vec<i32>)>,
}

thread_local! {
    static PATH_SLOT: RefCell<Option<PathSlot>> = const { RefCell::new(None) };
}

/// Clears this thread's path slot when the simulation ends, a panic included.
struct SlotGuard;

impl Drop for SlotGuard {
    fn drop(&mut self) {
        PATH_SLOT.with(|slot| slot.borrow_mut().take());
    }
}

/// The path a commanded step of `unit` (the `unit_idx`-th unit of its owner) to `target` takes:
/// [`crate::moves::compute_shortest_path`], or the target alone where it finds none. The first such search of a move
/// simulated by [`Game::simulate_kept`] reads the move's memo when it holds the same unit, start and target, and
/// fills it otherwise (plan 13, S15).
pub(crate) fn step_path(state: &GameState, unit: &UnitState, unit_idx: usize, target: i32) -> Vec<i32> {
    let search = || crate::moves::compute_shortest_path(state, unit, target).unwrap_or_else(|| vec![target]);
    PATH_SLOT.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(slot) = slot.as_mut().filter(|s| !s.asked) else {
            return search();
        };
        slot.asked = true;
        let key = PathKey { owner: unit.owner, unit: unit_idx, from: unit.coords.idx, to: target };
        if let Some((_, path)) = slot.known.take_if(|(known, _)| *known == key) {
            // In shadow mode, the path used is compared with a fresh search's.
            if shadow() {
                let fresh = search();
                assert!(
                    fresh == path,
                    "shadow: the memo's path {path:?} of the unit at {} to {target} differs from a fresh search's {fresh:?}",
                    key.from
                );
            }
            return path;
        }
        let path = search();
        slot.found = Some((key, path.clone()));
        path
    })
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

    /// Plan 13, S15, for tests and telemetry: how many moves of this list hold a memo, and how many of those hold a
    /// path.
    pub fn memo_counts(&self) -> (usize, usize) {
        let memos = self.inner.memos.lock().unwrap_or_else(|e| e.into_inner());
        (memos.len(), memos.iter().filter(|(_, m)| m.path.is_some()).count())
    }

    /// Plan 13, S15, for tests and telemetry: how many moves of this list hold a memo whose answer is "changed" for
    /// the explored check, capital vision and the monument check, in that order.
    pub fn memo_changes(&self) -> [usize; 3] {
        let memos = self.inner.memos.lock().unwrap_or_else(|e| e.into_inner());
        let count = |f: fn(&MoveAnswers) -> Option<bool>| memos.iter().filter(|(_, m)| f(&m.answers) == Some(true)).count();
        [count(|a| a.explored), count(|a| a.vision), count(|a| a.monuments)]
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
                memos: Mutex::new(Vec::new()),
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
        // Plan 13, S15: the move's memo, if it was simulated from this state before.
        let key = index as u32;
        let memo = {
            let memos = kept.inner.memos.lock().unwrap_or_else(|e| e.into_inner());
            memos.iter().find(|(i, _)| *i == key).map(|(_, m)| m.clone())
        };
        let (undo, learned) = self.simulate_with_memo(selected.as_ref(), kept.stamp(), rotation, memo)?;
        if let Some(memo) = learned {
            let mut memos = kept.inner.memos.lock().unwrap_or_else(|e| e.into_inner());
            match memos.iter_mut().find(|(i, _)| *i == key) {
                Some((_, m)) => *m = memo,
                None => memos.push((key, memo)),
            }
        }
        Ok(undo)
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
        KeptMove { stamp: self.state._stamp, moves, memo: Mutex::new(None) }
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
        let memo = kept.memo.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (undo, learned) = self.simulate_with_memo(selected.as_ref(), kept.stamp, rotation, memo)?;
        if learned.is_some() {
            *kept.memo.lock().unwrap_or_else(|e| e.into_inner()) = learned;
        }
        Ok(undo)
    }

    /// Simulates `selected`, a move of the state named `parent`, reading its memo, and gives the child its stamp. Also
    /// returns the memo to keep, when this simulation found something it did not hold (plan 13, S15).
    fn simulate_with_memo(
        &mut self,
        selected: &dyn Move,
        parent: StateStamp,
        rotation: TurnRotation,
        memo: Option<MoveMemo>,
    ) -> Result<(UndoCallback, Option<MoveMemo>), ActionError> {
        let action = Action::from_move(selected).expect("generated move has an action identity");
        let had_memo = memo.is_some();
        let mut memo = memo.unwrap_or_default();
        let known_path = memo.path.is_some();
        PATH_SLOT.with(|slot| {
            *slot.borrow_mut() = Some(PathSlot { known: memo.path.take(), asked: false, found: None });
        });
        let guard = SlotGuard;
        let undo = self.simulate_generated_memo(selected, Some(rotation), &mut memo.answers);
        let slot = PATH_SLOT.with(|slot| slot.borrow_mut().take());
        drop(guard);
        let undo = undo.ok_or(ActionError::ExecutionFailed)?;
        self.state._stamp = parent.child(&action, rotation);
        // Keep what this simulation found that the memo did not hold.
        let found = slot.and_then(|s| s.found);
        let learned = (!had_memo || (!known_path && found.is_some())).then(|| {
            memo.path = found;
            memo
        });
        Ok((undo, learned))
    }
}
