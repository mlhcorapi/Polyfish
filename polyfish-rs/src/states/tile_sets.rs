// Modified in the mlhcorapi/Polyfish fork (Polytopia-Bot plan 13): 2026-12-21 (S11), `PlayerIdSet::mask_and_overflow`;
// 2026-12-23 (S29), `PlayerIdSet` is `Copy`, with the ids past its mask in a list of their own.
use std::collections::BTreeSet;
use std::sync::RwLock;

use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use strum::IntoEnumIterator;

use crate::{states::PlayerId, types::TileEffect};

/// Player IDs stored inline for normal seat IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerIdSet {
    mask: u64,
    /// The ids past the mask: 0 for none, else the place, counted from 1, of their set in [`OVERFLOW`].
    overflow: u32,
}

/// Every set of ids past the mask that this process has met, each once and never freed, so that equal sets have equal
/// places and a `PlayerIdSet`, with it a tile and a whole board of tiles, is copied as plain bytes. No match has such
/// ids (its players are numbered from 1), so the list stays empty in play.
static OVERFLOW: RwLock<Vec<&'static BTreeSet<PlayerId>>> = RwLock::new(Vec::new());

pub type TileExplorers = PlayerIdSet;

impl Default for PlayerIdSet {
    fn default() -> Self {
        Self { mask: 0, overflow: 0 }
    }
}

impl PlayerIdSet {
    pub fn is_empty(&self) -> bool {
        self.mask == 0 && self.overflow == 0
    }

    pub fn len(&self) -> usize {
        self.mask.count_ones() as usize + self.past_mask().map_or(0, |ids| ids.len())
    }

    /// The ids past the mask.
    fn past_mask(&self) -> Option<&'static BTreeSet<PlayerId>> {
        let place = (self.overflow as usize).checked_sub(1)?;
        Some(OVERFLOW.read().expect("no thread panics while it holds the list")[place])
    }

    /// Makes `ids` the ids past the mask.
    fn set_past_mask(&mut self, ids: BTreeSet<PlayerId>) {
        if ids.is_empty() {
            self.overflow = 0;
            return;
        }
        let mut sets = OVERFLOW.write().expect("no thread panics while it holds the list");
        let place = sets.iter().position(|known| **known == ids).unwrap_or_else(|| {
            sets.push(Box::leak(Box::new(ids)));
            sets.len() - 1
        });
        self.overflow = u32::try_from(place + 1).expect("fewer than 2^32 sets");
    }

    /// Added in the mlhcorapi/Polyfish fork (Polytopia-Bot plan 13, S11): the set's inline mask, and whether it also
    /// holds ids past the mask.
    #[inline]
    pub(crate) fn mask_and_overflow(&self) -> (u64, bool) {
        (self.mask, self.overflow != 0)
    }

    pub fn contains(&self, player: &PlayerId) -> bool {
        match Self::bit(*player) {
            Some(bit) => self.mask & bit != 0,
            None => self.past_mask().is_some_and(|ids| ids.contains(player)),
        }
    }

    pub fn insert(&mut self, player: PlayerId) -> bool {
        let Some(bit) = Self::bit(player) else {
            let mut ids = self.past_mask().cloned().unwrap_or_default();
            let inserted = ids.insert(player);
            self.set_past_mask(ids);
            return inserted;
        };
        let inserted = self.mask & bit == 0;
        self.mask |= bit;
        inserted
    }

    pub fn remove(&mut self, player: &PlayerId) -> bool {
        if let Some(bit) = Self::bit(*player) {
            let removed = self.mask & bit != 0;
            self.mask &= !bit;
            return removed;
        }
        let Some(ids) = self.past_mask() else {
            return false;
        };
        let mut ids = ids.clone();
        let removed = ids.remove(player);
        self.set_past_mask(ids);
        removed
    }

    pub fn clear(&mut self) {
        self.mask = 0;
        self.overflow = 0;
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&PlayerId) -> bool) {
        for id in Self::inline_ids(self.mask) {
            if !keep(&id) {
                self.mask &= !(1 << id);
            }
        }
        if let Some(ids) = self.past_mask() {
            let mut ids = ids.clone();
            ids.retain(keep);
            self.set_past_mask(ids);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = PlayerId> + '_ {
        Self::inline_ids(self.mask).chain(self.past_mask().into_iter().flatten().copied())
    }

    fn bit(id: PlayerId) -> Option<u64> {
        // The cast also sends negative IDs to overflow.
        1u64.checked_shl(id as u32)
    }

    fn inline_ids(mut mask: u64) -> impl Iterator<Item = PlayerId> {
        std::iter::from_fn(move || {
            if mask == 0 {
                return None;
            }
            let player = mask.trailing_zeros();
            mask &= mask - 1;
            Some(player as PlayerId)
        })
    }
}

impl Extend<PlayerId> for PlayerIdSet {
    fn extend<T: IntoIterator<Item = PlayerId>>(&mut self, ids: T) {
        for id in ids {
            self.insert(id);
        }
    }
}

impl FromIterator<PlayerId> for PlayerIdSet {
    fn from_iter<T: IntoIterator<Item = PlayerId>>(ids: T) -> Self {
        let mut explorers = Self::default();
        explorers.extend(ids);
        explorers
    }
}

impl Serialize for PlayerIdSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len()))?;
        for id in self.iter() {
            sequence.serialize_element(&id)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for PlayerIdSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Vec::<PlayerId>::deserialize(deserializer)?
            .into_iter()
            .collect())
    }
}

/// Membership bits for the small, fixed set of tile effects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TileEffects(u8);

impl TileEffects {
    pub fn contains(&self, effect: &TileEffect) -> bool {
        self.0 & Self::bit(*effect) != 0
    }

    pub fn insert(&mut self, effect: TileEffect) -> bool {
        let inserted = !self.contains(&effect);
        self.0 |= Self::bit(effect);
        inserted
    }

    pub fn remove(&mut self, effect: &TileEffect) -> bool {
        let removed = self.contains(effect);
        self.0 &= !Self::bit(*effect);
        removed
    }

    pub fn clear(&mut self) {
        self.0 = 0;
    }

    fn bit(effect: TileEffect) -> u8 {
        1 << effect as u32
    }
}

impl Serialize for TileEffects {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(TileEffect::iter().filter(|effect| self.contains(effect)))
    }
}

impl<'de> Deserialize<'de> for TileEffects {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut effects = Self::default();
        for effect in Vec::deserialize(deserializer)? {
            effects.insert(effect);
        }
        Ok(effects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TileState;
    use serde_json::json;

    #[test]
    fn visibility_keeps_all_legacy_player_ids() {
        let mut explorers = TileExplorers::default();
        let ids = [i32::MIN, -1, 0, 1, 31, 32, 63, 64, i32::MAX];
        explorers.extend(ids);
        for id in ids {
            assert!(explorers.contains(&id));
            assert!(!explorers.insert(id));
        }
        let original = explorers.clone();
        explorers.retain(|&id| id == 63 || id == i32::MAX);
        assert_eq!(explorers.iter().collect::<Vec<_>>(), vec![63, i32::MAX]);
        assert!(explorers.remove(&i32::MAX));
        assert!(!explorers.remove(&i32::MAX));
        assert_eq!(explorers.overflow, 0);
        explorers.clear();
        assert_eq!(explorers.iter().count(), 0);
        assert_eq!(original.iter().count(), ids.len());
    }

    #[test]
    fn legacy_tile_arrays_round_trip_with_set_semantics() {
        assert_eq!(std::mem::size_of::<TileEffects>(), 1);
        for effect in TileEffect::iter() {
            assert!((effect as u8) < 8);
        }
        let legacy = json!({
            "coords": {"x": 1, "y": 1, "idx": 12},
            "type": 3,
            "explorers": [1, -2, 1, 64],
            "effects": [0, 4, 1, 4]
        });
        let tile: TileState = serde_json::from_value(legacy).unwrap();
        let saved = serde_json::to_value(&tile).unwrap();
        assert_eq!(saved["explorers"], json!([1, -2, 64]));
        assert_eq!(saved["effects"], json!([0, 1, 4]));

        let mut restored: TileState = serde_json::from_value(saved).unwrap();
        assert_eq!(tile.explorers, restored.explorers);
        assert_eq!(tile.effects, restored.effects);
        assert!(restored.effects.remove(&TileEffect::Algae));
        assert!(!restored.effects.remove(&TileEffect::Algae));
        restored.effects.clear();
        assert_eq!(serde_json::to_value(restored.effects).unwrap(), json!([]));
    }

    #[test]
    fn game_loads_legacy_wrapped_tiles_and_saves_same_membership() {
        let legacy = json!({
            "settings": crate::GameSettings::default(),
            "tribes": {},
            "map": {
                "tiles": [{"idx": 12, "x": 1, "y": 1, "type": 3, "explorers": [63, 64, -7], "effects": [4]}],
                "structures": [], "resources": []
            }
        });
        let game = crate::game::Game::from_json(&legacy.to_string()).unwrap();
        let restored = crate::game::Game::from_json(&game.to_json().unwrap()).unwrap();
        let tile = &restored.state.tiles[&12];
        for player in [63, 64, -7] {
            assert!(tile.explorers.contains(&player));
        }
        assert!(tile.effects.contains(&TileEffect::Algae));
    }
}
