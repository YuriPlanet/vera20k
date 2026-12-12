//! Foot4DBDF0 navigation coordinates and the active locomotor's retained head.
//! Native witnesses: tools/spatial_oracle/foot_navigation_coordinate.{py,json}.
//! Hover Head_To514D10 uses this same retained-head/null-current projection;
//! locomotor_force_track.hover_mark_all executes it through the actual+9C caller.
//! These are read projections; paths, selectors and lifecycle do not own them.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::Simulation;

pub(super) const NULL_COORD: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

pub(super) fn head_or_current(stored: Option<DriveCoord>, current: DriveCoord) -> DriveCoord {
    stored
        .filter(|coord| *coord != NULL_COORD)
        .unwrap_or(current)
}

/// Physical Object+9C projection: retained XY and the object's world Z,
/// without resampling changed terrain (an object without an exact coordinate
/// uses its stored level plus its altitude source).
pub(super) fn current_coordinate(entity: &GameEntity) -> DriveCoord {
    let [x, y] = super::ground_pose::position_world_xy(&entity.position);
    DriveCoord {
        x,
        y,
        z: super::ground_pose::object_world_z_leptons(entity, false, None),
    }
}

/// Stored head, before the Head_To null fallback. AtCoord's handoff transform
/// needs these original XY values even when Head_To resolves to current XYZ.
pub(super) fn stored_head(entity: &GameEntity) -> Option<DriveCoord> {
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

pub(super) fn navigation_coordinate(
    entity: &GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Result<DriveCoord, String> {
    // Foot+684 is tested before dereferencing the locomotor, even on a row
    // awaiting Uninit. Tube+28 is the exit, not the retained transit target.
    if let Some(state) = entity.active_tube() {
        let tube = terrain
            .and_then(|grid| grid.tube(state.tube_id()))
            .ok_or("Foot coordinate references a missing active TubeClass")?;
        return Ok(DriveCoord {
            x: i32::from(tube.exit.0 as i16) * 256 + 128,
            y: i32::from(tube.exit.1 as i16) * 256 + 128,
            z: 0,
        });
    }
    let loco = entity
        .locomotor
        .as_ref()
        .ok_or("Foot coordinate requires an active locomotor")?;
    let current = current_coordinate(entity);
    match loco.active_kind() {
        LocomotorKind::Drive
        | LocomotorKind::Ship
        | LocomotorKind::Walk
        | LocomotorKind::Mech
        | LocomotorKind::Hover => {
            // The owner installs constructor-default Drive/Ship storage
            // lazily as None. This is a null retained head, not a missing
            // active locomotor. Original constructors 4AF540/69EC50 and
            // null_head_current/both_null receipts pin the current fallback;
            // see tools/spatial_oracle/foot_bridge_layer.{json,md}.
            Ok(head_or_current(stored_head(entity), current))
        }
        // Fly/Rocket/Teleport/Tunnel share +18/55ACA0: copy linked Object+9C.
        LocomotorKind::Teleport
        | LocomotorKind::Fly
        | LocomotorKind::Rocket
        | LocomotorKind::Tunnel => Ok(current),
        LocomotorKind::Jumpjet => {
            let state = loco
                .jumpjet_runtime()
                .ok_or("Jumpjet payload does not match active class")?;
            Ok(head_or_current(Some(state.coordinate(current)), current))
        }
    }
}

/// `FootClass::ShouldBeOnBridge @ 0x004DDC40` with false: in a Tube the
/// Location itself, otherwise the navigation coordinate (vt+0x4C)
/// against the Location ([`super::ground_pose::navigation_should_be_on_bridge`]).
pub(crate) fn foot_should_be_on_bridge(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Result<bool, String> {
    let (entity, status) = entities
        .get_with_status(id)
        .ok_or("Foot bridge owner disappeared")?;
    let terrain = resolved_terrain.ok_or("ShouldBeOnBridge requires map cells")?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let current = super::ground_pose::position_world_coord(&entity.position);
    let in_tube = entity.active_tube().is_some();
    let navigation = if in_tube {
        current
    } else {
        foot_navigation_coordinate(entities, resolved_terrain, id)?
    };
    super::ground_pose::navigation_should_be_on_bridge(
        &cells,
        navigation,
        current,
        status.on_bridge(),
        in_tube,
    )
}

impl Simulation {
    pub fn foot_navigation_coordinate(&self, id: u64) -> Result<DriveCoord, String> {
        foot_navigation_coordinate(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        )
    }
}

pub fn foot_navigation_coordinate(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Result<DriveCoord, String> {
    let entity = entities
        .get(id)
        .ok_or("Foot coordinate owner disappeared")?;
    navigation_coordinate(entity, terrain)
}

/// The object's own coordinate ([`current_coordinate`]), altitude
/// included.
pub fn foot_current_coordinate(
    entities: &EntityStore,
    id: u64,
) -> Result<DriveCoord, String> {
    let entity = entities
        .get(id)
        .ok_or("Foot coordinate owner disappeared")?;
    Ok(current_coordinate(entity))
}

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_coordinate_tests.rs"]
mod tests;
