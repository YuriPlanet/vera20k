//! Jumpjet locomotor runtime state and pure order transitions.

#[path = "jumpjet_flight.rs"]
pub mod jumpjet_flight;

use super::state::coord_cell;
use crate::sim::sim_geo::{DriveCoord, WorldCoordinate, cell_center};
use jumpjet_flight::{FlightOwnerKind, STATE_ASCEND, STATE_DESCEND};

/// Persistent jumpjet instance fields.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct JumpjetRuntime {
    destination: DriveCoord,
    moving: bool,
    phase: i32,
    params: jumpjet_flight::JumpjetFlightParams,
    flight: jumpjet_flight::JumpjetFlight,
    #[serde(default)]
    landing_latched: bool,
}

impl Default for JumpjetRuntime {
    fn default() -> Self {
        Self {
            destination: Self::NULL,
            moving: false,
            phase: 0,
            params: Default::default(),
            flight: Default::default(),
            landing_latched: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MoveToOutcome {
    pub lifted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    Idle,
    Retargeted(MoveToOutcome),
    SearchFailed,
}

pub trait JumpjetOrderHost {
    fn withdraw_landing(&mut self, destination: DriveCoord);
    fn owner_kind(&self) -> FlightOwnerKind;
    fn balloon_hover(&self) -> bool;
    fn mission_is_enter(&self) -> bool;
    fn location(&self) -> DriveCoord;
    fn stop_search(&mut self, seed: (i16, i16)) -> Option<(i16, i16)>;
    fn move_search(
        &mut self,
        seed: (i16, i16),
        alt: bool,
        allow_bridge: bool,
    ) -> Option<(i16, i16)>;
    fn cell_coords(&self, xy: [i32; 2]) -> [i32; 2];
    fn floor_height(&self, xy: [i32; 2]) -> i32;
    fn cell_high_bridge(&self, xy: [i32; 2]) -> bool;
    fn bridge_deck_z(&self, xy: [i32; 2], ground: i32) -> Option<i32> {
        self.cell_high_bridge(xy)
            .then(|| ground.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS))
    }
    fn infantry_destination(&mut self, centre: DriveCoord) -> Option<DriveCoord>;
    fn set_nav_com(&mut self, destination: DriveCoord);
}

fn unit_destination(centre: DriveCoord, host: &impl JumpjetOrderHost) -> DriveCoord {
    let [x, y] = host.cell_coords([centre.x, centre.y]);
    let ground = host.floor_height([x, y]);
    let z = host.bridge_deck_z([x, y], ground).unwrap_or(ground);
    DriveCoord { x, y, z }
}

impl JumpjetRuntime {
    pub const NULL: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

    pub fn destination(&self) -> DriveCoord {
        self.destination
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    /// The flight phase controls readiness. Descent still counts as motion.
    #[inline]
    pub fn is_moving_now(&self) -> bool {
        !matches!(
            self.phase,
            jumpjet_flight::STATE_GROUND | jumpjet_flight::STATE_HOLD
        )
    }

    pub fn phase(&self) -> i32 {
        self.phase
    }

    pub fn params(&self) -> jumpjet_flight::JumpjetFlightParams {
        self.params
    }

    pub fn flight(&self) -> jumpjet_flight::JumpjetFlight {
        self.flight
    }

    pub fn landing_latched(&self) -> bool {
        self.landing_latched
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_destination_for_test(mut self, destination: DriveCoord) -> Self {
        self.destination = destination;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_moving_for_test(mut self, moving: bool) -> Self {
        self.moving = moving;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_phase_for_test(mut self, phase: i32) -> Self {
        self.phase = phase;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_params_for_test(mut self, params: jumpjet_flight::JumpjetFlightParams) -> Self {
        self.params = params;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_flight_for_test(mut self, flight: jumpjet_flight::JumpjetFlight) -> Self {
        self.flight = flight;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_landing_latched_for_test(mut self, landing_latched: bool) -> Self {
        self.landing_latched = landing_latched;
        self
    }

    pub fn coordinate(&self, current: DriveCoord) -> DriveCoord {
        if self.phase == 0 {
            current
        } else {
            self.destination
        }
    }

    pub fn link(&mut self, type_params: &crate::rules::jumpjet_params::JumpjetParams) {
        self.params = jumpjet_flight::JumpjetFlightParams::link(type_params);
        self.flight = jumpjet_flight::JumpjetFlight::linked(&self.params);
    }

    pub fn aim_facing(&mut self, facing: u16, frame: u32) -> bool {
        if self.phase == jumpjet_flight::STATE_TRANSLATE {
            return false;
        }
        self.flight.set_facing_destination(facing, frame);
        true
    }

    /// Phobos `JumpjetLocomotionClass_Unlimbo` (vtable slot `0x007ECDB8`): a
    /// Jumpjet put on the map takes the heading its body has, so a first
    /// take-off no longer starts from the link-time east.
    pub fn take_body_facing(&mut self, body: super::FacingClass, frame: u32) {
        self.flight.take_body_facing(body, frame);
    }

    /// `LocomotionFacing.SetCurrent(DirStruct(facing))` in Phobos
    /// `TechnoTypeExt::CreateUnit` (`Ext/TechnoType/Body.cpp:686`).
    pub fn set_locomotion_facing_current(&mut self, facing: u8, frame: u32) {
        self.flight.set_facing_current(facing, frame);
    }

    /// Phobos CreateUnit BalloonHover branch: order the jumpjet to ascend in
    /// place (`IsMoving=true`, `DestinationCoords=GetCoords()`,
    /// `JumpjetStraightAscend=true`).
    pub fn begin_straight_ascend(&mut self, current: DriveCoord) {
        self.destination = current;
        self.moving = true;
        self.flight.set_straight_ascend(true);
    }

    /// See [`JumpjetFlight::straight_ascend`].
    pub fn straight_ascend(&self) -> bool {
        self.flight.straight_ascend()
    }

    pub fn set_type_flags(
        &mut self,
        climb_ignore_building: bool,
        rotate_on_crash: bool,
        allow_layer_deviation: bool,
        crash_rot: i32,
    ) {
        self.params.set_type_flags(
            climb_ignore_building,
            rotate_on_crash,
            allow_layer_deviation,
            crash_rot,
        );
    }

    fn withdraw_landing(&mut self, host: &mut impl JumpjetOrderHost) {
        if self.destination != Self::NULL && self.phase != 0 && self.landing_latched {
            host.withdraw_landing(self.destination);
            self.landing_latched = false;
        }
    }

    pub fn mark_all_occupation_bits_remove(
        &mut self,
        current: DriveCoord,
        remove: impl FnOnce(DriveCoord),
    ) -> bool {
        let head = self.coordinate(current);
        if head == Self::NULL || (self.phase != 0 && !self.landing_latched) {
            return false;
        }
        remove(head);
        self.landing_latched = false;
        true
    }

    pub fn move_to(
        &mut self,
        request: DriveCoord,
        host: &mut impl JumpjetOrderHost,
    ) -> MoveToOutcome {
        self.withdraw_landing(host);
        self.destination = request;
        if request == Self::NULL {
            self.moving = false;
            return MoveToOutcome::default();
        }
        let unit = host.owner_kind() == FlightOwnerKind::Unit;
        let balloon = host.balloon_hover();
        let seed = coord_cell(request);
        let cell = if unit && !balloon {
            host.move_search(seed, false, false)
        } else {
            let alt = host.cell_high_bridge([request.x, request.y]);
            host.move_search(seed, alt, true)
        }
        .unwrap_or((0, 0));
        let centre = DriveCoord::from(cell_center(cell.into(), 0));
        let adjusted = if unit {
            Some(unit_destination(centre, host))
        } else {
            host.infantry_destination(centre)
        };
        let Some(adjusted) = adjusted.filter(|adjusted| *adjusted != Self::NULL) else {
            return MoveToOutcome::default();
        };
        let entering = host.mission_is_enter();
        if !unit || !(balloon || entering) {
            self.destination = adjusted;
        }
        if !entering {
            host.set_nav_com(self.destination);
        }
        self.moving = true;
        let lifted = self.phase == STATE_DESCEND;
        if lifted {
            self.phase = STATE_ASCEND;
            self.flight.lift_to(self.params.height());
        }
        MoveToOutcome { lifted }
    }

    pub fn stop_moving(&mut self, host: &mut impl JumpjetOrderHost) -> StopOutcome {
        if !self.moving {
            return StopOutcome::Idle;
        }
        self.withdraw_landing(host);
        let here = host.location();
        let Some(cell) = host.stop_search(coord_cell(here)) else {
            return StopOutcome::SearchFailed;
        };
        let WorldCoordinate { x, y, .. } = cell_center(cell.into(), 0);
        let ground = host.floor_height([x, y]);
        let z = host.bridge_deck_z([x, y], ground).unwrap_or(ground);
        StopOutcome::Retargeted(self.move_to(DriveCoord { x, y, z }, host))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn activate(&mut self) {
        if self.phase == 0 && self.moving {
            self.phase = 1;
        }
    }

    pub fn clear_failed_stop_destination(&mut self) {
        self.destination = Self::NULL;
    }
}
