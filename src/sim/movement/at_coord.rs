//! Original locomotor Is_At_Coord projection, shared by live and snapshot callers.
//!
//! Drive4B4920 / Ship6A3F50 / Walk75CA80 / Mech5B1AA0 / Hover517210. The caller supplies the
//! active instance's retained state in raw world leptons; this query never
//! reconstructs a committed head from a path or newly changed terrain.
//! Native comparisons: tools/spatial_oracle/locomotor_at_coord.{py,json}.

use super::track_process::{TrackFamily, TrackProgress, track_handoff_coord};
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

const NULL_COORD: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

/// A value projection can be retained by a snapshot consumer. A live callback
/// instead constructs a fresh projection from the currently active instance.
#[derive(Clone, Copy, Debug)]
pub struct AtCoordQuery {
    head: DriveCoord,
    handoff: Option<DriveCoord>,
    reject_null_head: bool,
}

impl AtCoordQuery {
    /// Fresh projection after a synchronous callback. Both the active instance
    /// and its retained head are reread; a path is not a substitute for either.
    pub fn from_entity(entity: &crate::sim::game_entity_state::GameEntity) -> Option<Self> {
        let locomotor = entity.locomotor.as_ref()?;
        let track = TrackFamily::from_kind(locomotor.active_kind())
            .and_then(|family| locomotor.track_progress(family))
            .unwrap_or_default();
        let head = super::foot_coordinate_core::stored_head(entity);
        let current = super::foot_coordinate_core::current_coordinate(entity);
        Self::from_state(locomotor.active_kind(), current, head, track)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn head_z(self) -> i32 {
        self.head.z
    }

    pub fn from_state(
        kind: LocomotorKind,
        current: DriveCoord,
        stored_head: Option<DriveCoord>,
        track: TrackProgress,
    ) -> Option<Self> {
        let family = TrackFamily::from_kind(kind);
        if family.is_none()
            && !matches!(
                kind,
                LocomotorKind::Walk | LocomotorKind::Mech | LocomotorKind::Hover
            )
        {
            // Active Fly/Jumpjet/Rocket/Teleport share the false leaf4B6630.
            // Dormant TS classes are deliberately not implemented here.
            return None;
        }
        let stored = stored_head.unwrap_or(NULL_COORD);
        let head = super::foot_coordinate_core::head_or_current(stored_head, current);
        let handoff = family
            .filter(|_| head != NULL_COORD)
            .and_then(|family| track_handoff_coord(family, &track, stored, current.z));
        Some(Self {
            head,
            handoff,
            reject_null_head: family.is_some(),
        })
    }

    pub fn matches(self, probe: DriveCoord) -> bool {
        self.matches_with(|point| matches_coord(point, probe))
    }

    /// Explicit deck reservations are keyed by exact Z. The native one-level
    /// tolerance would include a ground mover just beneath the deck.
    pub fn matches_deck(self, probe: DriveCoord) -> bool {
        self.matches_with(|point| point.z == probe.z && matches_coord(point, probe))
    }

    fn matches_with(self, matches: impl Fn(DriveCoord) -> bool) -> bool {
        if self.reject_null_head && self.head == NULL_COORD {
            return false;
        }
        self.handoff.is_some_and(&matches) || matches(self.head)
    }

    /// The native signed cell words of the handoff and the head.
    #[cfg(any(test, feature = "test-support"))]
    pub fn cells(self) -> (Option<(i16, i16)>, (i16, i16)) {
        let cell = |point: DriveCoord| ((point.x / 256) as i16, (point.y / 256) as i16);
        (self.handoff.map(cell), cell(self.head))
    }
}

fn matches_coord(point: DriveCoord, probe: DriveCoord) -> bool {
    (point.x / 256) as i16 == (probe.x / 256) as i16
        && (point.y / 256) as i16 == (probe.y / 256) as i16
        && point.z.wrapping_sub(probe.z).wrapping_abs() <= GROUND_LEVEL_HEIGHT_LEPTONS
}

#[cfg(all(test, tests_sim_movement_core))]
#[path = "at_coord_tests.rs"]
mod tests;
