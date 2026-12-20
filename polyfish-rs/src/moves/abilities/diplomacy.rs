//! Diplomacy move implementation (Break Peace, Peace Response, Establish Embassy)
//!
//! Rules v123 (Polytopia-Bot plan 11, rows D1 to D5; T3's `diplomacy.rs`): an embassy is a relation, not a building,
//! and has no destroy action; peace offers and their answers exist behind the game setting `peace_offers` (off by
//! default); breaking peace starts a cool-down, disbands the breaker's units in the other's territory and exhausts its
//! other units.

use crate::actions::diplomacy::{
    embassy_cost, is_alive, others_in_turn_order, pending_peace_sender, update_relation,
};
use crate::actions::{UndoCallback, chain_undos, require_stars, spend_stars};
use crate::moves::{Move, MoveResult};
use crate::states::GameState;
use crate::states::PlayerId;
use crate::types::{AbilityType, MoveType, TechnologyType, UnitEffect};

/// Both players' connections after their relation changed (T3: the update routes and update city connections actions
/// queued by breaking peace or accepting it).
fn update_both_connections(state: &mut GameState, a: PlayerId, b: PlayerId) -> UndoCallback {
    chain_undos(vec![
        crate::actions::connection::update_capital_connections(state, a),
        crate::actions::connection::update_capital_connections(state, b),
    ])
}

// --- Break Peace ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakPeaceMove {
    pub opponent_id: PlayerId,
}

impl BreakPeaceMove {
    pub fn new(opponent_id: PlayerId) -> Self {
        Self { opponent_id }
    }
}

impl Move for BreakPeaceMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let pov_id = state.settings.current_player_turn_id;
        let target_id = self.opponent_id;
        let turn = state.settings.turn;
        let mut undos = Vec::new();

        // Rules v123 (Polytopia-Bot plan 11, row D4; T3's break peace action): both relations leave peace for the
        // cool-down, which records the breaker and the turn.
        for (a, b) in [(pov_id, target_id), (target_id, pov_id)] {
            undos.push(update_relation(state, a, b, true, |r| {
                r.state = 0;
                r.truce_breaker = pov_id;
                r.last_peace_broken_turn = turn;
            }));
        }

        // The breaker's units in the other player's territory are disbanded: no refund, no spores, counted as casualties.
        let doomed: Vec<usize> = state.tribes.get(&pov_id).map_or_else(Vec::new, |t| {
            let mut doomed: Vec<(i32, usize)> = t
                .units
                .iter()
                .enumerate()
                .filter(|(_, u)| {
                    state
                        .tiles
                        .get(&u.coords.idx)
                        .is_some_and(|tile| tile.owner == target_id)
                })
                .map(|(i, u)| (u.coords.idx, i))
                .collect();
            doomed.sort_unstable();
            doomed.into_iter().map(|(_, i)| i).collect()
        });
        let mut by_index = doomed;
        by_index.sort_unstable_by(|a, b| b.cmp(a));
        for unit_idx in by_index {
            let poisoned = state
                .tribes
                .get_mut(&pov_id)
                .is_some_and(|t| t.units[unit_idx].effects.remove(&UnitEffect::Poison));
            if poisoned {
                undos.push(Box::new(move |s: &mut GameState| {
                    if let Some(u) = s
                        .tribes
                        .get_mut(&pov_id)
                        .and_then(|t| t.units.get_mut(unit_idx))
                    {
                        u.effects.insert(UnitEffect::Poison);
                    }
                }) as UndoCallback);
            }
            undos.push(crate::actions::units::remove_unit_counted(
                state, pov_id, unit_idx, None, None, true,
            ));
        }

        // Every other unit of the breaker is done for the turn; the turn itself goes on.
        let count = state.tribes.get(&pov_id).map_or(0, |t| t.units.len());
        for unit_idx in 0..count {
            undos.push(crate::actions::end_unit_turn(state, pov_id, unit_idx));
        }

        undos.push(update_both_connections(state, pov_id, target_id));
        Ok(MoveResult {
            undo: chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Break peace with tribe {}", self.opponent_id)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "src": self.opponent_id,
        })
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.opponent_id as usize)
    }

    #[inline]
    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::BreakPeace)
    }
}

pub fn generate_break_peace_moves(state: &GameState, moves: &mut Vec<Box<dyn Move>>) {
    let pov_id = state.settings.current_player_turn_id;
    if let Some(tribe) = state.tribes.get(&pov_id) {
        for other_id in others_in_turn_order(state, pov_id) {
            if tribe.known_players.contains(&other_id)
                && is_alive(state, other_id)
                && crate::functions::is_at_peace(state, pov_id, other_id)
            {
                moves.push(Box::new(BreakPeaceMove::new(other_id)));
            }
        }
    }
}

// --- Peace Request Response ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeaceRequestResponse {
    pub opponent_id: PlayerId,
    pub accepted: i32,
}

impl PeaceRequestResponse {
    pub fn new(opponent_id: PlayerId, accepted: i32) -> Self {
        Self {
            opponent_id,
            accepted,
        }
    }
}

impl Move for PeaceRequestResponse {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let pov_id = state.settings.current_player_turn_id;
        let opp_id = self.opponent_id; // the tribe who sent the request
        let accepted = self.accepted == 1;
        let mut undos = Vec::new();

        // Rules v123 (Polytopia-Bot plan 11, row D2; T3's peace request response action): accepting makes peace both
        // ways, which ends a cool-down; either answer clears the offer.
        undos.push(update_relation(state, pov_id, opp_id, true, |r| {
            if accepted {
                r.state = 1;
                r.truce_breaker = 0;
            }
            r.has_offered_peace = false;
        }));
        if accepted {
            undos.push(update_relation(state, opp_id, pov_id, true, |r| {
                r.state = 1;
                r.truce_breaker = 0;
            }));
            undos.push(update_both_connections(state, pov_id, opp_id));
        }

        Ok(MoveResult {
            undo: chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!(
            "Peace request {} {}",
            self.opponent_id,
            if self.accepted == 1 {
                "accepted"
            } else {
                "rejected"
            }
        )
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "target": self.accepted, // target = did we accept?
            "src": self.opponent_id, // source = who sent the request?
        })
    }

    #[inline]
    fn target_idx(&self) -> Result<usize, String> {
        Ok(self.accepted as usize)
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.opponent_id as usize)
    }

    #[inline]
    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::PeaceRequestResponse)
    }
}

// --- Establish Embassy ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EstablishEmbassyMove {
    pub target_index: i32,
    pub opponent_id: PlayerId,
}

impl EstablishEmbassyMove {
    pub fn new(target_index: i32, opponent_id: PlayerId) -> Self {
        Self {
            target_index,
            opponent_id,
        }
    }
}

impl Move for EstablishEmbassyMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let pov_id = state.settings.current_player_turn_id;
        let opp_id = self.opponent_id;
        // Rules v123 (Polytopia-Bot plan 11, row D3; T3's establish embassy command): 4 stars plus 2 per embassy the
        // builder already has; the embassy is a relation, and the host's capital stays a plain city.
        let cost = embassy_cost(state, pov_id);
        require_stars(state, cost, "establish embassy")?;

        let mut undos = Vec::new();
        undos.push(spend_stars(state, cost));
        undos.push(update_relation(state, pov_id, opp_id, true, |r| {
            r.embassy_level = 1
        }));

        // The host meets the builder (star exchange included); a host with Diplomacy meeting it now explores the
        // builder's capital.
        let new_meet = state
            .tribes
            .get(&opp_id)
            .is_some_and(|t| !t.known_players.contains(&pov_id));
        undos.push(crate::actions::meet_tribe(state, opp_id, pov_id));
        let host_has_diplomacy = state.tribes.get(&opp_id).is_some_and(|t| {
            crate::settings::technology::has_technology(&t.tech_vanilla, TechnologyType::Diplomacy)
        });
        if new_meet && host_has_diplomacy {
            let capital: Vec<i32> = state
                .tiles
                .iter()
                .filter(|(_, t)| t.capital_of == pov_id)
                .map(|(&i, _)| i)
                .collect();
            undos.push(crate::actions::discovery::explore_for(
                state, opp_id, capital,
            ));
        }

        // The builder explores the host's capital and the tiles around it.
        let mut around = crate::functions::get_adjacent_indices(state, self.target_index, 1);
        around.push(self.target_index);
        undos.push(crate::actions::discovery::explore_for(
            state, pov_id, around,
        ));

        Ok(MoveResult {
            undo: chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!(
            "Establish embassy in tribe {} at {}",
            self.opponent_id, self.target_index
        )
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "target": self.target_index,
            "src": self.opponent_id,
        })
    }

    #[inline]
    fn target_idx(&self) -> Result<usize, String> {
        Ok(self.target_index as usize)
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.opponent_id as usize)
    }

    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::EstablishEmbassy)
    }
}

// --- Peace Treaty (Offer) ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeaceTreatyMove {
    pub target_index: i32,
    pub opponent_id: PlayerId,
}

impl PeaceTreatyMove {
    pub fn new(target_index: i32, opponent_id: PlayerId) -> Self {
        Self {
            target_index,
            opponent_id,
        }
    }
}

impl Move for PeaceTreatyMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let pov_id = state.settings.current_player_turn_id;
        let opp_id = self.opponent_id;

        // SIGN PEACE TREATY is an offer: the other player answers it at the start of its turn
        // (Rules v123, Polytopia-Bot plan 11, row D1; T3's peace treaty action).
        let undo = update_relation(state, opp_id, pov_id, true, |r| r.has_offered_peace = true);

        Ok(MoveResult {
            undo,
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Sign peace treaty with tribe {}", self.opponent_id)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "target": self.target_index,
            "src": self.opponent_id,
        })
    }

    #[inline]
    fn target_idx(&self) -> Result<usize, String> {
        Ok(self.target_index as usize)
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.opponent_id as usize)
    }

    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::PeaceTreaty)
    }
}

// --- Destroy Embassy ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DestroyEmbassyMove {
    pub target_index: i32,
    pub opponent_id: PlayerId,
}

impl DestroyEmbassyMove {
    pub fn new(target_index: i32, opponent_id: PlayerId) -> Self {
        Self {
            target_index,
            opponent_id,
        }
    }
}

impl Move for DestroyEmbassyMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        // Rules v123 (Polytopia-Bot plan 11, row D3): never generated (an embassy ends only through a hostile action or
        // the loss of the capital); kept so that the action identity still decodes. It ends the relation alone.
        let pov_id = state.settings.current_player_turn_id;
        let opp_id = self.opponent_id;
        let undo = update_relation(state, pov_id, opp_id, false, |r| r.embassy_level = 0);

        Ok(MoveResult {
            undo,
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!(
            "Destroy embassy with tribe {} at {}",
            self.opponent_id, self.target_index
        )
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "target": self.target_index,
            "src": self.opponent_id,
        })
    }

    #[inline]
    fn target_idx(&self) -> Result<usize, String> {
        Ok(self.target_index as usize)
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.opponent_id as usize)
    }

    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::DestroyEmbassy)
    }
}

/// Rules v123 (Polytopia-Bot plan 11, rows D1 to D4; T3's `diplomacy::legal`): towards each player the mover has met
/// and who is still in the game, in turn order: break peace while at peace; an embassy with Diplomacy, none there yet,
/// the other holding its own capital and stars for the cost; with the setting `peace_offers`, a peace offer with Strategy
/// while not at peace and no offer is waiting either way. A waiting offer is answered first (`generate_peace_answers`).
pub fn generate_diplomacy_moves(state: &GameState, moves: &mut Vec<Box<dyn Move>>) {
    let pov_id = state.settings.current_player_turn_id;
    let tribe = match state.tribes.get(&pov_id) {
        Some(t) => t,
        None => return,
    };

    let has_tech = |tech| crate::settings::technology::has_technology(&tribe.tech_vanilla, tech);
    let has_diplomacy = has_tech(TechnologyType::Diplomacy);
    let may_offer = state.settings.peace_offers && has_tech(TechnologyType::Strategy);
    let cost = embassy_cost(state, pov_id);

    for other_id in others_in_turn_order(state, pov_id) {
        if !tribe.known_players.contains(&other_id) || !is_alive(state, other_id) {
            continue;
        }
        let relation = tribe.relations.get(&other_id);
        let at_peace = relation.is_some_and(|r| r.state == 1);
        if at_peace {
            moves.push(Box::new(BreakPeaceMove::new(other_id)));
        }
        if has_diplomacy && !relation.is_some_and(|r| r.embassy_level > 0) && tribe.stars >= cost {
            if let Some(other_capital) = crate::functions::get_capital_city(state, other_id) {
                moves.push(Box::new(EstablishEmbassyMove::new(
                    other_capital.idx,
                    other_id,
                )));
            }
        }
        if may_offer && !at_peace {
            let offered_to_us = relation.is_some_and(|r| r.has_offered_peace);
            let offered_by_us = state
                .tribes
                .get(&other_id)
                .and_then(|t| t.relations.get(&pov_id))
                .is_some_and(|r| r.has_offered_peace);
            if !offered_to_us && !offered_by_us {
                let own_capital =
                    crate::functions::get_best_capital(state, pov_id).map_or(0, |c| c.idx);
                moves.push(Box::new(PeaceTreatyMove::new(own_capital, other_id)));
            }
        }
    }
}

/// Rules v123 (Polytopia-Bot plan 11, row D2; T3's `masks`): while a peace offer waits for the mover, answering it is
/// all the mover may do (besides resigning): decline, or accept if the setting `peace_offers` is on. Returns whether
/// an offer was waiting.
pub fn generate_peace_answers(state: &GameState, moves: &mut Vec<Box<dyn Move>>) -> bool {
    let Some(sender) = pending_peace_sender(state) else {
        return false;
    };
    moves.push(Box::new(PeaceRequestResponse::new(sender, 0)));
    if state.settings.peace_offers {
        moves.push(Box::new(PeaceRequestResponse::new(sender, 1)));
    }
    true
}
