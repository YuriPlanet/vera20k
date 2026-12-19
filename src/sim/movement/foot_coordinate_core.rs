//! Movement rules that `movement::foot_coordinate` owns.

use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity_state::GameEntity;

pub const NULL_COORD: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

pub fn head_or_current(stored: Option<DriveCoord>, current: DriveCoord) -> DriveCoord {
    stored
        .filter(|coord| *coord != NULL_COORD)
        .unwrap_or(current)
}

/// Physical Object+9C projection: retained XY and the object's world Z,
/// without resampling changed terrain (an object without an exact coordinate
/// uses its stored level plus its altitude source).
pub fn current_coordinate(entity: &GameEntity) -> DriveCoord {
    let [x, y] = crate::sim::movement::position::position_world_xy(&entity.position);
    DriveCoord {
        x,
        y,
        z: crate::sim::movement::ground_pose_state::object_world_z_leptons(entity, false, None),
    }
}

/// Stored head, before the Head_To null fallback. AtCoord's handoff transform
/// needs these original XY values even when Head_To resolves to current XYZ.
pub fn stored_head(entity: &GameEntity) -> Option<DriveCoord> {
    match entity.locomotor.as_ref()?.active_kind() {
        LocomotorKind::Drive => entity
            .locomotor
            .as_ref()?
            .track_head(super::track_process::TrackFamily::Drive),
        LocomotorKind::Ship => entity
            .locomotor
            .as_ref()?
            .track_head(super::track_process::TrackFamily::Ship),
        LocomotorKind::Walk | LocomotorKind::Mech | LocomotorKind::Hover => {
            entity.locomotor.as_ref()?.step_head()
        }
        _ => None,
    }
}
