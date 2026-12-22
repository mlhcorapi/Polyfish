// Modified in the mlhcorapi/Polyfish fork, 2026-12-16: `op_counters` module behind the `op-counters` feature.
// Modified 2026-12-20 (Polytopia-Bot plan 13): exports `KeptDecision` and `StateStamp`; 2026-12-22 (S17): `KeptMove`.
//! Polyfish - Polytopia game simulator in Rust
//!
//! This library provides a complete simulation of the Polytopia game engine,
//! translated from the original TypeScript implementation.

pub mod actions;
pub mod ai;
pub mod coords;
pub mod dotnet_rng;
pub mod fow;
pub mod functions;
pub mod game;
pub mod hash;
pub mod mapgen;
pub mod memory;
pub mod moves;
// Added in the mlhcorapi/Polyfish fork, 2026-12-16: operation counters (feature `op-counters`).
#[cfg(feature = "op-counters")]
pub mod op_counters;
pub mod prediction;
pub mod recorder;
pub mod replay;
pub mod research;
pub mod score;
pub mod settings;
pub mod settlement;
pub mod states;
pub mod training_api;
pub mod types;
pub mod version_sync;

pub use coords::Coords;
pub use game::{Action, ActionError, Decision, Game, KeptDecision, KeptMove, StateStamp, Trial, TurnRotation};
pub use states::*;
pub use types::*;
