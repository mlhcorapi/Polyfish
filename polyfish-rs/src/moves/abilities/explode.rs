//! Modified for Polytopia-Bot (plan 11 amendment 3, Cymanti): the explosion follows polytopia-sim's `do_explode`.

use crate::PlayerId;
use crate::actions::{UndoCallback, chain_undos};
use crate::moves::{Move, MoveResult};
use crate::states::GameState;
use crate::types::{AbilityType, MoveType, UnitEffect};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExplodeMove {
    pub src_index: i32,
}

impl ExplodeMove {
    pub fn new(src_index: i32) -> Self {
        Self { src_index }
    }
}

impl Move for ExplodeMove {
    fn move_type(&self) -> MoveType {
        MoveType::Ability
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        let owner = state.settings.current_player_turn_id;
        let found = state
            .tribes
            .get(&owner)
            .is_some_and(|t| t.units.iter().any(|u| u.coords.idx == self.src_index));
        if !found {
            return Err("Unit not found".to_string());
        }
        let mut undos = Vec::new();
        // The exploding unit, then its follower, and so on down the tail.
        let mut next = Some(self.src_index);
        while let Some(tile_idx) = next {
            next = explode_one(state, owner, tile_idx, &mut undos);
        }
        Ok(MoveResult {
            undo: chain_undos(undos),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Explode unit at {}", self.src_index)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "type": self.ability_type().unwrap(),
            "src": self.src_index,
        })
    }

    #[inline]
    fn source_idx(&self) -> Result<usize, String> {
        Ok(self.src_index as usize)
    }

    #[inline]
    fn ability_type(&self) -> Result<AbilityType, String> {
        Ok(AbilityType::Explode)
    }
}

/// One unit explodes; returns the tile of its follower, which explodes next. Rules v123 (Polytopia-Bot plan 11
/// amendment 3, Cymanti), polytopia-sim's `do_explode` (version above 120):
/// - a leader loses its tail, and the unit's own follower is not promoted (it explodes in turn);
/// - spores grow on the tile (on water after Algae), whatever stands there;
/// - every unit next to it that is not its owner's and not protected takes half the battle damage, floored (Polyfish's
///   `splash_damage`), and each is a hostile action and resets the Pacifist task;
/// - the unit leaves the board at once, not as a casualty;
/// - the hits land in reverse order: each clears the victim's Boosted, Swift and Bubble; a survivor is poisoned, a
///   killed unit is a kill for the exploding player (no unit gains it) and a casualty of its own.
///
/// Before, every adjacent enemy took a flat 2 health and was poisoned, spores grew only on land without a building, and
/// the unit was a casualty.
fn explode_one(
    state: &mut GameState,
    owner: PlayerId,
    tile_idx: i32,
    undos: &mut Vec<UndoCallback>,
) -> Option<i32> {
    use crate::functions::{
        get_defense_bonus, get_unit_attack, get_unit_defense, get_unit_max_health,
    };

    let tribe = state.tribes.get(&owner)?;
    let u_idx = tribe.units.iter().position(|u| u.coords.idx == tile_idx)?;
    let unit = tribe.units[u_idx].clone();
    let follower_tile = unit
        .child_unit_idx
        .and_then(|c| tribe.units.get(c))
        .map(|c| c.coords.idx);

    // The chain is cut on both sides before the unit leaves, so removing it promotes no segment.
    if let Some(p) = unit.parent_unit_idx {
        undos.push(set_child(state, owner, p, None));
    }
    if unit.child_unit_idx.is_some() {
        undos.push(set_child(state, owner, u_idx, None));
    }

    undos.push(crate::actions::units::spawn_spores(state, tile_idx));

    let atk = get_unit_attack(state, &unit);
    let atk_max = get_unit_max_health(&unit);
    let mut hits: Vec<(PlayerId, i32, f32)> = Vec::new();
    for n in crate::functions::get_adjacent_indices(state, tile_idx, 1) {
        let Some(victim) = crate::functions::get_true_unit_at(state, n) else {
            continue;
        };
        if victim.owner == owner || crate::functions::is_protected(state, owner, victim.owner) {
            continue;
        }
        let combat = crate::actions::units::calculate_combat(
            atk,
            unit.health,
            atk_max,
            get_unit_defense(victim),
            victim.health,
            get_unit_max_health(victim),
            get_defense_bonus(state, victim),
        );
        hits.push((victim.owner, n, combat.splash_damage.floor()));
    }
    for &(victim_owner, _, _) in &hits {
        undos.push(crate::actions::diplomacy::hostile(state, victim_owner));
    }
    if !hits.is_empty()
        && let Some(t) = state.tribes.get_mut(&owner)
    {
        let old = std::mem::replace(&mut t.attacked_this_turn, true);
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(t) = s.tribes.get_mut(&owner) {
                t.attacked_this_turn = old;
            }
        }));
    }

    undos.push(crate::actions::units::remove_unit_counted(
        state, owner, u_idx, None, None, false,
    ));

    for &(victim_owner, n, damage) in hits.iter().rev() {
        let Some(vi) = state
            .tribes
            .get(&victim_owner)
            .and_then(|t| t.units.iter().position(|u| u.coords.idx == n))
        else {
            continue;
        };
        if state.settings._are_you_sure && damage > 0.0 {
            undos.push(crate::memory::note_attacked(state, victim_owner, n));
        }
        for effect in [UnitEffect::Boosted, UnitEffect::Swift, UnitEffect::Bubble] {
            undos.push(crate::actions::try_remove_effect(
                state,
                victim_owner,
                vi,
                effect,
            ));
        }
        let health = state.tribes[&victim_owner].units[vi].health;
        if damage < health {
            let tribe = state.tribes.get_mut(&victim_owner).unwrap();
            tribe.units[vi].health = health - damage;
            undos.push(Box::new(move |s: &mut GameState| {
                if let Some(u) = s
                    .tribes
                    .get_mut(&victim_owner)
                    .and_then(|t| t.units.get_mut(vi))
                {
                    u.health = health;
                }
            }));
            undos.push(crate::actions::units::poison_unit(state, victim_owner, vi));
        } else {
            undos.push(crate::actions::units::remove_unit(
                state,
                victim_owner,
                vi,
                Some(owner),
                None,
            ));
        }
    }
    follower_tile
}

/// Set a unit's follower link, with its undo.
fn set_child(
    state: &mut GameState,
    owner: PlayerId,
    unit_idx: usize,
    child: Option<usize>,
) -> UndoCallback {
    let Some(u) = state
        .tribes
        .get_mut(&owner)
        .and_then(|t| t.units.get_mut(unit_idx))
    else {
        return Box::new(|_| {});
    };
    let old = std::mem::replace(&mut u.child_unit_idx, child);
    Box::new(move |s: &mut GameState| {
        if let Some(u) = s
            .tribes
            .get_mut(&owner)
            .and_then(|t| t.units.get_mut(unit_idx))
        {
            u.child_unit_idx = old;
        }
    })
}
