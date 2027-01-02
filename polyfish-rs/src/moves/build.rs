// Modified in the mlhcorapi/Polyfish fork, 2026-12-21 (Polytopia-Bot plan 13, S3): `terrain_allows` reads a `TerrainSet`;
// the adjacency checks walk the neighbours without collecting them.
//! Build move
//!
//! Build a structure on a tile.

use crate::functions::{get_resource_at, get_structure_at};
use crate::moves::{Move, MoveResult};
use crate::settings::get_resource_setting;
use crate::states::GameState;
use crate::types::{MoveType, ShoreMark, StructureType, TerrainType};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildMove {
    pub target_index: i32,
    #[serde(rename = "structure")]
    pub structure_type: StructureType,
}

impl BuildMove {
    pub fn new(target_index: i32, structure_type: StructureType) -> Self {
        Self {
            target_index,
            structure_type,
        }
    }
}

// ... (struct remains)

impl Move for BuildMove {
    fn move_type(&self) -> MoveType {
        MoveType::Build
    }

    fn execute(
        &self,
        state: &mut GameState,
        _: crate::moves::MoveExecution,
    ) -> Result<MoveResult, String> {
        use crate::settings::structures::get_structure_setting;

        let pov_id = state.settings.current_player_turn_id;
        let settings = get_structure_setting(self.structure_type);

        // 0. Validation
        if let Some(reason) = crate::settings::structures::unimplemented_reason(self.structure_type)
        {
            return Err(reason.to_string());
        }
        if self.structure_type == StructureType::Road
            && crate::functions::is_city(state, self.target_index)
        {
            return Err("Cannot build road on a city".to_string());
        }
        if let Some(cost) = settings.cost {
            if let Some(tribe) = state.tribes.get(&pov_id) {
                if tribe.stars < cost {
                    return Err(format!(
                        "Insufficient stars for build: need {} (Stars: {}), have {}",
                        cost, tribe.stars, tribe.stars
                    ));
                }
                // Check if already built unique structure
                if settings.reward_score > 0
                    && tribe
                        .built_unique_improvements
                        .contains(&self.structure_type)
                {
                    return Err(format!(
                        "Unique structure {:?} already built",
                        self.structure_type
                    ));
                }
            } else {
                return Err("Tribe not found".to_string());
            }
        } else if settings.reward_score > 0 {
            // Logic for free structures (monuments)
            if let Some(tribe) = state.tribes.get(&pov_id) {
                if tribe
                    .built_unique_improvements
                    .contains(&self.structure_type)
                {
                    return Err(format!(
                        "Unique structure {:?} already built",
                        self.structure_type
                    ));
                }
            }
        }

        use crate::actions::structure::build_structure;

        Ok(MoveResult {
            undo: build_structure(state, self.target_index, self.structure_type),
            rewards: None,
        })
    }

    fn describe(&self, _state: &GameState) -> String {
        format!("Build {:?} at {}", self.structure_type, self.target_index)
    }

    fn serialize(&self) -> serde_json::Value {
        serde_json::json!({
            "moveType": self.move_type(),
            "target": self.target_index,
            "type": self.structure_type,
        })
    }

    #[inline]
    fn target_idx(&self) -> Result<usize, String> {
        Ok(self.target_index as usize)
    }

    #[inline]
    fn structure_type(&self) -> Result<StructureType, String> {
        Ok(self.structure_type)
    }
}

/// Generate build / structure moves
pub fn generate_build_moves(state: &GameState, moves: &mut Vec<Box<dyn Move>>) {
    generate_build_moves_with_occupancy(state, &super::OccupiedTiles::new(state), moves);
}

pub(super) fn generate_build_moves_with_occupancy(
    state: &GameState,
    occupied: &super::OccupiedTiles,
    moves: &mut Vec<Box<dyn Move>>,
) {
    let pov_id = state.settings.current_player_turn_id;
    if let Some(tribe) = state.tribes.get(&pov_id) {
        use crate::settings::structures::get_structure_setting;
        use crate::settings::tasks::{check_task, get_task_setting};
        use strum::IntoEnumIterator;

        // --- OPTIMIZATION: Pre-calculate tribe-wide data ---

        let mut unlocked_structures = Vec::new();
        for struct_type in crate::types::StructureType::iter() {
            let settings = get_structure_setting(struct_type);

            if settings.cost.is_none() || settings.resource_type.is_some() {
                continue;
            }

            if crate::settings::structures::unimplemented_reason(struct_type).is_some() {
                continue;
            }

            if tribe.stars < settings.cost.unwrap_or(0) {
                continue;
            }

            // Tribe-specific structure
            if let Some(s_tribe) = settings.tribe_type {
                if s_tribe != tribe.tribe_type {
                    continue;
                }
            }

            // Rules v123 (Polytopia-Bot plan 11 amendment 3, found by the registered special set): a unique building (the
            // Ice Bank) is offered until its player has built one, standing or not (polytopia-sim's `unique`). Before,
            // until one stood in the player's territory.
            if settings.limited_per_tribe && tribe.built_unique_improvements.contains(&struct_type) {
                continue;
            }

            if is_structure_unlocked(tribe, struct_type) {
                unlocked_structures.push((struct_type, settings));
            }
        }

        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): Aqua Base's Pontoon lets a building that needs a field
        // stand on water or ocean (polytopia-sim's `requirement_met`), except a Road, a Temple and a Canal.
        let pontoon = has_pontoon(tribe);

        // Structures rewarded from tasks.
        // Rules v123 (Polytopia-Bot plan 11, rows B8 and B9): a monument is available once its task is met, now or at
        // any earlier point (`earned_monuments`), and is blocked only by having built it yourself; one standing in a
        // captured city's territory no longer blocks it. The task's technology is part of its condition.
        let mut pending_monument_structures = Vec::new();
        for task in crate::types::TaskType::iter() {
            let setting = get_task_setting(task);
            // Pacifist and Converter share the Altar of Peace: list it once.
            if tribe
                .built_unique_improvements
                .contains(&setting.structure_type)
                || pending_monument_structures.iter().any(|(t, _)| *t == setting.structure_type)
            {
                continue;
            }
            if tribe.earned_monuments.contains(&setting.structure_type) || check_task(state, task) {
                let struct_settings = get_structure_setting(setting.structure_type);
                if tribe.stars >= struct_settings.cost.unwrap_or(0) {
                    pending_monument_structures.push((setting.structure_type, struct_settings));
                }
            }
        }

        // Standard structures
        for city in &tribe.cities {
            for &idx in &city._territory {
                if occupied.enemy_at(state, idx, pov_id).is_some() {
                    continue;
                }

                let existing_struct = get_structure_at(state, idx);
                let tile = match state.tiles.get(&idx) {
                    Some(t) => t,
                    None => continue,
                };
                if tile.owner != pov_id
                    || tile.ruling_city_coords.is_some_and(|coords| coords.idx != city.idx)
                {
                    continue;
                }

                // 1. Resource-based structures
                if existing_struct.is_none() {
                    if let Some(res_type) = get_resource_at(state, idx) {
                        let res_settings = get_resource_setting(res_type);
                        if let Some(struct_type) = res_settings.struct_required {
                            let struct_settings = get_structure_setting(struct_type);
                            let cost = struct_settings.cost.unwrap_or(0);

                            if tribe.stars >= cost {
                                let tech_req = res_settings.tech_required;
                                let has_tech = match tech_req {
                                    crate::types::TechnologyType::Basic => true,
                                    t => tribe.tech_vanilla.iter().any(|tech| tech.tech_type == t),
                                };

                                if has_tech {
                                    moves.push(Box::new(BuildMove::new(idx, struct_type)));
                                }
                            }
                        }
                    }
                }

                // 2. Terrain-based structures
                for &(struct_type, ref settings) in &unlocked_structures {
                    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): the Canal is offered under the player's
                    // units, wherever they stand (`generate_canal_moves`).
                    if struct_type == StructureType::Canal {
                        continue;
                    }
                    if struct_type == StructureType::Algae {
                        // Rules v123 (Polytopia-Bot plan 11 amendment 3, Cymanti): Algae is discrete, so a building does
                        // not block it; its `creates` block it on a tile with Algae already or with fruit
                        // (polytopia-sim's `can_build_on`).
                        if settings.terrain_types.contains(&tile.terrain_type)
                            && !tile.is_algae()
                            && state.resources.get(&idx).and_then(|r| r.as_ref()).map(|r| r.resource_type)
                                != Some(crate::types::ResourceType::Fruit)
                        {
                            moves.push(Box::new(BuildMove::new(idx, struct_type)));
                        }
                        continue;
                    }
                    if struct_type != StructureType::Road {
                        if existing_struct.is_some() {
                            continue;
                        }
                    } else if tile.has_road
                        || crate::functions::is_city(state, idx)
                        || existing_struct
                            .is_some_and(|s| s.structure_type == StructureType::Village)
                    {
                        // Rules v123 (plan 11, row B1): a village or city tile already has a road.
                        continue;
                    }

                    if !terrain_allows_for(&settings.terrain_types, tile, pontoon && !NON_PONTOON.contains(&struct_type)) {
                        continue;
                    }

                    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): Fertilize creates crop, so a tile that
                    // has crop already does not take it (polytopia-sim's `can_build_on` for `creates`).
                    if struct_type == StructureType::Fertilize
                        && state.resources.get(&idx).and_then(|r| r.as_ref()).map(|r| r.resource_type)
                            == Some(crate::types::ResourceType::Crop)
                    {
                        continue;
                    }

                    if settings.limited_per_city {
                        let already_has = city._territory.iter().any(|&t_idx| {
                            crate::functions::get_structure_type_at(state, t_idx) == Some(struct_type)
                        });
                        if already_has {
                            continue;
                        }
                    }

                    if !settings.adjacent_types.is_empty() {
                        // Polytopia-Bot plan 13, S3: the neighbours as an iterator, not a collected vector (same order).
                        let mut adj = crate::functions::adjacent_indices(state.settings.size, idx, 1);
                        let has_required_adj = adj.any(|n_idx| {
                            if let Some(s) = crate::functions::get_structure_at(state, n_idx)
                                && state.tiles.get(&n_idx).unwrap().owner == pov_id
                            {
                                settings.adjacent_types.contains(&s.structure_type)
                            } else {
                                false
                            }
                        });
                        if !has_required_adj {
                            continue;
                        }
                    }

                    // Rules v123 (plan 11, row B3): a bridge needs land on both sides by the true terrain (fog
                    // no longer counts as land) and no flood on its tile.
                    if struct_type == StructureType::Bridge
                        && (bridge_span(state, idx) == 0 || tile.is_flooded())
                    {
                        continue;
                    }

                    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Elyrion): a Sanctuary needs a forest beside it, any
                    // tile's (the game's `adjacency_requirements`, polytopia-sim's `can_build_on`).
                    if struct_type == StructureType::Sanctuary
                        && !crate::functions::adjacent_indices(state.settings.size, idx, 1).any(|n_idx| {
                            state.tiles.get(&n_idx).is_some_and(|t| t.terrain_type == TerrainType::Forest)
                        })
                    {
                        continue;
                    }


                    moves.push(Box::new(BuildMove::new(idx, struct_type)));
                }

                // 3. Monuments (Tasks)
                if existing_struct.is_none() {
                    for &(struct_type, ref settings) in &pending_monument_structures {
                        if terrain_allows_for(&settings.terrain_types, tile, pontoon) {
                            if tribe.built_unique_improvements.contains(&struct_type) {
                                continue;
                            }
                            // This if statement is dev specific behavior. Node: with god mode there is no need for this monument
                            if struct_type != StructureType::EyeOfGod || state.settings._fow {
                                moves.push(Box::new(BuildMove::new(idx, struct_type)));
                            }
                        }
                    }
                }
            }
        }

        // 4. Roads and bridges in neutral territory. Skip the board scan when neither is available.
        // Rules v123 (Polytopia-Bot plan 11, rows B1 and B3): no road on a village (it already has one), and a bridge
        // can be built on neutral water as a road can on neutral land, with a span by the true terrain and no flood.
        let road = unlocked_structures
            .iter()
            .find(|(kind, _)| *kind == StructureType::Road)
            .map(|(_, settings)| settings);
        let bridge = unlocked_structures
            .iter()
            .find(|(kind, _)| *kind == StructureType::Bridge)
            .map(|(_, settings)| settings);
        if road.is_some() || bridge.is_some() {
            for (&idx, tile) in &state.tiles {
                if tile.owner != 0
                    || (state.settings._fow && !tile.explorers.contains(&pov_id))
                    || occupied.enemy_at(state, idx, pov_id).is_some()
                {
                    continue;
                }
                let structure = crate::functions::get_structure_type_at(state, idx);
                if let Some(road) = road
                    && !tile.has_road
                    && structure != Some(StructureType::Village)
                    && terrain_allows(&road.terrain_types, tile)
                {
                    moves.push(Box::new(BuildMove::new(idx, StructureType::Road)));
                }
                if let Some(bridge) = bridge
                    && structure.is_none()
                    && !tile.is_flooded()
                    && bridge.terrain_types.contains(&tile.terrain_type)
                    && bridge_span(state, idx) != 0
                {
                    moves.push(Box::new(BuildMove::new(idx, StructureType::Bridge)));
                }
            }
        }
    }
}

/// Whether a tile meets a structure's terrain list (polytopia-sim's `requirement_met`). Rules v123 (Polytopia-Bot plan 11
/// amendment 3): a tile with Algae or Flooded counts as Wetland unless it is a forest, and a flooded forest as Mangrove.
/// Before, a tile with Algae took no building at all.
pub fn terrain_allows(
    terrains: &crate::settings::structures::TerrainSet,
    tile: &crate::states::TileState,
) -> bool {
    terrain_allows_for(terrains, tile, false)
}

/// [`terrain_allows`], with the builder's Pontoon (rules v123, Polytopia-Bot plan 11 amendment 3, Aquarion): a list that
/// holds Field is met by water or ocean too.
pub fn terrain_allows_for(
    terrains: &crate::settings::structures::TerrainSet,
    tile: &crate::states::TileState,
    pontoon: bool,
) -> bool {
    let terrain = tile.terrain_type;
    terrains.contains(&terrain)
        || ((tile.is_algae() || tile.is_flooded())
            && terrain != TerrainType::Forest
            && terrains.contains(&TerrainType::Wetland))
        || (tile.is_flooded() && terrain == TerrainType::Forest && terrains.contains(&TerrainType::Mangrove))
        || (pontoon
            && matches!(terrain, TerrainType::Water | TerrainType::Ocean)
            && terrains.contains(&TerrainType::Field))
}

/// The buildings Aqua Base's Pontoon does not move onto water (polytopia-sim's `NON_PONTOON`: road, grow forest, temple,
/// canal).
const NON_PONTOON: [StructureType; 3] = [StructureType::Road, StructureType::Temple, StructureType::Canal];

/// Whether the tribe has the Pontoon (Aqua Base). Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion).
pub fn has_pontoon(tribe: &crate::states::TribeState) -> bool {
    crate::settings::technology::has_technology(&tribe.tech_vanilla, crate::types::TechnologyType::AquaBase)
}

/// Rules v123 (Polytopia-Bot plan 11 amendment 3, Aquarion): the Canal (Waterways), polytopia-sim's `can_build_on` for a
/// Manual, Freelance, Discrete improvement. It is offered on a field or forest that is not flooded yet, under a unit of
/// the player (or of a peace partner) that the player sees, whoever owns the tile and whatever stands on it; it costs
/// nothing. A spent unit can dig one.
pub fn generate_canal_moves(state: &GameState, moves: &mut Vec<Box<dyn Move>>) {
    let pov_id = state.settings.current_player_turn_id;
    let Some(tribe) = state.tribes.get(&pov_id) else { return };
    if !is_structure_unlocked(tribe, StructureType::Canal) {
        return;
    }
    let settings = crate::settings::structures::get_structure_setting(StructureType::Canal);
    let mut tiles: Vec<i32> = Vec::new();
    for (&owner, other) in &state.tribes {
        if owner != pov_id && !crate::functions::is_at_peace(state, pov_id, owner) {
            continue;
        }
        for unit in &other.units {
            if owner != pov_id && crate::functions::has_effect(unit, crate::types::UnitEffect::Invisible) {
                continue;
            }
            tiles.push(unit.coords.idx);
        }
    }
    tiles.sort_unstable();
    tiles.dedup();
    for idx in tiles {
        let Some(tile) = state.tiles.get(&idx) else { continue };
        if tile.is_flooded() || !settings.terrain_types.contains(&tile.terrain_type) {
            continue;
        }
        moves.push(Box::new(BuildMove::new(idx, StructureType::Canal)));
    }
}

/// Rules v123 (Polytopia-Bot plan 11, row B3): the direction a bridge on `idx` would span, read from the true terrain
/// (T3's `structures::bridge_span`): 1 north-south (land above and below), 2 east-west (land left and right), 0 none;
/// north-south wins when both hold. Land is anything but Water and Ocean.
///
/// On a player's observation an unexplored side is `Fog`, and it is land only if the shore lines show it (`ShoreMark`,
/// Polytopia-Bot plan 24, section 3.4). Before, every unexplored side counted as land there, and the list offered bridges
/// that the game refuses. A bridge tile is explored shallow water, so all of its sides are marked, but for (0, 0) seen
/// from (0, 1), where the game draws no edge: no bridge is offered there until (0, 0) is explored.
pub fn bridge_span(state: &GameState, idx: i32) -> u8 {
    let size = state.settings.size;
    let (x, y) = (idx % size, idx / size);
    let land = |i: i32| {
        state
            .tiles
            .get(&i)
            .is_some_and(|t| match t.terrain_type {
                TerrainType::Water | TerrainType::Ocean => false,
                TerrainType::Fog => t.shore == ShoreMark::Land,
                _ => true,
            })
    };
    if y > 0 && y < size - 1 && land(idx - size) && land(idx + size) {
        1
    } else if x > 0 && x < size - 1 && land(idx - 1) && land(idx + 1) {
        2
    } else {
        0
    }
}

fn is_structure_unlocked(tribe: &crate::states::TribeState, struct_type: StructureType) -> bool {
    use crate::settings::structures::get_structure_setting;
    use crate::settings::technology::technology_setting;

    // Check if the structure itself is tribe-restricted
    let struct_setting = get_structure_setting(struct_type);
    if let Some(required_tribe) = struct_setting.tribe_type {
        if required_tribe != tribe.tribe_type {
            return false;
        }
    }

    // Rules v123 (Polytopia-Bot plan 11 amendment 3, Polaris): Trade's Market is Polaris's Ice Bank through
    // `tribe_structure`, as Cymanti's buildings are.
    let target = struct_type;

    for tech in &tribe.tech_vanilla {
        if !tech.discovered {
            continue;
        }
        // Rules v123 (Polytopia-Bot plan 11 amendment 3): each unlock is read through the tribe's replacements.
        let settings = technology_setting(tech.tech_type);
        let own = |s: StructureType| crate::settings::structures::tribe_structure(s, tribe.tribe_type);
        if settings.unlocks_structure.and_then(own) == Some(target) {
            return true;
        }
        if settings.unlocks_special_structures.iter().any(|&s| own(s) == Some(target)) {
            return true;
        }
    }
    false
}
