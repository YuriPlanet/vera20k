//! State that `movement::infantry_action` owns.

use crate::map::entities::EntityCategory;
use crate::sim::game_entity_state::GameEntity;

/// Infantry's Doing/Stage owns its pose and completion for every locomotor.
pub fn doing_owns_sequence(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Infantry
}
