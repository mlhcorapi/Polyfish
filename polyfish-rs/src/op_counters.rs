// Added in the mlhcorapi/Polyfish fork, 2026-12-16: operation counters for search-cost reporting.
//! Thread-local counts of the engine operations a search pays for: legal-move
//! generations and move executions (committed plays and simulations).
//!
//! Compiled only with the `op-counters` feature. With the feature off, this
//! module and every call site that bumps it are absent, so the engine is the
//! same code as without it. The counters change no game state.

use std::cell::Cell;

thread_local! {
    static LEGAL_GENERATIONS: Cell<u64> = const { Cell::new(0) };
    static PLAYS: Cell<u64> = const { Cell::new(0) };
    static SIMULATES: Cell<u64> = const { Cell::new(0) };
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
}

impl OpCounts {
    /// The counts accumulated between `earlier` and `self`.
    pub fn since(&self, earlier: &OpCounts) -> OpCounts {
        OpCounts {
            legal_generations: self.legal_generations - earlier.legal_generations,
            plays: self.plays - earlier.plays,
            simulates: self.simulates - earlier.simulates,
        }
    }
}

/// Read this thread's counts.
pub fn snapshot() -> OpCounts {
    OpCounts {
        legal_generations: LEGAL_GENERATIONS.with(Cell::get),
        plays: PLAYS.with(Cell::get),
        simulates: SIMULATES.with(Cell::get),
    }
}

/// Set this thread's counts to zero.
pub fn reset() {
    LEGAL_GENERATIONS.with(|c| c.set(0));
    PLAYS.with(|c| c.set(0));
    SIMULATES.with(|c| c.set(0));
}

#[inline]
pub(crate) fn count_legal_generation() {
    LEGAL_GENERATIONS.with(|c| c.set(c.get() + 1));
}

#[inline]
pub(crate) fn count_play() {
    PLAYS.with(|c| c.set(c.get() + 1));
}

#[inline]
pub(crate) fn count_simulate() {
    SIMULATES.with(|c| c.set(c.get() + 1));
}
