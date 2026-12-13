//! DriveLocomotion runtime helpers.
//!
//! This module owns Drive-specific state updates. Detailed DriveTrack
//! consumption remains in `track_host`; this file owns private per-instance
//! storage and the Drive/Ship speed prefix. Storage operations do not
//! duplicate native movement ports.

use super::FacingClass;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::components::FootSpeedState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::game_entity::GameEntity;
#[cfg(any(test, feature = "test-support"))]
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{MaskedX87Chop53 as M, MaskedX87Ordering, NativeF64Bits};

pub use vera20k_sim_world::sim::movement::drive_state::{
    DriveLocomotionRuntime, DriveRuntime, ShipLocomotionRuntime, ShipRuntime, TrackStateMutation,
};

// Drive qwords 0x7E6240/0x7E6248/0x7E6250 (Ship 0x7F1308/0x7F1310/0x7F1318):
// the 0.3 brake floor, the 0.1 sinking floor and the 0.0015 sinking brake,
// promoted binary32; crush cap 0x7E3548 (binary64 0.2).
const DRIVE_DESTINATION_BRAKE_FLOOR: NativeF64Bits =
    NativeF64Bits::from_bits(0x3fd3_3333_4000_0000);
const SINKING_BRAKE_FLOOR: NativeF64Bits = NativeF64Bits::from_bits(0x3fb9_9999_a000_0000);
const SINKING_BRAKE: NativeF64Bits = NativeF64Bits::from_bits(0x3f58_9374_c000_0000);
pub(super) const CRUSH_SLOWDOWN_CAP: NativeF64Bits =
    NativeF64Bits::from_bits(0x3fc9_9999_9999_999a);

/// Drive4B0EF0, Ship6A05C0, Hover516370 and Teleport7192C0 have identical
/// ILocomotion+4C bodies: Set4C9220 on the owner's PrimaryFacing+388.
/// The active-slot adapter calls this same delegate; Drive Process also
/// calls its concrete owner directly. A repeated destination retains its
/// running timer (tools/mcv_deploy_oracle.json turns).
pub(crate) fn drive_do_turn(body_facing: &mut FacingClass, desired: u16, frame: u32) {
    body_facing.set(desired, frame);
}

/// The live inputs of one Drive/Ship speed prefix (Drive 0x004B0F20..0x004B1295,
/// Ship 0x006A05F0..0x006A095D), read by `track_speed::advance`.
pub(super) struct TrackSpeedPrefix {
    pub accelerates: bool,
    /// Already includes the Unit RTTI gate; Passive on a non-Unit is ignored.
    pub unit_passive: bool,
    pub selector: i32,
    /// Drive: actual owner virtual+38C. Ship: actual Type+678 integer.
    pub raw_type_speed: i32,
    pub accel: NativeF64Bits,
    pub decel: NativeF64Bits,
    pub slowdown_distance: i32,
    pub sinking: bool,
    pub crush_slowdown: bool,
    /// Phobos `CrushSlowdownMultiplier`, or the stock binary64 0.2.
    pub crush_slowdown_multiplier: NativeF64Bits,
    /// Phobos `SkipCrushSlowdown`: bypass the crush cap, not the flag.
    pub skip_crush_slowdown: bool,
}

impl TrackSpeedPrefix {
    pub(super) fn applies_acceleration(&self) -> bool {
        self.accelerates && self.selector < 64 && !self.unit_passive
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrackSpeedStep {
    /// Class+50: unchanged bit-for-bit except the crush arm's FLD/FSTP.
    pub target: NativeF64Bits,
    /// Exact double argument to the Foot setter, before that setter's clamp.
    pub set_fraction: Option<NativeF64Bits>,
}

/// The native TEST AH,1 condition: both Less and Unordered set C0.
fn track_c0_set(order: MaskedX87Ordering) -> bool {
    matches!(
        order,
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
    )
}

/// Process_Drive_Track speed prefix: Drive4B0F74..4B1218 / Ship6A0644..6A08E0.
/// Exact PC53/chop arithmetic feeds the same frame's movement budget.
/// The track host hands the resulting applied fraction to linked Units on
/// the accelerating path (Drive 0x4B1218, Ship 0x6A08E0).
///
/// `distance` is called exactly once only after Accelerates/selector/Passive
/// gates. The native distance owner is a pure ground/Cell query. Live mutable
/// receiver callbacks are not represented by this closure or these snapshots.
pub(super) fn track_speed_prefix(
    input: &TrackSpeedPrefix,
    distance: impl FnOnce() -> i32,
    target: NativeF64Bits,
    applied: NativeF64Bits,
) -> TrackSpeedStep {
    use MaskedX87Ordering::Greater;

    let unchanged_target = |set_fraction| TrackSpeedStep {
        target,
        set_fraction,
    };

    // Direct MOV/PUSH of both target words: no x87 load/store normalization.
    // This branch also bypasses the accelerating linked-member propagation.
    if !input.accelerates {
        return unchanged_target(Some(target));
    }
    // Signed selector comparison; negative values are not rejected here.
    if !input.applies_acceleration() {
        return unchanged_target(None);
    }

    // The native saved applied double is loaded only after the lazy distance
    // calculation. Neither destination braking nor sinking changes class+50.
    // The ordinary destination branch takes priority over sinking.
    let braking = if distance() < input.slowdown_distance {
        let product = M::mul(M::load_i32(input.raw_type_speed), M::load_f64(input.decel));
        let candidate = M::sub(M::load_f64(applied), product);
        // FLD floor; FCOMP candidate; TEST AH,41: only Greater picks floor.
        // Equal, Less, and Unordered spill the arithmetic result instead.
        Some(
            if M::compare(M::load_f64(DRIVE_DESTINATION_BRAKE_FLOOR), candidate) == Greater {
                DRIVE_DESTINATION_BRAKE_FLOOR
            } else {
                M::store_f64_masked_chop(candidate)
            },
        )
    } else if input.sinking {
        let product = M::mul(
            M::load_i32(input.raw_type_speed),
            M::load_f64(SINKING_BRAKE),
        );
        let candidate = M::sub(M::load_f64(applied), product);
        Some(
            if M::compare(M::load_f64(SINKING_BRAKE_FLOOR), candidate) == Greater {
                SINKING_BRAKE_FLOOR
            } else {
                M::store_f64_masked_chop(candidate)
            },
        )
    } else {
        None
    };

    // Native computes/spills any brake candidate before testing Foot+6B5,
    // even though the crush arm subsequently overwrites that local argument.
    if input.crush_slowdown {
        // Phobos `SkipCrushSlowdown` jumps over the cap and keeps class+50 /
        // the Foot argument at the unchanged target.
        if input.skip_crush_slowdown {
            return unchanged_target(Some(target));
        }
        let selected = if track_c0_set(M::compare(
            M::load_f64(target),
            M::load_f64(input.crush_slowdown_multiplier),
        )) {
            M::load_f64(target)
        } else {
            M::load_f64(input.crush_slowdown_multiplier)
        };
        // The same register is FST to local and FSTP to class+50. Both stores
        // have identical bits, including quieting a selected signaling NaN.
        let capped = M::store_f64_masked_chop(selected);
        return TrackSpeedStep {
            target: capped,
            set_fraction: Some(capped),
        };
    }
    if let Some(braked) = braking {
        return unchanged_target(Some(braked));
    }

    // TEST AH,1: an unordered applied/target comparison takes acceleration.
    if track_c0_set(M::compare(M::load_f64(applied), M::load_f64(target))) {
        // FLD accel; FADD applied. Preserve operand and operation order.
        let candidate = M::add(M::load_f64(input.accel), M::load_f64(applied));
        let selected = if track_c0_set(M::compare(M::load_f64(target), candidate)) {
            // The original explicitly FLDs target again before the store.
            M::load_f64(target)
        } else {
            candidate
        };
        return unchanged_target(Some(M::store_f64_masked_chop(selected)));
    }

    // Second native comparison uses TEST AH,41: only Greater decelerates.
    // Equal performs no setter. This is not f64 min/max or a total ordering.
    if M::compare(M::load_f64(applied), M::load_f64(target)) == Greater {
        let product = M::mul(M::load_i32(input.raw_type_speed), M::load_f64(input.decel));
        let candidate = M::sub(M::load_f64(applied), product);
        let selected = if M::compare(M::load_f64(target), candidate) == Greater {
            M::load_f64(target)
        } else {
            candidate
        };
        return unchanged_target(Some(M::store_f64_masked_chop(selected)));
    }
    unchanged_target(None)
}

#[cfg(all(test, tests_sim_motion))]
mod tests {
    use super::*;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::components::{DriveCoord, TrackProgress};
    use crate::sim::movement::foot_speed::owner_current_speed_from_fraction;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::movement::track_process::TrackFamily;
    use crate::util::fixed_math::{SIM_HALF, SIM_ONE, SIM_ZERO};

    #[test]
    fn complete_track_payload_survives_suspension_serialization_and_end() {
        for (family, kind) in [
            (TrackFamily::Drive, LocomotorKind::Drive),
            (TrackFamily::Ship, LocomotorKind::Ship),
        ] {
            let mut state = LocomotorState::for_test_kind(kind);
            assert!(!state.has_track_state(family));
            assert!(!state.store_track_valid(family, true));
            assert!(state.ensure_installed_track_state());
            state.active_slope_transition_mut().unwrap().snap(2, 100);
            state
                .active_slope_transition_mut()
                .unwrap()
                .sample_process_entry(5, 200);
            let destination = Some(DriveCoord::cell(9, 8, 416));
            let head = Some(DriveCoord::cell(8, 8, 416));
            let progress = TrackProgress::for_test(3, 7, true, -11);
            assert!(state.store_track_destination(family, destination));
            assert!(state.store_track_head(family, head));
            assert!(state.store_track_progress(family, progress));
            assert!(state.store_track_valid(family, true));
            assert!(state.store_track_turn_latched(family, true));
            let target = NativeF64Bits::from_bits(0x3ff3_3333_3333_3333);
            assert!(state.store_track_target_fraction_native(family, target));
            assert_eq!(state.track_target_fraction_native(family), Some(target));
            let payload_hash = |state: &LocomotorState| {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::hash::DefaultHasher::new();
                match family {
                    TrackFamily::Drive => state
                        .selected_drive_runtime()
                        .unwrap()
                        .retained()
                        .hash(&mut hasher),
                    TrackFamily::Ship => state
                        .selected_ship_runtime()
                        .unwrap()
                        .retained()
                        .hash(&mut hasher),
                }
                hasher.finish()
            };
            let mut adjacent = state.clone();
            assert!(adjacent.store_track_target_fraction_native(
                family,
                NativeF64Bits::from_bits(target.bits() ^ 1),
            ));
            assert_ne!(payload_hash(&state), payload_hash(&adjacent));
            if family == TrackFamily::Drive {
                assert!(state.store_drive_end_permission(false));
                assert_eq!(state.drive_straight(), Some(false));
                let unlatched = state.clone();
                assert!(state.store_drive_straight(true));
                let payload_hash = |state: &LocomotorState| {
                    use std::hash::{Hash, Hasher};
                    let mut hasher = std::hash::DefaultHasher::new();
                    state
                        .selected_drive_runtime()
                        .unwrap()
                        .retained()
                        .hash(&mut hasher);
                    hasher.finish()
                };
                assert_ne!(payload_hash(&state), payload_hash(&unlatched));
            }
            let before = state.clone();
            assert!(state.begin_piggyback(LocomotorKind::Teleport, 999));
            assert_eq!(state.track_destination(family), destination);
            assert_eq!(state.track_head(family), head);
            assert_eq!(state.track_progress(family), Some(progress));
            assert_eq!(state.track_target_fraction_native(family), Some(target));
            if family == TrackFamily::Drive {
                assert_eq!(state.drive_straight(), Some(true));
            }
            assert!(!state.ensure_installed_track_state());

            let bytes = serde_json::to_vec(&state).unwrap();
            let mut loaded: LocomotorState = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(loaded, state);
            let released = loaded.end_piggyback().unwrap();
            assert_eq!(released.active_kind(), LocomotorKind::Teleport);
            assert_eq!(loaded, before);
            if family == TrackFamily::Drive {
                assert_eq!(loaded.drive_straight(), Some(true));
                let mut retired = loaded.clone();
                let mut selector = retired.track_progress(family).unwrap();
                selector.clear_selector();
                retired.store_track_progress(family, selector);
                retired.store_track_head(family, None);
                assert_eq!(retired.drive_straight(), Some(true));
            }
            assert_eq!(loaded.track_destination(family), destination);
            assert_eq!(loaded.track_progress(family), Some(progress));
            assert_eq!(loaded.track_target_fraction_native(family), Some(target));
        }
    }

    #[test]
    fn matching_installed_absence_masks_saved_retained_state() {
        let mut state = LocomotorState::for_test_kind(LocomotorKind::Drive);
        assert!(state.ensure_installed_track_state());
        let destination = Some(DriveCoord::cell(5, 6, 0));
        assert!(state.store_track_destination(TrackFamily::Drive, destination));
        let before = state.clone();
        assert!(state.begin_piggyback(LocomotorKind::Drive, 200));
        assert!(!state.has_track_state(TrackFamily::Drive));
        assert_eq!(state.track_destination(TrackFamily::Drive), None);
        assert!(!state.store_track_destination(TrackFamily::Drive, None));
        assert!(!state.store_drive_end_permission(false));
        assert!(state.drive_end_permitted());
        assert!(state.ensure_installed_track_state());
        assert_eq!(state.track_destination(TrackFamily::Drive), None);
        state.end_piggyback().unwrap();
        assert_eq!(state, before);
        assert_eq!(state.track_destination(TrackFamily::Drive), destination);
    }

    fn prefix(accelerates: bool, raw_type_speed: i32, slowdown_distance: i32) -> TrackSpeedPrefix {
        TrackSpeedPrefix {
            accelerates,
            unit_passive: false,
            selector: 0,
            raw_type_speed,
            accel: NativeF64Bits::from_bits(0x3f9e_b851_eb85_1eb8),
            decel: NativeF64Bits::from_bits(0x3f60_624d_d2f1_a9fc),
            slowdown_distance,
            sinking: false,
            crush_slowdown: false,
            crush_slowdown_multiplier: CRUSH_SLOWDOWN_CAP,
            skip_crush_slowdown: false,
        }
    }

    #[test]
    fn crush_multiplier_and_skip_select_the_authored_cap() {
        let target = NativeF64Bits::from_bits(1.0_f64.to_bits());
        let applied = NativeF64Bits::from_bits(0.5_f64.to_bits());
        let mut input = prefix(true, 17, 500);
        input.crush_slowdown = true;

        let stock = track_speed_prefix(&input, || 500, target, applied);
        assert_eq!(stock.target, CRUSH_SLOWDOWN_CAP, "stock 0.2 cap");

        input.crush_slowdown_multiplier = NativeF64Bits::from_bits(0.5_f64.to_bits());
        let custom = track_speed_prefix(&input, || 500, target, applied);
        assert_eq!(
            custom.target,
            NativeF64Bits::from_bits(0.5_f64.to_bits()),
            "the authored multiplier replaces the stock cap"
        );
        assert_eq!(custom.set_fraction, Some(custom.target));

        input.skip_crush_slowdown = true;
        let skipped = track_speed_prefix(&input, || 500, target, applied);
        assert_eq!(skipped.target, target, "skip keeps class+50 unchanged");
        assert_eq!(skipped.set_fraction, Some(target));
    }

    #[test]
    fn gsi_13_06_stock_shp_current_speed_preserves_native_truncation() {
        use crate::util::fixed_math::ra2_speed_to_leptons_per_second;

        let stock_ship_speed = ra2_speed_to_leptons_per_second(8);
        assert_eq!(
            owner_current_speed_from_fraction(stock_ship_speed, SimFixed::lit("0.03")),
            0,
            "DLPH/SQD first acceleration step truncates to zero"
        );
        assert_eq!(
            owner_current_speed_from_fraction(stock_ship_speed, SimFixed::lit("0.06")),
            1
        );
        let stock_dron_speed = ra2_speed_to_leptons_per_second(10);
        assert_eq!(
            owner_current_speed_from_fraction(stock_dron_speed, SimFixed::lit("0.03")),
            0,
            "DRON's raw stage 25 still truncates 0.75 to zero"
        );
        assert_eq!(
            owner_current_speed_from_fraction(stock_dron_speed, SIM_ONE),
            25,
            "Accelerates=false DRON uses its full converted type speed"
        );
    }

    #[test]
    fn gsi_13_06_nonterminal_ship_post_stop_process_preserves_clamped_target() {
        use crate::util::fixed_math::ra2_speed_to_leptons_per_second;

        let speed = ra2_speed_to_leptons_per_second(8);
        let mut owner_speed = FootSpeedState::default();
        owner_speed.set_speed_fraction(SIM_HALF);
        let ship = ShipLocomotionRuntime::default()
            .with_target_speed_fraction_for_test(SimFixed::lit("0.3"));

        let mut ship = ship;
        for _ in 0..10 {
            let step = track_speed_prefix(
                &prefix(
                    true,
                    crate::util::fixed_math::ra2_speed_to_leptons_per_frame(8),
                    0,
                ),
                || 256,
                ship.target_speed_fraction_native_for_test(),
                owner_speed.native_applied_fraction(),
            );
            ship.set_target_speed_fraction_native_for_test(step.target);
            if let Some(fraction) = step.set_fraction {
                owner_speed.set_speed_fraction_native_bits(fraction.bits());
            }
            assert_eq!(ship.target_speed_fraction(), SimFixed::lit("0.3"));
            assert!(owner_current_speed_from_fraction(speed, owner_speed.applied_fraction()) > 0);
        }

        assert_eq!(owner_speed.applied_fraction(), SimFixed::lit("0.3"));
        assert_eq!(
            owner_current_speed_from_fraction(speed, owner_speed.applied_fraction()),
            6
        );
    }

    fn drive_entity_at(rx: u16, ry: u16) -> GameEntity {
        let mut entity = GameEntity::test_default(1, "HARV", "Americans", rx, ry);
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .ensure_installed_track_state()
        );
        entity
    }

    fn drive_is_moving(entity: &GameEntity) -> bool {
        crate::sim::movement::motion_query::is_moving(entity) == Some(true)
    }

    /// GSI-06.12 GAP 3: a Drive's Is_Moving (ILocomotion+0x10, `0x004AFB80`)
    /// looks at the Drive locomotor's own destination and head-to coords — not
    /// at the owner's order. A non-null destination alone means "moving".
    #[test]
    fn gsi_06_12_drive_is_moving_reads_its_own_destination() {
        let mut entity = drive_entity_at(3, 3);
        assert!(
            !drive_is_moving(&entity),
            "no destination and no head: not moving"
        );

        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_destination(TrackFamily::Drive, Some(DriveCoord::cell(9, 3, 0)))
        );
        assert!(drive_is_moving(&entity));
    }

    /// With no destination, a null head-to is not moving and a head-to that
    /// already equals the owner's exact lepton X/Y is not moving either. Z is
    /// deliberately not part of the comparison.
    #[test]
    fn gsi_06_12_drive_is_moving_compares_head_to_against_the_owner_position() {
        let mut entity = drive_entity_at(3, 3);
        entity.position.set_sub_x_for_test(SimFixed::from_num(128));
        entity.position.set_sub_y_for_test(SimFixed::from_num(128));

        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(3, 3, 0)))
        );
        assert!(
            !drive_is_moving(&entity),
            "head-to at the owner's own cell centre is not moving"
        );

        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(3, 3, 7)))
        );
        assert!(
            !drive_is_moving(&entity),
            "a Z-only difference does not make it moving"
        );

        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(4, 3, 0)))
        );
        assert!(drive_is_moving(&entity));
    }

    #[test]
    fn a_downhill_target_stays_above_one_but_the_owner_fraction_does_not() {
        // `Process_Movement` @ 0x004B2630 writes `drive+0x50` unclamped on its
        // ordinary `drive+0x58 < 0x40` arm (`0x004B3E00`), so a 1.2 downhill
        // product survives on the locomotor-owned slot; the only native clamp is
        // `FootClass::SetSpeedFraction` @ 0x004D3710, and every arm of
        // `Process_Drive_Track` that writes the owner's fraction goes through
        // it, so that fraction never exceeds 1.
        let mut owner_speed = FootSpeedState::default();
        owner_speed.set_speed_fraction(SIM_ZERO);
        let mut drive = DriveLocomotionRuntime::default();

        drive = drive.with_target_speed_fraction_for_test(SimFixed::lit("1.2"));
        let step = track_speed_prefix(
            &prefix(false, 10, 500),
            || 1000,
            drive.target_speed_fraction_native_for_test(),
            owner_speed.native_applied_fraction(),
        );
        drive.set_target_speed_fraction_native_for_test(step.target);
        owner_speed.set_speed_fraction_native_bits(step.set_fraction.unwrap().bits());

        assert_eq!(drive.target_speed_fraction(), SimFixed::lit("1.2"));
        assert_eq!(owner_speed.applied_fraction(), SIM_ONE);
    }
}
