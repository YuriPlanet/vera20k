//! Drive and Ship locomotor runtime state and `LocomotorState` track storage accessors.

#[cfg(all(test, tests_sim_world))]
use super::locomotion::piggyback::LocomotorRuntimePayload;
use super::locomotor::LocomotorState;
use super::slope_state::SlopeTransitionState;
use super::track_state::{TrackFamily, TrackProgress};
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::sim_geo::DriveCoord;
#[cfg(any(test, feature = "test-support"))]
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

/// The active or suspended vehicle's one track. Ship movement uses
/// the same fields, leaving the two ground-only flags at their defaults.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename = "DriveLocomotionRuntime")]
pub struct TrackMotion {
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

impl Default for TrackMotion {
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

impl TrackMotion {
    /// The selector and validity flag decide whether a track owns the
    /// current segment. A movement callback can already have cleared its head.
    #[inline]
    pub fn active(&self) -> bool {
        self.track_valid && self.track.turn_index() != -1
    }

    /// Movement and presence of a committed head. Height alone cannot
    /// move an actor off its current ground coordinates.
    #[inline]
    pub fn motion_at(&self, xy: [i32; 2]) -> (bool, bool) {
        let nonnull = |c: &DriveCoord| c.x != 0 || c.y != 0 || c.z != 0;
        let head = self.head_to.filter(nonnull);
        (
            self.destination.is_some_and(|c| nonnull(&c)) || head.is_some_and(|c| [c.x, c.y] != xy),
            head.is_some(),
        )
    }

    #[inline]
    pub fn destination(&self) -> Option<DriveCoord> {
        self.destination
    }
    #[inline]
    pub fn head_to(&self) -> Option<DriveCoord> {
        self.head_to
    }
    #[inline]
    pub fn track(&self) -> TrackProgress {
        self.track
    }
    #[inline]
    pub fn track_valid(&self) -> bool {
        self.track_valid
    }
    #[inline]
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

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename = "DriveRuntime")]
pub struct TrackRuntime {
    slope: SlopeTransitionState,
    retained: Option<TrackMotion>,
}

impl TrackRuntime {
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
    pub fn retained(&self) -> Option<&TrackMotion> {
        self.retained.as_ref()
    }
}

// Existing callers name the locomotor family when constructing fixtures.
pub type DriveLocomotionRuntime = TrackMotion;
pub type ShipLocomotionRuntime = TrackMotion;
pub type DriveRuntime = TrackRuntime;
pub type ShipRuntime = TrackRuntime;

/// The saved Ship has no ground flags. Keep the distinction at the
/// snapshot and checksum boundary, away from the motion loop.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename = "ShipLocomotionRuntime")]
struct SavedShipMotion {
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

impl From<&TrackMotion> for SavedShipMotion {
    fn from(state: &TrackMotion) -> Self {
        Self {
            destination: state.destination,
            head_to: state.head_to,
            track: state.track,
            track_valid: state.track_valid,
            turn_latched: state.turn_latched,
            target_speed_fraction: state.target_speed_fraction,
        }
    }
}

impl From<SavedShipMotion> for TrackMotion {
    fn from(state: SavedShipMotion) -> Self {
        Self {
            destination: state.destination,
            head_to: state.head_to,
            track: state.track,
            track_valid: state.track_valid,
            turn_latched: state.turn_latched,
            target_speed_fraction: state.target_speed_fraction,
            ..Self::default()
        }
    }
}

impl TrackRuntime {
    pub fn hash_ship_motion(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.retained().map(SavedShipMotion::from).hash(hasher);
    }
}

pub(super) mod ship {
    use super::*;
    use serde::{Deserialize, Serialize};
    #[derive(Serialize, Deserialize)]
    #[serde(rename = "ShipRuntime")]
    struct Snapshot {
        slope: SlopeTransitionState,
        retained: Option<SavedShipMotion>,
    }
    pub fn serialize<S: serde::Serializer>(
        state: &TrackRuntime,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Snapshot {
            slope: state.slope,
            retained: state.retained().map(SavedShipMotion::from),
        }
        .serialize(serializer)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<TrackRuntime, D::Error> {
        let state = Snapshot::deserialize(deserializer)?;
        Ok(TrackRuntime {
            slope: state.slope,
            retained: state.retained.map(TrackMotion::from),
        })
    }
}

impl LocomotorState {
    /// A matching kind masks earlier instances even if the payload
    /// is missing or disagrees with that kind.
    #[inline]
    fn selected_track(&self, family: TrackFamily) -> Option<&TrackRuntime> {
        let mut current = self;
        while TrackFamily::from_kind(current.active_kind()) != Some(family) {
            current = current.piggyback().as_deref()?;
        }
        current.installed_track()
    }

    #[inline]
    pub fn track_motion(&self, family: TrackFamily) -> Option<&TrackMotion> {
        self.selected_track(family)?.retained()
    }

    #[inline]
    fn edit_track(&mut self, family: TrackFamily, write: impl FnOnce(&mut TrackMotion)) -> bool {
        let Some(motion) = self
            .selected_track_mut(family)
            .and_then(|state| state.retained.as_mut())
        else {
            return false;
        };
        write(motion);
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn selected_drive_runtime(&self) -> Option<&DriveRuntime> {
        self.selected_track(TrackFamily::Drive)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn selected_ship_runtime(&self) -> Option<&ShipRuntime> {
        self.selected_track(TrackFamily::Ship)
    }

    #[inline]
    pub fn ensure_installed_track_state(&mut self) -> bool {
        let Some(state) = self.installed_track_mut() else {
            return false;
        };
        state.retained.get_or_insert_with(Default::default);
        true
    }

    #[inline]
    pub fn has_track_state(&self, family: TrackFamily) -> bool {
        self.track_motion(family).is_some()
    }
    #[inline]
    pub fn track_destination(&self, family: TrackFamily) -> Option<DriveCoord> {
        self.track_motion(family)
            .and_then(|state| state.destination())
    }
    #[inline]
    pub fn track_head(&self, family: TrackFamily) -> Option<DriveCoord> {
        self.track_motion(family).and_then(|state| state.head_to())
    }
    #[inline]
    pub fn track_progress(&self, family: TrackFamily) -> Option<TrackProgress> {
        self.track_motion(family).map(|state| state.track())
    }
    #[inline]
    pub fn track_valid(&self, family: TrackFamily) -> Option<bool> {
        self.track_motion(family).map(|state| state.track_valid())
    }
    #[inline]
    pub fn track_turn_latched(&self, family: TrackFamily) -> Option<bool> {
        self.track_motion(family).map(|state| state.turn_latched())
    }
    #[inline]
    pub fn drive_straight(&self) -> Option<bool> {
        self.track_motion(TrackFamily::Drive)
            .map(TrackMotion::straight)
    }
    #[inline]
    pub fn track_target_fraction_native(&self, family: TrackFamily) -> Option<NativeF64Bits> {
        self.track_motion(family)
            .map(|state| state.target_speed_fraction)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn track_target_fraction(&self, family: TrackFamily) -> Option<SimFixed> {
        self.track_target_fraction_native(family)
            .map(|value| SimFixed::from_num(f64::from_bits(value.bits())))
    }

    #[inline]
    pub fn drive_end_permitted(&self) -> bool {
        self.active_kind() != LocomotorKind::Drive
            || self
                .installed_track()
                .and_then(TrackRuntime::retained)
                .is_none_or(TrackMotion::end_permitted)
    }

    #[inline]
    pub fn ship_end_permitted(&self) -> bool {
        self.active_kind() != LocomotorKind::Ship
            || self
                .installed_track()
                .and_then(TrackRuntime::retained)
                .is_none_or(TrackMotion::end_permitted)
    }

    #[inline]
    pub fn store_track_destination(
        &mut self,
        family: TrackFamily,
        value: Option<DriveCoord>,
    ) -> bool {
        self.edit_track(family, |state| state.destination = value)
    }
    #[inline]
    pub fn store_track_head(&mut self, family: TrackFamily, value: Option<DriveCoord>) -> bool {
        self.edit_track(family, |state| state.head_to = value)
    }
    /// Stop the active locomotor. Its committed head can still finish
    /// the segment. The movement pass owns the applied speed.
    pub fn stop_track(&mut self) {
        use crate::util::native_x87::{
            MaskedX87Chop53 as X,
            MaskedX87Ordering::{Less, Unordered},
        };

        let Some(track) = self.installed_track_mut() else {
            return;
        };
        let motion = track.retained.get_or_insert_with(Default::default);
        // Keep the promoted single-precision limit and the unordered case.
        let limit = X::load_f64(NativeF64Bits::from_bits(0x3fd3_3333_4000_0000));
        let target = X::load_f64(motion.target_speed_fraction);
        motion.target_speed_fraction =
            X::store_f64_masked_chop(if matches!(X::compare(target, limit), Less | Unordered) {
                target
            } else {
                limit
            });
        motion.destination = None;
    }

    /// A step can begin a segment or continue the current one. Only
    /// the first step sets the new head and direction policy.
    #[inline]
    pub fn advance_track(
        &mut self,
        family: TrackFamily,
        progress: TrackProgress,
        target: Option<NativeF64Bits>,
        start: Option<(DriveCoord, bool)>,
    ) {
        self.edit_track(family, |motion| {
            if let Some((head, straight)) = start {
                if family == TrackFamily::Drive {
                    motion.straight = straight;
                }
                motion.head_to = Some(head);
                motion.track_valid = true;
            }
            if let Some(target) = target {
                motion.target_speed_fraction = target;
            }
            motion.track = progress;
        });
    }

    #[inline]
    pub fn store_track_progress(&mut self, family: TrackFamily, value: TrackProgress) -> bool {
        self.edit_track(family, |state| state.track = value)
    }
    #[inline]
    pub fn store_track_valid(&mut self, family: TrackFamily, value: bool) -> bool {
        self.edit_track(family, |state| state.track_valid = value)
    }
    #[inline]
    pub fn store_track_turn_latched(&mut self, family: TrackFamily, value: bool) -> bool {
        self.edit_track(family, |state| state.turn_latched = value)
    }
    #[inline]
    pub fn store_drive_straight(&mut self, value: bool) -> bool {
        self.edit_track(TrackFamily::Drive, |state| state.straight = value)
    }
    #[inline]
    pub fn store_track_target_fraction_native(
        &mut self,
        family: TrackFamily,
        value: NativeF64Bits,
    ) -> bool {
        self.edit_track(family, |state| state.target_speed_fraction = value)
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
        if self.active_kind() != LocomotorKind::Drive {
            return false;
        }
        let Some(motion) = self
            .installed_track_mut()
            .and_then(|state| state.retained.as_mut())
        else {
            return false;
        };
        motion.end_permitted = value;
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_drive_state_for_test(
        &mut self,
        retained: Option<DriveLocomotionRuntime>,
    ) -> bool {
        let Some(state) = self.selected_track_mut(TrackFamily::Drive) else {
            return false;
        };
        state.retained = retained;
        true
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_ship_state_for_test(&mut self, retained: Option<ShipLocomotionRuntime>) -> bool {
        let Some(state) = self.selected_track_mut(TrackFamily::Ship) else {
            return false;
        };
        state.retained = retained;
        true
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;

    #[test]
    fn both_track_families_round_trip_their_original_fields_and_variant() {
        use crate::util::save_codec::{deserialize, serialize};
        let destination = Some(DriveCoord {
            x: 94,
            y: -65,
            z: 33,
        });
        let head = Some(DriveCoord {
            x: 32,
            y: 76,
            z: -88,
        });
        let progress = TrackProgress::for_test(4, 2, true, 11);
        let speed = NativeF64Bits::from_bits(0.625f64.to_bits());
        let slope = SlopeTransitionState::at_binary_frame(76);
        let ship = (destination, head, progress, true, false, speed);
        let drive = (destination, head, progress, false, true, true, false, speed);
        for (old, kind) in [
            (
                serialize(&(0u32, slope, Some(drive))).unwrap(),
                TrackFamily::Drive,
            ),
            (
                serialize(&(5u32, slope, Some(ship))).unwrap(),
                TrackFamily::Ship,
            ),
        ] {
            let payload: LocomotorRuntimePayload = deserialize(&old).unwrap();
            assert_eq!(serialize(&payload).unwrap(), old);
            let state = match (&payload, kind) {
                (LocomotorRuntimePayload::Drive(state), TrackFamily::Drive)
                | (LocomotorRuntimePayload::Ship(state), TrackFamily::Ship) => state,
                _ => panic!("wrong variant"),
            };
            let motion = state.retained().unwrap();
            assert_eq!(motion.track, progress);
            assert_eq!(motion.destination, destination);
            assert_eq!(motion.head_to, head);
            assert!(motion.track_valid);
            assert!(!motion.turn_latched);
            assert_eq!(motion.target_speed_fraction, speed);
            assert_eq!(motion.end_permitted, kind == TrackFamily::Ship);
            assert_eq!(motion.straight, kind == TrackFamily::Drive);
        }
    }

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
