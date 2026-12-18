//! State that `movement::ground_pose` owns.

use crate::sim::movement::position::position_world_xy;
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
pub fn object_center_xy(entity: &crate::sim::game_entity_state::GameEntity) -> [i32; 2] {
    let location = position_world_xy(&entity.position);
    if entity.category() == crate::map::entities::EntityCategory::Structure {
        foundation_center_xy(location, entity.seldom.type_facts.foundation())
    } else {
        location
    }
}
