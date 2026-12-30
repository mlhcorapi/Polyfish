//! Tentacles: the Jelly's hold on the tiles around it.
//!
//! Added in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 11 amendment 3, Aquarion): polytopia-sim's
//! `update_tentacles`, `tentacle_owner`, `tentacle_hit` and `land_tentacle_hit` (`engine/apply.rs`, rules version 123).
//!
//! - **The Tentacle tiles** (from version 105): every tile loses the Tentacle effect, then every unit with Tentacles
//!   that is not frozen puts it on the eight tiles around it. The update runs after a move, a push or an advance of a
//!   unit with Tentacles, after one is trained, disbanded, frozen or killed, and at the end of a turn that thaws one.
//! - **The tentacle hit** (above version 106): a unit that ends a move, a push or an advance on a Tentacle tile takes a
//!   hit from the strongest unit with Tentacles next to it (another player's, not at peace with the mover, not frozen;
//!   the most health wins, the first in polytopia-sim's area order on a tie), the full damage of that unit's attack
//!   against it. The damage is fixed when the unit arrives and lands on whatever stands on the tile at the end of the
//!   move. Like any hit it takes the victim's Boosted, Swift and Bubble, and the hitter's Boosted.

use crate::PlayerId;
use crate::actions::{UndoCallback, chain_undos, noop_undo};
use crate::states::GameState;
use crate::types::{SkillType, TileEffect, UnitEffect};

/// The Tentacle tiles exist from this rules version (polytopia-sim's `update_tentacles`).
const VERSION_TENTACLE_TILES: i32 = 105;
/// The tentacle hit exists above this rules version (polytopia-sim's `tentacle_owner`).
const VERSION_TENTACLE_HIT: i32 = 106;

/// Whether a unit of `unit_type` has Tentacles.
pub fn has_tentacles(unit_type: crate::types::UnitType) -> bool {
    crate::settings::units::has_skill(unit_type, SkillType::Tentacles)
}

/// The tentacle update (polytopia-sim's `update_tentacles`): every tile loses the Tentacle effect, then every unit with
/// Tentacles that is not frozen puts it on the eight tiles around it. The undo restores the tiles that changed.
pub fn update_tentacles(state: &mut GameState) -> UndoCallback {
    if state.settings.version < VERSION_TENTACLE_TILES {
        return noop_undo();
    }
    let size = state.settings.size;
    let mut held = std::collections::BTreeSet::new();
    for tribe in state.tribes.values() {
        for unit in &tribe.units {
            if !unit.effects.contains(&UnitEffect::Frozen) && has_tentacles(unit.unit_type) {
                held.extend(crate::functions::adjacent_indices(size, unit.coords.idx, 1));
            }
        }
    }
    let mut changed = Vec::new();
    for (&idx, tile) in state.tiles.iter_mut() {
        let now = tile.effects.contains(&TileEffect::Tentacle);
        let want = held.contains(&idx);
        if now != want {
            if want {
                tile.effects.insert(TileEffect::Tentacle);
            } else {
                tile.effects.remove(&TileEffect::Tentacle);
            }
            changed.push((idx, now));
        }
    }
    if changed.is_empty() {
        return noop_undo();
    }
    Box::new(move |s| {
        for &(idx, had) in &changed {
            if let Some(t) = s.tiles.get_mut(&idx) {
                if had {
                    t.effects.insert(TileEffect::Tentacle);
                } else {
                    t.effects.remove(&TileEffect::Tentacle);
                }
            }
        }
    })
}

/// A tentacle hit fixed when a unit arrives: the hitting player, the tile it hits from and the damage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TentacleHit {
    pub owner: PlayerId,
    pub from: i32,
    pub damage: f32,
}

/// The neighbours of `idx` in polytopia-sim's area order (x outer, y inner), which settles ties.
fn area_order(size: i32, idx: i32) -> Vec<i32> {
    let (x, y) = (idx % size, idx / size);
    let mut out = Vec::with_capacity(8);
    for dx in -1..=1 {
        for dy in -1..=1 {
            let (nx, ny) = (x + dx, y + dy);
            if (dx != 0 || dy != 0) && nx >= 0 && ny >= 0 && nx < size && ny < size {
                out.push(ny * size + nx);
            }
        }
    }
    out
}

/// The tentacle hit on `owner`'s unit `slot`, which has just reached `to` (polytopia-sim's `tentacle_hit`): none unless
/// `to` is a Tentacle tile with an enemy tentacle unit next to it.
pub fn tentacle_hit(
    state: &GameState,
    owner: PlayerId,
    slot: usize,
    to: i32,
) -> Option<TentacleHit> {
    if state.settings.version <= VERSION_TENTACLE_HIT
        || !state
            .tiles
            .get(&to)
            .is_some_and(|t| t.effects.contains(&TileEffect::Tentacle))
    {
        return None;
    }
    let victim = state.tribes.get(&owner)?.units.get(slot)?;
    let mut best: Option<(i32, f32)> = None;
    for n in area_order(state.settings.size, to) {
        let Some(u) = crate::functions::get_unit_at(state, n) else {
            continue;
        };
        if u.owner == owner
            || crate::functions::is_at_peace(state, u.owner, owner)
            || u.effects.contains(&UnitEffect::Frozen)
            || !has_tentacles(u.unit_type)
        {
            continue;
        }
        if best.is_none_or(|(_, h)| h < u.health) {
            best = Some((n, u.health));
        }
    }
    let (from, _) = best?;
    let hitter = crate::functions::get_unit_at(state, from)?;
    let combat = crate::actions::units::calculate_combat(
        crate::functions::get_unit_attack(state, hitter),
        hitter.health,
        crate::functions::get_unit_max_health(hitter),
        crate::functions::get_unit_defense(victim),
        victim.health,
        crate::functions::get_unit_max_health(victim),
        crate::functions::get_defense_bonus(state, victim),
    );
    Some(TentacleHit {
        owner: hitter.owner,
        from,
        damage: combat.attack_damage,
    })
}

/// Land a tentacle hit on whatever stands on `to` (polytopia-sim's `land_tentacle_hit` and `perform_attack`). Returns
/// the undo and whether the unit there died.
pub fn land_tentacle_hit(state: &mut GameState, to: i32, hit: TentacleHit) -> (UndoCallback, bool) {
    let Some((victim_owner, victim_slot)) = crate::actions::flood::unit_slot(state, to) else {
        return (noop_undo(), false);
    };
    let mut undos = Vec::new();
    let hitter = crate::actions::flood::unit_slot(state, hit.from);
    // mlhcorapi fork (Polytopia-Bot plan 50): like any attack, the hit turns the two units to each other.
    if state.settings.facing {
        undos.push(crate::actions::facing::face_each_other(state, hit.from, to));
    }
    if let Some((h_owner, h_slot)) = hitter {
        undos.push(crate::actions::try_remove_effect(
            state,
            h_owner,
            h_slot,
            UnitEffect::Boosted,
        ));
    }
    for effect in [UnitEffect::Boosted, UnitEffect::Swift, UnitEffect::Bubble] {
        undos.push(crate::actions::try_remove_effect(
            state,
            victim_owner,
            victim_slot,
            effect,
        ));
    }
    let health = state.tribes[&victim_owner].units[victim_slot].health;
    let dealt = hit.damage.max(0.0).min(health);
    let dead = health - dealt <= 0.0;
    if dealt > 0.0 {
        if let Some(u) = state
            .tribes
            .get_mut(&victim_owner)
            .and_then(|t| t.units.get_mut(victim_slot))
        {
            u.health -= dealt;
        }
        undos.push(Box::new(move |s: &mut GameState| {
            if let Some(u) = s
                .tribes
                .get_mut(&victim_owner)
                .and_then(|t| t.units.get_mut(victim_slot))
            {
                u.health += dealt;
            }
        }));
    }
    if dead {
        // The kill goes to the hitter's owner (no experience: a unit with Tentacles is Static).
        let killer = hitter.map(|(o, _)| o);
        undos.push(crate::actions::units::remove_unit(
            state,
            victim_owner,
            victim_slot,
            killer,
            None,
        ));
    } else if let Some((h_owner, h_slot)) = hitter
        && crate::settings::units::has_skill(
            state.tribes[&h_owner].units[h_slot].unit_type,
            SkillType::Poison,
        )
    {
        undos.push(crate::actions::try_add_effect(
            state,
            victim_owner,
            victim_slot,
            UnitEffect::Poison,
        ));
    }
    (chain_undos(undos), dead)
}
