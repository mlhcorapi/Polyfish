//! Boards made outside Polyfish's generator. Polytopia-Bot change (mlhcorapi fork, Polytopia-Bot plan 14): the game's
//! own map generator (polytopia-sim) makes the map, and [`finish_board`] seats the players on it with Polyfish's own
//! setup code, the same `board::prepare` and `players::finish` that Polyfish's generator ends with.

use super::{MapGenSettings, MapgenProfile, board, players, validate_player_count};
use crate::coords::Coords;
use crate::states::{GameState, ResourceState, StructureState, TileState};
use crate::types::StructureType;

/// Seats `settings.tribes` on a finished map and returns the board, as [`super::generate`] does after making its own.
///
/// `tiles`, `structures` and `resources` are row-major, one entry per tile; each tile's `coords` must be its own.
/// `capitals[i]` is seat `i + 1`'s capital, which must hold a village. Starting stars, technologies, units and the
/// capital's territory come from Polyfish's setup code. The board's profile is [`MapgenProfile::Game`].
pub fn finish_board(
    settings: &MapGenSettings,
    tiles: Vec<TileState>,
    structures: Vec<Option<StructureState>>,
    resources: Vec<Option<ResourceState>>,
    capitals: &[Coords],
) -> Result<GameState, &'static str> {
    validate_player_count(settings)?;
    if settings.symmetric {
        return Err("A finished board is never symmetric");
    }
    if settings.tribes.is_empty() || capitals.len() != settings.tribes.len() {
        return Err("A finished board needs one capital per tribe");
    }
    let width = settings.size.get_size();
    let area = (width * width) as usize;
    if tiles.len() != area || structures.len() != area || resources.len() != area {
        return Err("A finished board needs one tile, structure and resource entry per tile");
    }
    for (key, tile) in tiles.iter().enumerate() {
        let own = Coords::from_index(key as i32, width);
        if (tile.coords.x, tile.coords.y) != (own.x, own.y) {
            return Err("A finished board's tiles must be in row-major order");
        }
    }
    for (seat, capital) in capitals.iter().enumerate() {
        let key = capital.y * width + capital.x;
        if !(0..width).contains(&capital.x)
            || !(0..width).contains(&capital.y)
            || capital.idx != key
        {
            return Err("A capital must be on the board, with its own index");
        }
        if capitals[..seat].iter().any(|other| other.idx == key) {
            return Err("Two seats cannot share a capital");
        }
        let village = structures[key as usize]
            .as_ref()
            .is_some_and(|s| s.structure_type == StructureType::Village);
        if !village {
            return Err("A capital must hold a village");
        }
    }

    let mut layout = board::Layout::new(area);
    for ((tile, structure), resource) in tiles.into_iter().zip(structures).zip(resources) {
        layout.push(tile, structure, resource);
    }
    let prepared = board::prepare(settings, MapgenProfile::Game, layout, capitals, false);
    Ok(players::finish(prepared, &settings.tribes))
}
