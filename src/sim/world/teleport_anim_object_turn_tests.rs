//! The teleport locomotor's `[General] WarpOut=` animations are real
//! `AnimClass` instances constructed inside the mover's own object turn.

use super::*;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::cell_neighbors::foot_neighbors_after_unlimbo;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::house_threat::spatial_threat_after_unlimbo;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
use crate::sim::world::FrameEffects;
use crate::sim::world::common_raw_test_terrain_cell;
use crate::sim::world::lifecycle::lose_projectile_targets;
use crate::sim::world::sim_object_admission::admit_projectile;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_next_stable_object_id_for_test;

fn rules(bind_warp_art: bool) -> RuleSet {
    rules_with(bind_warp_art, "")
}

/// [`rules`] with `extra` appended to its rules INI.
fn rules_with(bind_warp_art: bool, extra: &str) -> RuleSet {
    rules_with_extras(bind_warp_art, "", "", extra)
}

/// [`rules_with`] with extra keys in `[General]` and the CMON section.
fn rules_with_extras(
    bind_warp_art: bool,
    general_extra: &str,
    type_extra: &str,
    extra: &str,
) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n{general_extra}WarpOut=WARPOUT\n\n[InfantryTypes]\n0=CLEG\n\n\
         [VehicleTypes]\n0=CMON\n\n\
         [CLEG]\nStrength=100\nSpeed=4\nSensorsSight=1\nSpeedType=Foot\nMovementZone=Infantry\n\
         [CMON]\nStrength=100\nSpeed=4\nSensorsSight=1\n{type_extra}\n\n[Clear]\nFoot=100%\n{extra}",
    )))
    .unwrap();
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(
        "[WARPOUT]\nFlat=yes\nTranslucent=yes\nRate=120\n",
    ));
    if bind_warp_art {
        art.bind_anim_frame_count_for_test("WARPOUT", 13);
    }
    rules.replace_art_registry_for_test(art);
    rules
}

/// Supply the already-revealed fixture's map-dependent Unlimbo producers
///before invoking its first native Cell destination. Keep the physical Z2.
fn install_destination_cells(sim: &mut Simulation, rules: &RuleSet) {
    let speed_costs = rules
        .terrain_rules
        .semantics_for_land_type(crate::rules::terrain_rules::LandType::Clear.as_index())
        .unwrap()
        .speed_costs;
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        ResolvedTerrainGrid::from_cells(
            32,
            32,
            (0..32)
                .flat_map(|y| {
                    (0..32).map(move |x| crate::map::resolved_terrain::ResolvedTerrainCell {
                        speed_costs,
                        base_speed_costs: speed_costs,
                        ..common_raw_test_terrain_cell(x, y, 2, false)
                    })
                })
                .collect(),
        ),
    );
    sim.playfield_bounds = Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(32, -32, -32, 64, 64),
    );
    sim.playfield_size_height = Some(32);
    // Reveal preceded map installation in relocating_owner. Finish the same
    // Techno threat/Foot neighbor producers as the existing object-turn fixture.
    spatial_threat_after_unlimbo(
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.map.resolved_terrain.as_ref(),
        1,
        rules,
    );
    foot_neighbors_after_unlimbo(
        &mut sim.substrate,
        &sim.interner,
        &sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        1,
        rules,
    );
}

/// An infantryman on Teleport with a warp armed from cell 5,5.
fn relocating_legionnaire(target: (u16, u16)) -> Simulation {
    relocating_owner(EntityCategory::Infantry, "CLEG", target)
}

/// A Unit on Teleport without `Teleporter=` (the retail CMON and SMON) with a
/// warp armed from cell 5,5.
fn relocating_chrono_unit(target: (u16, u16)) -> Simulation {
    relocating_owner(EntityCategory::Unit, "CMON", target)
}

fn relocating_owner(category: EntityCategory, type_name: &str, target: (u16, u16)) -> Simulation {
    let mut sim = Simulation::with_seed(0);
    sim.fog.set_width_for_test(32);
    sim.fog.set_height_for_test(32);
    // Construct the actual class. Reclassifying a Unit test default leaves
    // Infantry's required fear/action runtime absent from its real AI turn.
    let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
        1,
        5,
        5,
        2,
        0,
        sim.intern("Americans"),
        crate::sim::combat::Health::new(100),
        sim.intern(type_name),
        category,
        0,
        5,
        category.is_unit(),
    );
    // Preserve this fixture's original centre pose: the target coordinate is
    // also the centre. An Infantry constructor starts in slot2, so name the
    // supplied centre premise rather than accidentally changing the old test.
    if category.is_infantry() {
        entity
            .position
            .set_sub_x_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
        entity
            .position
            .set_sub_y_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
        entity.set_sub_cell_for_test(Some(0));
    }
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
    entity.install_teleport_state_for_test(Some(TeleportState::for_test(
        TeleportPhase::Relocate,
        target.0,
        target.1,
        0,
    )));
    sim.substrate.entities.insert_pair((entity, hot));
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 2);
    assert!(matches!(
        sim.reveal(1),
        super::super::RevealOutcome::Revealed { .. }
    ));
    sim
}

#[test]
fn relocation_constructs_departure_and_arrival_warp_anims_in_the_mover_turn() {
    let rules = rules(true);
    let mut sim = relocating_legionnaire((8, 9));
    let warp_out = sim.intern("WARPOUT");

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let anims: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim)
        .filter(|anim| anim.type_id() == warp_out)
        .collect();
    assert_eq!(anims.len(), 2, "one at the origin, one at the destination");
    let mut cells: Vec<_> = anims
        .iter()
        .map(|anim| {
            let (rx, ry, _, _, z) = anim.world_coord().to_cell_sub_z();
            (rx, ry, z)
        })
        .collect();
    cells.sort_unstable();
    // Each at the exact Location: the arrival's is the destination's (z 0).
    assert_eq!(cells, vec![(5, 5, 2), (8, 9, 0)]);
    for anim in &anims {
        assert_eq!(anim.draw_flags(), 0x600);
        assert_eq!(anim.z_adjust(), 0);
        assert_eq!(anim.runtime().delay_remaining, 0);
        assert_eq!(
            anim.runtime().rate_reload,
            crate::rules::art_data::art_rate_to_logic_frames(120),
            "the art section's own Rate=, through the one AnimType rule"
        );
    }
}

#[test]
fn phobos_type_warp_anim_lists_drive_both_ends_of_a_relocation() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\nWarpIn=WARPOUT\nWarpOut=WARPOUT\n\n\
         [InfantryTypes]\n0=CLEG\n\n\
         [CLEG]\nStrength=100\nSpeed=4\nSensorsSight=1\nSpeedType=Foot\n\
         MovementZone=Infantry\nWarpOut=WDOUT1,WDOUT2\nWarpIn=WIN1\n\n\
         [Clear]\nFoot=100%\n",
    ))
    .unwrap();
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(
        "[WDOUT1]\nFlat=yes\nRate=120\n[WDOUT2]\nFlat=yes\nRate=120\n\
         [WIN1]\nFlat=yes\nRate=120\n",
    ));
    for name in ["WDOUT1", "WDOUT2", "WIN1"] {
        art.bind_anim_frame_count_for_test(name, 13);
    }
    rules.replace_art_registry_for_test(art);

    let mut sim = relocating_legionnaire((8, 9));
    let departure = [sim.intern("WDOUT1"), sim.intern("WDOUT2")];
    let arrival = sim.intern("WIN1");
    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let anims: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim)
        .filter(|anim| departure.contains(&anim.type_id()) || anim.type_id() == arrival)
        .collect();
    assert_eq!(anims.len(), 2, "one departure list pick and one arrival");
    let departure_count = anims
        .iter()
        .filter(|anim| departure.contains(&anim.type_id()))
        .count();
    let arrival_count = anims
        .iter()
        .filter(|anim| anim.type_id() == arrival)
        .count();
    assert_eq!((departure_count, arrival_count), (1, 1));
}

#[test]
fn teleport_without_relocation_keeps_incoming_bullet_target() {
    use crate::sim::projectile::ProjectileTarget;
    let rules = rules(false);
    for post_warp in [false, true] {
        let mut sim = relocating_legionnaire(if post_warp { (8, 9) } else { (5, 5) });
        install_destination_cells(&mut sim, &rules);
        let mut state = TeleportState::for_test(
            if post_warp {
                TeleportPhase::ChronoDelay
            } else {
                TeleportPhase::Relocate
            },
            8,
            9,
            10,
        );
        if !post_warp {
            // The native refusal compares full XYZ, not just the cell.
            state.set_destination_for_test(
                crate::sim::movement::ground_pose::position_world_coord(
                    &sim.substrate.entities.get(1).unwrap().position,
                ),
            );
        }
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .install_teleport_state_for_test(Some(state));
        let mut shot = super::super::lifecycle_tests::gsi_05_02_projectile(1, None);
        shot.target = ProjectileTarget::Entity(1);
        sim.projectiles.spawn(99, shot);
        let expected = sim.projectiles.get(99).unwrap().clone();

        sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
            .unwrap();

        assert_eq!(sim.projectiles.get(99), Some(&expected));
    }
}

#[test]
fn teleport_target_loss_and_pointer_expiry_match_native_controls() {
    use crate::sim::components::DriveCoord;
    use crate::sim::projectile::ProjectileTarget;

    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/teleport_targets.json",
    ))
    .unwrap();
    let rules = rules(false);
    // These controls must pass the earlier high-flight gate and actually
    // query MapClass; otherwise a null result would hide the intended branch.
    for (name, kind) in [("unallocated_cell", "dummy"), ("word_wrap", "cell")] {
        let row = corpus["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == name)
            .unwrap();
        assert_eq!(row["target"]["kind"], kind);
        assert_eq!(row["map_queries"].as_array().unwrap().len(), 1);
    }
    for row in corpus["rows"].as_array().unwrap() {
        for expire in [false, true] {
            let mut sim = relocating_chrono_unit((9, 8));
            let mut terrain = ResolvedTerrainGrid::from_cells(
                512,
                32,
                (0..32)
                    .flat_map(|y| {
                        (0..512).map(move |x| common_raw_test_terrain_cell(x, y, 6, false))
                    })
                    .collect(),
            );
            let mut allocated: Vec<_> = (16..25)
                .flat_map(|y| (6..25).map(move |x| (x, y)))
                .collect();
            allocated.extend([(0, 20), (511, 20)]);
            terrain.test_set_native_allocated_cells(&allocated);
            install_resolved_terrain_for_new_map(
                &mut sim.terrain_objects,
                &mut sim.houses,
                &mut sim.movement_pass_cache,
                &mut sim.map.resolved_terrain,
                &mut sim.map.shared_cell_dummy,
                &mut sim.map.real_cell_bridge_flags_0x1180,
                &mut sim.map.dynamic_terrain_cells,
                &mut sim.map.ice_cracks,
                terrain,
            );
            let input = &row["input"];
            let xyz: [i32; 3] = serde_json::from_value(input["xyz"].clone()).unwrap();
            let (entity, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(1)
                .unwrap();
            entity.position.put_location(DriveCoord {
                x: xyz[0],
                y: xyz[1],
                z: xyz[2],
            });
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(input["marked"].as_bool().unwrap());
            let mut shot = super::super::lifecycle_tests::gsi_05_02_projectile(1, None);
            shot.target = ProjectileTarget::Entity(1);
            admit_projectile(
                &mut sim.substrate,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                sim.session.binary_frame(),
                99,
                shot,
            );
            let mut expected = sim.projectiles.get(99).unwrap().clone();
            expected.set_target_for_test(match row["target"]["kind"].as_str().unwrap() {
                "none" => ProjectileTarget::None,
                "dummy" => ProjectileTarget::DummyCell,
                "cell" => ProjectileTarget::Cell {
                    rx: row["target"]["cell"][0].as_u64().unwrap() as u16,
                    ry: row["target"]["cell"][1].as_u64().unwrap() as u16,
                },
                other => panic!("unexpected native target {other}"),
            });
            let repair = |sim: &mut Simulation| {
                if expire {
                    sim.detach_all_pointer_expired(1, &rules, &mut FrameEffects::default());
                } else {
                    lose_projectile_targets(
                        &sim.substrate.entities,
                        &sim.substrate.spotlights,
                        &sim.substrate.particle_systems,
                        &sim.interner,
                        &sim.terrain_objects,
                        sim.object_placement_scope.depth(),
                        &mut sim.projectiles,
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.smudge_grid.as_ref(),
                        1,
                        &rules,
                    );
                }
            };
            if input["scope"].as_bool().unwrap() {
                sim.with_object_placement_scope(repair);
            } else {
                repair(&mut sim);
            }
            if expire {
                assert_eq!(row["expiry_source_cleared"], true);
                expected.set_source_id_for_test(crate::sim::combat::RAD_NO_ATTACKER);
            } else {
                assert_eq!(row["source_preserved"], true);
            }
            assert_eq!(
                sim.projectiles.get(99),
                Some(&expected),
                "{} expiry={expire}",
                input["name"]
            );
        }
    }
}

#[test]
fn retail_cmin_teleport_preserves_departure_cell_through_guidance_and_snapshot() {
    use crate::sim::combat::{FiredBullet, RAD_NO_ATTACKER, admit_fired_bullet};
    use crate::sim::projectile::{
        ProjectileCoord, ProjectilePayload, ProjectileTarget, ProjectileVelocity,
    };
    use crate::sim::snapshot::GameSnapshot;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    assert_eq!(
        rules.object("CMIN").unwrap().locomotor,
        LocomotorKind::Teleport
    );
    let weapon = rules.weapon("MissileLauncher").unwrap();
    assert_eq!(weapon.projectile.as_deref(), Some("AAHeatSeeker2"));
    assert!(rules.projectile("AAHeatSeeker2").unwrap().ag);
    assert_eq!(rules.projectile("AAHeatSeeker2").unwrap().rot, 60);
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/teleport_targets.json",
    ))
    .unwrap();
    let flight = &corpus["flight"];
    // Translate the supplied native level6 scene to this fixture's level2
    // centre(5,5). Relative target/flight coordinates and binary frame/ID agree.
    let translated = |value: &serde_json::Value| {
        let xyz: [i32; 3] = serde_json::from_value(value.clone()).unwrap();
        ProjectileCoord::new(xyz[0] - 1792, xyz[1] - 3840, xyz[2] - 416)
    };
    let mut sim = relocating_owner(EntityCategory::Unit, "CMIN", (9, 8));
    install_destination_cells(&mut sim, &rules);
    sim.session.set_binary_frame_for_test(1);
    let bullet_id = sim.substrate.allocate_stable_id();
    let payload = ProjectilePayload::new(
        weapon.damage,
        sim.intern(weapon.warhead.as_deref().unwrap()),
        weapon.projectile.as_deref().map(|name| sim.intern(name)),
        weapon.bright,
    )
    .with_installed_weapon(Some(sim.intern("MissileLauncher")));
    let bullet = FiredBullet::launched(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        100,
        RAD_NO_ATTACKER,
        ProjectileTarget::Entity(1),
        payload,
        102,
        translated(&flight["old"]),
        ProjectileVelocity::new(1, 0, 0),
    )
    .unwrap();
    admit_fired_bullet(
        &mut sim,
        &rules,
        weapon.range_leptons,
        bullet_id,
        bullet,
        false,
    );
    let original = sim.projectiles.get(bullet_id).unwrap().clone();

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let mut expected = original;
    expected.set_target_for_test(ProjectileTarget::Cell { rx: 5, ry: 5 });
    assert_eq!(sim.projectiles.get(bullet_id), Some(&expected));
    let mover = sim.substrate.entities.get(1).unwrap();
    assert_eq!((mover.position.rx(), mover.position.ry()), (9, 8));
    let repaired_hash = sim.state_hash();
    sim.projectiles
        .get_mut(bullet_id)
        .unwrap()
        .set_target_for_test(ProjectileTarget::Entity(1));
    assert_ne!(repaired_hash, sim.state_hash());
    sim.projectiles
        .get_mut(bullet_id)
        .unwrap()
        .set_target_for_test(expected.target());

    // Native load resets the Scenario stream; keep that independent policy
    // equal while checking the repaired target and its next flight step.
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let saved = GameSnapshot::save(&sim, 0, 0, "teleport-target", 0);
    let mut restored = GameSnapshot::load(&saved).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    restored.map.resolved_terrain = sim.map.resolved_terrain.clone();
    restored.restore_after_snapshot_load().unwrap();
    // Bullet Load46AE9C..46AEB0 deliberately restarts the arm timer at zero.
    // Canonicalize that existing load policy before comparing continuation.
    sim.projectiles
        .get_mut(bullet_id)
        .unwrap()
        .arm_timer_mut_for_test()
        .start(sim.session.binary_frame() as i32, 0);
    assert_eq!(
        restored.projectiles.get(bullet_id),
        sim.projectiles.get(bullet_id)
    );
    for world in [&mut sim, &mut restored] {
        assert!(world.object_ai_visit_one(
            bullet_id,
            Some(&rules),
            &mut techno_ai::ObjectAiCtx::default()
        ));
        let advanced = world.projectiles.get(bullet_id).unwrap();
        assert_eq!(advanced.position(), translated(&flight["candidate"]));
        assert_eq!(
            advanced.last_target_position(),
            translated(&flight["homing_targets"][0])
        );
        let actual = advanced
            .velocity()
            .native()
            .map(|v| format!("{:016x}", v.bits()));
        let expected: Vec<_> = flight["velocity"]["bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(actual.as_slice(), expected.as_slice());
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
}

/// Teleport Process runs the arrival Per_Cell_Process (`0x0071971C`) before
/// its own Stop_Moving (`0x00719725`), so the Unit's own-cell arm reads
/// Is_Moving set (`0x0073AE65`): a unit warped onto a cell its Can_Enter_Cell
/// refuses keeps its strength, and the request is retired by the turn's end.
#[test]
fn a_warp_arrival_skips_the_units_own_cell_arm() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=CMON\n[CMON]\nStrength=100\nSpeed=4\nSensorsSight=1\n\
         [Clear]\nFoot=100%\n[CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n\
         [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = relocating_chrono_unit((8, 9));
    install_destination_cells(&mut sim, &rules);
    let zero = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    terrain.cell_mut_for_test(8, 9).unwrap().speed_costs =
        crate::rules::terrain_rules::SpeedCostProfile {
            foot: zero,
            track: zero,
            wheel: zero,
            float: zero,
            amphibious: zero,
            float_beach: zero,
            hover: zero,
            winged: zero,
        };

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let blocks_landing = sim.substrate.entities.flight_attitude(1).blocks_landing();
    let (unit, unit_core) = sim.substrate.entities.get_with_core(1).unwrap();
    assert_eq!((unit.position.rx(), unit.position.ry()), (8, 9));
    assert_eq!(unit_core.health().current(), 100);
    assert!(sim.combat_light_requests.as_slice().is_empty());
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(unit, blocks_landing),
        Some(false)
    );
}

/// The warp's first step is the shared detach sweep (`0x007193C7` ->
/// `0x0070D4A0`): an attacker aiming at the owner restores its suspended
/// mission and takes the class NULL setter, which also clears its
/// passive-acquire flag.
#[test]
fn the_warp_restores_its_attackers_suspended_missions() {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    let rules = rules(false);
    let mut sim = relocating_legionnaire((8, 9));
    let attacker = GameEntity::test_default(2, "CMON", "Russians", 4, 5);
    sim.substrate.entities.insert(attacker);
    sim.substrate
        .entities
        .mission_mut_for_test(2)
        .unwrap()
        .apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Attack),
            suspended: MissionId::from_known(MissionType::Guard),
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
    sim.substrate
        .entities
        .passive_scan_mut_for_test(2)
        .unwrap()
        .set_passively_acquired_target_for_test(true);
    sim.substrate
        .entities
        .attack_target_mut_for_test(2)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(1)));

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let attacker_mission = sim.substrate.entities.mission(2).unwrap();
    assert!(sim.substrate.entities.attack_target_of(2).is_none());
    assert!(!sim.substrate.entities.passive_scan(2).unwrap().acquired());
    assert_eq!(
        attacker_mission.current(),
        MissionId::from_known(MissionType::Guard)
    );
    assert_eq!(attacker_mission.suspended(), MissionId::NONE);
}

/// A mission Restore represents `Assign_Destination(saved, 1)` by NavCom and
/// the deferred flag. The Teleport Process entry finishes it through the
/// Infantry setter, so the man warps (`FootClass::Restore_Mission`
/// `0x004D8F99`, then `0x0051AA40` and Teleport Move_To `0x00718100`); no
/// route is built.
#[test]
fn a_restored_destination_warps_at_the_teleport_process_entry() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::concrete_effects::represented_assign_destination;
    let rules = rules(false);
    let mut sim = relocating_legionnaire((8, 9));
    install_destination_cells(&mut sim, &rules);
    let mover = sim.substrate.entities.get_mut(1).unwrap();
    mover.install_teleport_state_for_test(None);
    represented_assign_destination(mover, Some(NavTargetRef::cell(8, 9)));
    mover
        .navigation
        .set_pending_destination_setter_for_test(true);

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let blocks_landing = sim.substrate.entities.flight_attitude(1).blocks_landing();
    let mover = sim.substrate.entities.get(1).unwrap();
    assert_eq!((mover.position.rx(), mover.position.ry()), (8, 9));
    assert!(!mover.navigation.pending_destination_setter());
    assert!(crate::sim::movement::motion_query::is_moving(&mover, blocks_landing) != Some(true));
}

/// Level the fixture's unit at ground Z so warp distance is pure cell
/// centre-to-centre leptons.
fn flatten_warp_ground(sim: &mut Simulation) {
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.position.set_z_for_test(0);
    entity.position.put_z(0);
}

/// Phobos teleport hook `0x7193F6`/`0x719742`: WarpOut fires at the origin,
/// WarpIn fires at the arrival, and `UseDistanceAsDamage` uses the whole cells
/// crossed. Each weapon targets the teleporter itself, which needs the
/// warhead's `AllowDamageOnSelf=yes` to take the hit.
#[test]
fn phobos_multi_weapon_warp_weapons_detonate_at_self_with_distance_damage() {
    let rules = rules_with_extras(
        true,
        "Phobos=yes\n",
        "WarpOutWeapon=WOW\nWarpInWeapon=WIW\nWarpInMinRangeWeapon=WMR\n\
         WarpInWeapon.UseDistanceAsDamage=yes\n",
        "[WeaponTypes]\n0=WOW\n1=WIW\n2=WMR\n\n\
         [Warheads]\n0=WARPH\n\n\
         [WOW]\nDamage=10\nWarhead=WARPH\n\
         [WIW]\nDamage=20\nWarhead=WARPH\n\
         [WMR]\nDamage=50\nWarhead=WARPH\n\
         [WARPH]\nCellSpread=0\nAllowDamageOnSelf=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut sim = relocating_chrono_unit((8, 9));
    flatten_warp_ground(&mut sim);

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    // 5 cells crossed: WarpOut deals 10, WarpIn replaces its 20 with 5.
    let health = sim
        .substrate
        .entities
        .get_with_core(1)
        .unwrap()
        .1
        .health()
        .current();
    assert_eq!(health, 85, "both warp weapons hit the teleporter itself");
}

#[test]
fn lethal_warp_out_weapon_ends_the_warp_at_departure() {
    let rules = rules_with_extras(
        true,
        "Phobos=yes\n",
        "WarpOutWeapon=WOW\nWarpInWeapon=WOW\n",
        "[WeaponTypes]\n0=WOW\n[Warheads]\n0=WARPH\n\
         [WOW]\nDamage=200\nWarhead=WARPH\n\
         [WARPH]\nCellSpread=0\nAllowDamageOnSelf=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut sim = relocating_chrono_unit((8, 9));
    flatten_warp_ground(&mut sim);
    let warp = sim.intern("WARPOUT");
    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();
    let ends: Vec<_> = sim.substrate.anims.iter()
        .filter(|(_, anim)| anim.type_id() == warp)
        .map(|(_, anim)| {
            let (x, y, ..) = anim.world_coord().to_cell_sub_z();
            (x, y)
        })
        .collect();
    assert_eq!(ends, [(5, 5)], "only the departure animation runs");
    if let Some((unit, core)) = sim.substrate.entities.get_with_core(1) {
        assert!(!core.health().is_alive() || !core.status().is_active());
        assert_ne!((unit.position.rx(), unit.position.ry()), (8, 9));
    }
}

/// WarpIn picks `WarpInMinRangeWeapon` when the distance crossed (in leptons)
/// is below `ChronoRangeMinimum`, and `UseDistanceAsDamage=no` keeps the
/// weapon's own damage. On level ground one adjacent cell is exactly 256
/// leptons, so the threshold is checked on both sides of the strict `<`.
#[test]
fn phobos_multi_weapon_warp_in_min_range_weapon_replaces_warp_in_weapon() {
    let rules_for = |minimum: i32| {
        rules_with_extras(
            true,
            &format!("Phobos=yes\nChronoRangeMinimum={minimum}\n"),
            "WarpOutWeapon=WOW\nWarpInWeapon=WIW\nWarpInMinRangeWeapon=WMR\n\
             WarpInWeapon.UseDistanceAsDamage=no\n",
            "[WeaponTypes]\n0=WOW\n1=WIW\n2=WMR\n\n\
             [Warheads]\n0=WARPH\n\n\
             [WOW]\nDamage=10\nWarhead=WARPH\n\
             [WIW]\nDamage=20\nWarhead=WARPH\n\
             [WMR]\nDamage=50\nWarhead=WARPH\n\
             [WARPH]\nCellSpread=0\nAllowDamageOnSelf=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        )
    };
    for (minimum, expected_health) in [(256, 70), (257, 40)] {
        let rules = rules_for(minimum);
        assert_eq!(rules.general.chrono_range_minimum, minimum);
        let warp_type = rules.object("CMON").unwrap();
        assert_eq!(warp_type.chrono_range_minimum(&rules), minimum);
        assert_eq!(warp_type.warp_in_min_range_weapon.as_deref(), Some("WMR"));
        let mut sim = relocating_chrono_unit((6, 5));
        flatten_warp_ground(&mut sim);

        sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
            .unwrap();

        let health = sim
            .substrate
            .entities
            .get_with_core(1)
            .unwrap()
            .1
            .health()
            .current();
        assert_eq!(
            health, expected_health,
            "minimum {minimum}: distance 256 uses min-range only when 256 < {minimum}"
        );
    }
}

/// The teleporter is always a target of the warp weapons, even when the
/// warhead's default `AllowDamageOnSelf=no` excludes it from damage: Phobos
/// applies per-target effects such as AttachEffect to it regardless.
#[test]
fn phobos_multi_weapon_warp_in_attaches_effect_to_self_without_self_damage() {
    let rules = rules_with_extras(
        true,
        "Phobos=yes\nChronoRangeMinimum=1000\n",
        "WarpOutWeapon=WOW\nWarpInWeapon=WIW\n",
        "[WeaponTypes]\n0=WOW\n1=WIW\n\
         [Warheads]\n0=WARPH_OUT\n1=WARPH_IN\n\
         [WOW]\nDamage=10\nWarhead=WARPH_OUT\n\
         [WIW]\nDamage=20\nWarhead=WARPH_IN\n\
         [WARPH_OUT]\nCellSpread=1\nAttachEffect.AttachTypes=DYE_OUT\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WARPH_IN]\nCellSpread=1\nAttachEffect.AttachTypes=DYE_IN\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [AttachEffectTypes]\n0=DYE_OUT\n1=DYE_IN\n\
         [DYE_OUT]\nDuration=100\n[DYE_IN]\nDuration=100\n",
    );
    let mut sim = relocating_chrono_unit((6, 5));
    flatten_warp_ground(&mut sim);
    let health_before = sim
        .substrate
        .entities
        .get_with_core(1)
        .unwrap()
        .1
        .health()
        .current();

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let (entity, core) = sim.substrate.entities.get_with_core(1).unwrap();
    assert_eq!(core.health().current(), health_before, "self damage is off");
    assert_eq!(
        entity.phobos_attach_effects().instances().len(),
        2,
        "both warp weapons' AttachEffects must reach the teleporter itself"
    );
}

/// Beyond `ChronoRangeMinimum`, WarpIn uses `WarpInWeapon`, and with
/// `UseDistanceAsDamage=no` its configured damage is not replaced by distance.
#[test]
fn phobos_multi_weapon_warp_in_keeps_damage_without_use_distance_as_damage() {
    let rules = rules_with_extras(
        true,
        // Five cells are 1280 leptons, above the 1000-lepton threshold.
        "Phobos=yes\nChronoRangeMinimum=1000\n",
        "WarpOutWeapon=WOW\nWarpInWeapon=WIW\nWarpInMinRangeWeapon=WMR\n\
         WarpInWeapon.UseDistanceAsDamage=no\n",
        "[WeaponTypes]\n0=WOW\n1=WIW\n2=WMR\n\n\
         [Warheads]\n0=WARPH\n\n\
         [WOW]\nDamage=10\nWarhead=WARPH\n\
         [WIW]\nDamage=20\nWarhead=WARPH\n\
         [WMR]\nDamage=50\nWarhead=WARPH\n\
         [WARPH]\nCellSpread=0\nAllowDamageOnSelf=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut sim = relocating_chrono_unit((8, 9));
    flatten_warp_ground(&mut sim);

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    // 5 cells crossed, above ChronoRangeMinimum=1000: WarpOut 10 + WarpIn 20.
    let health = sim
        .substrate
        .entities
        .get_with_core(1)
        .unwrap()
        .1
        .health()
        .current();
    assert_eq!(
        health, 70,
        "UseDistanceAsDamage=no keeps WarpInWeapon Damage"
    );
}
