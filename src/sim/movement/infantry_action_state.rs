//! State that `movement::infantry_action` owns.

use crate::sim::game_entity_state::GameEntity;

/// Infantry's Doing/Stage owns its pose and completion for every locomotor.
pub fn doing_owns_sequence(entity: &GameEntity) -> bool {
    entity.category().is_infantry()
}
