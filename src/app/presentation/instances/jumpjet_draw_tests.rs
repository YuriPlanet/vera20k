//! Phobos' Jumpjet Draw_Matrix (vtable slot `0x007ECD8C`) through the
//! production Unit draw selectors.
use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::render::unit_atlas::PoseTilt;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::jumpjet_movement::jumpjet_flight::{STATE_ASCEND, STATE_GROUND};
use crate::sim::movement::locomotor::LocomotorState;

const RAMP: u8 = 7;
const ROCKING: [f32; 2] = [0.2, -0.1];

/// The record of a voxel Jumpjet over a ramp.
fn jumpjet(phobos: bool, phase: i32, angles: [f32; 2]) -> ObjectRecord {
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    terrain.cell_mut_for_test(10, 10).unwrap().slope_type = RAMP;
    let mut entity = GameEntity::test_default(1, "JET", "Americans", 10, 10);
    entity.set_is_voxel_for_test(true);
    let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = locomotor.jumpjet_runtime_mut().unwrap();
    *runtime = runtime.clone().with_phase_for_test(phase);
    entity.locomotor = Some(locomotor);
    let mut rules = crate::rules::ruleset::RuleSet::empty_for_test().clone();
    rules.set_phobos_for_test(phobos);
    let mut record = ObjectRecord::of_test_in(&entity, Some(&terrain), &rules);
    record.pose.angles = angles;
    record
}

fn body_slope(record: &ObjectRecord, band: EntityDrawBand) -> UnitRenderSlopeState {
    unit_render_slope_state(None, record, band, record.pose.angles)
}

#[test]
fn phobos_leans_a_landed_jumpjet_with_its_cell() {
    let ground = EntityDrawBand::Ground;
    for (phobos, phase, slope) in [
        (false, STATE_GROUND, 0),
        (true, STATE_GROUND, RAMP),
        (true, STATE_ASCEND, 0),
    ] {
        assert_eq!(
            body_slope(&jumpjet(phobos, phase, [0.0; 2]), ground),
            UnitRenderSlopeState::Stable(slope),
            "phobos={phobos} phase={phase}"
        );
    }
}

/// Without Phobos only a `TiltCrashJumpjet=` type rocks.
#[test]
fn phobos_rocks_every_jumpjet() {
    let air = EntityDrawBand::Top;
    let stock = jumpjet(false, STATE_ASCEND, ROCKING);
    assert_eq!(body_pose(&stock, air, false), None);
    assert_eq!(
        body_pose(&stock, air, true),
        Some(PoseTilt::Jumpjet(ROCKING))
    );
    let flying = jumpjet(true, STATE_ASCEND, ROCKING);
    for tilt_crash_jumpjet in [false, true] {
        assert_eq!(
            body_pose(&flying, air, tilt_crash_jumpjet),
            Some(PoseTilt::Fly {
                angles: ROCKING,
                aircraft_pitch: 0.0
            })
        );
    }
    assert_eq!(
        body_pose(&jumpjet(true, STATE_ASCEND, [0.0; 2]), air, true),
        None
    );
    // On the ground it rocks as a vehicle does, clear of its cell's surface.
    let ground = EntityDrawBand::Ground;
    let on_ground = |phobos| {
        let record = jumpjet(phobos, STATE_GROUND, ROCKING);
        assert_eq!(body_pose(&record, ground, false), None);
        let slope = body_slope(&record, ground);
        ground_pose_with_angles(&record, slope, 0, ROCKING)
    };
    assert!(on_ground(false).is_none());
    assert_eq!(on_ground(true).unwrap().angles, ROCKING);
}

/// Phobos `JumpjetLocomotionClass_Draw_Matrix_JumpjetTilt` computes the raw
/// speed/acceleration forward and turn sideways angles used by the body and
/// shadow hooks, under the same alive/not-grounded/not-attacked/native-clear
/// gates.
#[test]
fn phobos_jumpjet_tilt_raw_angles_share_body_and_shadow_gates() {
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=JET\n[JET]\nStrength=100\n\
             JumpjetTilt=yes\nJumpjetTilt.ForwardAccelFactor=2\n\
             JumpjetTilt.ForwardSpeedFactor=3\nJumpjetTilt.SidewaysRotationFactor=4\n\
             JumpjetTilt.SidewaysSpeedFactor=5\n",
        ))
        .expect("jumpjet tilt rules");
    let ty = rules.object("JET").expect("JET type");
    let entity = GameEntity::test_default(1, "JET", "Americans", 0, 0);
    let mut record = ObjectRecord::of_test_in(&entity, None, &rules);
    record.details_mut_for_test().motion = Some(crate::app::presentation::frame::Motion::Jumpjet {
        speed: 8.0,
        accel: 12.0,
        rotating: true,
        rotation_delta: 5.0,
        grounded: false,
    });
    const BASE_TILT: f32 = std::f32::consts::FRAC_PI_8;
    let forward = ((12.0 * 2.0f32 + 8.0 * 3.0) * (BASE_TILT / 32.0))
        .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
    let sideways = ((8.0f32 * 5.0) * (5.0 * 4.0) * (BASE_TILT / (32768.0 * 32.0)))
        .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
    let angles = [0.0, 0.0];
    let extra = [sideways, forward];
    assert_eq!(
        phobos_jumpjet_tilt(&record, Some(ty), Some(&rules), angles),
        Some(extra)
    );
    assert_eq!(
        body_pose_with_angles(
            &record,
            EntityDrawBand::Top,
            false,
            angles,
            0.0,
            Some(ty),
            Some(&rules),
            None
        ),
        Some(PoseTilt::JumpjetPhobos { angles, extra })
    );
    assert_eq!(
        phobos_jumpjet_tilt(&record, Some(ty), Some(&rules), ROCKING),
        None,
        "native rocking above 0.005 keeps the native tilt matrix"
    );

    let plain = {
        let mut plain = rules.clone();
        plain.set_phobos_for_test(false);
        plain
    };
    assert_eq!(
        phobos_jumpjet_tilt(&record, Some(ty), Some(&plain), angles),
        None
    );

    record.details_mut_for_test().attacked_by_locomotor = true;
    assert_eq!(
        phobos_jumpjet_tilt(&record, Some(ty), Some(&rules), angles),
        None
    );
    record.details_mut_for_test().attacked_by_locomotor = false;
    record.details_mut_for_test().motion = Some(crate::app::presentation::frame::Motion::Jumpjet {
        speed: 8.0,
        accel: 12.0,
        rotating: true,
        rotation_delta: 5.0,
        grounded: true,
    });
    assert_eq!(
        phobos_jumpjet_tilt(&record, Some(ty), Some(&rules), angles),
        None
    );
}
