//! Weapon fire and wave tests: sonic, psychedelic and Ares laser waves (constructor,
//! tracking, damage, tail order and bridge-plane selection) and a guard-infantry
//! acquire, return-fire and duel scenario.

use super::*;
use crate::sim::native_identity::native_identity_cursor;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::clear_lifecycle_test_events_for_test;
use crate::sim::world::sim_combat_commit::prepare_fired_wave;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::techno_ai::wave_update_context;

fn sonic_wave_test_rules(range: u8) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=DLPH\n1=TARGET\n\n\
         [DLPH]\nStrength=200\nArmor=light\nSpeed=8\nPrimary=SonicZap\nElitePrimary=SonicZapE\n\n\
         [TARGET]\nStrength=100\nArmor=wood\n\n\
         [SonicZap]\nDamage=4\nAmbientDamage=10\nROF=20\nRange={range}\nProjectile=Sonic\nSpeed=100\nWarhead=SonicWH\nIsSonic=yes\n\n\
         [SonicZapE]\nDamage=8\nAmbientDamage=15\nROF=20\nRange={range}\nProjectile=Sonic\nSpeed=100\nWarhead=SonicWH\nIsSonic=yes\n\n\
         [Sonic]\nLevel=yes\n\n\
         [SonicWH]\nWood=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    )))
    .expect("Sonic Wave fixture")
}

fn sonic_tail_order_test_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=DLPH\n1=LATER\n2=TARGET\n\n\
         [DLPH]\nStrength=200\nArmor=light\nSpeed=8\nSight=8\nPrimary=SonicZap\n\n\
         [LATER]\nStrength=200\nArmor=light\nSpeed=8\nSight=8\nPrimary=LaterGun\n\n\
         [TARGET]\nStrength=100\nArmor=none\nSpeed=1\n\n\
         [SonicZap]\nDamage=4\nAmbientDamage=10\nROF=20\nRange=6\nProjectile=Sonic\nSpeed=100\nWarhead=SonicWH\nIsSonic=yes\n\n\
         [LaterGun]\nDamage=7\nROF=20\nRange=6\nWarhead=LaterWH\n\n\
         [Sonic]\nLevel=yes\n\n\
         [SonicWH]\nWood=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n\n\
         [LaterWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    ))
    .expect("Sonic Logic-tail ordering fixture")
}

fn admit_test_wave(sim: &mut Simulation, rules: &RuleSet, event: &SimFireEvent) {
    let wave = prepare_fired_wave(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        rules,
        event,
        0,
        0,
    )
    .expect("wave prepared");
    sim.admit_fired_wave(event.attacker_id, wave, rules);
}

fn sonic_fire_event(
    sim: &mut Simulation,
    rules: &RuleSet,
    attacker_id: u64,
    target_id: u64,
) -> SimFireEvent {
    let attack_target = sim
        .substrate
        .entities
        .attack_target_mut_for_test(attacker_id)
        .unwrap();
    // These fixtures supply a successful FireAt caller, whose TarCom is
    // already admitted. Preserve the explicit Cell-target fixture.
    if attack_target.target().is_none() {
        attack_target.set_for_test(Some(TargetKind::Entity(target_id)));
    }
    let (slot, entity) = sim.substrate.entities.get_in_hot_slot(attacker_id).unwrap();
    let hot = sim.substrate.entities.hot_at(slot);
    let object = sim.interner.object_type(entity.type_ref(), rules).unwrap();
    let fire_coord = crate::sim::combat::fire_coord::fire_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        rules,
        &crate::sim::combat::fire_coord::FireSource::of_entity(
            entity,
            hot.body_facing(),
            hot.attack_target().target(),
        ),
        object,
        0,
        0,
        crate::rules::flh::Flh::default(),
    )
    .coord;
    SimFireEvent {
        attacker_id,
        weapon_slot: crate::sim::combat::combat_weapon::WeaponSlot::Primary,
        weapon_id: sim.interner.intern("SonicZap"),
        weapon_index: 0,
        facing: 0,
        origin_snapshot: FireOriginSnapshot { facing: 0 },
        target: crate::sim::combat::TargetKind::Entity(target_id),
        report_sound_id: None,
        fire_coord,
        fire_offset_y: 0,
        muzzle_anim: None,
        occupied_building: false,
        firer_category: EntityCategory::Unit,
    }
}

#[test]
fn sonic_constructor_dead_pointer_link_lives_until_deferred_delete_at_239() {
    let rules = sonic_wave_test_rules(6);
    let mut sim = Simulation::new();
    let firer_id = sim.substrate.allocate_stable_id();
    let target_id = sim.substrate.allocate_stable_id();
    let owner = sim.interner.intern("Americans");
    let firer_type = sim.interner.intern("DLPH");
    let target_type = sim.interner.intern("TARGET");
    let mut firer = GameEntity::test_default(firer_id, "DLPH", "Americans", 0, 0);
    firer.set_owner_for_test(owner);
    firer.set_type_ref_for_test(firer_type);
    firer.position.set_sub_x_for_test(SimFixed::from_num(0));
    firer.position.set_sub_y_for_test(SimFixed::from_num(0));
    let mut target = GameEntity::test_default(target_id, "TARGET", "Russians", 0, 0);
    target.set_type_ref_for_test(target_type);
    target.position.set_sub_x_for_test(SimFixed::from_num(239));
    target.position.set_sub_y_for_test(SimFixed::from_num(0));
    sim.substrate.entities.insert(firer);
    sim.substrate.entities.insert(target);
    let event = sonic_fire_event(&mut sim, &rules, firer_id, target_id);

    let cursor = native_identity_cursor(sim.native_unique_ids.as_ref());
    admit_test_wave(&mut sim, &rules, &event);
    assert_eq!(
        native_identity_cursor(sim.native_unique_ids.as_ref()),
        cursor,
        "short ctor abort precedes CreateID"
    );

    let wave_id = sim
        .active_wave_links
        .wave_of(firer_id)
        .expect("dead pointer stored");
    assert!(sim.waves.get(wave_id).is_some());
    assert!(!sim.waves.get(wave_id).unwrap().in_logic_vector());
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![wave_id]);

    sim.process_pending_delete();
    assert!(sim.active_wave_links.wave_of(firer_id).is_none());
    assert!(sim.waves.get(wave_id).is_none());
}

#[test]
fn target_coord_offset_moves_initial_wave_endpoint_but_not_tracking() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    let mut sim = Simulation::new();
    let dolphin = sim
        .spawn_object("DLPH", "Americans", 2, 2, 0, &rules)
        .unwrap();
    let yard = sim
        .spawn_object("GAYARD", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let centre = crate::sim::movement::ground_pose::object_get_coords(
        sim.substrate.entities.get(yard).unwrap(),
        sim.substrate.entities.on_bridge(yard),
        None,
    );
    let event = sonic_fire_event(&mut sim, &rules, dolphin, yard);
    let wave = prepare_fired_wave(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        &event,
        0,
        0,
    )
    .unwrap();
    // Ares CreateWave passes the launch source first instead.
    if !rules.ares() {
        assert_eq!(
            wave.source(),
            crate::sim::projectile::ProjectileCoord::new(centre.x + 300, centre.y + 200, centre.z,)
        );
    }
    admit_test_wave(&mut sim, &rules, &event);
    let id = sim.active_wave_links.wave_of(dolphin).unwrap();
    assert_eq!(
        wave_update_context(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.capture_managers,
            &sim.bombs,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            sim.waves.get(id).unwrap(),
            &rules
        )
        .target_position,
        Some(crate::sim::projectile::ProjectileCoord::new(
            centre.x, centre.y, centre.z
        ))
    );
}

/// Ares TechnoClass_Fire_OtherWaves (Ares.dll 10056E60, hook 0x6FF5F5) and
/// WaveClass_Update (100571A0, hook 0x760F50): a `Wave.IsLaser` or
/// `Wave.IsBigLaser` shot creates a TS laser wave of type 1 or 2, whose
/// AmbientDamage strikes the cells under the beam on each of its 22 updates
/// (nLaserIntensity 160, less 6 each, leaves below 32), and then it leaves.
#[test]
#[ignore = "slow; CI runs it"]
fn ares_laser_wave_damages_its_cells_on_each_update_until_it_fades() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (key, wave_type) in [("Wave.IsLaser", 1), ("Wave.IsBigLaser", 2)] {
        let Some(patched) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
            &IniFile::from_str(&format!(
                "[MTNK]\nPrimary=LaserWave\n\
                     [LaserWave]\nDamage=0\nAmbientDamage=3\nROF=200\nRange=6\n\
                     Projectile=InvisibleLow\nSpeed=100\nWarhead=RailShot2\n{key}=yes\n",
            )),
        ) else {
            return;
        };
        let rules = &patched.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x1A5E_0001);
        sim.fog = crate::sim::vision::FogState::new(32, 32);
        let owner = sim.interner.intern("Americans");
        sim.session.set_current_house_for_test(Some(owner));
        intern_rule_type_ids(&mut sim.interner, rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
        let source = sim
            .spawn_object("MTNK", "Americans", 16, 16, 64, rules)
            .unwrap();
        let target = sim
            .spawn_object("SMCV", "Russians", 20, 16, 192, rules)
            .unwrap();
        let on_line = sim
            .spawn_object("SMCV", "Russians", 18, 16, 192, rules)
            .unwrap();
        sim.fog.mark_visible_for_owner(owner, 20, 16);
        assert!(sim.apply_command(
            "Americans",
            &Command::Attack {
                attacker_id: source,
                target_id: target
            },
            Some(rules),
        ));
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        let health = |sim: &Simulation| {
            sim.substrate
                .entities
                .health(on_line)
                .unwrap()
                .current()
        };
        let mut wave_id = None;
        let mut damaged_updates = 0;
        for _ in 0..96 {
            let before = health(&sim);
            sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
            if health(&sim) != before {
                assert_eq!(before - health(&sim), 3, "{key}: one AmbientDamage");
                damaged_updates += 1;
            }
            if let Some(id) = sim.active_wave_links.wave_of(source) {
                assert_eq!(*wave_id.get_or_insert(id), id, "{key}: one shot");
                assert_eq!(sim.waves.get(id).unwrap().wave_type(), wave_type, "{key}");
            }
        }
        let id = wave_id.expect("the laser-wave shot creates its wave");
        assert_eq!(damaged_updates, 22, "{key}");
        assert!(sim.waves.get(id).is_none(), "{key}: the faded wave leaves");
    }
}

#[test]
fn sonic_constructor_at_240_registers_then_runs_at_same_pass_tail() {
    let rules = sonic_wave_test_rules(6);
    let mut sim = Simulation::new();
    let firer_id = sim.substrate.allocate_stable_id();
    let target_id = sim.substrate.allocate_stable_id();
    let owner = sim.interner.intern("Americans");
    let firer_type = sim.interner.intern("DLPH");
    let target_type = sim.interner.intern("TARGET");
    let mut firer = GameEntity::test_default(firer_id, "DLPH", "Americans", 0, 0);
    firer.set_owner_for_test(owner);
    firer.set_type_ref_for_test(firer_type);
    firer.position.set_sub_x_for_test(SimFixed::from_num(0));
    firer.position.set_sub_y_for_test(SimFixed::from_num(0));
    let mut target = GameEntity::test_default(target_id, "TARGET", "Russians", 0, 0);
    target.set_type_ref_for_test(target_type);
    target.position.set_sub_x_for_test(SimFixed::from_num(240));
    target.position.set_sub_y_for_test(SimFixed::from_num(0));
    sim.substrate.entities.insert(firer);
    sim.substrate.entities.insert(target);
    let event = sonic_fire_event(&mut sim, &rules, firer_id, target_id);

    let cursor = native_identity_cursor(sim.native_unique_ids.as_ref()).unwrap();
    admit_test_wave(&mut sim, &rules, &event);
    let native = &crate::test_fixture::json("tools/procedural_drawing_oracle/magnetic_wave.json")["birth_rows"]
        [0];
    let delta = (native["id_after"].as_u64().unwrap() as u32)
        .wrapping_sub(native["id_before"].as_u64().unwrap() as u32);
    assert_eq!(
        native_identity_cursor(sim.native_unique_ids.as_ref()),
        Some(cursor.wrapping_add(delta)),
        "admitted Wave spends the original CreateID count through the Scenario owner"
    );

    let wave_id = sim
        .active_wave_links
        .wave_of(firer_id)
        .expect("live owner link");
    let wave = sim.waves.get(wave_id).expect("registered Wave");
    assert!(wave.in_logic_vector());
    assert_eq!(wave.lifetime(), 100, "FireAt only registers the Logic tail");

    sim.visit_combat_tail(
        0,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let wave = sim.waves.get(wave_id).expect("Wave survives first tail AI");
    assert_eq!(wave.lifetime(), 99, "first AI belongs to the firing pass");
    assert_eq!(
        wave.target().z,
        50,
        "type-0 uses the live target-side Sonic Z adjustment"
    );
    assert!(sim.substrate.pending_delete.is_empty());
}

#[test]
fn sonic_cell_target_uses_persistent_dummy_gettargetcoords_on_create_and_refresh() {
    let rules = sonic_wave_test_rules(6);
    let mut sim = Simulation::new();
    let terrain = ResolvedTerrainGrid::from_cells(0, 0, Vec::new());
    terrain.test_set_dummy_cell_level_slope(2, 0);
    let process_dummy = terrain.shared_cell_dummy();
    process_dummy.set_bridge_flags_0x1180(crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL);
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
    assert!(
        process_dummy.same_identity(&effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy
        )),
        "the Wave lookup must retain the map's process-global dummy identity",
    );

    let firer_id = sim.substrate.allocate_stable_id();
    let owner = sim.interner.intern("Americans");
    let firer_type = sim.interner.intern("DLPH");
    let mut firer = GameEntity::test_default(firer_id, "DLPH", "Americans", 0, 0);
    firer.set_owner_for_test(owner);
    firer.set_type_ref_for_test(firer_type);
    firer.position.set_sub_x_for_test(SimFixed::from_num(0));
    firer.position.set_sub_y_for_test(SimFixed::from_num(0));
    sim.substrate.entities.insert(firer);
    sim.substrate
        .entities
        .attack_target_mut_for_test(firer_id)
        .unwrap()
        .set_for_test(Some(TargetKind::Cell(u16::MAX, 7)));

    let mut event = sonic_fire_event(&mut sim, &rules, firer_id, u64::MAX);
    event.target = crate::sim::combat::TargetKind::Cell(u16::MAX, 7);
    admit_test_wave(&mut sim, &rules, &event);

    let wave_id = sim
        .active_wave_links
        .wave_of(firer_id)
        .expect("off-map Cell target produces a live Wave");
    let wave = sim.waves.get(wave_id).expect("registered Wave");
    assert_eq!(
        wave.target(),
        crate::sim::projectile::ProjectileCoord::new(-128, 1_920, 674),
        "CellClass ground 2*104 plus structural +416 and Sonic +50",
    );
    assert_eq!(process_dummy.snapshot().coord, (-1, 7));

    process_dummy.stamp_coord(-9, -9);
    let context = wave_update_context(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.substrate.capture_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        sim.waves.get(wave_id).unwrap(),
        &rules,
    );
    assert_eq!(process_dummy.snapshot().coord, (-1, 7));
    assert_eq!(
        context.target_position,
        Some(crate::sim::projectile::ProjectileCoord::new(
            -128, 1_920, 624,
        )),
        "every live refresh re-enters GetCellClass then GetTargetCoords",
    );
    assert_eq!(process_dummy.snapshot().level, 2);
    assert_eq!(
        process_dummy.snapshot().bridge_flags_0x1180,
        crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL,
        "coordinate restamps preserve the dummy's live non-coordinate fields",
    );

    // Update_Wave puts the owner's GetFLH first (0x00762D15..0x00762D52), so
    // UpdateCells walks out from the firer's corner: the first AI's two
    // samples stay in its cell and look nothing up.
    sim.visit_combat_tail(
        0,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let wave = sim.waves.get(wave_id).expect("Wave survives first live AI");
    assert_eq!(wave.lifetime(), 99);
    assert_eq!(wave.target().z, 674);
    assert!(wave.recorded_cells().is_empty());
    assert_eq!(process_dummy.snapshot().coord, (-1, 7));
    // The second AI's third sample enters (0, 1), off this empty map.
    sim.visit_combat_tail(
        0,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let wave = sim
        .waves
        .get(wave_id)
        .expect("Wave survives second live AI");
    assert_eq!(wave.lifetime(), 98);
    assert_eq!(
        wave.recorded_cells(),
        [crate::sim::wave::WaveRecordedCell {
            identity: crate::sim::wave::WaveCellIdentity::SharedDummy,
        }]
    );
    assert_eq!(
        process_dummy.snapshot().coord,
        (0, 1),
        "UpdateCells keeps the shared identity but leaves the final miss restamp live",
    );
}

// Ares WaveClass_Update damages before the update; see the ares_wave tests.
#[test]
fn sonic_fire_registers_immediately_but_later_techno_fires_before_wave_tail_ai() {
    let rules = sonic_tail_order_test_rules();
    let mut sim = Simulation::with_seed(0x5EED_760F);
    sim.input_delay_ticks = 0;
    let terrain = ResolvedTerrainGrid::from_cells(
        8,
        3,
        (0..3)
            .flat_map(|ry| (0..8).map(move |rx| bridgehead_base_cell(rx, ry)))
            .collect(),
    );
    install_rectangular_test_playfield(&mut sim, terrain.width(), terrain.height());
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
    let dolphin_id = sim
        .spawn_object("DLPH", "Americans", 0, 0, 64, &rules)
        .expect("Dolphin placed first in Logic order");
    let later_id = sim
        .spawn_object("LATER", "Americans", 0, 2, 64, &rules)
        .expect("later shooter placed after Dolphin");
    let sonic_endpoint_id = sim
        .spawn_object("TARGET", "Russians", 6, 0, 0, &rules)
        .expect("Sonic endpoint");
    // Update_Wave walks out from the Dolphin's GetFLH (0x00762D15..0x00762D52);
    // its first AI's samples at 0.05 and 0.10 record only (1, 0).
    let wave_receiver_id = sim
        .spawn_object("TARGET", "Russians", 1, 0, 0, &rules)
        .expect("cell-list Wave receiver");
    let later_target_id = sim
        .spawn_object("TARGET", "Russians", 2, 2, 0, &rules)
        .expect("later shooter's target");
    // These later Units take their Techno AI between the firers and the Wave.
    // Hold their unrelated Guard/scan timers so the RNG equality below
    // isolates the two FireAt transactions and the Wave receiver boundary.
    for id in [sonic_endpoint_id, wave_receiver_id, later_target_id] {
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .write_dispatch_epilogue(0, 1000);
        sim.substrate
            .entities
            .passive_scan_mut_for_test(id)
            .unwrap()
            .timer_mut_for_test()
            .arm(0, 1000);
    }
    assert!(crate::sim::combat::install_entity_attack_target_for_test(
        &mut sim.substrate.entities,
        dolphin_id,
        sonic_endpoint_id
    ));
    assert!(crate::sim::combat::install_entity_attack_target_for_test(
        &mut sim.substrate.entities,
        later_id,
        later_target_id
    ));
    clear_lifecycle_test_events_for_test(&mut sim.lifecycle_test_events);

    let path = PathGrid::test_all_passable(8, 3);
    sim.map.path_grid = Some(std::sync::Arc::new(path));
    let mut runtime = crate::sim::runtime::SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules;
    let output = runtime
        .advance_frame(
            &[],
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    assert!(output.tick.frame_committed);
    let sim = &runtime.simulation;

    assert_eq!(
        sim.substrate
            .entities
            .health(later_target_id)
            .expect("later target survives")
            .current(),
        93,
        "the later pre-existing Techno completed its FireAt effects",
    );
    assert_eq!(
        sim.substrate
            .entities
            .health(wave_receiver_id)
            .expect("Wave receiver survives")
            .current(),
        90,
        "the appended Wave still damages its first recorded cell this frame",
    );
    let wave_id = sim
        .active_wave_links
        .wave_of(dolphin_id)
        .expect("Dolphin retains the live Wave link");
    assert_eq!(
        sim.waves
            .get(wave_id)
            .expect("Wave remains live")
            .lifetime(),
        99,
        "the new Logic tail owns its first AI in the firing pass",
    );

    let events = sim.lifecycle_test_events_for_test();
    let dolphin_boundary = events
        .iter()
        .enumerate()
        .find_map(|(index, event)| match event {
            LifecycleTestEvent::CombatFireEffectsCommitted {
                attacker_id,
                scenario_rng_state,
            } if *attacker_id == dolphin_id => Some((index, *scenario_rng_state)),
            _ => None,
        })
        .expect("Dolphin FireAt boundary traced");
    let later_boundary = events
        .iter()
        .enumerate()
        .find_map(|(index, event)| match event {
            LifecycleTestEvent::CombatFireEffectsCommitted {
                attacker_id,
                scenario_rng_state,
            } if *attacker_id == later_id => Some((index, *scenario_rng_state)),
            _ => None,
        })
        .expect("later FireAt boundary traced");
    let wave_receiver = events
        .iter()
        .enumerate()
        .find_map(|(index, event)| match event {
            LifecycleTestEvent::WaveDamageReceiverSelected {
                wave_id: selected_wave,
                target_id,
                scenario_rng_state,
            } if *selected_wave == wave_id && *target_id == wave_receiver_id => {
                Some((index, *scenario_rng_state))
            }
            _ => None,
        })
        .expect("Wave receiver boundary traced");
    assert!(dolphin_boundary.0 < later_boundary.0);
    assert!(
        later_boundary.0 < wave_receiver.0,
        "later FireAt/effects must finish before the appended Wave receiver walk",
    );
    assert_ne!(
        dolphin_boundary.1, later_boundary.1,
        "the later FireAt consumed its own ROF RNG before the Wave",
    );
    assert_eq!(
        later_boundary.1, wave_receiver.1,
        "the Wave receiver begins from the RNG state left by the later Techno",
    );
}

// Ares WaveClass_Update damages before the update; see the ares_wave tests.
#[test]
fn sonic_cell_fire_wave_damage_selects_level_two_bridge_plane() {
    // Range6 cannot reach this six-cell horizontal separation plus the
    // source deck/target WaterSet-ground difference. Keep the Wave's tested
    // geometry while placing the shot strictly inside the weapon's range.
    let rules = sonic_wave_test_rules(7);
    let mut sim = Simulation::with_seed(0x5EED_6240);
    sim.input_delay_ticks = 0;
    let mut cells = (0..8)
        .map(|rx| bridgehead_base_cell(rx, 0))
        .collect::<Vec<_>>();
    for cell in &mut cells {
        cell.level = 2;
        cell.template_height = 2;
        cell.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
        cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
        cell.ground_walk_blocked = true;
        cell.base_ground_walk_blocked = true;
        cell.base_build_blocked = true;
        cell.base_land_type = cell.land_type;
        cell.has_bridge_deck = true;
        cell.bridge_walkable = true;
        cell.bridge_deck_level = 6;
        cell.bridge_facts.raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    }
    install_rectangular_test_playfield(&mut sim, 8, 1);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        ResolvedTerrainGrid::from_cells(8, 1, cells),
    );
    // Stay inside Range=6 after the native Cell range query includes the
    // 416-lepton height difference; this test covers the Wave receiver plane.
    let dolphin_id = sim
        .spawn_object("DLPH", "Americans", 1, 0, 64, &rules)
        .expect("bridge Dolphin");
    // The Wave walks out from the Dolphin's GetFLH; its first AI records (2, 0).
    let receiver_id = sim
        .spawn_object("TARGET", "Russians", 2, 0, 0, &rules)
        .expect("bridge receiver");
    for id in [dolphin_id, receiver_id] {
        sim.remove_entity_occupancy(id);
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(id)
            .expect("live entity");
        status.set_on_bridge_for_test(true);
        // This fixture relocates spawned ground objects onto the deck. The
        // native Cell-target range query reads the retained Object coordinate,
        // so update it through the same height owner as ground movement.
        entity
            .position
            .set_height(true, 0, sim.map.resolved_terrain.as_ref(), None);
        assert_eq!(entity.position.exact_z_leptons(), Some(624));
        sim.add_entity_occupancy(id);
    }
    assert!(crate::sim::combat::install_cell_attack_target_for_test(
        &mut sim.substrate.entities,
        dolphin_id,
        6,
        0,
        Some(&rules),
        &sim.interner,
    ));
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let target = cells.lookup((6, 0));
    assert_eq!(
        crate::sim::combat::in_range::native_cell_range_coords(target, &cells),
        Some((6 * 256 + 128, 128, 208)),
        "WaterSet Cell range uses its ground coordinate before Wave construction"
    );
    let source = sim.substrate.entities.get(dolphin_id).unwrap();
    let source_z = i64::from(crate::sim::movement::ground_pose::object_world_z_leptons(
        source,
        sim.substrate.entities.on_bridge(dolphin_id),
        Some(terrain),
    ));
    assert_eq!(source_z, 624);
    assert!(crate::sim::combat::in_range::compute_in_range(
        source,
        (128, 128, source_z),
        &crate::sim::combat::TargetKind::Cell(6, 0),
        rules.weapon("SonicZap").unwrap(),
        &rules,
        &sim.interner,
        &sim.substrate.entities,
        &sim.terrain_objects,
        terrain,
        &Default::default(),
    ));

    let path = PathGrid::test_all_passable(8, 1);
    sim.map.path_grid = Some(std::sync::Arc::new(path));
    let mut runtime = crate::sim::runtime::SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules;
    let output = runtime
        .advance_frame(
            &[],
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    assert!(output.tick.frame_committed);
    let wave_id = runtime
        .simulation
        .active_wave_links
        .wave_of(dolphin_id)
        .expect("cell FireAt registered its Wave");
    // The Sonic bullet, Logic-appended just ahead of its Wave, strikes the
    // deck on its first AI in the same tail. Its removal shifts the Wave into
    // the visited slot (`0x0055B608..0x0055B619`), so the Wave's first AI is
    // the next frame's.
    assert_eq!(
        runtime.simulation.waves.get(wave_id).unwrap().lifetime(),
        100
    );
    let output = runtime
        .advance_frame(
            &[],
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    assert!(output.tick.frame_committed);
    let sim = &runtime.simulation;
    let wave = sim.waves.get(wave_id).expect("Wave survives its first AI");
    assert_eq!(wave.lifetime(), 99);
    assert_eq!(
        wave.target().z,
        674,
        "level 2 CellClass target is 2*104 + structural 416 + Sonic 50",
    );
    assert_eq!(
        sim.substrate
            .entities
            .health(receiver_id)
            .expect("bridge receiver survives")
            .current(),
        90,
        "B4 Z 624, the Dolphin's deck GetFLH, meets the level-2 threshold 624 and walks AltObject",
    );
}
