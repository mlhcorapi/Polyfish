//! Added in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 13, S11): the "did this action explore?"
//! check of rules v123 row E5, without counting every tile's explorers twice.
//!
//! `play_generated`, `simulate_generated_with_rotation` and `end_turn` ask whether the number of (tile, explorer)
//! pairs changed across an action (`Game::explored_count` before and after). Counting walks every tile and counts the
//! bits of its explorer set, twice per action. Here the "before" keeps each tile's explorer mask instead; "after"
//! first compares the masks, and only when one differs counts both sides as before. Equal masks give equal counts,
//! so the answer is the count comparison's in every case. A tile whose set holds an id past the mask takes the count
//! itself. The masks are read through `BoardTiles::values`, so `states/board_tiles.rs`, whose text the fork's
//! verification binds, is unchanged.
//!
//! Plan 13, S24 (2026-12-22): a simulated action explores nothing, so a simulation asks nothing. An action writes
//! `explorers` in two places, `actions::discovery::explore` and `actions::update_exploration`, and both leave them alone
//! unless `settings._are_you_sure` is set, which `play_generated` alone does. With the flag off the answer is "no" by
//! construction; a debug build still counts, and asserts it, in every simulation it makes.

use super::Game;
use crate::states::GameState;

/// The explorers before an action: every tile's mask, or the count where the masks do not cover the board, or nothing
/// in a simulation, which cannot explore.
pub(crate) enum ExploredBefore {
    Simulated(#[cfg(debug_assertions)] usize),
    Masks(Vec<u64>),
    Count(usize),
}

impl ExploredBefore {
    /// Before the action that is about to run on `state`: played if `_are_you_sure` is set, else simulated.
    pub(crate) fn take(state: &GameState) -> Self {
        if state.settings._are_you_sure {
            Self::of_tiles(state)
        } else {
            ExploredBefore::Simulated(
                #[cfg(debug_assertions)]
                Game::explored_count(state),
            )
        }
    }

    fn of_tiles(state: &GameState) -> Self {
        let mut overflow = false;
        let masks: Vec<u64> = state
            .tiles
            .values()
            .map(|tile| {
                let (mask, over) = tile.explorers.mask_and_overflow();
                overflow |= over;
                mask
            })
            .collect();
        if overflow {
            ExploredBefore::Count(Game::explored_count(state))
        } else {
            ExploredBefore::Masks(masks)
        }
    }

    /// `Game::explored_count(state) != Game::explored_count(before)`.
    pub(crate) fn changed(&self, state: &GameState) -> bool {
        match self {
            #[cfg(debug_assertions)]
            ExploredBefore::Simulated(count) => {
                assert_eq!(
                    Game::explored_count(state),
                    *count,
                    "a simulated action explored"
                );
                false
            }
            #[cfg(not(debug_assertions))]
            ExploredBefore::Simulated() => false,
            ExploredBefore::Masks(masks) => {
                !masks_equal(state, masks)
                    && Game::explored_count(state)
                        != masks.iter().map(|m| m.count_ones() as usize).sum::<usize>()
            }
            ExploredBefore::Count(count) => Game::explored_count(state) != *count,
        }
    }
}

/// Whether the board holds exactly these explorer masks, tile for tile in the board's order, with no set past its
/// mask. Equal masks with no overflow give equal counts, whatever the order.
fn masks_equal(state: &GameState, masks: &[u64]) -> bool {
    if state.tiles.len() != masks.len() {
        return false;
    }
    let mut differ = 0u64;
    let mut overflow = false;
    for (tile, &mask) in state.tiles.values().zip(masks) {
        let (now, over) = tile.explorers.mask_and_overflow();
        differ |= now ^ mask;
        overflow |= over;
    }
    differ == 0 && !overflow
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::{self, MatchConfig, Opponent};
    use crate::types::{MapSize, MapType, TribeType};
    use crate::{Action, TurnRotation};

    /// The masks' answer is the counts' answer, before and after every action of random games, played and simulated.
    #[test]
    fn masks_answer_as_the_counts() {
        let maps = [
            MapType::Drylands,
            MapType::Lakes,
            MapType::Continents,
            MapType::Archipelago,
            MapType::WaterWorld,
            MapType::Pangea,
        ];
        let tribes = [
            TribeType::Imperius,
            TribeType::Bardur,
            TribeType::Oumaji,
            TribeType::Kickoo,
            TribeType::Hoodrick,
            TribeType::Luxidoor,
        ];
        let mut x: u64 = 0xA076_1D64_78BD_642F;
        let mut next = move || {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let (mut checks, mut changed) = (0usize, 0usize);
        for g in 0..12usize {
            let size = if g % 2 == 0 { MapSize::Tiny } else { MapSize::Small };
            let mut game = research::new_match_on(
                size,
                maps[g % maps.len()],
                [tribes[g % tribes.len()], tribes[(g + 3) % tribes.len()]],
                950_001 + g as i64,
                MatchConfig::new(Opponent::Human, 2),
            );
            for _ply in 0..80 {
                if game.is_game_over() {
                    break;
                }
                let actions: Vec<Action> = game
                    .legal_actions()
                    .into_iter()
                    .filter(|a| *a != Action::Resign)
                    .collect();
                let action = actions[(next() as usize) % actions.len()].clone();
                // Simulated: the search's path. Nothing is explored (S24), whoever moves next.
                for rotation in [TurnRotation::NextPlayer, TurnRotation::SamePlayer] {
                    let mut sim = game.clone();
                    let before = ExploredBefore::of_tiles(&sim.state);
                    let count = Game::explored_count(&sim.state);
                    let undo = sim.simulate(&action, rotation).expect("a legal action");
                    assert_eq!(
                        Game::explored_count(&sim.state),
                        count,
                        "game {g}, simulated {action:?}"
                    );
                    assert!(!before.changed(&sim.state), "game {g}, simulated {action:?}");
                    undo(&mut sim.state);
                    assert!(!before.changed(&sim.state), "game {g}: undone");
                    checks += 1;
                }
                // Played: reveals tiles for real.
                let before = ExploredBefore::of_tiles(&game.state);
                let count = Game::explored_count(&game.state);
                let _ = game.play(&action).expect("a legal action");
                let expected = Game::explored_count(&game.state) != count;
                assert_eq!(before.changed(&game.state), expected, "game {g}, played {action:?}");
                checks += 1;
                changed += usize::from(expected);
            }
        }
        eprintln!("explored check: {checks} actions, {changed} explored");
        assert!(changed > 0 && changed < checks, "{changed} of {checks} actions explored");
    }
}
