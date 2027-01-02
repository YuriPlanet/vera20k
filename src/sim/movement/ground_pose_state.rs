//! State that `movement::ground_pose` owns.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::movement::position::{corrected_deck_z_at_xy, position_world_xy};
use crate::util::lepton::{
    BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS, ground_height_leptons,
};

/// `BuildingClass::GetCoords @ 0x00447AC0`'s XY: a building's Location plus
/// `(dimension - 1) * 128` leptons along each axis of its foundation. The
/// Location is its north-west cell's centre, so the result is the
/// foundation's geometric centre.
pub fn foundation_center_xy(
    location: [i32; 2],
    foundation: &crate::rules::foundation::Foundation,
) -> [i32; 2] {
    let (width, height) = foundation.dimensions();
    [
        location[0].wrapping_add(i32::from(width).wrapping_mul(128).wrapping_sub(128)),
        location[1].wrapping_add(i32::from(height).wrapping_mul(128).wrapping_sub(128)),
    ]
}

/// The XY of an object's GetCoords (virtual +0x48). A Unit, Infantry or
/// Aircraft returns its Location (`ObjectClass::GetCoords @ 0x005F65A0`). A
/// building returns its foundation centre ([`foundation_center_xy`]), read
/// from the foundation its type stamped on it at construction.
pub fn object_center_xy(entity: &GameEntity) -> [i32; 2] {
    let location = position_world_xy(&entity.position);
    if entity.category().is_structure() {
        foundation_center_xy(location, entity.seldom.type_facts.foundation())
    } else {
        location
    }
}

/// ObjectClass GetCoords Z (virtual +0x48, Object+0xA4) of any object: the
/// one answer to "how high is this object". An exact coordinate a native
/// writer retained is already total world Z. An object without one stands on
/// its ground ([`object_ground_z_leptons`]): every Reveal commits an exact Z
/// (`unlimbo_z`) except a tube owner's, whose tube movement inserts one at its
/// first step, so only objects never revealed, and headless fixtures, read
/// this ground. InRange's low-flying snap is its caller's rule, not part of
/// this read.
pub fn object_world_z_leptons(
    entity: &GameEntity,
    on_bridge: bool,
    terrain: Option<&ResolvedTerrainGrid>,
) -> i32 {
    entity
        .position
        .exact_z_leptons()
        .unwrap_or_else(|| object_ground_z_leptons(entity, on_bridge, terrain))
}

/// The ground an object without an exact coordinate stands on: the live
/// sloped ground at its XY plus the OnBridge deck, or without terrain its
/// stored signed level (which already includes a deck).
pub fn object_ground_z_leptons(
    entity: &GameEntity,
    on_bridge: bool,
    terrain: Option<&ResolvedTerrainGrid>,
) -> i32 {
    let [x, y] = position_world_xy(&entity.position);
    if on_bridge
        && let Some(spans) = terrain.and_then(|t| t.bridge_spans())
        && let Some(deck) = spans.at_level(
            (entity.position.rx(), entity.position.ry()),
            i16::from(entity.position.z()),
        )
    {
        return i32::from(deck.level) * GROUND_LEVEL_HEIGHT_LEPTONS;
    }
    if on_bridge && let Some(deck) = corrected_deck_z_at_xy([x, y], terrain) {
        return deck;
    }
    terrain
        .and_then(|terrain| terrain.ground_fields_at(entity.position.rx(), entity.position.ry()))
        .and_then(|(level, slope_type)| ground_height_leptons(level, slope_type, x, y).ok())
        .map(|ground| {
            ground.wrapping_add(if on_bridge {
                BRIDGE_DECK_HEIGHT_LEPTONS
            } else {
                0
            })
        })
        .unwrap_or_else(|| i32::from(entity.position.z() as i8) * GROUND_LEVEL_HEIGHT_LEPTONS)
}
