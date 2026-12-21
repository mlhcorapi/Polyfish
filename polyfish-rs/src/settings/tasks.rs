// Modified in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 13, amendment 5 item 2): a tribe's whole
// technology tree is built once per tribe type, not walked again in every monument check.
use crate::states::GameState;
use crate::types::{StructureType, TaskType, TechnologyType};

pub struct TaskSetting {
    pub tech_type: Option<TechnologyType>,
    pub structure_type: StructureType,
}

pub fn get_task_setting(task_type: TaskType) -> TaskSetting {
    match task_type {
        TaskType::Pacifist => TaskSetting {
            tech_type: Some(TechnologyType::Meditation),
            structure_type: StructureType::AltarOfPeace,
        },
        TaskType::Genius => TaskSetting {
            tech_type: Some(TechnologyType::Philosophy),
            structure_type: StructureType::TowerOfWisdom,
        },
        TaskType::Wealth => TaskSetting {
            tech_type: Some(TechnologyType::Trade),
            structure_type: StructureType::EmperorsTomb,
        },
        TaskType::Explorer => TaskSetting {
            tech_type: None,
            structure_type: StructureType::EyeOfGod,
        },
        TaskType::Killer => TaskSetting {
            tech_type: None,
            structure_type: StructureType::GateOfPower,
        },
        TaskType::Network => TaskSetting {
            tech_type: None,
            structure_type: StructureType::GrandBazaar,
        },
        TaskType::Metropolis => TaskSetting {
            tech_type: None,
            structure_type: StructureType::ParkOfFortune,
        },
        // Rules v123 (Polytopia-Bot plan 11 amendment 3, found in the Aquarion games): the game's Converter task
        // unlocks monument1, the Altar of Peace's id 23 (polytopia-sim's rules data, task `convert`), as Pacifist
        // does for the other tribes. `ChurchOfConverts` (123) has no game id; it stays declared so old saves load.
        TaskType::Converter => TaskSetting {
            tech_type: Some(TechnologyType::Rituals),
            structure_type: StructureType::AltarOfPeace,
        },
    }
}

/// Whether the player to move meets a task's condition now (see [`check_task_for`]).
pub fn check_task(state: &GameState, task_type: TaskType) -> bool {
    check_task_for(state, state.settings.current_player_turn_id, task_type)
}

/// Whether `player_id` meets a task's condition now.
///
/// Rules v123 (Polytopia-Bot plan 11, row B9): the conditions are the game's (T3's `structures::monument_bits`):
/// the Tower of Wisdom needs every technology of the tribe's own tree (it was any 25 technologies), the Emperor's
/// Tomb needs Trade and 100 stars (it was Trade and 5 connected cities), the Gate of Power 10 kills, and the Eye of
/// God every corner explored in a game with fog. A task once met stays met: [`remember_monuments`] keeps it in
/// `TribeState::earned_monuments`, which the build moves read.
pub fn check_task_for(state: &GameState, player_id: crate::PlayerId, task_type: TaskType) -> bool {
    use crate::settings::technology::has_technology;
    let tribe = match state.tribes.get(&player_id) {
        Some(t) => t,
        None => return false,
    };

    match task_type {
        // Meditation, and 5 turns without an attack
        TaskType::Pacifist => {
            has_technology(&tribe.tech_vanilla, TechnologyType::Meditation)
                && tribe.pacifist_turns >= 5
        }
        TaskType::Genius => knows_whole_tree(tribe),
        TaskType::Wealth => {
            has_technology(&tribe.tech_vanilla, TechnologyType::Trade) && tribe.stars >= 100
        }
        TaskType::Explorer => {
            // Every corner explored by this player, in a game with fog
            let size = state.settings.size;
            let corners = [0, size - 1, size * size - 1, size * size - size];
            state.settings._fow
                && corners.iter().all(|&idx| {
                    state
                        .tiles
                        .get(&idx)
                        .is_some_and(|tile| tile.explorers.contains(&player_id))
                })
        }
        TaskType::Killer => tribe.kills >= 10,
        TaskType::Network => {
            tribe
                .cities
                .iter()
                .filter(|c| c.connected_to_capital)
                .count()
                >= 5
        }
        TaskType::Metropolis => tribe.cities.iter().any(|c| c.level >= 5),
        // Cymanti (phase 6): Rituals and 3 conversions
        TaskType::Converter => {
            has_technology(&tribe.tech_vanilla, TechnologyType::Rituals) && tribe.conversions >= 3
        }
    }
}

/// Whether a tribe knows every technology of its own tree: the technologies reachable from Basic through the
/// research links, each replaced by the tribe's own version (T3's `get all tech for tribe`).
///
/// Polytopia-Bot plan 13 (amendment 5, item 2): the tree depends only on the tribe type, so it is built once per type
/// ([`tribe_tree`]) and each check only looks the technologies up. The walk it replaces stopped at the first
/// technology not known, so its answer was "every technology of the tree is known", which is this one.
fn knows_whole_tree(tribe: &crate::states::TribeState) -> bool {
    use crate::settings::technology::has_technology;
    tribe_tree(tribe.tribe_type)
        .iter()
        .all(|&tech| has_technology(&tribe.tech_vanilla, tech))
}

/// The technologies reachable from Basic through the research links for `tribe`, in the order of the walk that
/// `knows_whole_tree` made (breadth first, Beyond Comprehension left out), built once per tribe type.
fn tribe_tree(tribe: crate::types::TribeType) -> &'static [TechnologyType] {
    const TRIBES: usize = 32;
    static TREES: std::sync::LazyLock<Vec<Vec<TechnologyType>>> = std::sync::LazyLock::new(|| {
        use strum::IntoEnumIterator;
        let mut trees = vec![Vec::new(); TRIBES];
        for tribe in crate::types::TribeType::iter() {
            let id = tribe as u8 as usize;
            assert!(id < TRIBES, "a tribe id past the table");
            trees[id] = walk_tree(tribe);
        }
        trees
    });
    &TREES[tribe as u8 as usize]
}

/// The walk `knows_whole_tree` made before plan 13, with every technology taken as known.
fn walk_tree(tribe: crate::types::TribeType) -> Vec<TechnologyType> {
    let mut seen = vec![TechnologyType::Basic];
    let mut at = 0;
    while at < seen.len() {
        let tech = seen[at];
        at += 1;
        for next in crate::moves::research::research_neighbors(tech, tribe) {
            if next != TechnologyType::BeyondComprehension && !seen.contains(&next) {
                seen.push(next);
            }
        }
    }
    seen
}

/// Rules v123 (Polytopia-Bot plan 11, row B9): every player keeps each monument whose task it has met, even when the
/// condition is later lost (stars spent, for example), as the game does (T3's `structures::remember_monuments`,
/// run after every action and End Turn). Returns the undo, which forgets only what this call added.
pub fn remember_monuments(state: &mut GameState) -> crate::actions::UndoCallback {
    use strum::IntoEnumIterator;
    let mut ids: Vec<crate::PlayerId> = state.tribes.keys().copied().collect();
    ids.sort_unstable();
    let mut added: Vec<(crate::PlayerId, StructureType)> = Vec::new();
    for id in ids {
        for task in TaskType::iter() {
            let structure = get_task_setting(task).structure_type;
            let known = state
                .tribes
                .get(&id)
                .is_some_and(|tribe| tribe.earned_monuments.contains(&structure));
            if !known && check_task_for(state, id, task) {
                if let Some(tribe) = state.tribes.get_mut(&id) {
                    tribe.earned_monuments.insert(structure);
                    added.push((id, structure));
                }
            }
        }
    }
    if added.is_empty() {
        return Box::new(|_| {});
    }
    Box::new(move |s: &mut GameState| {
        for (id, structure) in added.iter().rev() {
            if let Some(tribe) = s.tribes.get_mut(id) {
                tribe.earned_monuments.remove(structure);
            }
        }
    })
}

#[cfg(test)]
mod tree_tests {
    //! Polytopia-Bot plan 13 (amendment 5, item 2): the tree built once answers as the walk it replaced.
    use super::*;
    use crate::states::{TechnologyState, TribeState};
    use crate::types::TribeType;
    use strum::IntoEnumIterator;

    /// `knows_whole_tree` before plan 13, word for word.
    fn knows_whole_tree_walk(tribe: &TribeState) -> bool {
        use crate::settings::technology::has_technology;
        let mut seen = vec![TechnologyType::Basic];
        let mut at = 0;
        while at < seen.len() {
            let tech = seen[at];
            at += 1;
            if !has_technology(&tribe.tech_vanilla, tech) {
                return false;
            }
            for next in crate::moves::research::research_neighbors(tech, tribe.tribe_type) {
                if next != TechnologyType::BeyondComprehension && !seen.contains(&next) {
                    seen.push(next);
                }
            }
        }
        true
    }

    fn tribe(tribe_type: TribeType, techs: &[(TechnologyType, bool)]) -> TribeState {
        TribeState {
            tribe_type,
            tech_vanilla: techs
                .iter()
                .map(|&(tech_type, discovered)| TechnologyState {
                    tech_type,
                    discovered,
                    discovered_turn: 0,
                })
                .collect(),
            ..TribeState::default()
        }
    }

    #[test]
    fn the_tree_answers_as_the_walk() {
        let all: Vec<TechnologyType> = TechnologyType::iter().collect();
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let mut cases = 0;
        let mut whole = 0;
        for tribe_type in TribeType::iter() {
            let tree = tribe_tree(tribe_type).to_vec();
            assert_eq!(tree[0], TechnologyType::Basic);
            // The whole tree, the whole tree but one (each), undiscovered entries, and random sets.
            let mut sets: Vec<Vec<(TechnologyType, bool)>> = vec![tree.iter().map(|&t| (t, true)).collect()];
            for skip in 0..tree.len() {
                sets.push(
                    tree.iter()
                        .enumerate()
                        .map(|(i, &t)| (t, i != skip))
                        .collect(),
                );
                sets.push(
                    tree.iter()
                        .enumerate()
                        .filter(|&(i, _)| i != skip)
                        .map(|(_, &t)| (t, true))
                        .collect(),
                );
            }
            for _ in 0..400 {
                let n = (next() % 48) as usize;
                let pool: &[TechnologyType] = if next() % 2 == 0 { &tree } else { &all };
                let mut set: Vec<(TechnologyType, bool)> = (0..n)
                    .map(|_| (pool[(next() as usize) % pool.len()], next() % 8 != 0))
                    .collect();
                if next() % 4 == 0 {
                    set.extend(tree.iter().map(|&t| (t, true)));
                }
                sets.push(set);
            }
            for set in sets {
                let t = tribe(tribe_type, &set);
                let expected = knows_whole_tree_walk(&t);
                assert_eq!(knows_whole_tree(&t), expected, "{tribe_type:?} {set:?}");
                cases += 1;
                whole += usize::from(expected);
            }
        }
        assert!(whole > 0, "some cases know the whole tree");
        assert!(cases > whole, "some cases do not");
    }
}
