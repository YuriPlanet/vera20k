//! Focused Kratos aircraft attitude / spawn facing behavior tests.

use super::kratos_attitude::{
    dir_normalized_16, dir_raw_radian, on_update, on_update_end, radians_to_dir16,
};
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

fn expected_relative(owner_raw: u16, index: i32) -> u16 {
    let target = dir_normalized_16(index);
    let angle = (dir_raw_radian(owner_raw) - dir_raw_radian(target)) as f32;
    radians_to_dir16(angle)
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
    let landing = expected_relative(0x4000, 10);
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
    let takeoff = expected_relative(0x4000, 4);
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(
        sim.substrate.entities.body_facing_current(plane, 0),
        Some(takeoff)
    );
    assert_eq!(entity.barrel_facing.unwrap().current(0), takeoff);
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
    assert_eq!(first.pitch, 0.0);
    assert!(
        first.target < -0.1,
        "climb (flight level above height) raises the nose: {}",
        first.target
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
        (second.pitch + step).abs() < 1e-5,
        "pitch moves one atan2(20,256) step per tick: {}",
        second.pitch
    );
    assert!(second.target < -0.1);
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
    assert_eq!(attitude.pitch, 0.0);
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
                *sim.substrate.entities.get_mut(plane).unwrap().sinking_mut() =
                    crate::sim::world::SinkingState::active_for_test();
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
        .set_kratos_aircraft_attitude(KratosAircraftAttitude {
            pitch: -0.2,
            target: -0.3,
            location: [1, 2, 3],
            type_ref: 0,
        });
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
