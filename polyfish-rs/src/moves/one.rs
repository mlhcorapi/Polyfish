// Added in the mlhcorapi/Polyfish fork, 2026-12-22 (Polytopia-Bot plan 13, S17): one action's moves without the list.
//! The moves of the legal list that one action names, without building the list.
//!
//! A search that repairs a plan asks of most states only whether one action is legal, and then applies it.
//! [`matching_moves`] answers with the generators of that action's kind alone, called as [`super::generate_legal_moves`]
//! calls them: the same functions, after the same checks for a finished game, a waiting peace offer and a pending city
//! reward. It holds no rule of its own.

use super::{EndTurnMove, Move, OccupiedTiles};
use crate::replay::ReplayCommand as Action;
use crate::states::GameState;

/// The moves of [`super::generate_legal_moves`]'s list whose identity is `action`, in the list's order: none when the
/// action is illegal, more than one when it is ambiguous. `None` for [`Action::Resign`], which that list never holds
/// ([`crate::Game::legal_actions`] adds it).
pub(crate) fn matching_moves(state: &GameState, action: &Action) -> Option<Vec<Box<dyn Move>>> {
    if *action == Action::Resign {
        return None;
    }
    #[cfg(feature = "op-counters")]
    let _span = crate::op_counters::span(crate::op_counters::LEGAL);
    let mut moves: Vec<Box<dyn Move>> = Vec::new();
    if state.settings.might_winner.is_some() {
        return Some(moves);
    }
    let waiting = crate::moves::abilities::diplomacy::generate_peace_answers(state, &mut moves);
    if !waiting {
        crate::moves::reward::generate_reward_moves(state, &mut moves);
        if moves.is_empty() {
            moves_of_kind(state, action, &mut moves);
        }
    }
    moves.retain(|m| Action::from_move(m.as_ref()).is_ok_and(|a| a == *action));
    Some(moves)
}

/// Every move of the list that `action`'s kind and source could name (and maybe others), in the list's order.
fn moves_of_kind(state: &GameState, action: &Action, moves: &mut Vec<Box<dyn Move>>) {
    let tribe = state.tribes.get(&state.settings.current_player_turn_id);
    let units_at = |source: i32| {
        tribe.into_iter().flat_map(|t| &t.units).filter(move |u| u.coords.idx == source)
    };
    match action {
        Action::EndTurn => moves.push(Box::new(EndTurnMove)),
        Action::Capture { source, .. } => {
            for unit in units_at(*source) {
                super::unit_captures(state, unit, moves);
            }
        }
        Action::Attack { source, .. } => {
            let occupied = OccupiedTiles::new(state);
            for unit in units_at(*source) {
                super::unit_attacks(state, unit, &occupied, moves);
            }
        }
        Action::Step { source, target, .. } => {
            let occupied = OccupiedTiles::new(state);
            for unit in units_at(*source) {
                super::unit_step_to(state, unit, &occupied, *target, moves);
            }
        }
        // Units, territory tiles and players all have abilities, and an ability's source and target do not say which.
        Action::Ability { .. } => {
            if let Some(tribe) = tribe {
                for unit in &tribe.units {
                    super::unit_actions::generate_unit_action_moves_for_unit(state, tribe, unit, moves);
                }
            }
            super::forest::generate_forest_moves(state, moves);
            super::unit_actions::generate_economic_ability_moves(state, moves);
            super::diplomacy::generate_diplomacy_moves(state, moves);
        }
        Action::Summon { .. } => super::summon::generate_summon_moves(state, moves),
        Action::Upgrade { .. } => super::upgrade::generate_upgrade_moves(state, moves),
        Action::Harvest { .. } => {
            super::generate_harvest_moves(state, &OccupiedTiles::new(state), moves);
        }
        Action::Research { .. } => super::research::generate_research_moves(state, moves),
        Action::Build { .. } => {
            super::build::generate_build_moves(state, moves);
            super::build::generate_canal_moves(state, moves);
        }
        // A reward is legal only while it is pending, and `matching_moves` has then listed the rewards already.
        Action::Reward { .. } => {}
        Action::Resign => unreachable!("`matching_moves` answers it"),
    }
}
