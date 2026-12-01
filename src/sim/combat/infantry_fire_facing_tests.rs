//! Fire-start owner, native prefix witnesses and connected frame regressions.
use super::*;
use crate::sim::movement::FacingClass;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::movement::current_speed_for_test;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::Simulation;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::retain_process_state_for_load;

fn pair() -> EntityStore {
    let mut store = EntityStore::new();
    let mut firer = make_infantry_entity(1, "E1", 5, 5, 125);
    firer.body_facing = FacingClass::new(0x8123, 5);
    store.insert(firer);
    store.insert(make_infantry_entity(2, "E2", 8, 5, 125));
    store
}

fn visit(store: &mut EntityStore, rules: &RuleSet, frame: u32) -> CombatTickResult {
    tick_combat(
        store,
        &mut OccupancyGrid::new(),
        rules,
        &mut test_interner(),
        u64::from(frame),
        67,
        frame,
        &mut SimRng::new(1),
    )
}

#[test]
fn infantry_orders_leave_facing_to_fire_start() {
    let rules = infantry_fire_frame_rules();
    for order in 0..2 {
        let mut store = pair();
        let interner = test_interner();
        match order {
            0 => assert!(install_entity_attack_target_for_test(&mut store, 1, 2)),
            _ => assert!(install_cell_attack_target_for_test(
                &mut store,
                1,
                8,
                5,
                Some(&rules),
                &interner
            )),
        }
        let entity = store.get(1).unwrap();
        assert_eq!(entity.body_facing.current(100), 0x8123, "order {order}");
    }
}

#[test]
fn infantry_fire_start_heading_matches_original_code_vectors() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_fire_start.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 69);
    let rules = infantry_fire_frame_rules();
    let mut compared = 0;
    // Compare the shared heading writer for standing, prone and deployed starts.
    // Secondary-action admission and the supplied native legality results are
    // outside this comparison; the corpus retains them as explicit witnesses.
    for row in rows.iter().filter(|r| {
        r["airstrike_control"].is_null()
            && r["fire_error"] == 0
            && r["pending"] == 0
            && r["has_target"] == true
            && r["weapon_slot"] == 0
            && r["target_kind"] == "object"
    }) {
        let mut store = pair();
        for (id, key) in [(1, "source"), (2, "target")] {
            let pos = &mut store.get_mut(id).unwrap().position;
            let x = row[key][0].as_i64().unwrap() as i32;
            let y = row[key][1].as_i64().unwrap() as i32;
            pos.set_rx_for_test((x / 256) as u16);
            pos.set_ry_for_test((y / 256) as u16);
            pos.set_sub_x_for_test(SimFixed::from_num(x % 256));
            pos.set_sub_y_for_test(SimFixed::from_num(y % 256));
        }
        let firer = store.get_mut(1).unwrap();
        let mut body = FacingClass::new(
            row["initial_previous"].as_u64().unwrap() as u16,
            row["rot"].as_u64().unwrap() as u8,
        );
        if row["initial_duration"] != 0 {
            body.set(
                row["initial_facing"].as_u64().unwrap() as u16,
                row["initial_start"].as_u64().unwrap() as u32,
            );
        }
        firer.body_facing = body;
        firer
            .infantry
            .as_mut()
            .unwrap()
            .set_is_prone_for_test(row["prone"] == 1);
        if row["deployed"] == true {
            firer.mission_leaf.set_infantry_doing_verified(28).unwrap();
        }
        firer
            .attack_target
            .set_for_test(Some(TargetKind::Entity(2)));
        let result = visit(&mut store, &rules, 100);
        let firer = store.get(1).unwrap();
        let expected = row["facing"].as_u64().unwrap() as u16;
        assert_eq!(firer.body_facing.current(100), expected, "{}", row["name"]);
        assert!(firer.mission_leaf.foot_firing_sequence_latch() != 0);
        assert!(result.consequences.fire_events().is_empty());
        compared += 1;
    }
    assert_eq!(compared, 31);
}

#[test]
fn airstrike_primary_fire_keeps_the_existing_secondary_action() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_fire_start.json",
    ))
    .unwrap();
    let rules = infantry_fire_frame_rules();
    let mut compared = 0;
    for row in rows.iter().filter(|row| {
        row["airstrike_link"] == true
            && row["weapon_slot"] == 0
            && matches!(row["current_doing"].as_i64(), Some(40 | 41))
    }) {
        let mut store = pair();
        let firer = store.get_mut(1).unwrap();
        firer.seldom.airstrike.set_test_link(Some(1));
        firer
            .mission_leaf
            .set_infantry_doing_verified(row["current_doing"].as_i64().unwrap() as i32)
            .unwrap();
        firer
            .attack_target
            .set_for_test(Some(TargetKind::Entity(2)));
        set_infantry_stage(&mut store, 1, row["initial_stage"].as_i64().unwrap() as i32);
        let result = visit(&mut store, &rules, 100);
        let firer = store.get(1).unwrap();
        assert_eq!(
            i64::from(firer.mission_leaf.as_infantry().unwrap().doing()),
            row["action"].as_i64().unwrap(),
            "{}",
            row["name"]
        );
        assert_eq!(
            i64::from(firer.native_stage().value()),
            row["stage_after"].as_i64().unwrap(),
            "{}",
            row["name"]
        );
        assert!(
            !row["calls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|call| call == "do_action")
        );
        assert!(result.consequences.fire_events().is_empty());
        compared += 1;
    }
    assert_eq!(compared, 2);
}

#[test]
fn infantry_refused_or_reloading_does_not_snap() {
    let rules = infantry_fire_frame_rules();
    for out_of_range in [false, true] {
        let mut store = pair();
        let attack = TargetKind::Entity(2);
        if out_of_range {
            store.get_mut(2).unwrap().position.set_rx_for_test(50);
        } else {
            store
                .get_mut(1)
                .unwrap()
                .seldom
                .rearm_timer
                .set_for_test(crate::sim::timer::CdTimer::started(100, 20));
        }
        store
            .get_mut(1)
            .unwrap()
            .attack_target
            .set_for_test(Some(attack));
        assert!(
            visit(&mut store, &rules, 100)
                .consequences
                .fire_events()
                .is_empty()
        );
        assert_eq!(store.get(1).unwrap().body_facing.current(100), 0x8123);
    }
}

#[test]
fn infantry_fire_speed_refusal_matches_original_threshold() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_fire_speed.json",
    ))
    .unwrap();
    let rules = infantry_fire_frame_rules();
    let mut compared = 0;
    for row in rows.iter().filter(|row| !row["fixed_bits"].is_null()) {
        let mut store = pair();
        let firer = store.get_mut(1).unwrap();
        firer.foot_speed.set_speed_fraction(SimFixed::from_bits(
            row["fixed_bits"].as_i64().unwrap() as i32,
        ));
        firer
            .attack_target
            .set_for_test(Some(TargetKind::Entity(2)));
        let result = visit(&mut store, &rules, 100);
        let firer = store.get(1).unwrap();
        let refused = row["refused"].as_bool().unwrap();
        assert_eq!(
            firer.mission_leaf.foot_firing_sequence_latch() == 0,
            refused,
            "{}",
            row["name"]
        );
        assert_eq!(
            firer.body_facing.current(100),
            if refused { 0x8123 } else { 0x3FFF },
            "{}",
            row["name"]
        );
        assert!(result.consequences.fire_events().is_empty());
        compared += 1;
    }
    assert_eq!(compared, 8);
}

#[test]
fn infantry_speed_refusal_at_fire_frame_clears_firing_latch() {
    let rules = infantry_fire_frame_rules();
    let mut store = pair();
    store
        .get_mut(1)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    visit(&mut store, &rules, 100);
    let body = store.get(1).unwrap().body_facing;
    set_infantry_stage(&mut store, 1, 2);
    let firer = store.get_mut(1).unwrap();
    assert!(firer.mission_leaf.foot_firing_sequence_latch() != 0);
    // The live Foot speed alone refuses the fire frame: the locomotor is still.
    assert!(crate::sim::movement::motion_query::is_moving(&firer) != Some(true));
    firer.foot_speed.set_speed_fraction(SimFixed::ONE);
    let result = visit(&mut store, &rules, 101);
    let firer = store.get(1).unwrap();
    assert!(result.consequences.fire_events().is_empty());
    assert!(firer.mission_leaf.foot_firing_sequence_latch() == 0);
    assert_eq!(firer.infantry_sprite_pose(), Some((0, 0)));
    assert_eq!(firer.body_facing, body);
}

/// A Rocketeer (`JumpJet=` on the Jumpjet locomotor, the retail
/// `[RocketeerSequence]`) hovering at 500 over (5, 5), firing at a GI three
/// cells off.
fn rocketeer_pair() -> (EntityStore, RuleSet) {
    let art_ini = IniFile::from_str(
        "[ROCK]\nSequence=RocketeerSequence\nFireUp=2\n\
         [RocketeerSequence]\nReady=0,1,1\nGuard=0,1,1\nWalk=8,6,6\nFireUp=164,6,6\n\
         Fly=292,6,6\nHover=292,6,6\nFireFly=370,6,6\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[InfantryTypes]\n0=JJ\n1=E2\n\
         [JJ]\nStrength=125\nArmor=flak\nSpeed=9\nImage=ROCK\nPrimary=M60\nJumpJet=yes\n\
         BalloonHover=yes\nLocomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
         SpeedType=Hover\nMovementZone=Fly\nJumpjetSpeed=30\nJumpjetHeight=500\n\
         [E2]\nStrength=125\nArmor=flak\nSpeed=4\n\
         [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\
         [SA]\nVerses=100%,100%,100%,90%,70%,0%,100%,25%,25%,0%,0%\n",
        ),
        &art_ini,
    )
    .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    let mut store = EntityStore::new();
    let mut firer = make_infantry_entity(1, "JJ", 5, 5, 125);
    firer.body_facing = FacingClass::new(0x4000, 127);
    // Object5F6B90 requires +74 as well as the height for the Hover remap.
    firer.lifecycle.set_cell_marked_for_test(true);
    firer.position.set_exact_z_leptons_for_test(Some(500));
    let mut locomotor = crate::sim::movement::locomotor::LocomotorState::from_object_type(
        rules.object("JJ").unwrap(),
        0,
    );
    let runtime = locomotor.jumpjet_runtime_mut().unwrap();
    *runtime = runtime
        .clone()
        .with_phase_for_test(crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_HOLD)
        .with_moving_for_test(true);
    firer.locomotor = Some(locomotor);
    store.insert(firer);
    store.insert(make_infantry_entity(2, "E2", 8, 5, 125));
    (store, rules)
}

#[test]
fn jumpjet_fire_precedes_airstrike_retained_action() {
    use crate::sim::movement::infantry_action::DO_FIRE_FLY;
    let (mut store, rules) = rocketeer_pair();
    let firer = store.get_mut(1).unwrap();
    firer.seldom.airstrike.set_test_link(Some(1));
    firer.mission_leaf.set_infantry_doing_verified(40).unwrap();
    firer
        .attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    set_infantry_stage(&mut store, 1, 5);
    let result = visit(&mut store, &rules, 100);
    let firer = store.get(1).unwrap();
    assert_eq!(
        firer.mission_leaf.as_infantry().unwrap().doing(),
        DO_FIRE_FLY
    );
    assert_eq!(firer.native_stage().value(), 0);
    assert!(result.consequences.fire_events().is_empty());
}

/// A Rocketeer's FireFly refused at its fire frame (here by I4, the speed
/// gate) takes the idle Do_Action (`0x00520A03..0x00520A51`): Ready, which
/// is Hover in the air, and its Hover sequence, not the walker's Stand.
#[test]
fn a_rocketeer_refused_at_its_fire_frame_hovers() {
    use crate::sim::movement::infantry_action::{DO_FIRE_FLY, DO_HOVER};
    let (mut store, rules) = rocketeer_pair();
    store
        .get_mut(1)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    visit(&mut store, &rules, 100);
    let doing = |store: &EntityStore| {
        store
            .get(1)
            .unwrap()
            .mission_leaf
            .as_infantry()
            .unwrap()
            .doing()
    };
    assert_eq!(doing(&store), DO_FIRE_FLY);
    assert_eq!(store.get(1).unwrap().infantry_sprite_pose(), Some((26, 0)));
    set_infantry_stage(&mut store, 1, 2);
    store
        .get_mut(1)
        .unwrap()
        .foot_speed
        .set_speed_fraction(SimFixed::ONE);
    let result = visit(&mut store, &rules, 101);
    assert!(result.consequences.fire_events().is_empty());
    let firer = store.get(1).unwrap();
    assert!(firer.mission_leaf.foot_firing_sequence_latch() == 0);
    assert_eq!(doing(&store), DO_HOVER);
    assert_eq!(firer.infantry_sprite_pose(), Some((23, 0)));
}

#[test]
fn firing_latch_keeps_start_facing_when_target_moves() {
    let rules = infantry_fire_frame_rules();
    let mut store = pair();
    store
        .get_mut(1)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    visit(&mut store, &rules, 100);
    let facing = store.get(1).unwrap().body_facing;
    store.get_mut(2).unwrap().position.set_rx_for_test(2);
    set_infantry_stage(&mut store, 1, 2);
    let result = visit(&mut store, &rules, 101);
    assert_eq!(result.consequences.fire_events().len(), 1);
    assert_eq!(store.get(1).unwrap().body_facing, facing);
    assert_eq!(
        result.consequences.fire_events()[0].facing,
        (facing.current(101) >> 8) as u8
    );
    assert_eq!(store.get(2).unwrap().health.current(), 100);
}

fn production_rules(fire_up: u32) -> RuleSet {
    // The receiver-only fixture has the default Sight=1. Give this full-frame
    // scenario the retail GI sight/locomotor inputs so its target three cells
    // away is visible through the ordinary fog update and firing gates.
    let rules_ini = &IniFile::from_str(
        "[InfantryTypes]\n0=E1\n1=E2\n[BuildingTypes]\n0=TARGET\n\
         [E1]\nStrength=125\nArmor=flak\nSpeed=4\nSight=5\nImage=GI\nPrimary=M60\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Infantry\n\
         [E2]\nStrength=125\nArmor=flak\nSpeed=4\nSight=5\n\
         [TARGET]\nStrength=125\nArmor=flak\nFoundation=2x3\n\
         [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\
         [SA]\nVerses=100%,100%,100%,90%,70%,0%,100%,25%,25%,0%,0%\n",
    );
    let art_ini = IniFile::from_str(&format!(
        "[GI]\nFireUp={fire_up}\nPrimaryFireFLH=80,20,40\nSequence=GISequence\n\
         [GISequence]\nReady=0,1,1\nGuard=0,1,1\nFireUp=8,6,6\n",
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    rules
}

fn production_pair(rules: &RuleSet) -> (Simulation, u64, u64) {
    let mut sim = Simulation::new();
    sim.install_resolved_terrain_for_new_map(flat_level_zero_terrain(16, 16));
    // This full-frame receiver can take damage before its own Infantry fear
    // turn. Supply both live House owners instead of a null-house fixture.
    for name in ["Americans", "Russians"] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
    }
    let firer = sim.spawn_object("E1", "Americans", 5, 5, 0, rules).unwrap();
    let target = sim.spawn_object("E2", "Russians", 8, 5, 0, rules).unwrap();
    assert!(install_entity_attack_target_for_test(
        &mut sim.substrate.entities,
        firer,
        target
    ));
    (sim, firer, target)
}

fn restore_production_pair(sim: &Simulation, rules: &RuleSet) -> Simulation {
    let bytes = GameSnapshot::save(sim, 0, 0, "fire_facing", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(sim),
    );
    restored.restore_after_snapshot_load().unwrap();
    // Terrain is rebuilt from map inputs by the load workflow, not serialized
    // with the entities. Damage must see the same subcell/ground context.
    restored.rebuild_caches_after_load(
        flat_level_zero_terrain(16, 16),
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        rules,
    );
    // Complete original LoadContent's hierarchy publication after terrain
    // and saved Cell state are bound; a decoded base is not a live graph.
    if sim.map.zone_grid.is_some() {
        assert!(
            restored
                .map
                .zone_grid
                .as_ref()
                .unwrap()
                .is_native_load_pending()
        );
        assert!(restored.rebuild_dynamic_navigation(rules));
        assert!(
            !restored
                .map
                .zone_grid
                .as_ref()
                .unwrap()
                .is_native_load_pending()
        );
    }
    restored
}

#[test]
fn production_zero_delay_shot_and_restore_use_new_heading() {
    let rules = production_rules(0);
    let (mut sim, firer, target) = production_pair(&rules);
    let source = &sim.substrate.entities.get(firer).unwrap().position;
    let source_x = i32::from(source.rx()) * 256 + source.sub_x().to_num::<i32>();
    let source_y = i32::from(source.ry()) * 256 + source.sub_y().to_num::<i32>();
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    let entity = sim.substrate.entities.get(firer).unwrap();
    assert!(sim.fog.is_cell_visible(entity.owner(), 8, 5));
    let facing = entity.body_facing.current(sim.session.binary_frame());
    assert_eq!(facing, 0x3FFF, "native eastward direction");
    let event = sim
        .fire_events
        .iter()
        .find(|event| event.attacker_id == firer)
        .expect("production shot");
    assert_eq!(event.facing, 63);
    assert_eq!(event.origin_snapshot.facing, 63);
    let delta = crate::util::flh_transform::native_flh_world_delta(
        80,
        20,
        40,
        0,
        crate::util::flh_transform::FlhFacings {
            aim: facing,
            body: facing,
            matrix: facing,
        },
        0,
        crate::util::flh_transform::FlhBasis::Locomotor(None),
    )
    .expect("bounded FLH");
    assert_eq!(event.fire_coord.x, source_x + delta.0);
    assert_eq!(event.fire_coord.y, source_y + delta.1);
    assert_eq!(
        sim.substrate.entities.get(target).unwrap().health.current(),
        100
    );

    // Body FacingClass is already serialized/hashed; no second stored heading.
    let mut restored = restore_production_pair(&sim, &rules);
    // Native Scenario load reseeds its RNG; compare against that load state.
    *sim.scenario_rng = SimRng::new(0);
    assert_eq!(sim.state_hash(), restored.state_hash());
    for _ in 0..4 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        restored.advance_tick(&[], Some(&rules), None, None, 67);
        assert_eq!(sim.state_hash(), restored.state_hash());
    }
}

#[test]
fn cell_and_building_fire_headings_match_original_coordinate_getters() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_fire_start.json",
    ))
    .unwrap();
    let rules = production_rules(2);
    let mut compared = 0;
    for row in rows.iter().filter(|row| row["target_kind"] != "object") {
        let mut store = EntityStore::new();
        let mut firer = make_infantry_entity(1, "E1", 5, 5, 125);
        firer.position.set_sub_x_for_test(SimFixed::from_num(
            row["source"][0].as_i64().unwrap() as i32 % 256,
        ));
        firer.position.set_sub_y_for_test(SimFixed::from_num(
            row["source"][1].as_i64().unwrap() as i32 % 256,
        ));
        firer
            .attack_target
            .set_for_test(Some(if row["target_kind"] == "cell" {
                TargetKind::Cell(8, 5)
            } else {
                let mut target = make_structure_entity(2, "TARGET", 8, 5, 125, 125);
                // Construction stamps the type's `Foundation=2x3`.
                target
                    .seldom
                    .type_facts
                    .set_foundation_for_test("2x3".to_string().into());
                store.insert(target);
                TargetKind::Entity(2)
            }));
        store.insert(firer);
        let result = visit(&mut store, &rules, 100);
        assert!(result.consequences.fire_events().is_empty());
        assert_eq!(
            u64::from(store.get(1).unwrap().body_facing.current(100)),
            row["facing"].as_u64().unwrap(),
            "{}",
            row["name"]
        );
        compared += 1;
    }
    assert_eq!(compared, 2);
}

#[test]
fn production_firing_latch_restores_heading_and_reaches_emission() {
    let rules = production_rules(2);
    let (mut sim, firer, target) = production_pair(&rules);
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    let entity = sim.substrate.entities.get(firer).unwrap();
    assert!(entity.mission_leaf.foot_firing_sequence_latch() != 0);
    let body = entity.body_facing;
    assert!(sim.fire_events.is_empty());
    let mut restored = restore_production_pair(&sim, &rules);
    *sim.scenario_rng = SimRng::new(0); // Native Scenario load reseed.
    assert_eq!(sim.state_hash(), restored.state_hash());
    for _ in 0..24 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        restored.advance_tick(&[], Some(&rules), None, None, 67);
        assert_eq!(sim.state_hash(), restored.state_hash());
        assert_eq!(
            restored.substrate.entities.get(firer).unwrap().body_facing,
            body
        );
        if restored
            .fire_events
            .iter()
            .any(|event| event.attacker_id == firer)
        {
            assert_eq!(
                restored
                    .substrate
                    .entities
                    .get(target)
                    .unwrap()
                    .health
                    .current(),
                100
            );
            return;
        }
    }
    panic!("restored production fire sequence did not emit");
}

#[test]
fn production_attack_during_paid_walk_step_waits_before_turning_and_firing() {
    production_attack_during_paid_walk_step_case(false);
}

#[test]
fn live_speed_crate_survives_walk_attack_and_production_save_restore() {
    production_attack_during_paid_walk_step_case(true);
}

fn production_attack_during_paid_walk_step_case(boosted: bool) {
    use crate::sim::command::Command;

    let rules = production_rules(0);
    let (mut sim, firer, target) = production_pair(&rules);
    // The full hierarchy must see the same bound map inputs as native load.
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let command = |sim: &mut Simulation, command: Command| {
        assert!(
            (sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                "Americans",
                &command,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            ))
            .is_ok()
        );
    };
    let frame = |sim: &mut Simulation| {
        let grid = path_grid_snapshot(&sim.map.path_grid);
        sim.advance_tick(&[], Some(&rules), grid.as_deref(), None, 67);
    };
    // Walk south, then attack the enemy east of us. The turn is observable.
    command(
        &mut sim,
        Command::Move {
            entity_id: firer,
            target_rx: 5,
            target_ry: 10,
        },
    );
    for _ in 0..50 {
        frame(&mut sim);
        if sim
            .substrate
            .entities
            .get(firer)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .step_head()
            .is_some()
        {
            break;
        }
    }
    let entity = sim.substrate.entities.get(firer).unwrap();
    let head = entity
        .locomotor
        .as_ref()
        .unwrap()
        .step_head()
        .expect("accepted Walk step");
    let body = entity.body_facing;
    assert_eq!(entity.foot_speed.applied_fraction(), SimFixed::ONE);
    if boosted {
        assert!(
            sim.substrate
                .entities
                .get_mut(firer)
                .unwrap()
                .foot_speed
                .accept_speed_crate(crate::util::native_x87::NativeF64Bits::from_bits(
                    1.2_f64.to_bits()
                ))
        );
    }
    command(
        &mut sim,
        Command::Attack {
            attacker_id: firer,
            target_id: target,
        },
    );
    let entity = sim.substrate.entities.get(firer).unwrap();
    assert_eq!(entity.locomotor.as_ref().unwrap().step_head(), Some(head));
    assert_eq!(
        entity.body_facing, body,
        "order keeps the paid-step heading"
    );
    assert_eq!(entity.foot_speed.applied_fraction(), SimFixed::ONE);
    assert!(rules.object("E1").unwrap().move_sound.is_empty());
    assert!(!entity.move_sound.is_active());
    assert_eq!(entity.move_sound.countdown(), 3);
    let mut resumed = restore_production_pair(&sim, &rules);
    *sim.scenario_rng = SimRng::new(0); // Native Scenario load reseeds this stream.
    let loaded_sound = resumed.substrate.entities.get(firer).unwrap().move_sound;
    assert!(!loaded_sound.is_active());
    assert_eq!(loaded_sound.countdown(), 0);
    // Foot4DAA87 refreshes +540 even with an empty MoveSound vector;
    // FootLoad4DB60D..4DB624 clears that inactive countdown. Match only this
    // native load transition in the live control, preserving the paid Walk,
    // crate multiplier, facing and firing state for full-hash continuation.
    sim.substrate.restore_move_sound_state_after_load(firer);
    assert_eq!(sim.state_hash(), resumed.state_hash());
    let mut refused_frames = 0;
    for _ in 0..100 {
        let position = &sim.substrate.entities.get(firer).unwrap().position;
        let current = crate::sim::movement::ground_pose::position_world_xy(position);
        let step_heading = crate::util::direction_tables::facing16_from_delta(
            head.x - current[0],
            head.y - current[1],
        );
        frame(&mut sim);
        frame(&mut resumed);
        assert_eq!(
            sim.state_hash(),
            resumed.state_hash(),
            "paid Walk save/restore continuation"
        );
        let entity = sim.substrate.entities.get(firer).unwrap();
        let fired = sim
            .fire_events
            .iter()
            .any(|event| event.attacker_id == firer);
        if entity.foot_speed.applied_fraction() > SimFixed::ONE / SimFixed::from_num(10) {
            if boosted {
                assert_eq!(
                    current_speed_for_test(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.houses,
                        firer,
                        &rules
                    ),
                    11,
                    "live native crate speed"
                );
            }
            assert!(!fired, "a retained paid step cannot fire");
            assert_eq!(
                entity.body_facing.current(sim.session.binary_frame()),
                step_heading,
                "movement may correct toward its head; fire must not turn toward the enemy"
            );
            assert!(entity.mission_leaf.foot_firing_sequence_latch() == 0);
            refused_frames += 1;
        } else if fired {
            assert!(
                refused_frames > 0,
                "exercise a frame with the step still live"
            );
            assert!(entity.locomotor.as_ref().unwrap().step_head().is_none());
            assert_ne!(
                entity.body_facing, body,
                "face target at accepted fire start"
            );
            assert_eq!(
                sim.substrate.entities.get(target).unwrap().health.current(),
                100
            );
            return;
        }
    }
    panic!("paid-step completion never reached a production shot");
}
