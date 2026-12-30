//! Focused Kratos aircraft attitude / spawn facing behavior tests.

use super::kratos_attitude::{on_update, on_update_end};
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::FacingClass;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::Simulation;

fn fixture(extra: &str) -> (Simulation, RuleSet, OverlayTypeRegistry) {
    let art = IniFile::from_str("[HORNET]\nVoxel=yes\n");
    let (mut sim, rules, registry) =
        crate::sim::world::entry_test_fixture::fixture_with_rules_and_fixed_art(extra, &art);
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let house = sim.interner.intern(name);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house,
                index as i32,
                None,
                index == 0,
                0,
                10,
            ));
    }
    (sim, rules, registry)
}

fn spawn_plane(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    rx: u16,
    ry: u16,
) -> u64 {
    let plane = sim
        .spawn_object_with_overlay_registry("HORNET", "Americans", rx, ry, 0, rules, registry)
        .expect("HORNET spawns");
    let entity = sim.substrate.entities.get_mut(plane).unwrap();
    entity.set_is_voxel_for_test(true);
    let facing = FacingClass::new(0x8000, 10);
    entity.ensure_fly_secondary_facing(facing);
    plane
}

#[test]
fn spawn_child_takeoff_snaps_and_landing_rotates_relative_to_owner_facing() {
    let extra = "[General]\nKratos=yes\n[AudioVisual]\nDisableAircraftAutoPitch=yes\n\
                 SpawnTakingOffDir=4\nSpawnLandingDir=10\n\
                 [HORNET]\nSpawnLandingDir=10\n";
    let (mut sim, rules, registry) = fixture(extra);
    let owner = sim
        .spawn_object_with_overlay_registry("ENGINEER", "Americans", 10, 12, 0, &rules, &registry)
        .expect("owner spawns");
    let plane = spawn_plane(&mut sim, &rules, &registry, 12, 12);
    sim.substrate
        .entities
        .body_facing_mut_for_test(owner)
        .unwrap()
        .snap(0x4000, 0);
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .seldom
        .spawn_owner_id
        .set_for_test(Some(owner));

    // Landing uses SetDesired on both facings.
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .begin_fly_landing();
    on_update_end(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    // Kratos DirNormalized(10) / GetRadian / Radians2Dir from owner 0x4000.
    let landing = 0xa38f_u16;
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(
        sim.substrate
            .entities
            .body_facing(plane)
            .unwrap()
            .destination(),
        landing
    );
    assert_eq!(entity.barrel_facing.unwrap().destination(), landing);

    // Takeoff uses SetCurrent: clear landing, keep a move order on the ground,
    // and put the plane in Guard under a parent with RadialFireSegments <= 1.
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .begin_fly_takeoff(0);
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap()
        .set_destination_for_test(
            DriveCoord {
                x: 14 * 256,
                y: 12 * 256,
                z: 0,
            },
            true,
        );
    sim.substrate
        .entities
        .mission_mut_for_test(plane)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    on_update_end(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    // Kratos DirNormalized(4) relative to owner 0x4000.
    let takeoff = 0x016c_u16;
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(
        sim.substrate.entities.body_facing_current(plane, 0),
        Some(takeoff)
    );
    assert_eq!(entity.barrel_facing.unwrap().current(0), takeoff);
}

fn run_update_end(sim: &mut Simulation, rules: &RuleSet, plane: u64) {
    on_update_end(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        rules,
        0,
        plane,
    );
}

fn facing_pair(sim: &Simulation, plane: u64) -> (u16, u16) {
    (
        sim.substrate
            .entities
            .body_facing_current(plane, 0)
            .unwrap_or(0),
        sim.substrate
            .entities
            .get(plane)
            .unwrap()
            .barrel_facing
            .as_ref()
            .map(|facing| facing.current(0))
            .unwrap_or(0),
    )
}

fn land_plane_under_owner(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    owner: u64,
) -> u64 {
    let plane = spawn_plane(sim, rules, registry, 12, 12);
    {
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.seldom.spawn_owner_id.set_for_test(Some(owner));
        entity.locomotor.as_mut().unwrap().begin_fly_landing();
    }
    run_update_end(sim, rules, plane);
    plane
}

#[test]
fn landing_facing_uses_owner_category_facing_and_structure_absolute_dir() {
    let extra = "[General]\nKratos=yes\n[AudioVisual]\nSpawnLandingDir=10\n\
                 [HORNET]\nSpawnLandingDir=10\n";
    let (mut sim, rules, registry) = fixture(extra);

    // Structure: absolute DirNormalized(10), ignoring the owner's body facing.
    let building = sim
        .spawn_object_with_overlay_registry("CABHUT", "Americans", 10, 12, 0, &rules, &registry)
        .expect("CABHUT spawns");
    let plane = land_plane_under_owner(&mut sim, &rules, &registry, building);
    assert_eq!(facing_pair(&sim, plane), (0x9c70, 0x9c70));

    // Aircraft: reads SecondaryFacing (0x2000), not body facing.
    let aircraft_owner = spawn_plane(&mut sim, &rules, &registry, 10, 12);
    sim.substrate
        .entities
        .get_mut(aircraft_owner)
        .unwrap()
        .barrel_facing
        .as_mut()
        .unwrap()
        .snap(0x2000, 0);
    let plane = land_plane_under_owner(&mut sim, &rules, &registry, aircraft_owner);
    assert_eq!(facing_pair(&sim, plane), (0x838f, 0x838f));

    // Jumpjet: reads the declared Jumpjet locomotor's flight facing (0x8000).
    let jumpjet_owner = sim
        .spawn_object_with_overlay_registry("JUMPJET", "Americans", 20, 20, 0, &rules, &registry)
        .expect("JUMPJET spawns");
    sim.substrate
        .entities
        .body_facing_mut_for_test(jumpjet_owner)
        .unwrap()
        .snap(0x4000, 0);
    {
        let runtime = sim
            .substrate
            .entities
            .get_mut(jumpjet_owner)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .jumpjet_runtime_mut()
            .expect("JUMPJET runtime");
        let mut flight = runtime.flight();
        flight.facing_mut().snap(0x8000, 0);
        *runtime = runtime.clone().with_flight_for_test(flight);
    }
    let plane = land_plane_under_owner(&mut sim, &rules, &registry, jumpjet_owner);
    assert_eq!(facing_pair(&sim, plane), (0xe391, 0xe391));

    // A non-Jumpjet declared type ignores a retained Jumpjet runtime facing
    // (Kratos checks GetTechnoType()->Locomotor) and falls back to body facing.
    sim.substrate
        .entities
        .get_mut(jumpjet_owner)
        .unwrap()
        .set_type_ref_for_test(sim.interner.intern("ENGINEER"));
    let plane = land_plane_under_owner(&mut sim, &rules, &registry, jumpjet_owner);
    assert_eq!(facing_pair(&sim, plane), (0xa38f, 0xa38f));
}

fn ready_takeoff_plane(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    owner_type: &str,
) -> (u64, u64) {
    let owner = sim
        .spawn_object_with_overlay_registry(owner_type, "Americans", 10, 12, 0, rules, registry)
        .expect("owner spawns");
    sim.substrate
        .entities
        .body_facing_mut_for_test(owner)
        .unwrap()
        .snap(0x4000, 0);
    let plane = spawn_plane(sim, rules, registry, 12, 12);
    {
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.seldom.spawn_owner_id.set_for_test(Some(owner));
        let loco = entity.locomotor.as_mut().unwrap();
        loco.begin_fly_takeoff(0);
        loco.fly_runtime_mut().unwrap().set_destination_for_test(
            DriveCoord {
                x: 14 * 256,
                y: 12 * 256,
                z: 0,
            },
            true,
        );
    }
    sim.substrate
        .entities
        .mission_mut_for_test(plane)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    (owner, plane)
}

#[test]
fn takeoff_facing_stays_unchanged_when_kratos_guard_conditions_fail() {
    let base = "[General]\nKratos=yes\n[AudioVisual]\nSpawnTakingOffDir=4\n";

    // Parent RadialFireSegments > 1.
    let (mut sim, rules, registry) = fixture(
        "[General]\nKratos=yes\n[AudioVisual]\nSpawnTakingOffDir=4\n\
         [ENGINEER]\nRadialFireSegments=2\n",
    );
    let (_owner, plane) = ready_takeoff_plane(&mut sim, &rules, &registry, "ENGINEER");
    let before = facing_pair(&sim, plane);
    run_update_end(&mut sim, &rules, plane);
    assert_eq!(facing_pair(&sim, plane), before, "RadialFireSegments > 1");

    // Mission outside Guard / AreaGuard.
    let (mut sim, rules, registry) = fixture(base);
    let (_owner, plane) = ready_takeoff_plane(&mut sim, &rules, &registry, "ENGINEER");
    sim.substrate
        .entities
        .mission_mut_for_test(plane)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Sleep), 0);
    let before = facing_pair(&sim, plane);
    run_update_end(&mut sim, &rules, plane);
    assert_eq!(facing_pair(&sim, plane), before, "Sleep mission");

    // Aircraft high above the ground.
    let (mut sim, rules, registry) = fixture(base);
    let (_owner, plane) = ready_takeoff_plane(&mut sim, &rules, &registry, "ENGINEER");
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(
            crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32 + 1,
        ));
    let before = facing_pair(&sim, plane);
    run_update_end(&mut sim, &rules, plane);
    assert_eq!(facing_pair(&sim, plane), before, "in the air");

    // Ground takeoff requires a retained move order.
    let (mut sim, rules, registry) = fixture(base);
    let (_owner, plane) = ready_takeoff_plane(&mut sim, &rules, &registry, "ENGINEER");
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap()
        .set_destination_for_test(DriveCoord { x: 0, y: 0, z: 0 }, false);
    let before = facing_pair(&sim, plane);
    run_update_end(&mut sim, &rules, plane);
    assert_eq!(facing_pair(&sim, plane), before, "no move order");

    // Missing or dead owner.
    let (mut sim, rules, registry) = fixture(base);
    let (_owner, plane) = ready_takeoff_plane(&mut sim, &rules, &registry, "ENGINEER");
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .seldom
        .spawn_owner_id
        .set_for_test(None);
    let before = facing_pair(&sim, plane);
    run_update_end(&mut sim, &rules, plane);
    assert_eq!(facing_pair(&sim, plane), before, "missing owner");

    let (mut sim, rules, registry) = fixture(base);
    let (owner, plane) = ready_takeoff_plane(&mut sim, &rules, &registry, "ENGINEER");
    sim.substrate
        .entities
        .health_mut_for_test(owner)
        .unwrap()
        .set_for_test(0);
    let before = facing_pair(&sim, plane);
    run_update_end(&mut sim, &rules, plane);
    assert_eq!(facing_pair(&sim, plane), before, "dead owner");

    // Dead aircraft itself.
    let (mut sim, rules, registry) = fixture(base);
    let (_owner, plane) = ready_takeoff_plane(&mut sim, &rules, &registry, "ENGINEER");
    sim.substrate
        .entities
        .health_mut_for_test(plane)
        .unwrap()
        .set_for_test(0);
    let before = facing_pair(&sim, plane);
    run_update_end(&mut sim, &rules, plane);
    assert_eq!(facing_pair(&sim, plane), before, "dead aircraft");
}

#[test]
fn auto_pitch_climbs_to_negative_target_and_smooths_by_atan_step() {
    let extra = "[General]\nKratos=yes\n[AudioVisual]\nDisableAircraftAutoPitch=no\n";
    let (mut sim, rules, registry) = fixture(extra);
    let plane = spawn_plane(&mut sim, &rules, &registry, 12, 12);
    {
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(500));
        let loco = entity.locomotor.as_mut().unwrap();
        loco.set_fly_target_height(800);
        loco.fly_runtime_mut().unwrap().set_destination_for_test(
            DriveCoord {
                x: 14 * 256,
                y: 12 * 256,
                z: 0,
            },
            true,
        );
    }
    on_update(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    let first = sim
        .substrate
        .entities
        .get(plane)
        .unwrap()
        .kratos_aircraft_attitude()
        .copied()
        .expect("airborne climb stores an attitude");
    assert_eq!(first.pitch_radians(), 0.0);
    assert!(
        first.target_radians() < -0.1,
        "climb (flight level above height) raises the nose: {}",
        first.target_radians()
    );
    on_update(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    let second = sim
        .substrate
        .entities
        .get(plane)
        .unwrap()
        .kratos_aircraft_attitude()
        .copied()
        .unwrap();
    let step = 0.07310952_f32;
    assert!(
        (second.pitch_radians() + step).abs() < 1e-5,
        "pitch moves one atan2(20,256) step per tick: {}",
        second.pitch_radians()
    );
    assert!(second.target_radians() < -0.1);
    let saved = GameSnapshot::save(&sim, 0, 0, "kratos aircraft attitude", 0);
    let mut restored = GameSnapshot::load(&saved).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(
        restored
            .substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_attitude(),
        Some(&second)
    );
}

#[test]
fn disable_auto_pitch_leaves_level_aircraft_without_attitude_state() {
    let extra = "[General]\nKratos=yes\n[AudioVisual]\nDisableAircraftAutoPitch=yes\n";
    let (mut sim, rules, registry) = fixture(extra);
    let plane = spawn_plane(&mut sim, &rules, &registry, 12, 12);
    {
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(500));
        let loco = entity.locomotor.as_mut().unwrap();
        loco.set_fly_target_height(800);
        loco.fly_runtime_mut().unwrap().set_destination_for_test(
            DriveCoord {
                x: 14 * 256,
                y: 12 * 256,
                z: 0,
            },
            true,
        );
    }
    on_update(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    assert!(
        sim.substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_attitude()
            .is_none()
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_pitch(),
        0.0
    );
}

fn climbing_plane(extra: &str) -> (Simulation, RuleSet, u64) {
    let (mut sim, rules, registry) = fixture(extra);
    let plane = spawn_plane(&mut sim, &rules, &registry, 12, 12);
    {
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(500));
        let loco = entity.locomotor.as_mut().unwrap();
        loco.set_fly_target_height(800);
        loco.fly_runtime_mut().unwrap().set_destination_for_test(
            DriveCoord {
                x: 14 * 256,
                y: 12 * 256,
                z: 0,
            },
            true,
        );
    }
    for _ in 0..2 {
        on_update(
            &mut sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            &rules,
            0,
            plane,
        );
    }
    assert_ne!(
        sim.substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_pitch(),
        0.0
    );
    (sim, rules, plane)
}

#[test]
fn stopping_an_aircraft_levels_the_pitch_instead_of_reading_a_stale_fly_destination() {
    let extra = "[General]\nKratos=yes\n[AudioVisual]\nDisableAircraftAutoPitch=no\n";
    let (mut sim, rules, plane) = climbing_plane(extra);
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap()
        .set_destination_for_test(
            DriveCoord {
                x: 14 * 256,
                y: 12 * 256,
                z: 0,
            },
            false,
        );
    on_update(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    let attitude = sim
        .substrate
        .entities
        .get(plane)
        .unwrap()
        .kratos_aircraft_attitude()
        .copied()
        .expect("flight state stays stored while the target settles");
    assert_eq!(attitude.pitch_radians(), 0.0);
}

#[test]
fn crashing_sinking_and_limbo_aircraft_freeze_the_attitude_update() {
    let extra = "[General]\nKratos=yes\n[AudioVisual]\nDisableAircraftAutoPitch=no\n";
    for state in 0..3 {
        let (mut sim, rules, plane) = climbing_plane(extra);
        let before = *sim
            .substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_attitude()
            .expect("climbing attitude");
        {
            let entity = sim.substrate.entities.get_mut(plane).unwrap();
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .fly_runtime_mut()
                .unwrap()
                .set_destination_for_test(
                    DriveCoord {
                        x: 14 * 256,
                        y: 12 * 256,
                        z: 0,
                    },
                    false,
                );
        }
        match state {
            0 => sim
                .substrate
                .entities
                .get_mut(plane)
                .unwrap()
                .crash
                .set_crashing_for_test(true),
            1 => {
                sim.substrate
                    .entities
                    .set_sinking_for_test(plane, crate::sim::world::SinkingState::active_for_test());
            }
            _ => {
                sim.substrate
                    .entities
                    .status_mut_for_test(plane)
                    .unwrap()
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(true);
            }
        }
        on_update(
            &mut sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            &rules,
            0,
            plane,
        );
        let after = sim
            .substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_attitude()
            .copied()
            .expect("terminal object keeps its last attitude");
        assert_eq!(
            after, before,
            "state {state} must skip the update like IsDeadOrInvisible"
        );
    }
}

#[test]
fn eligibility_requires_the_declared_fly_locomotor_not_only_a_retained_runtime() {
    let extra = "[General]\nKratos=yes\n[AudioVisual]\nDisableAircraftAutoPitch=no\n\
                 [AircraftTypes]\n0=HORNET\n1=CHOPPER\n\
                 [CHOPPER]\nStrength=75\nSpeed=12\nSpeedType=Winged\n\
                 Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n";
    let (mut sim, rules, registry) = fixture(extra);
    let plane = spawn_plane(&mut sim, &rules, &registry, 12, 12);
    {
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.set_type_ref_for_test(sim.interner.intern("CHOPPER"));
        entity.position.set_exact_z_leptons_for_test(Some(500));
        let loco = entity.locomotor.as_mut().unwrap();
        loco.set_fly_target_height(800);
        loco.fly_runtime_mut().unwrap().set_destination_for_test(
            DriveCoord {
                x: 14 * 256,
                y: 12 * 256,
                z: 0,
            },
            true,
        );
    }
    assert!(
        !sim.substrate
            .entities
            .get(plane)
            .is_some_and(|entity| super::kratos_attitude::eligible(entity, &rules, &sim.interner)),
        "CHOPPER declares Drive even though the reused locomotor has a Fly runtime"
    );
    on_update(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    assert!(
        sim.substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_attitude()
            .is_none()
    );
}

#[test]
fn ineligible_or_disabled_aircraft_clear_an_existing_attitude() {
    use super::kratos_attitude::KratosAircraftAttitude;

    let extra = "[General]\nKratos=yes\n[AudioVisual]\nDisableAircraftAutoPitch=no\n";
    let (mut sim, rules, plane) = climbing_plane(extra);
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .set_is_voxel_for_test(false);
    on_update(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    assert!(
        sim.substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_attitude()
            .is_none()
    );

    let disabled = "[General]\nKratos=no\n[AudioVisual]\nDisableAircraftAutoPitch=no\n";
    let (mut sim, rules, registry) = fixture(disabled);
    let plane = spawn_plane(&mut sim, &rules, &registry, 12, 12);
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .set_kratos_aircraft_attitude(KratosAircraftAttitude::from_radians(
            -0.2,
            -0.3,
            [1, 2, 3],
            0,
        ));
    on_update(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        0,
        plane,
    );
    assert!(
        sim.substrate
            .entities
            .get(plane)
            .unwrap()
            .kratos_aircraft_attitude()
            .is_none()
    );
}

#[test]
fn smoothing_compares_and_steps_pitch_at_x87_precision() {
    use super::kratos_attitude::smooth_pitch;
    use crate::util::native_x87::NativeF32Bits;

    let step = NativeF32Bits::from_bits(0.07310952_f32.to_bits());
    let step_value = f32::from_bits(step.bits());
    let next = f32::from_bits(step.bits() + 1);
    let pitch = NativeF32Bits::from_bits(((next - step_value) * 0.6).to_bits());
    let target = NativeF32Bits::from_bits(step.bits() + 1);
    assert_eq!(smooth_pitch(pitch, target, step), step);
}

#[test]
fn repeated_attitude_updates_reuse_the_attachment_allocation() {
    use super::kratos_attitude::KratosAircraftAttitude;

    let extra = "[General]\nKratos=yes\n[AudioVisual]\nDisableAircraftAutoPitch=no\n";
    let (mut sim, _rules, plane) = climbing_plane(extra);
    let updated = KratosAircraftAttitude::from_radians(-0.2, -0.3, [4, 5, 6], 7);
    let entity = sim.substrate.entities.get_mut(plane).unwrap();
    let before = entity
        .kratos_aircraft_attitude()
        .expect("climbing plane stores an attitude")
        as *const KratosAircraftAttitude;
    entity.set_kratos_aircraft_attitude(updated);
    let after = entity
        .kratos_aircraft_attitude()
        .expect("updated attitude stays stored") as *const KratosAircraftAttitude;
    assert_eq!(
        before, after,
        "an active attitude must not allocate every tick"
    );
    assert_eq!(entity.kratos_aircraft_attitude(), Some(&updated));
}
