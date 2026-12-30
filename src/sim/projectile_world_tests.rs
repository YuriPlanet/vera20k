//! Projectile behaviour that runs through a Simulation and its snapshot.

use crate::sim::intern::InternedId;
use crate::sim::projectile::*;
use crate::sim::world::effective_shared_cell_dummy;
use serde_json::Value;

#[test]
fn simulation_hash_and_save_preserve_pending_projectile() {
    let mut empty = crate::sim::world::Simulation::new();
    let mut sim = crate::sim::world::Simulation::new();
    let stable_id = sim.substrate.allocate_stable_id();
    sim.admit_projectile(stable_id, spawn(ProjectileTarget::Cell { rx: 1, ry: 0 }));
    // Native in-scenario load restarts Scenario RNG from Seed0. Normalize
    // both controls so this fixture isolates projectile persistence/hash.
    empty.scenario_rng = crate::sim::rng::SimRng::new(0);
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let expected_hash = sim.state_hash();

    assert_ne!(empty.state_hash(), expected_hash);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "projectile", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("projectile snapshot should load")
        .sim;

    assert_eq!(restored.state_hash(), expected_hash);
    assert_eq!(restored.projectiles.len(), 1);
}

#[test]
fn only_an_explicit_ice_target_keeps_its_planting_intent_across_a_save() {
    let launch = |explicit| {
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        let id = sim.substrate.allocate_stable_id();
        let mut shot = spawn(ProjectileTarget::Cell { rx: 1, ry: 0 });
        if explicit {
            shot.payload = shot.payload.with_ice_charge_cell((1, 0));
        }
        sim.admit_projectile(id, shot);
        sim
    };
    let ordinary = launch(false);
    let ice = launch(true);
    assert_ne!(ordinary.state_hash(), ice.state_hash());
    for (explicit, sim) in [(false, ordinary), (true, ice)] {
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "flight", 0);
        let loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        let (_, shot) = loaded.projectiles.iter().next().unwrap();
        assert_eq!(shot.payload().ice_charge_cell(), explicit.then_some((1, 0)));
    }
}

/// A Cell, Entity or Terrain shot from object 7 (the projectile tests' `spawn`).
fn spawn(target: ProjectileTarget) -> ProjectileSpawn {
    ProjectileSpawn {
        native_unique_id: 0,
        line_trail: None,
        flat: false,
        source_id: 7,
        origin: ProjectileCoord::new(0, 0, 0),
        target,
        initial_target_position: match target {
            ProjectileTarget::Entity(_) | ProjectileTarget::Terrain(_) => {
                ProjectileCoord::new(128, 0, 0)
            }
            ProjectileTarget::Cell { rx, ry } => cell_target_coord(None, rx, ry),
            ProjectileTarget::None => ProjectileCoord::new(0, 0, 0),
            ProjectileTarget::DummyCell => ProjectileCoord::new(0, 0, 0),
        },
        payload: ProjectilePayload::new(40, InternedId::from_index(3), None, false)
            .with_installed_weapon(Some(InternedId::from_index(4))),
        speed_leptons_per_frame: 64,
        velocity: ProjectileVelocity::new(64, 0, 0),
        trajectory: ProjectileTrajectory::Straight,
        guidance: None,
        visual: ProjectileVisualState::new(0, 0, 0),
        arm_frames: 0,
        fuse_frames: None,
        ranged_fuse: false,
        tracks_target: true,
        target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
        collision: ProjectileCollisionPolicy::NONE,
    }
}

#[test]
fn projectile_trailer_launch_placement_matches_original_bullet_fire() {
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};
    use crate::sim::world::Simulation;
    use crate::util::native_x87::NativeF64Bits;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let kind = retail.rules.projectile("Torpedo").unwrap();
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/projectile_trailer.json",
    ))
    .unwrap();
    let point = |value: &Value| {
        ProjectileCoord::new(
            value[0].as_i64().unwrap() as i32,
            value[1].as_i64().unwrap() as i32,
            value[2].as_i64().unwrap() as i32,
        )
    };
    let world = |input: &Value| {
        let mut sim = Simulation::new();
        sim.install_resolved_terrain_for_new_map(test_grid(25, 25, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = input["level"].as_u64().unwrap() as u8;
            cell.slope_type = input["slope"].as_u64().unwrap() as u8;
            if input["live_bridge"].as_bool().unwrap() {
                cell.bridge_facts.raw_flags = 0x100;
            }
            cell
        }));
        sim
    };
    for row in corpus["placement_controls"]["fixup"].as_array().unwrap() {
        let input = &row["supplied"];
        let sim = world(input);
        assert_eq!(
            bullet_unlimbo_coord(
                sim.map.resolved_terrain.as_ref(),
                &effective_shared_cell_dummy(
                    sim.map.resolved_terrain.as_ref(),
                    &sim.map.shared_cell_dummy
                ),
                point(&input["origin"]),
            ),
            point(&row["adjusted"]),
            "{}",
            row["name"]
        );
    }
    let rows = corpus["placement_controls"]["fire"].as_array().unwrap();
    assert!(rows.iter().any(|row| row["name"] == "surface_below_far"));
    for row in rows {
        let input = &row["supplied"];
        let mut sim = world(input);
        let target = &input["target_cell"];
        let mut shot = spawn(ProjectileTarget::Cell {
            rx: target[0].as_u64().unwrap() as u16,
            ry: target[1].as_u64().unwrap() as u16,
        });
        shot.source_id = 0;
        shot.origin = point(&input["origin"]);
        shot.initial_target_position = point(&row["target_coord"]);
        shot.payload = ProjectilePayload::new(
            0,
            sim.interner.intern("AP"),
            Some(sim.interner.intern(&kind.id)),
            retail.rules.weapon("SubTorpedo").unwrap().bright,
        )
        .with_installed_weapon(Some(sim.interner.intern("SubTorpedo")));
        shot.flat = kind.flat;
        shot.arm_frames = kind.arm;
        // This test supplies the already-normalized Fire velocity, just as
        // the existing launch owner does. It compares placement and detector
        // setup against full original Fire468670, not the preceding FireAt.
        shot.velocity = ProjectileVelocity::from_native(std::array::from_fn(|axis| {
            NativeF64Bits::from_bits(
                u64::from_str_radix(row["velocity"]["bits"][axis].as_str().unwrap(), 16).unwrap(),
            )
        }));
        let id = sim.substrate.allocate_stable_id();
        sim.admit_projectile(id, shot);
        let bullet = sim.projectiles.get(id).unwrap();
        assert_eq!(
            bullet.position_for_test(),
            point(&row["location"]),
            "{}",
            row["name"]
        );
        assert_eq!(bullet.launch_origin_for_test(), point(&row["fire_coord"]));
        assert_eq!(bullet.launch_target_for_test(), point(&row["target_coord"]));
        assert_eq!(
            bullet.previous_cell_for_test(),
            (
                row["last_cell"][0].as_i64().unwrap() as i16,
                row["last_cell"][1].as_i64().unwrap() as i16,
            )
        );
        assert_eq!(
            bullet.velocity_for_test(),
            shot.velocity,
            "placement preserves velocity"
        );
        let detector = &row["detector"];
        assert_eq!(
            bullet.last_target_position_for_test(),
            point(&detector["reference"])
        );
        assert_eq!(
            i64::from(bullet.last_distance_half_for_test()),
            detector["distance_watermark"].as_i64().unwrap(),
            "{}: detector starts at placed Location, not FireCoord",
            row["name"]
        );
        assert_eq!(
            i64::from(bullet.arm_timer_for_test().start_frame()),
            detector["arm_start"].as_i64().unwrap()
        );
        assert_eq!(
            i64::from(bullet.arm_timer_for_test().duration()),
            detector["arm_duration"].as_i64().unwrap()
        );
    }
}
