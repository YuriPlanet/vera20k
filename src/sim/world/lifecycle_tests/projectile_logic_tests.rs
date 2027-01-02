//! Projectile lifecycle tests: bullet logic slots, mixed six-family logic
//! order, projectile source and target retargeting on expiry, and graph
//! restore of fired objects.

use super::*;
use crate::sim::world::lifecycle::register_terrain_object;
use crate::sim::world::sim_object_admission::admit_projectile;
use crate::sim::world::sim_object_admission::admit_wave;

fn gsi_05_04_guided_projectile(
    source_id: u64,
    target: ProjectileTarget,
    initial_target_position: ProjectileCoord,
) -> ProjectileSpawn {
    let mut spawn = gsi_05_02_projectile(source_id, None);
    // These fixtures test pointer lifetime/steering, above the native ground
    // impact plane (including their level-2 terrain). Impact tests override it.
    spawn.origin.z = 1000;
    spawn.target = target;
    spawn.initial_target_position = initial_target_position;
    spawn.guidance = Some(ProjectileGuidance {
        rot: 60,
        missile_rot_var: crate::util::native_x87::NativeF64Bits::from_bits(0.25f64.to_bits()),
        course_lock_duration: 0,
        course_frames: 0,
        course_locked: true,
        very_high: false,
        max_speed: 0,
        acceleration: 3,
        closing_frames: 0,
        closing_accumulator_bits: 0,
    });
    spawn.tracks_target = true;
    spawn.target_expiry = TargetExpiryPolicy::DetonateAtLastKnown;
    spawn
}

#[test]
fn homing_ground_impact_reaches_damage_and_cleanup_through_runtime_frame() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::runtime::SimRuntime;

    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/ifv_lifecycle_controls.json",
    ))
    .unwrap();
    // Supplied guided motion isolates the OLD-height collision predicate and
    // JumpJet fuse handoff, with a one-point wall receiver exposing the final
    // impact cell. Full retail AAHeatSeeker2 steering has separate native
    // flight comparisons; it may climb here rather than cross the ground.
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nJumpJet=yes\nStrength=100\n\
         [Warheads]\n0=WALLWH\n[OverlayTypes]\n0=GAWALL\n\
         [WALLWH]\nWall=yes\nCellSpread=0\nPercentAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [GAWALL]\nWall=yes\nStrength=1\n",
    );
    let art = IniFile::from_str("[GAWALL]\nDamageLevels=4\n");
    for (old_height, with_source, expire_source) in [
        (0, false, false),
        (1, false, false),
        (0, true, false),
        (0, true, true),
    ] {
        let mut sim = Simulation::new();
        install_common_raw_terrain(&mut sim, 16, 16, 2, None);
        let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(16, 16);
        overlays.place_overlay(5, 5, 0, 0);
        overlays.place_overlay(12, 5, 0, 0);
        let _ = overlays.take_dirty_cells();
        sim.map.overlay_grid = Some(overlays);
        let origin = ProjectileCoord::new(5 * 256 + 128, 5 * 256 + 128, 208 + old_height);
        let mut shot = gsi_05_04_guided_projectile(
            crate::sim::combat::RAD_NO_ATTACKER,
            ProjectileTarget::Cell { rx: 12, ry: 5 },
            ProjectileCoord::new(12 * 256 + 128, 5 * 256 + 128, 208),
        );
        shot.origin = origin;
        shot.speed_leptons_per_frame = 4;
        shot.velocity = ProjectileVelocity::new(4, 0, -2);
        shot.arm_frames = 2;
        shot.ranged_fuse = true;
        // Original HomingTrack5B20F0 honors Level by skipping cruise-height
        // correction. No acceleration keeps the supplied first [4,0,-2]
        // step; otherwise native ramp/clearance changes this fixture's crossing.
        // Exact supplied controls: ifv_lifecycle_controls.{py,json}.
        shot.collision.level = true;
        let guidance = shot.guidance.as_mut().unwrap();
        guidance.max_speed = 4;
        guidance.acceleration = 0;
        let source_id = if with_source {
            let source_id = sim.substrate.allocate_stable_id();
            insert_entity(&mut sim, source_id, EntityCategory::Unit);
            let type_ref = sim.interner.intern("MTNK");
            sim.substrate
                .entities
                .get_mut(source_id)
                .unwrap()
                .set_type_ref_for_test(type_ref);
            shot.source_id = source_id;
            shot.arm_frames = 0;
            Some(source_id)
        } else {
            None
        };
        shot.payload = ProjectilePayload::new(1, sim.interner.intern("WALLWH"), None, false);
        let id = sim.substrate.allocate_stable_id();
        admit_projectile(
            &mut sim.substrate,
            &mut sim.lifecycle_outputs,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            id,
            shot,
        );
        // The native control supplies an in-flight OLD-height boundary.
        // Restore it after admission's independent 46C4F0 launch-floor fixup.
        sim.projectiles
            .get_mut(id)
            .unwrap()
            .set_position_for_test(origin);
        if with_source {
            let bullet = sim.projectiles.get_mut(id).unwrap();
            bullet.set_proximity_reference_for_test(ProjectileCoord::new(
                origin.x + 104,
                origin.y,
                origin.z - 2,
            ));
            bullet.set_last_distance_half_for_test(0);
        }
        if expire_source {
            sim.uninit(source_id.unwrap());
            assert_eq!(
                sim.projectiles.get(id).unwrap().source_id(),
                crate::sim::combat::RAD_NO_ATTACKER
            );
        }
        let mut runtime = SimRuntime::from_simulation(sim);
        runtime.resources_mut().rules =
            RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();

        let _ = runtime
            .advance_frame(
                &[],
                16,
                super::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        if old_height == 1 {
            let bullet = runtime.simulation.projectiles.get(id).expect(
                "crossing below ground does not trigger the OLD-height predicate until next visit",
            );
            assert!(runtime.simulation.in_logic_vector(bullet.id()));
            // Native ground_old1 uses level6; this fixture uses level2.
            let row = &native["rows"][0];
            assert_eq!(row["input"]["name"], "ground_old1_level_no_acceleration");
            let native_relative_z = row["candidate"][2].as_i64().unwrap()
                - row["prepared"]["level"].as_i64().unwrap() * 104;
            assert_eq!(i64::from(bullet.position().z), 208 + native_relative_z);
            assert_eq!(
                runtime
                    .simulation
                    .map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .cell(5, 5)
                    .overlay_data,
                0
            );
            let _ = runtime
                .advance_frame(
                    &[],
                    16,
                    super::TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("fixture frame must complete");
        }
        assert!(runtime.simulation.projectiles.get(id).is_none());
        let hits_target = with_source && !expire_source;
        let overlays = runtime.simulation.map.overlay_grid.as_ref().unwrap();
        assert_eq!(
            overlays.cell(5, 5).overlay_data,
            if hits_target { 0 } else { 0x10 }
        );
        assert_eq!(
            overlays.cell(12, 5).overlay_data,
            if hits_target { 0x10 } else { 0 },
            "only a still-live JumpJet firer converts overshoot mode2 to the target-location mode1 snap"
        );
    }
}

/// A guided missile climbs out from under the end of a bridge toward a wall on
/// the high bank. The deck it has left behind must not stop it.
#[test]
fn guided_missile_leaving_a_bridge_reaches_its_target_on_the_high_bank() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::runtime::SimRuntime;

    let ini = IniFile::from_str(
        "[Warheads]\n0=WALLWH\n[OverlayTypes]\n0=GAWALL\n\
         [WALLWH]\nWall=yes\nCellSpread=0\nPercentAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [GAWALL]\nWall=yes\nStrength=1\n",
    );
    let art = IniFile::from_str("[GAWALL]\nDamageLevels=4\n");
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 16, 16, 2, Some((5, 5)));
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    // The deck is level with the bank, four levels above the river bed.
    terrain
        .cell_mut_for_test(5, 5)
        .unwrap()
        .bridge_facts
        .fixed_deck_level = Some(6);
    for (x, y) in (6..16).flat_map(|x| (0..16).map(move |y| (x, y))) {
        terrain.cell_mut_for_test(x, y).unwrap().level = 6;
    }
    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(16, 16);
    overlays.place_overlay(6, 5, 0, 0);
    overlays.place_overlay(9, 5, 0, 0);
    let _ = overlays.take_dirty_cells();
    sim.map.overlay_grid = Some(overlays);

    let origin = ProjectileCoord::new(6 * 256 - 20, 5 * 256 + 128, 610);
    let mut shot = gsi_05_04_guided_projectile(
        crate::sim::combat::RAD_NO_ATTACKER,
        ProjectileTarget::Cell { rx: 9, ry: 5 },
        ProjectileCoord::new(9 * 256 + 128, 5 * 256 + 128, 624),
    );
    shot.origin = origin;
    shot.speed_leptons_per_frame = 50;
    shot.velocity = ProjectileVelocity::new(40, 0, 30);
    shot.ranged_fuse = true;
    let guidance = shot.guidance.as_mut().unwrap();
    guidance.max_speed = 50;
    guidance.acceleration = 0;
    guidance.course_locked = false;
    shot.payload = ProjectilePayload::new(1, sim.interner.intern("WALLWH"), None, false);
    let id = sim.substrate.allocate_stable_id();
    admit_projectile(
        &mut sim.substrate,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        id,
        shot,
    );
    let mut runtime = SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    for _ in 0..60 {
        if runtime.simulation.projectiles.get(id).is_none() {
            break;
        }
        let _ = runtime
            .advance_frame(
                &[],
                16,
                super::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
    }
    assert!(runtime.simulation.projectiles.get(id).is_none());
    let overlays = runtime.simulation.map.overlay_grid.as_ref().unwrap();
    assert_eq!(
        [6, 9].map(|x| overlays.cell(x, 5).overlay_data),
        [0, 0x10],
        "the wall at the bridge end is intact and the target wall is hit"
    );
}

#[test]
fn homing_mode_one_fuse_snaps_to_cell_location_below_bridge_aim_point() {
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 16, 16, 2, Some((5, 5)));
    let aim = cell_target_coord(sim.map.resolved_terrain.as_ref(), 5, 5);
    assert_eq!(aim.z, 624);
    let mut shot = gsi_05_04_guided_projectile(
        crate::sim::combat::RAD_NO_ATTACKER,
        ProjectileTarget::Cell { rx: 5, ry: 5 },
        aim,
    );
    shot.origin = ProjectileCoord::new(4 * 256 + 128, 5 * 256 + 128, 400);
    shot.speed_leptons_per_frame = 4;
    shot.velocity = ProjectileVelocity::new(4, 0, 0);
    shot.ranged_fuse = true;
    shot.guidance.as_mut().unwrap().max_speed = 4;
    let origin = shot.origin;
    let id = sim.substrate.allocate_stable_id();
    admit_projectile(
        &mut sim.substrate,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        id,
        shot,
    );
    sim.projectiles
        .get_mut(id)
        .unwrap()
        .set_proximity_reference_for_test(origin);
    let result = sim.projectiles.advance(
        0,
        &BTreeMap::new(),
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        |_, _| None,
    );
    assert_eq!(result.detonations.len(), 1);
    assert_eq!(
        result.detonations[0].impact,
        ProjectileCoord::new(aim.x, aim.y, 208)
    );
    assert_eq!(
        result.detonations[0].reason,
        crate::sim::projectile::ProjectileDetonationReason::Fuse
    );
}

/// The Wave owner's type (`insert_entity`'s TEST), whose fire coordinate
/// keeps a Wave tracking; the warhead a detonating fixture projectile names;
/// the particle system type `insert_particle_system` places; and the ART of
/// `insert_anim`'s TESTANIM.
fn gsi_05_02_rules() -> crate::rules::ruleset::RuleSet {
    use crate::rules::ini_parser::IniFile;
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n\
         [Warheads]\n0=GSIWH\n[GSIWH]\nCellSpread=0\n\
         [ParticleSystems]\n0=GSISYS\n[GSISYS]\nBehavesLike=Smoke\n",
    ))
    .expect("GSI fixture rules");
    let mut art =
        crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str("[TESTANIM]\nEnd=10\n"));
    art.bind_anim_frame_count_for_test("TESTANIM", 10);
    rules.replace_art_registry_for_test(art);
    rules
}

fn gsi_05_02_mixed_fixture() -> (Simulation, [u64; 6]) {
    let mut sim = Simulation::new();

    let entity_id = sim.substrate.allocate_stable_id();
    insert_entity(&mut sim, entity_id, EntityCategory::Unit);
    sim.substrate
        .entities
        .attack_target_mut_for_test(entity_id)
        .unwrap()
        .set_for_test(Some(TargetKind::Cell(1, 0)));
    sim.register_live_object(entity_id);

    let anim_id = sim.substrate.allocate_stable_id();
    insert_anim(&mut sim, anim_id, false);
    sim.register_live_object(anim_id);

    let particle_id = sim.substrate.allocate_stable_id();
    insert_particle_system(&mut sim, particle_id);
    sim.register_live_object(particle_id);

    let terrain_id = sim.substrate.allocate_stable_id();
    sim.terrain_objects.insert_constructed(
        {
            let mut terrain =
                TerrainObjectState::for_test(terrain_id, sim.interner.intern("TREE01"), 8, 9);
            terrain.set_health_for_test(10);
            terrain.set_max_health_for_test(10);
            terrain
        },
        false,
    );
    sim.terrain_objects.add_to_cell(terrain_id, (8, 9));
    assert!(register_terrain_object(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.alpha_shapes,
        terrain_id,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));

    let projectile_id = sim.substrate.allocate_stable_id();
    admit_projectile(
        &mut sim.substrate,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        projectile_id,
        gsi_05_02_projectile(entity_id, None),
    );

    let wave_id = sim.substrate.allocate_stable_id();
    admit_wave(
        &mut sim.substrate,
        &mut sim.lifecycle_test_events,
        &mut sim.waves,
        wave_id,
        Wave::new_owned(
            3,
            entity_id,
            TargetKind::Cell(1, 0),
            ProjectileCoord::new(0, 0, 0),
            ProjectileCoord::new(256, 0, 0),
        ),
    );

    // Each visit before the last keeps its object, since an object leaving
    // the vector during its own visit makes the walk skip its successor (see
    // the terminal-current test below). So the Wave precedes its owner, whose
    // visit drops the cell target (TEST has no weapon) that keeps the Wave
    // tracking, and the particle system, which has nothing to spawn and
    // retires at once, comes last.
    let mixed = [
        terrain_id,
        wave_id,
        entity_id,
        anim_id,
        projectile_id,
        particle_id,
    ];
    sim.set_logic_order_for_test(mixed.to_vec());
    (sim, mixed)
}

#[test]
fn gsi_05_02_mixed_six_family_order_roundtrips_and_dispatches_every_slot() {
    let (sim, mixed) = gsi_05_02_mixed_fixture();
    let bytes = GameSnapshot::save(&sim, 0, 0, "logic-membership", 0);
    let mut restored = GameSnapshot::load(&bytes)
        .expect("mixed Logic snapshot")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("mixed Logic identities restore");

    assert_eq!(restored.live_object_order_snapshot(), mixed);
    use crate::sim::world::ObjectKind;
    for (id, kind) in mixed.into_iter().zip([
        ObjectKind::Terrain,
        ObjectKind::Wave,
        ObjectKind::Entity,
        ObjectKind::Anim,
        ObjectKind::Projectile,
        ObjectKind::ParticleSystem,
    ]) {
        assert!(restored.in_logic_vector(id));
        assert_eq!(restored.object_stores_for_test().kind_of(id), Some(kind));
        assert_eq!(restored.substrate.logic.kind_of(id), Some(kind));
    }

    let rules = gsi_05_02_rules();
    let mut visited = Vec::new();
    restored.for_each_live_object(|sim, id| {
        if sim.object_ai_visit_one(id, Some(&rules), &mut ObjectAiCtx::default()) {
            visited.push(id);
        }
    });
    assert_eq!(visited, mixed);
    restored.object_stores_for_test().debug_assert_membership();
}

/// All six families share the same registration order, membership gate,
/// removal and rejection of missing objects.
#[test]
fn substrate_registration_and_removal_dispatch_is_order_identical() {
    let (mut sim, mixed) = gsi_05_02_mixed_fixture();
    let [
        terrain_id,
        wave_id,
        entity_id,
        anim_id,
        projectile_id,
        particle_id,
    ] = mixed;

    // Re-registering an existing member of every family reports success and
    // appends nothing (the membership gate short-circuits before the push).
    for id in mixed {
        assert!(sim.register_live_object(id), "member re-register {id}");
    }
    assert_eq!(sim.live_object_order_snapshot(), mixed);

    // An id represented nowhere is rejected by both directions and leaves the
    // order untouched.
    let ghost = sim.substrate.allocate_stable_id();
    assert!(!sim.register_live_object(ghost));
    assert!(!sim.substrate.logic.remove_first(ghost));
    assert_eq!(sim.live_object_order_snapshot(), mixed);

    // First-match compacting erase from the middle: relative order of the
    // survivors is preserved, and all objects remain stored.
    assert!(sim.substrate.logic.remove_first(wave_id));
    assert_eq!(
        sim.live_object_order_snapshot(),
        vec![terrain_id, entity_id, anim_id, projectile_id, particle_id]
    );
    for id in mixed {
        assert!(sim.object_stores_for_test().get(id).is_some());
        assert_eq!(sim.in_logic_vector(id), id != wave_id);
    }

    // Removing again fails. A new registration goes at the end.
    assert!(!sim.substrate.logic.remove_first(wave_id));
    assert!(sim.register_live_object(wave_id));
    assert_eq!(
        sim.live_object_order_snapshot(),
        vec![
            terrain_id,
            entity_id,
            anim_id,
            projectile_id,
            particle_id,
            wave_id
        ]
    );
    assert!(sim.in_logic_vector(wave_id));

    // The retire subset dispatches through the same classifier: Terrain /
    // Bullet / Wave retire; Entity and Anim do not.
    assert!(!sim.retire_non_entity_object(entity_id, crate::sim::world::UninitContext::default()));
    assert!(!sim.retire_non_entity_object(anim_id, crate::sim::world::UninitContext::default()));
    assert!(sim.retire_non_entity_object(terrain_id, crate::sim::world::UninitContext::default()));
    assert!(sim.substrate.pending_delete.contains_object(&terrain_id));
    assert!(!sim.in_logic_vector(terrain_id));

    sim.object_stores_for_test().debug_assert_membership();
}

#[test]
fn gsi_05_02_lethal_terrain_unregisters_and_inactive_slot_cannot_roundtrip() {
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [TerrainTypes]\n0=TREE01\n[Warheads]\n0=WOODWH\n\
             [TREE01]\nStrength=10\nArmor=wood\nImmune=no\n\
             [WOODWH]\nWood=yes\nCellSpread=1\nPercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
        ))
        .expect("lethal terrain rules");
    let mut sim = Simulation::new();
    let terrain_id = sim.substrate.allocate_stable_id();
    let type_ref = sim.interner.intern("TREE01");
    let warhead_ref = sim.interner.intern("WOODWH");
    sim.terrain_objects
        .objects_mut_for_test()
        .insert(terrain_id, {
            let mut terrain = TerrainObjectState::for_test(terrain_id, type_ref, 5, 6);
            terrain.set_health_for_test(10);
            terrain.set_max_health_for_test(10);
            terrain
        });
    sim.terrain_objects
        .cell_index_mut_for_test()
        .insert((5, 6), terrain_id);
    assert!(register_terrain_object(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.alpha_shapes,
        terrain_id,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));

    sim.commit_noncombat_aoe_receivers(
        &rules,
        None,
        &[crate::sim::combat::combat_aoe::AreaDamageReceiver::Terrain(
            crate::sim::combat::TerrainDamageEvent {
                damage_writeback: None,
                stable_id: terrain_id,
                rx: 5,
                ry: 6,
                damage: 10,
                distance_leptons: 0,
                warhead_ref,
                near_center_ic_isolation_eligible: false,
                ignore_defenses: false,
            },
        )],
        &mut crate::sim::world::FrameEffects::default(),
    );
    let terrain = &sim.terrain_objects.objects()[&terrain_id];
    assert_eq!(terrain.lifecycle(), TerrainObjectLifecycle::Destroyed);
    assert!(!sim.in_logic_vector(terrain_id));
    assert!(sim.live_object_order_snapshot().is_empty());
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![terrain_id]);

    let bytes = GameSnapshot::save(&sim, 0, 0, "inactive-terrain", 0);
    let mut restored = GameSnapshot::load(&bytes)
        .expect("inactive terrain snapshot")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("inactive terrain remains outside Logic");
    assert!(restored.live_object_order_snapshot().is_empty());

    restored.set_logic_order_for_test(vec![terrain_id]);
    assert_eq!(
        restored.restore_after_snapshot_load(),
        Err(SnapshotRestoreError::InactiveLogicIdentity {
            registry: "TerrainObjectStore",
            object_id: terrain_id,
        })
    );
}

#[test]
fn gsi_05_04_high_flying_source_and_target_become_explicit_null() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/ifv_lifecycle_controls.json",
    ))
    .unwrap();
    let control = &native["rows"][2];
    assert_eq!(control["input"]["name"], "expired_null_below_safety");
    let mut sim = Simulation::new();
    sim.session.set_map_width_for_test(32);
    sim.session.set_map_height_for_test(32);
    // Installed so the case is production-shaped rather than a bare store; the
    // replacement no longer reads terrain either way.
    // `ObjectClass::IsHighFlying @ 0x005F6B90` is the only thing keeping this
    // target from becoming the aircraft's Cell: drop that gate and the three
    // *target* assertions below flip to `Cell { rx: 13, ry: 15 }`. The two
    // `source_id` assertions do not move — native's firer clear at
    // `0x00468503` is gated on the firer matching the expiring pointer
    // (`0x004684FF`), never on the high-flying predicate.
    install_common_raw_terrain(&mut sim, 32, 32, 0, None);

    let target_id = sim.substrate.allocate_stable_id();
    install_fly_aircraft(&mut sim, target_id, SimFixed::from_num(208));
    assert!(matches!(
        sim.try_reveal_entity(target_id, request(13, 15, PlacementEvidence::MarkSucceeded)),
        RevealOutcome::Revealed { .. }
    ));
    // A Reveal without rules commits no exact Z; SetHeight puts the aircraft
    // at 208, the high-flight threshold.
    sim.set_object_height(
        target_id,
        208,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    let projectile_id = sim.substrate.allocate_stable_id();
    let mut spawn = gsi_05_04_guided_projectile(
        target_id,
        ProjectileTarget::Entity(target_id),
        ProjectileCoord::new(13 * 256 + 128, 15 * 256 + 64, 208),
    );
    // Null-target Bullet466E70 detonates at old height>=MissileSafetyAltitude.
    // Stay below its constructor500 to observe the separate null pitch arm.
    // ifv_lifecycle_controls preserves the executed ID/frame and velocity;
    // translating native floor624 to0 keeps the same400-lepton height.
    spawn.origin = ProjectileCoord::new(1024, 1024, 400);
    spawn.native_unique_id = control["prepared"]["unique_id"].as_i64().unwrap() as i32;
    sim.session
        .set_binary_frame_for_test(control["prepared"]["binary_frame"].as_u64().unwrap() as u32);
    admit_projectile(
        &mut sim.substrate,
        &mut sim.lifecycle_outputs,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        projectile_id,
        spawn,
    );
    sim.lifecycle_test_events.clear();

    sim.uninit(target_id);

    let projectile = sim.projectiles.get(projectile_id).unwrap();
    assert_eq!(projectile.source_id(), crate::sim::combat::RAD_NO_ATTACKER);
    assert_eq!(projectile.target(), ProjectileTarget::None);
    assert!(sim.in_logic_vector(projectile.id()));
    assert!(sim.lifecycle_test_events.iter().any(|event| {
        *event
            == LifecycleTestEvent::ProjectilePointerExpiredVisited {
                expired_id: target_id,
                projectile_id,
                expired_resolvable: true,
                projectile_resolvable: true,
                source_id: crate::sim::combat::RAD_NO_ATTACKER,
                target: ProjectileTarget::None,
            }
    }));

    let bytes = GameSnapshot::save(&sim, 0, 0, "null-bullet-target", 0);
    let mut restored = GameSnapshot::load(&bytes)
        .expect("null Bullet target snapshot")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("null Bullet target remains valid on restore");
    assert_eq!(
        restored.projectiles.get(projectile_id).unwrap().target(),
        ProjectileTarget::None
    );
    assert!(restored.object_ai_visit_one(projectile_id, None, &mut ObjectAiCtx::default()));
    let advanced = restored.projectiles.get(projectile_id).unwrap();
    assert_eq!(advanced.target(), ProjectileTarget::None);
    let expected_velocity: [u64; 3] = std::array::from_fn(|i| {
        u64::from_str_radix(control["velocity"]["bits"][i].as_str().unwrap(), 16).unwrap()
    });
    assert_eq!(
        [
            advanced.velocity().x.bits(),
            advanced.velocity().y.bits(),
            advanced.velocity().z.bits()
        ],
        expected_velocity,
        "native null-target tracking preserves yaw and pitches upward, rather than tracking the cached target"
    );
    // Closing-accumulator distance depends on the translated absolute XYZ;
    // this pointer-lifecycle comparison deliberately does not compare it.
}

#[test]
fn gsi_05_02_graph_restore_allows_static_terrain_and_requires_fired_objects() {
    let mut terrain = Simulation::new();
    let terrain_id = terrain.substrate.allocate_stable_id();
    terrain.terrain_objects.insert_constructed(
        {
            let mut terrain =
                TerrainObjectState::for_test(terrain_id, terrain.interner.intern("TREE01"), 1, 1);
            terrain.set_health_for_test(1);
            terrain.set_max_health_for_test(1);
            terrain
        },
        false,
    );
    terrain.terrain_objects.add_to_cell(terrain_id, (1, 1));
    terrain
        .restore_after_snapshot_load()
        .expect("static Terrain has no required Logic slot");

    let mut projectile = Simulation::new();
    let projectile_id = projectile.substrate.allocate_stable_id();
    projectile
        .projectiles
        .spawn(projectile_id, gsi_05_02_projectile(0, None));
    assert_eq!(
        projectile.restore_after_snapshot_load(),
        Err(SnapshotRestoreError::MissingRequiredLogicIdentity {
            registry: "ProjectileStore",
            object_id: projectile_id,
        })
    );

    let mut wave = Simulation::new();
    let wave_id = wave.substrate.allocate_stable_id();
    wave.waves.spawn(
        wave_id,
        Wave::new(
            3,
            ProjectileCoord::new(0, 0, 0),
            ProjectileCoord::new(1, 0, 0),
        ),
    );
    assert_eq!(
        wave.restore_after_snapshot_load(),
        Err(SnapshotRestoreError::MissingRequiredLogicIdentity {
            registry: "WaveStore",
            object_id: wave_id,
        })
    );
}

/// Phobos `BulletClass_PointerExpired_OwnerFix` (`0x00468503`): a firer that
/// only drops out of sight stays its shell's firer, one that leaves the game
/// does not. Either way the shell lets go of it as a target.
#[test]
fn a_shell_keeps_a_firer_that_is_still_in_the_game_with_phobos() {
    for (phobos, target_is_firer) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n",
            ))
            .unwrap();
        rules.set_phobos_for_test(phobos);
        let mut sim = Simulation::new();
        let firer = sim.substrate.allocate_stable_id();
        insert_entity(&mut sim, firer, EntityCategory::Unit);
        let target = if target_is_firer {
            firer
        } else {
            let target = sim.substrate.allocate_stable_id();
            insert_entity(&mut sim, target, EntityCategory::Unit);
            target
        };
        let shell = sim.substrate.allocate_stable_id();
        let mut spawn = gsi_05_02_projectile(firer, None);
        spawn.target = ProjectileTarget::Entity(target);
        admit_projectile(
            &mut sim.substrate,
            &mut sim.lifecycle_outputs,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            shell,
            spawn,
        );

        sim.detach_all_pointer_expired(firer, &rules, &mut FrameEffects::default());

        let held = sim.projectiles.get(shell).unwrap();
        assert_eq!(
            held.source_id() == firer,
            phobos,
            "Phobos {phobos}, target_is_firer {target_is_firer}"
        );
        if target_is_firer {
            assert_ne!(held.target(), ProjectileTarget::Entity(firer));
        } else {
            assert_eq!(held.target(), ProjectileTarget::Entity(target));
        }
        sim.uninit_with_rules(firer, &rules);
        assert_ne!(sim.projectiles.get(shell).unwrap().source_id(), firer);
    }
}

#[test]
fn phase_4a_laser_trail_sample_is_the_premove_bullet_state_and_does_not_change_the_frame() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::runtime::SimRuntime;
    use crate::sim::world::{FrameEffects, LifecycleOutput, TickLane};

    let run = |with_trails: bool, separate: bool| {
        let rules_ini = IniFile::from_str("[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n");
        let art_ini = IniFile::from_str(if with_trails {
            "[LaserTrailTypes]\n0=Red\n\n[Red]\n"
        } else {
            ""
        });
        let mut rules =
            RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &IniFile::from_str("")).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        rules.set_phobos_for_test(true);
        assert!(rules.phobos());
        assert_eq!(
            !rules.art().laser_trails().is_empty(),
            with_trails,
            "fixture must install the LaserTrail registry only in the sampled run"
        );
        let mut sim = Simulation::new();
        sim.separate_turn_streams(separate);
        install_common_raw_terrain(&mut sim, 16, 16, 2, None);
        let source_id = sim.substrate.allocate_stable_id();
        insert_entity(&mut sim, source_id, EntityCategory::Unit);
        let owner = sim.interner.intern("Americans");
        let projectile_type = sim.interner.intern("ROCKET");
        let origin = ProjectileCoord::new(5 * 256 + 64, 5 * 256 + 128, 0);
        let velocity = ProjectileVelocity::new(64, 0, 0);
        let mut shot = gsi_05_02_projectile(source_id, None);
        shot.origin = origin;
        shot.velocity = velocity;
        shot.speed_leptons_per_frame = 64;
        shot.payload = ProjectilePayload::new(
            1,
            sim.interner.intern("TESTWH"),
            Some(projectile_type),
            false,
        );
        let id = sim.substrate.allocate_stable_id();
        admit_projectile(
            &mut sim.substrate,
            &mut sim.lifecycle_outputs,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            id,
            shot,
        );
        let before = sim
            .projectiles
            .get(id)
            .map(|projectile| (projectile.position(), projectile.velocity()))
            .expect("admitted projectile is present before the frame");
        let mut runtime = SimRuntime::from_simulation(sim);
        runtime.resources_mut().rules = rules;
        let output = runtime
            .advance_frame(
                &[],
                16,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        let sim = runtime.simulation;
        let after = sim
            .projectiles
            .get(id)
            .map(|projectile| (projectile.position(), projectile.velocity(), projectile.source_id()));
        (
            sim.state_hash(),
            sim.main_rng.logical_state().native_state_hex(),
            id,
            before.0,
            before.1,
            owner,
            projectile_type,
            after,
            output.lifecycle_outputs,
        )
    };

    for separate in [false, true] {
        let (
            hash_with,
            rng_with,
            id,
            origin,
            velocity,
            owner,
            projectile_type,
            after,
            outputs_with,
        ) = run(true, separate);
        let (hash_without, rng_without, _, _, _, _, _, _, outputs_without) =
            run(false, separate);
        assert_eq!(
            hash_with, hash_without,
            "presentation sampling is read-only (separate={separate})"
        );
        assert_eq!(
            rng_with, rng_without,
            "presentation sampling draws no RNG (separate={separate})"
        );
        let samples: Vec<_> = outputs_with
            .iter()
            .filter_map(|output| match output {
                LifecycleOutput::ProjectileLaserTrailSample(sample) => Some(*sample),
                _ => None,
            })
            .collect();
        assert_eq!(
            samples.len(),
            1,
            "after={after:?} separate={separate} lifecycle_outputs={outputs_with:?}"
        );
        let sample = samples[0];
        assert_eq!(sample.id, id);
        assert_eq!(sample.position, origin, "sample must be pre-move");
        assert_ne!(
            after.map(|state| state.0),
            Some(origin),
            "the bullet must have moved after the pre-move sample"
        );
        assert_eq!(sample.velocity, velocity);
        assert_eq!(sample.owner, Some(owner));
        assert_eq!(sample.projectile_type, Some(projectile_type));
        assert!(outputs_without.iter().all(|output| !matches!(
            output,
            LifecycleOutput::ProjectileLaserTrailSample(_)
        )));
    }
}
