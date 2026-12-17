// Added in the mlhcorapi/Polyfish fork, 2026-12-16: operation counters for search-cost reporting.
// Extended 2026-12-17 (Polytopia-Bot plan amendment 14): copies, evaluations, move scorings and search iterations,
// self-time profiling, and a priced stop meter, after MAGAT's `magat.meter.Meter`.
//! Thread-local counts of the operations a search pays for, their self-time when profiling, and an optional
//! priced budget that the Expert and heuristic MCTS searches stop on.
//!
//! Compiled only with the `op-counters` feature. With the feature off, this module and every call site that
//! touches it are absent, so the engine is the same code as without it. Nothing here changes game state, and with
//! no meter armed [`exhausted`] is always false, so every search plays exactly as without the feature.
//!
//! **Counts** are exact and always kept. **Nanoseconds** are kept only while [`set_profile`] is on, as self-time:
//! an operation nested inside another (a legal-move generation inside an End Turn simulation) is subtracted from
//! its parent, so no nanosecond is priced twice (as MAGAT's `Meter.Span`). **The meter** prices the counts made
//! since [`arm`] and reports [`exhausted`] once they reach the limit.

use std::cell::{Cell, RefCell};
use std::time::Instant;

/// Legal-move generations (`moves::generate_legal_moves`).
pub const LEGAL: usize = 0;
/// Committed moves (`Game::play_generated`, including Expert's rollouts).
pub const PLAY: usize = 1;
/// Simulated moves (`Game::simulate_generated`, `Game::simulate`).
pub const SIMULATE: usize = 2;
/// State copies made by a search: `research::observation`, and each Expert rollout's clone of its root.
pub const COPY: usize = 3;
/// Position evaluations by a search: Expert's `fitness`, heuristic MCTS's `evaluate_state` at a rollout's end.
pub const EVAL: usize = 4;
/// Heuristic MCTS's greedy rollout scoring one move (`ai::scoring::score_move`).
pub const SCORE: usize = 5;
/// One search iteration's own bookkeeping, nested operations excluded: a heuristic MCTS iteration (selection,
/// expansion, backup), or one Expert rolling-horizon rollout (mutation, candidate ordering, result checks, dropping
/// the trial copy).
pub const ITERATION: usize = 6;
/// The number of kinds.
pub const KINDS: usize = 7;
/// Their names, in index order.
pub const NAMES: [&str; KINDS] = ["legal", "play", "simulate", "copy", "eval", "score", "iteration"];

thread_local! {
    static COUNTS: [Cell<u64>; KINDS] = const { [const { Cell::new(0) }; KINDS] };
    static NANOS: [Cell<u64>; KINDS] = const { [const { Cell::new(0) }; KINDS] };
    static PROFILE: Cell<bool> = const { Cell::new(false) };
    /// Open spans' child time, innermost last.
    static STACK: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static METER: RefCell<Option<StopMeter>> = const { RefCell::new(None) };
}

/// The counts on this thread since the last [`reset`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OpCounts {
    /// Calls of `moves::generate_legal_moves`.
    pub legal_generations: u64,
    /// Calls of `Game::play_generated` (committed moves, including Expert's rollouts).
    pub plays: u64,
    /// Calls of the simulate path (`Game::simulate_generated` and `Game::simulate`).
    pub simulates: u64,
    /// State copies made by a search.
    pub copies: u64,
    /// Position evaluations made by a search.
    pub evals: u64,
    /// Moves scored by heuristic MCTS's rollouts.
    pub scores: u64,
    /// Search iterations: heuristic MCTS iterations and Expert rollouts.
    pub iterations: u64,
}

impl OpCounts {
    /// The counts accumulated between `earlier` and `self`.
    pub fn since(&self, earlier: &OpCounts) -> OpCounts {
        OpCounts {
            legal_generations: self.legal_generations - earlier.legal_generations,
            plays: self.plays - earlier.plays,
            simulates: self.simulates - earlier.simulates,
            copies: self.copies - earlier.copies,
            evals: self.evals - earlier.evals,
            scores: self.scores - earlier.scores,
            iterations: self.iterations - earlier.iterations,
        }
    }

    /// The counts in kind order ([`NAMES`]).
    pub fn as_array(&self) -> [u64; KINDS] {
        [
            self.legal_generations,
            self.plays,
            self.simulates,
            self.copies,
            self.evals,
            self.scores,
            self.iterations,
        ]
    }

    fn from_array(a: [u64; KINDS]) -> OpCounts {
        OpCounts {
            legal_generations: a[LEGAL],
            plays: a[PLAY],
            simulates: a[SIMULATE],
            copies: a[COPY],
            evals: a[EVAL],
            scores: a[SCORE],
            iterations: a[ITERATION],
        }
    }
}

fn counts_array() -> [u64; KINDS] {
    COUNTS.with(|c| std::array::from_fn(|k| c[k].get()))
}

/// Read this thread's counts.
pub fn snapshot() -> OpCounts {
    OpCounts::from_array(counts_array())
}

/// Set this thread's counts and nanoseconds to zero.
pub fn reset() {
    COUNTS.with(|c| c.iter().for_each(|x| x.set(0)));
    NANOS.with(|c| c.iter().for_each(|x| x.set(0)));
}

/// Turn self-time profiling on or off for this thread.
pub fn set_profile(on: bool) {
    PROFILE.with(|p| p.set(on));
}

/// This thread's self-time nanoseconds per kind since the last [`reset`] (zero unless profiling).
pub fn nanos() -> [u64; KINDS] {
    NANOS.with(|c| std::array::from_fn(|k| c[k].get()))
}

/// The cost of one profiled span with no work inside (opened and closed), in nanoseconds, over `n` spans on this
/// thread: what profiling adds to each counted operation. It leaves no trace: the counts, nanoseconds and the
/// profiling switch are restored.
pub fn span_overhead_ns(n: usize) -> f64 {
    let counts = counts_array();
    let ns = nanos();
    let was = PROFILE.with(Cell::get);
    set_profile(true);
    let t0 = Instant::now();
    for _ in 0..n {
        let _s = span(ITERATION);
    }
    let per = t0.elapsed().as_nanos() as f64 / n.max(1) as f64;
    COUNTS.with(|c| c.iter().zip(counts).for_each(|(x, v)| x.set(v)));
    NANOS.with(|c| c.iter().zip(ns).for_each(|(x, v)| x.set(v)));
    set_profile(was);
    per
}

/// One occurrence of an operation: counted at once, and timed as self-time until dropped when profiling.
pub struct Span {
    kind: usize,
    start: Option<Instant>,
}

/// Opens a span: counts one `kind` now, and times it while profiling.
#[inline]
pub(crate) fn span(kind: usize) -> Span {
    COUNTS.with(|c| c[kind].set(c[kind].get() + 1));
    let start = if PROFILE.with(Cell::get) {
        STACK.with(|s| s.borrow_mut().push(0));
        Some(Instant::now())
    } else {
        None
    };
    Span { kind, start }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            let elapsed = start.elapsed().as_nanos() as u64;
            STACK.with(|s| {
                let mut s = s.borrow_mut();
                let children = s.pop().unwrap_or(0);
                NANOS.with(|n| {
                    let c = &n[self.kind];
                    c.set(c.get() + elapsed.saturating_sub(children));
                });
                if let Some(parent) = s.last_mut() {
                    *parent += elapsed;
                }
            });
        }
    }
}

/// Kept for the call sites of 2026-12-16: count one occurrence without timing it.
#[inline]
pub(crate) fn count_legal_generation() {
    COUNTS.with(|c| c[LEGAL].set(c[LEGAL].get() + 1));
}

#[inline]
pub(crate) fn count_play() {
    COUNTS.with(|c| c[PLAY].set(c[PLAY].get() + 1));
}

#[inline]
pub(crate) fn count_simulate() {
    COUNTS.with(|c| c[SIMULATE].set(c[SIMULATE].get() + 1));
}

/// A priced budget: the units of the counts made since it was armed.
struct StopMeter {
    prices: [f64; KINDS],
    base: [u64; KINDS],
    limit: f64,
}

/// Arms this thread's meter: from now, the counts priced at `prices` (units per occurrence, kind order) are
/// spent against `limit` units, and [`exhausted`] says when they reach it.
pub fn arm(prices: [f64; KINDS], limit: f64) {
    let base = counts_array();
    METER.with(|m| *m.borrow_mut() = Some(StopMeter { prices, base, limit }));
}

/// Disarms this thread's meter; [`exhausted`] is false again.
pub fn disarm() {
    METER.with(|m| *m.borrow_mut() = None);
}

/// True while this thread's meter is armed.
pub fn armed() -> bool {
    METER.with(|m| m.borrow().is_some())
}

/// The units spent since the meter was armed (0 when it is not).
pub fn spent() -> f64 {
    METER.with(|m| match &*m.borrow() {
        None => 0.0,
        Some(sm) => {
            let now = counts_array();
            (0..KINDS)
                .map(|k| (now[k] - sm.base[k]) as f64 * sm.prices[k])
                .sum()
        }
    })
}

/// True once an armed meter's units are spent; always false with no meter armed.
#[inline]
pub fn exhausted() -> bool {
    METER.with(|m| match &*m.borrow() {
        None => false,
        Some(sm) => {
            let now = counts_array();
            let spent: f64 = (0..KINDS)
                .map(|k| (now[k] - sm.base[k]) as f64 * sm.prices[k])
                .sum();
            spent >= sm.limit
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_count_and_meter_stops() {
        reset();
        disarm();
        assert!(!exhausted());
        let mut prices = [0.0; KINDS];
        prices[COPY] = 2.0;
        prices[EVAL] = 1.0;
        arm(prices, 5.0);
        {
            let _a = span(COPY);
            let _b = span(EVAL);
        }
        assert_eq!(spent(), 3.0);
        assert!(!exhausted());
        let _c = span(COPY);
        assert!(exhausted());
        disarm();
        assert!(!exhausted());
        assert_eq!(snapshot().copies, 2);
        assert_eq!(snapshot().evals, 1);
    }

    #[test]
    fn nested_self_time_is_subtracted() {
        reset();
        set_profile(true);
        {
            let _outer = span(SIMULATE);
            let _inner = span(LEGAL);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        set_profile(false);
        let n = nanos();
        assert!(n[LEGAL] >= 5_000_000);
        assert!(n[SIMULATE] < n[LEGAL]);
    }
}
