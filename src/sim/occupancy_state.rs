//! State that `occupancy` owns.

use crate::map::entities::EntityCategory;
use crate::sim::game_entity_state::GameEntity;

/// The cells an object's Mark lists it in: its own cell, or a building's
/// occupy list (`vt+0x108`, Type `+0xDFC`), which Place_Down's AddContent
/// (`0x0047E8A0`) walks. The lists are row-major rectangles except
/// `3x3Refinery`'s, which omits `(2, 1)`.
pub fn entity_occupancy_cells(entity: &GameEntity) -> Vec<(u16, u16)> {
    if entity.category() != EntityCategory::Structure {
        return vec![(entity.position.rx(), entity.position.ry())];
    }
    entity
        .seldom
        .type_facts
        .foundation()
        .cell_offsets()
        .into_iter()
        .filter_map(|(dx, dy)| {
            Some((
                entity.position.rx().checked_add_signed(dx)?,
                entity.position.ry().checked_add_signed(dy)?,
            ))
        })
        .collect()
}
