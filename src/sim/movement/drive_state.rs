//! Drive and Ship locomotor runtime state and `LocomotorState` track storage accessors.

use super::locomotion::piggyback::LocomotorRuntimePayload;
use super::locomotor::LocomotorState;
use super::slope_state::SlopeTransitionState;
use super::track_state::{TrackFamily, TrackProgress};
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::sim_geo::DriveCoord;
#[cfg(any(test, feature = "test-support"))]
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

/// Ship locomotor owned destination, committed head, and target speed state.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ShipLocomotionRuntime {
    #[serde(default)]
    destination: Option<DriveCoord>,
    #[serde(default)]
    head_to: Option<DriveCoord>,
    #[serde(default)]
    track: TrackProgress,
    #[serde(default)]
    track_valid: bool,
    #[serde(default)]
    turn_latched: bool,
    #[serde(default = "track_target_fraction_default")]
    target_speed_fraction: NativeF64Bits,
}

/// Drive locomotor owned destination, head-to, and track state.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DriveLocomotionRuntime {
    #[serde(default)]
    destination: Option<DriveCoord>,
    #[serde(default)]
    head_to: Option<DriveCoord>,
    #[serde(default)]
    track: TrackProgress,
    #[serde(default = "drive_end_permitted_default")]
    end_permitted: bool,
    #[serde(default)]
    track_valid: bool,
    #[serde(default)]
    straight: bool,
    #[serde(default)]
    turn_latched: bool,
    #[serde(default = "track_target_fraction_default")]
    target_speed_fraction: NativeF64Bits,
}

fn track_target_fraction_default() -> NativeF64Bits {
    NativeF64Bits::POSITIVE_ZERO
}

fn drive_end_permitted_default() -> bool {
    true
}

impl Default for DriveLocomotionRuntime {
    fn default() -> Self {
        Self {
            destination: None,
            head_to: None,
            track: TrackProgress::default(),
            end_permitted: true,
            track_valid: false,
            straight: false,
            turn_latched: false,
            target_speed_fraction: NativeF64Bits::POSITIVE_ZERO,
        }
    }
}

impl Default for ShipLocomotionRuntime {
    fn default() -> Self {
        Self {
            destination: None,
            head_to: None,
            track: TrackProgress::default(),
            track_valid: false,
            turn_latched: false,
            target_speed_fraction: NativeF64Bits::POSITIVE_ZERO,
        }
    }
}

impl DriveLocomotionRuntime {
    #[cfg(any(test, feature = "test-support"))]
    pub fn destination(&self) -> Option<DriveCoord> {
        self.destination
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn head_to(&self) -> Option<DriveCoord> {
        self.head_to
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn track(&self) -> TrackProgress {
        self.track
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn track_valid(&self) -> bool {
        self.track_valid
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn turn_latched(&self) -> bool {
        self.turn_latched
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn target_speed_fraction(&self) -> SimFixed {
        SimFixed::from_num(f64::from_bits(self.target_speed_fraction.bits()))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn target_speed_fraction_native_for_test(&self) -> NativeF64Bits {
        self.target_speed_fraction
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_speed_fraction_native_for_test(&mut self, value: NativeF64Bits) {
        self.target_speed_fraction = value;
    }
    #[inline]
    pub fn end_permitted(&self) -> bool {
        self.end_permitted
    }
    #[inline]
    pub fn straight(&self) -> bool {
        self.straight
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_destination_for_test(mut self, value: Option<DriveCoord>) -> Self {
        self.destination = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_head_to_for_test(mut self, value: Option<DriveCoord>) -> Self {
        self.head_to = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_track_for_test(mut self, value: TrackProgress) -> Self {
        self.track = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_track_valid_for_test(mut self, value: bool) -> Self {
        self.track_valid = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_turn_latched_for_test(mut self, value: bool) -> Self {
        self.turn_latched = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_target_speed_fraction_for_test(self, value: SimFixed) -> Self {
        self.with_target_speed_fraction_native_for_test(NativeF64Bits::from_bits(
            value.to_num::<f64>().to_bits(),
        ))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_target_speed_fraction_native_for_test(mut self, value: NativeF64Bits) -> Self {
        self.target_speed_fraction = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_end_permitted_for_test(mut self, value: bool) -> Self {
        self.end_permitted = value;
        self
    }
}

impl ShipLocomotionRuntime {
    #[cfg(any(test, feature = "test-support"))]
    pub fn destination(&self) -> Option<DriveCoord> {
        self.destination
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn head_to(&self) -> Option<DriveCoord> {
        self.head_to
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn track(&self) -> TrackProgress {
        self.track
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn track_valid(&self) -> bool {
        self.track_valid
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn turn_latched(&self) -> bool {
        self.turn_latched
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn target_speed_fraction(&self) -> SimFixed {
        SimFixed::from_num(f64::from_bits(self.target_speed_fraction.bits()))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn target_speed_fraction_native_for_test(&self) -> NativeF64Bits {
        self.target_speed_fraction
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_speed_fraction_native_for_test(&mut self, value: NativeF64Bits) {
        self.target_speed_fraction = value;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_destination_for_test(mut self, value: Option<DriveCoord>) -> Self {
        self.destination = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_head_to_for_test(mut self, value: Option<DriveCoord>) -> Self {
        self.head_to = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_track_for_test(mut self, value: TrackProgress) -> Self {
        self.track = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_track_valid_for_test(mut self, value: bool) -> Self {
        self.track_valid = value;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_target_speed_fraction_for_test(mut self, value: SimFixed) -> Self {
        self.target_speed_fraction = NativeF64Bits::from_bits(value.to_num::<f64>().to_bits());
        self
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DriveRuntime {
    slope: SlopeTransitionState,
    retained: Option<DriveLocomotionRuntime>,
}

impl DriveRuntime {
    pub fn at_binary_frame(frame: u32) -> Self {
        Self {
            slope: SlopeTransitionState::at_binary_frame(frame),
            retained: None,
        }
    }

    #[inline]
    pub fn slope(&self) -> &SlopeTransitionState {
        &self.slope
    }
    #[inline]
    pub fn slope_mut(&mut self) -> &mut SlopeTransitionState {
        &mut self.slope
    }
    #[inline]
    pub fn retained(&self) -> Option<&DriveLocomotionRuntime> {
        self.retained.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ShipRuntime {
    slope: SlopeTransitionState,
    retained: Option<ShipLocomotionRuntime>,
}

impl ShipRuntime {
    pub fn at_binary_frame(frame: u32) -> Self {
        Self {
            slope: SlopeTransitionState::at_binary_frame(frame),
            retained: None,
        }
    }

    #[inline]
    pub fn slope(&self) -> &SlopeTransitionState {
        &self.slope
    }
    #[inline]
    pub fn slope_mut(&mut self) -> &mut SlopeTransitionState {
        &mut self.slope
    }
    #[inline]
    pub fn retained(&self) -> Option<&ShipLocomotionRuntime> {
        self.retained.as_ref()
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy)]
enum TrackStorageSelection {
    Installed,
    Stashed,
    Absent,
}

enum TrackRuntimeRef<'a> {
    Drive(&'a DriveRuntime),
    Ship(&'a ShipRuntime),
}
enum TrackRetainedRef<'a> {
    Drive(&'a DriveLocomotionRuntime),
    Ship(&'a ShipLocomotionRuntime),
}
enum TrackRetainedMut<'a> {
    Drive(&'a mut DriveLocomotionRuntime),
    Ship(&'a mut ShipLocomotionRuntime),
}

pub enum TrackStateMutation {
    Destination(Option<DriveCoord>),
    Head(Option<DriveCoord>),
    Progress(TrackProgress),
    Valid(bool),
    TurnLatched(bool),
    DriveStraight(bool),
    TargetFraction(NativeF64Bits),
}

impl TrackRetainedRef<'_> {
    #[inline]
    fn destination(&self) -> Option<DriveCoord> {
        match self {
            Self::Drive(state) => state.destination,
            Self::Ship(state) => state.destination,
        }
    }
    #[inline]
    fn head_to(&self) -> Option<DriveCoord> {
        match self {
            Self::Drive(state) => state.head_to,
            Self::Ship(state) => state.head_to,
        }
    }
    #[inline]
    fn track(&self) -> TrackProgress {
        match self {
            Self::Drive(state) => state.track,
            Self::Ship(state) => state.track,
        }
    }
    #[inline]
    fn track_valid(&self) -> bool {
        match self {
            Self::Drive(state) => state.track_valid,
            Self::Ship(state) => state.track_valid,
        }
    }
    #[inline]
    fn turn_latched(&self) -> bool {
        match self {
            Self::Drive(state) => state.turn_latched,
            Self::Ship(state) => state.turn_latched,
        }
    }
    #[inline]
    fn target_speed_fraction(&self) -> NativeF64Bits {
        match self {
            Self::Drive(state) => state.target_speed_fraction,
            Self::Ship(state) => state.target_speed_fraction,
        }
    }
}

impl TrackRetainedMut<'_> {
    #[inline]
    fn apply(self, mutation: TrackStateMutation) {
        match mutation {
            TrackStateMutation::Destination(value) => match self {
                Self::Drive(state) => state.destination = value,
                Self::Ship(state) => state.destination = value,
            },
            TrackStateMutation::Head(value) => match self {
                Self::Drive(state) => state.head_to = value,
                Self::Ship(state) => state.head_to = value,
            },
            TrackStateMutation::Progress(value) => match self {
                Self::Drive(state) => state.track = value,
                Self::Ship(state) => state.track = value,
            },
            TrackStateMutation::Valid(value) => match self {
                Self::Drive(state) => state.track_valid = value,
                Self::Ship(state) => state.track_valid = value,
            },
            TrackStateMutation::TurnLatched(value) => match self {
                Self::Drive(state) => state.turn_latched = value,
                Self::Ship(state) => state.turn_latched = value,
            },
            TrackStateMutation::DriveStraight(value) => match self {
                Self::Drive(state) => state.straight = value,
                Self::Ship(_) => unreachable!("Drive-only track state selected a Ship"),
            },
            TrackStateMutation::TargetFraction(value) => match self {
                Self::Drive(state) => state.target_speed_fraction = value,
                Self::Ship(state) => state.target_speed_fraction = value,
            },
        }
    }
}

impl LocomotorState {
    #[cfg(any(test, feature = "test-support"))]
    fn track_storage_selection(&self, family: TrackFamily) -> TrackStorageSelection {
        let kind = match family {
            TrackFamily::Drive => LocomotorKind::Drive,
            TrackFamily::Ship => LocomotorKind::Ship,
        };
        if self.active_kind() == kind {
            match (family, &self.runtime_payload()) {
                (TrackFamily::Drive, LocomotorRuntimePayload::Drive(_))
                | (TrackFamily::Ship, LocomotorRuntimePayload::Ship(_)) => {
                    TrackStorageSelection::Installed
                }
                _ => TrackStorageSelection::Absent,
            }
        } else if self.piggyback().is_some() {
            TrackStorageSelection::Stashed
        } else {
            TrackStorageSelection::Absent
        }
    }

    #[cold]
    #[inline(never)]
    fn selected_track_runtime_piggyback(&self, family: TrackFamily) -> Option<TrackRuntimeRef<'_>> {
        let mut current = self;
        loop {
            match (family, current.active_kind(), current.runtime_payload()) {
                (
                    TrackFamily::Drive,
                    LocomotorKind::Drive,
                    LocomotorRuntimePayload::Drive(state),
                ) => return Some(TrackRuntimeRef::Drive(state)),
                (TrackFamily::Ship, LocomotorKind::Ship, LocomotorRuntimePayload::Ship(state)) => {
                    return Some(TrackRuntimeRef::Ship(state));
                }
                (TrackFamily::Drive, LocomotorKind::Drive, _)
                | (TrackFamily::Ship, LocomotorKind::Ship, _) => return None,
                _ => current = current.piggyback().as_deref()?,
            }
        }
    }

    #[inline]
    fn selected_track_runtime(&self, family: TrackFamily) -> Option<TrackRuntimeRef<'_>> {
        match (family, self.active_kind(), self.runtime_payload()) {
            (TrackFamily::Drive, LocomotorKind::Drive, LocomotorRuntimePayload::Drive(state)) => {
                Some(TrackRuntimeRef::Drive(state))
            }
            (TrackFamily::Ship, LocomotorKind::Ship, LocomotorRuntimePayload::Ship(state)) => {
                Some(TrackRuntimeRef::Ship(state))
            }
            (TrackFamily::Drive, LocomotorKind::Drive, _)
            | (TrackFamily::Ship, LocomotorKind::Ship, _) => None,
            _ => match self.piggyback().as_deref() {
                Some(stashed) => stashed.selected_track_runtime_piggyback(family),
                None => None,
            },
        }
    }

    #[inline]
    fn selected_track_retained(&self, family: TrackFamily) -> Option<TrackRetainedRef<'_>> {
        match self.selected_track_runtime(family)? {
            TrackRuntimeRef::Drive(state) => state.retained.as_ref().map(TrackRetainedRef::Drive),
            TrackRuntimeRef::Ship(state) => state.retained.as_ref().map(TrackRetainedRef::Ship),
        }
    }

    #[inline]
    fn installed_track_retained_mut(&mut self) -> Option<TrackRetainedMut<'_>> {
        match self.active_kind() {
            LocomotorKind::Drive => self
                .drive_runtime_mut()?
                .retained
                .as_mut()
                .map(TrackRetainedMut::Drive),
            LocomotorKind::Ship => self
                .ship_runtime_mut()?
                .retained
                .as_mut()
                .map(TrackRetainedMut::Ship),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn selected_drive_runtime(&self) -> Option<&DriveRuntime> {
        match self.selected_track_runtime(TrackFamily::Drive)? {
            TrackRuntimeRef::Drive(state) => Some(state),
            _ => None,
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn selected_ship_runtime(&self) -> Option<&ShipRuntime> {
        match self.selected_track_runtime(TrackFamily::Ship)? {
            TrackRuntimeRef::Ship(state) => Some(state),
            _ => None,
        }
    }

    #[inline]
    pub fn ensure_installed_track_state(&mut self) -> bool {
        if let Some(state) = self.drive_runtime_mut() {
            state.retained.get_or_insert_with(Default::default);
            true
        } else if let Some(state) = self.ship_runtime_mut() {
            state.retained.get_or_insert_with(Default::default);
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn has_track_state(&self, family: TrackFamily) -> bool {
        self.selected_track_retained(family).is_some()
    }
    #[inline]
    pub fn track_destination(&self, family: TrackFamily) -> Option<DriveCoord> {
        self.selected_track_retained(family)
            .and_then(|state| state.destination())
    }
    #[inline]
    pub fn track_head(&self, family: TrackFamily) -> Option<DriveCoord> {
        self.selected_track_retained(family)
            .and_then(|state| state.head_to())
    }
    #[inline]
    pub fn track_progress(&self, family: TrackFamily) -> Option<TrackProgress> {
        self.selected_track_retained(family)
            .map(|state| state.track())
    }
    #[inline]
    pub fn track_valid(&self, family: TrackFamily) -> Option<bool> {
        self.selected_track_retained(family)
            .map(|state| state.track_valid())
    }
    #[inline]
    pub fn track_turn_latched(&self, family: TrackFamily) -> Option<bool> {
        self.selected_track_retained(family)
            .map(|state| state.turn_latched())
    }
    #[inline]
    pub fn drive_straight(&self) -> Option<bool> {
        match self.selected_track_retained(TrackFamily::Drive)? {
            TrackRetainedRef::Drive(state) => Some(state.straight()),
            TrackRetainedRef::Ship(_) => None,
        }
    }
    #[inline]
    pub fn track_target_fraction_native(&self, family: TrackFamily) -> Option<NativeF64Bits> {
        self.selected_track_retained(family)
            .map(|state| state.target_speed_fraction())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn track_target_fraction(&self, family: TrackFamily) -> Option<SimFixed> {
        self.track_target_fraction_native(family)
            .map(|value| SimFixed::from_num(f64::from_bits(value.bits())))
    }

    #[inline]
    pub fn drive_end_permitted(&self) -> bool {
        match (self.active_kind(), &self.runtime_payload()) {
            (LocomotorKind::Drive, LocomotorRuntimePayload::Drive(state)) => state
                .retained
                .as_ref()
                .is_none_or(|state| state.end_permitted()),
            _ => true,
        }
    }

    #[cold]
    #[inline(never)]
    fn apply_track_state_mutation_piggyback(
        &mut self,
        family: TrackFamily,
        mutation: TrackStateMutation,
    ) -> bool {
        match self.piggyback_mut() {
            Some(stashed) => stashed.apply_track_state_mutation(family, mutation),
            None => false,
        }
    }

    #[inline]
    pub fn apply_track_state_mutation(
        &mut self,
        family: TrackFamily,
        mutation: TrackStateMutation,
    ) -> bool {
        let expected = match family {
            TrackFamily::Drive => LocomotorKind::Drive,
            TrackFamily::Ship => LocomotorKind::Ship,
        };
        if self.active_kind() == expected {
            let Some(state) = self.installed_track_retained_mut() else {
                return false;
            };
            state.apply(mutation);
            true
        } else if self.piggyback().is_some() {
            self.apply_track_state_mutation_piggyback(family, mutation)
        } else {
            false
        }
    }
    #[inline]
    pub fn store_track_destination(
        &mut self,
        family: TrackFamily,
        value: Option<DriveCoord>,
    ) -> bool {
        self.apply_track_state_mutation(family, TrackStateMutation::Destination(value))
    }
    #[inline]
    pub fn store_track_head(&mut self, family: TrackFamily, value: Option<DriveCoord>) -> bool {
        self.apply_track_state_mutation(family, TrackStateMutation::Head(value))
    }
    #[inline]
    pub fn store_track_progress(&mut self, family: TrackFamily, value: TrackProgress) -> bool {
        self.apply_track_state_mutation(family, TrackStateMutation::Progress(value))
    }
    #[inline]
    pub fn store_track_valid(&mut self, family: TrackFamily, value: bool) -> bool {
        self.apply_track_state_mutation(family, TrackStateMutation::Valid(value))
    }
    #[inline]
    pub fn store_track_turn_latched(&mut self, family: TrackFamily, value: bool) -> bool {
        self.apply_track_state_mutation(family, TrackStateMutation::TurnLatched(value))
    }
    #[inline]
    pub fn store_drive_straight(&mut self, value: bool) -> bool {
        self.apply_track_state_mutation(
            TrackFamily::Drive,
            TrackStateMutation::DriveStraight(value),
        )
    }
    #[inline]
    pub fn store_track_target_fraction_native(
        &mut self,
        family: TrackFamily,
        value: NativeF64Bits,
    ) -> bool {
        self.apply_track_state_mutation(family, TrackStateMutation::TargetFraction(value))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn store_track_target_fraction(&mut self, family: TrackFamily, value: SimFixed) -> bool {
        self.store_track_target_fraction_native(
            family,
            NativeF64Bits::from_bits(value.to_num::<f64>().to_bits()),
        )
    }

    #[inline]
    pub fn store_drive_end_permission(&mut self, value: bool) -> bool {
        match self.drive_runtime_mut() {
            Some(state) => {
                let Some(state) = state.retained.as_mut() else {
                    return false;
                };
                state.end_permitted = value;
                true
            }
            None => false,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_drive_state_for_test(
        &mut self,
        retained: Option<DriveLocomotionRuntime>,
    ) -> bool {
        match self.track_storage_selection(TrackFamily::Drive) {
            TrackStorageSelection::Installed => match self.runtime_payload_mut_for_test() {
                LocomotorRuntimePayload::Drive(state) => {
                    state.retained = retained;
                    true
                }
                _ => false,
            },
            TrackStorageSelection::Stashed => self
                .piggyback_mut()
                .unwrap()
                .install_drive_state_for_test(retained),
            TrackStorageSelection::Absent => false,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_ship_state_for_test(&mut self, retained: Option<ShipLocomotionRuntime>) -> bool {
        match self.track_storage_selection(TrackFamily::Ship) {
            TrackStorageSelection::Installed => match self.runtime_payload_mut_for_test() {
                LocomotorRuntimePayload::Ship(state) => {
                    state.retained = retained;
                    true
                }
                _ => false,
            },
            TrackStorageSelection::Stashed => self
                .piggyback_mut()
                .unwrap()
                .install_ship_state_for_test(retained),
            TrackStorageSelection::Absent => false,
        }
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;

    #[test]
    fn selected_track_runtime_handles_installed_mismatched_and_piggybacked_chains() {
        let mut drive = LocomotorState::for_test_kind(LocomotorKind::Drive);
        assert!(drive.ensure_installed_track_state());
        let dest = DriveCoord {
            x: 1024,
            y: 2048,
            z: 0,
        };
        let head = DriveCoord {
            x: 512,
            y: 768,
            z: 0,
        };
        let progress = TrackProgress::for_test(4, 2, false, 11);
        assert!(drive.store_track_destination(TrackFamily::Drive, Some(dest)));
        assert!(drive.store_track_head(TrackFamily::Drive, Some(head)));
        assert!(drive.store_track_progress(TrackFamily::Drive, progress));
        assert!(drive.store_track_valid(TrackFamily::Drive, true));
        assert!(drive.store_track_turn_latched(TrackFamily::Drive, true));
        assert!(drive.store_drive_straight(true));
        assert!(!drive.has_track_state(TrackFamily::Ship));
        assert_eq!(drive.track_destination(TrackFamily::Drive), Some(dest));
        assert_eq!(drive.track_head(TrackFamily::Drive), Some(head));
        assert_eq!(drive.track_progress(TrackFamily::Drive), Some(progress));
        assert_eq!(drive.track_valid(TrackFamily::Drive), Some(true));
        assert_eq!(drive.track_turn_latched(TrackFamily::Drive), Some(true));
        assert_eq!(drive.drive_straight(), Some(true));

        // Suspend Drive beneath Teleport, then beneath Walk (2-level piggyback chain).
        assert!(drive.begin_piggyback(LocomotorKind::Teleport, 0));
        assert!(drive.begin_piggyback(LocomotorKind::Walk, 0));
        assert!(drive.has_track_state(TrackFamily::Drive));
        assert!(!drive.has_track_state(TrackFamily::Ship));
        assert_eq!(drive.track_destination(TrackFamily::Drive), Some(dest));
        assert_eq!(drive.track_head(TrackFamily::Drive), Some(head));
        assert_eq!(drive.track_progress(TrackFamily::Drive), Some(progress));
        assert_eq!(drive.track_valid(TrackFamily::Drive), Some(true));
        assert_eq!(drive.drive_straight(), Some(true));

        // Mutations traverse the piggyback chain to the stashed Drive state.
        let new_head = DriveCoord {
            x: 768,
            y: 1024,
            z: 0,
        };
        assert!(drive.store_track_head(TrackFamily::Drive, Some(new_head)));
        assert!(drive.store_drive_straight(false));
        assert!(!drive.store_track_head(TrackFamily::Ship, Some(new_head)));
        assert_eq!(drive.track_head(TrackFamily::Drive), Some(new_head));
        assert_eq!(drive.drive_straight(), Some(false));
    }
}
