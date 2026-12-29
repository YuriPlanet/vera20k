use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::world::rng_state;
use serde_json::Value;

#[test]
fn cheer_matches_original_admission_and_shared_do_action_clock() {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};
    use crate::sim::world::FrameEffects;

    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_cheer.json",
    ))
    .unwrap();
    for row in corpus.as_array().unwrap() {
        let input = &row["input"];
        let count = input["counts"]
            .as_array()
            .and_then(|counts| counts.first())
            .map_or(6, |record| record[1].as_i64().unwrap());
        let art = IniFile::from_str(&format!(
            "[ENGINEER]\nSequence=CheerSequence\n[CheerSequence]\n\
             Ready=100,6,6\nIdle1=100,6,6\nIdle2=100,6,6\n\
             Die1=100,6,6\nCheer=100,{count},6\n"
        ));
        let (mut sim, rules, _) =
            crate::sim::world::entry_test_fixture::fixture_with_rules_and_fixed_art("", &art);
        // The original control supplies Type+E3C's signed action bank through
        // the same fixed-ART read as the loader.
        assert_eq!(
            i64::from(
                rules
                    .animation_sequence("ENGINEER")
                    .unwrap()
                    .infantry_action(32)
                    .unwrap()
                    .frames_per_facing,
            ),
            count,
            "{input}: supplied native Cheer count"
        );
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, false, 0, 10,
            ));
        sim.session.set_binary_frame_for_test(100);
        // infantry_deploy_action leaves GameOptions+A8EB60 at the loaded
        // image's zero prior; Cheer normalizes its action-table delay there.
        sim.session.game_options_mut_for_test().game_speed = 0;
        let id = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                10,
                10,
                0,
                0,
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(input["alive"].as_i64().unwrap_or(1) != 0);
        status
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(input["limbo"].as_i64().unwrap_or(0) != 0);
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(100);
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_raw(input["mission"].as_i64().unwrap() as i32),
                queued: MissionId::from_raw(input["queued"].as_i64().unwrap_or(-1) as i32),
                suspended: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        let (actor, stage) = sim.substrate.entities.get_mut_with_stage(id).unwrap();
        actor
            .mission_leaf
            .set_infantry_doing_verified(input["doing"].as_i64().unwrap() as i32)
            .unwrap();
        *stage = crate::sim::stage::StageClass::from_native_fixture(
            7,
            0,
            crate::sim::timer::CdTimer::from_raw(17, 91),
            92,
            1,
        );
        let before_rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        infantry_cheer(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            &sim.trigger_runtime,
            id,
            input["bypass_admission"].as_bool().unwrap_or(false),
            &rules,
        );
        let stage = sim.substrate.entities.stage(id).unwrap();
        let after = &row["after"];
        assert_eq!(
            doing(&sim, id),
            after["doing"].as_i64().unwrap() as i32,
            "{input}"
        );
        assert_eq!(
            stage.value(),
            after["frame"].as_i64().unwrap() as i32,
            "{input}"
        );
        assert_eq!(
            [
                stage.timer().start_frame(),
                stage.timer().duration(),
                stage.rate()
            ],
            [
                // The native packet omits +104 and projects +100/+108/+10C/+110:
                // start, duration, rate, increment (not contiguous timer memory).
                after["stage"][0].as_i64().unwrap() as i32,
                after["stage"][1].as_i64().unwrap() as i32,
                after["stage"][2].as_i64().unwrap() as i32,
            ],
            "{input}: shared native clock"
        );
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            before_rng,
            "{input}: no random first-frame request"
        );
        assert_eq!(row["rng_before"], row["rng_after"], "{input}: original RNG");
    }
}

#[test]
fn do_action_refuses_unchanged_and_uninterruptible_actions() {
    // Oracle astar_null rows: Doing 0 with request 0 leaves frame/timer alone.
    assert!(!do_action_admits(0, 0, false));
    assert!(do_action_admits(-1, 0, false));
    // Walk (3) is interruptible in the 0x7EAF7C table; Die1 (11) is not.
    assert!(do_action_admits(3, 0, false));
    assert!(!do_action_admits(11, 0, false));
    assert!(do_action_admits(11, 0, true));
    assert!(!do_action_admits(11, 11, true));
}

/// The retail `[RocketeerSequence]` (artmd.ini) with the Hover record's
/// value as given; `WALKJET` flies the Jumpjet locomotor without `JumpJet=`.
fn rocketeer_rules(hover: &str) -> RuleSet {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=JUMPJET\n1=WALKJET\n\
         [JUMPJET]\nStrength=125\nJumpJet=yes\nBalloonHover=yes\nCrashable=yes\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\nSpeedType=Hover\n\
         MovementZone=Fly\nJumpjetSpeed=30\nJumpjetClimb=20\nJumpjetCrash=25\n\
         JumpjetHeight=500\nJumpjetNoWobbles=yes\n\
         [WALKJET]\nStrength=125\nImage=JUMPJET\nBalloonHover=yes\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\nSpeedType=Hover\n\
         MovementZone=Fly\nJumpjetSpeed=30\nJumpjetHeight=500\n",
    );
    let art = IniFile::from_str(&format!(
        "[JUMPJET]\nSequence=RocketeerSequence\n\
         [RocketeerSequence]\nReady=0,1,1\nGuard=0,1,1\nProne=86,1,6\nWalk=8,6,6\n\
         FireUp=164,6,6\nDown=260,2,2\nCrawl=86,6,6\nUp=276,2,2\nFireProne=212,6,6\n\
         Idle1=56,15,0,S\nIdle2=71,15,0,E\nDie1=134,15,0\nDie2=149,15,0\nDie3=0,0,0\n\
         Die4=0,0,0\nDie5=0,0,0\nFly=292,6,6\nHover={hover}\nFireFly=370,6,6\n\
         Tumble=340,15,0\nAirDeathStart=340,8,0\nAirDeathFalling=348,1,0\n\
         AirDeathFinish=349,6,0\nParadrop=418,1,0\nCheer=419,8,0,E\nPanic=8,6,6\n"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

/// A Rocketeer in the state one corpus row declares: flown by the Jumpjet
/// locomotor in `owner.phase` with its moving byte, at the row's height, with
/// its Doing, speed fraction, firing latch and Health.
fn rocketeer(input: &Value) -> (Simulation, RuleSet, u64) {
    let hover_start = input["hover_start"].as_i64().unwrap_or(292);
    let rules = rocketeer_rules(&format!("{hover_start},6,6"));
    let mut sim = Simulation::with_seed(0);
    // Original Actions/States supplies A8ED84=1000.
    sim.session.set_binary_frame_for_test(1000);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    sim.session.game_options_mut_for_test().game_speed =
        input["game_speed"].as_i64().unwrap_or(1) as i32;
    let type_id = if input["jumpjet"].as_bool().unwrap_or(true) {
        "JUMPJET"
    } else {
        "WALKJET"
    };
    let id = sim
        .construct_object_limbo_at_height(
            type_id,
            "Americans",
            10,
            10,
            64,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("rocketeer");
    let height = input["height"].as_i64().unwrap_or(500) as i32;
    let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    // jumpjet_infantry_actions.Actions supplies OWNER+74=1; Do_Action's
    // Object5F6B90 height predicate requires this independently of XYZ.
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    status.set_on_bridge_for_test(input["on_bridge"].as_bool().unwrap_or(false));
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(input["health"].as_i64().unwrap_or(125) as _);
    let (entity, stage) = sim.substrate.entities.get_mut_with_stage(id).unwrap();
    entity.position.set_exact_z_leptons_for_test(Some(height));
    entity
        .mission_leaf
        .set_infantry_doing_verified(input["doing"].as_i64().unwrap_or(-1) as i32)
        .unwrap();
    entity
        .foot_speed
        .set_speed_fraction_native_bits(input["fraction"].as_f64().unwrap_or(0.0).to_bits());
    entity
        .mission_leaf
        .set_foot_firing_sequence(u8::from(input["firing"].as_bool().unwrap_or(false)));
    if entity.locomotor.is_none() {
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::from_object_type(
                rules.object(type_id).unwrap(),
                0,
            ),
        );
    }
    // The supplied signed +0xF8 and native clock belong to the Stage owner.
    *stage = crate::sim::stage::StageClass::from_native_fixture(
        input["stage"].as_i64().unwrap_or(0) as i32,
        0,
        crate::sim::timer::CdTimer::from_raw(17, 91),
        92,
        1,
    );
    let locomotor = entity.locomotor.as_mut().expect("Jumpjet locomotor");
    let runtime = locomotor.jumpjet_runtime_mut().expect("Jumpjet runtime");
    *runtime = runtime
        .clone()
        .with_phase_for_test(input["owner"]["phase"].as_i64().unwrap_or(2) as i32)
        .with_moving_for_test(input["owner"]["moving"].as_bool().unwrap_or(true));
    (sim, rules, id)
}

/// Compare the retained native dwords, including a refused action's clock.
fn assert_stage(sim: &Simulation, id: u64, output: &Value, name: &str) {
    let stage = sim.substrate.entities.stage(id).unwrap();
    let expected: Vec<i32> = output["timer"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(
        stage.value(),
        output["stage"].as_i64().unwrap() as i32,
        "{name}: stage"
    );
    assert_eq!(
        [
            stage.timer().start_frame(),
            stage.timer().duration(),
            stage.rate()
        ],
        expected.as_slice(),
        "{name}: retained stage timer and rate"
    );
}

fn doing(sim: &Simulation, id: u64) -> i32 {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .mission_leaf
        .as_infantry()
        .unwrap()
        .doing()
}

/// Parity with `tools/spatial_oracle/jumpjet_infantry_actions.json`: the
/// original Do_Action, locomotion action tail, firing arm and sequencer on a
/// Rocketeer flown by the real Jumpjet locomotor, the sequencer's AirDeath
/// arms included (AirDeathFinish's end UnInits it). Not compared here: the
/// locomotor stop of the Health-0 Stop_Driver re-entry, which needs a map
/// (`world::jumpjet_infantry_tests` compares it through the crash); and the
/// firing arm's walker FireUp path, covered by the ground firing corpus.
#[test]
#[ignore = "slow; CI runs it"]
fn jumpjet_infantry_actions_match_the_native_bodies() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/jumpjet_infantry_actions.json",
    ))
    .expect("corpus parses");
    let mut compared = 0;
    for (index, row) in corpus["rows"].as_array().expect("rows").iter().enumerate() {
        let input = &row["input"];
        let output = &row["output"];
        let name = format!("row {index} {input}");
        let kind = input["kind"].as_str().unwrap();
        let native_doing = output["doing"].as_i64().unwrap() as i32;
        let (mut sim, rules, id) = rocketeer(input);
        match kind {
            "do_action" => {
                let request = input["request"].as_i64().unwrap() as i32;
                let force = input["force"].as_bool().unwrap_or(false);
                let accepted = sim.infantry_do_action(id, request, force, &rules).unwrap();
                assert_eq!(accepted, output["accepted"].as_bool().unwrap(), "{name}");
            }
            "movement" => sim.infantry_movement_actions(
                id,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            ),
            "sequencer" => {
                // The object turn (`infantry_action_turn`) follows the
                // sequencer with the locomotion actions, which this row does
                // not run.
                let removed = sim.infantry_sequencer(
                    id,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                );
                let native_removed = output["recorded"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|event| event == "uninit");
                assert_eq!(removed, native_removed, "{name}: UnInit");
                if removed {
                    assert!(
                        !sim.substrate.entities.is_object_alive(id),
                        "{name}: removed"
                    );
                    compared += 1;
                    continue;
                }
            }
            "firing" => {
                if !input["jumpjet"].as_bool().unwrap() {
                    continue;
                }
                sim.infantry_do_action(id, DO_FIRE_FLY, false, &rules)
                    .unwrap();
            }
            other => panic!("unknown row kind {other}"),
        }
        assert_eq!(doing(&sim, id), native_doing, "{name}");
        assert_stage(&sim, id, output, &name);
        compared += 1;
    }
    assert_eq!(compared, 527);
}

/// `FootClass::SetSpeedFraction @ 0x004D3710` retains the native double:
/// a Jumpjet at speed 30 braking by 3 reaches 3/30 and
/// 24/30, which the truncating native division leaves just below 0.1 and 0.8.
/// The clamp itself is checked against the original setter in
/// `components::tests::speed_fraction_setter_matches_the_original`.
#[test]
fn a_native_speed_fraction_retains_bits_below_its_thresholds() {
    let mut speed = crate::sim::components::FootSpeedState::default();
    let mut set = |bits: u64| {
        speed.set_speed_fraction_native_bits(bits);
        speed.native_applied_fraction().bits()
    };
    // 3/30 and 24/30 divided with truncation: one ulp below 0.1 and 0.8.
    let tenth = 0x3FB9_9999_9999_9999;
    let eight_tenths = 0x3FE9_9999_9999_9999;
    assert!(f64::from_bits(tenth) < 0.1 && f64::from_bits(eight_tenths) < 0.8);
    assert_eq!(set(tenth), tenth);
    assert_eq!(set(eight_tenths), eight_tenths);
    // Neither reads as above its threshold; the next step above does.
    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(1, "JUMPJET", "Americans", 0, 0);
    entity.foot_speed.set_speed_fraction_native_bits(tenth);
    assert!(!entity.foot_speed.above_tenth());
    entity
        .foot_speed
        .set_speed_fraction_native_bits(eight_tenths);
    assert!(!entity.foot_speed.above_eight_tenths());
    entity
        .foot_speed
        .set_speed_fraction_native_bits((4.0f64 / 30.0).to_bits());
    assert!(entity.foot_speed.above_tenth());
    entity
        .foot_speed
        .set_speed_fraction_native_bits((26.0f64 / 30.0).to_bits());
    assert!(entity.foot_speed.above_eight_tenths());
}

/// `takes_default_arm` against the native dispatch: the arm
/// `DoType_Sequencer` takes for each Doing, read from the tables at
/// `0x00520F1C` and `0x00520EFC` in the corpus.
#[test]
fn the_default_arm_follows_the_native_sequencer_tables() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/jumpjet_infantry_actions.json",
    ))
    .expect("corpus parses");
    let arms = corpus["sequencer_arms"].as_array().expect("arms");
    assert_eq!(arms.len(), 43);
    for arm in arms {
        let doing = arm[0].as_i64().unwrap() as i32;
        let native_default = arm[1].as_str().unwrap() == "00520CE6";
        assert_eq!(takes_default_arm(doing), native_default, "Doing {doing}");
    }
}

/// One `infantry_movement_action` consumer row's actor: a Walk infantryman
/// with all 42 sequence records of six frames, the row's Doing and prone
/// byte, Health 100 and the old stage (image frame 7, timer start 17 and
/// duration 91, rate 92) at frame 100. A motion row's head (2880, 2624, 0)
/// went through Walk Process to `0x0075BD25`, which set +0x36 alone: the
/// destination and IsMoving byte (+0x34) keep the constructor's null and
/// false, as in a row without motion.
fn walk_consumer(input: &Value) -> (Simulation, RuleSet, u64) {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Infantry\n",
    );
    let mut text = String::from("[E1]\nSequence=SuppliedSequence\n[SuppliedSequence]\n");
    for name in crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES {
        text.push_str(&format!("{name}=0,6,0\n"));
    }
    let art = IniFile::from_str(&text);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut sim = Simulation::with_seed(0);
    sim.session.set_binary_frame_for_test(100);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    let id = sim
        .construct_object_limbo_at_height(
            "E1",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("infantryman");
    sim.substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(100);
    let (entity, stage) = sim.substrate.entities.get_mut_with_stage(id).unwrap();
    entity
        .infantry
        .as_mut()
        .unwrap()
        .set_is_prone_for_test(input["prone"] == true);
    entity
        .mission_leaf
        .set_infantry_doing_verified(input["current"].as_i64().unwrap() as i32)
        .unwrap();
    *stage = crate::sim::stage::StageClass::from_native_fixture(
        7,
        0,
        crate::sim::timer::CdTimer::from_raw(17, 91),
        92,
        0,
    );
    if input["motion"] == true {
        let locomotor = entity.locomotor.as_mut().expect("Walk locomotor");
        locomotor.set_step_head(Some(crate::sim::components::DriveCoord {
            x: 2880,
            y: 2624,
            z: 0,
        }));
        locomotor.begin_walk_motion();
    }
    (sim, rules, id)
}

/// The locomotion action tail of `0x00520F40` asks Walk's
/// `Is_Really_Moving_Now` (`0x0075CB20`, its +0x36), not `Is_Moving_Now`: a
/// head admitted with a null destination and a clear IsMoving byte still
/// walks or crawls. Compares every original consumer row's Doing, prone byte,
/// +0x36, image frame and stage clock.
#[test]
fn walk_locomotion_actions_match_original_consumer_rows() {
    let corpus: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_movement_action.json",
    ))
    .unwrap();
    let mut compared = 0;
    for row in corpus.iter().filter(|row| row["input"]["consumer"] == true) {
        let name = row["input"].to_string();
        let (mut sim, rules, id) = walk_consumer(&row["input"]);
        sim.infantry_movement_actions(
            id,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            entity.mission_leaf.as_infantry().unwrap().doing(),
            row["doing"].as_i64().unwrap() as i32,
            "{name}: Doing"
        );
        assert_eq!(
            entity.infantry.as_ref().unwrap().is_prone(),
            row["prone"] != 0,
            "{name}: prone"
        );
        assert_eq!(
            entity.locomotor.as_ref().unwrap().walk_animation_moving(),
            Some(row["motion"] != 0),
            "{name}: Walk +0x36"
        );
        let stage = sim.substrate.entities.stage(id).unwrap();
        assert_eq!(
            [
                stage.value(),
                stage.timer().start_frame(),
                stage.timer().duration(),
                stage.rate()
            ],
            [
                row["frame"].as_i64().unwrap() as i32,
                row["timer_start"].as_i64().unwrap() as i32,
                row["timer_duration"].as_i64().unwrap() as i32,
                row["timer_repeat"].as_i64().unwrap() as i32,
            ],
            "{name}: image frame and stage clock"
        );
        compared += 1;
    }
    assert_eq!(compared, 20);
}

/// Original Teleport constructor/Move_To/Stop and whole Infantry sequencer
/// controls from `jumpjet_infantry_actions.py --default-motion` (54 rows).
/// Rules/ART use the production retail readers and sequence binder. The
/// ordinary Teleport request is produced through its existing move/stop owner;
/// subcell resolution uses the same placement owner and is compared separately
/// in teleport_cell_destination_tests. This corpus bounds the subsequent
/// sequencer, rather than full Teleport lifetime or Chronosphere behaviour.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_teleport_default_action_matches_the_native_sequencer() {
    let Some((retail_rules, retail_art)) = crate::rules::retail_ini_fixture::retail_rules_and_art()
    else {
        return;
    };
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&retail_rules, &retail_art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&retail_art));
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_default_motion.json",
    ))
    .unwrap();
    // These values come from original523D00 on physical ClegSequence, not
    // from the Rust binder. Confirm the retained bank used by the sequencer.
    let records = rules.animation_sequence("CLEG").unwrap();
    for (action, native) in corpus["records"].as_array().unwrap().iter().enumerate() {
        let record = records.infantry_action(action as i32).unwrap();
        assert_eq!(record.start_frame, native[0].as_i64().unwrap() as i32);
        assert_eq!(record.frames_per_facing, native[1].as_i64().unwrap() as i32);
        assert_eq!(record.facings, native[2].as_i64().unwrap() as i32);
    }
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 54);
    let clear_costs = rules
        .terrain_rules
        .semantics_for_land_type(crate::rules::terrain_rules::LandType::Clear.as_index())
        .unwrap()
        .speed_costs;
    for (index, row) in rows.iter().enumerate() {
        let input = &row["input"];
        let name = format!("Teleport row {index} {input}");
        let mut sim = Simulation::with_seed(31);
        sim.map.resolved_terrain = Some(
            crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
                32,
                32,
                (0..32)
                    .flat_map(|y| {
                        (0..32).map(move |x| {
                            let mut cell =
                                crate::sim::world::common_raw_test_terrain_cell(x, y, 0, false);
                            cell.speed_costs = clear_costs;
                            cell.base_speed_costs = cell.speed_costs;
                            cell
                        })
                    })
                    .collect(),
            ),
        );
        sim.session.set_binary_frame_for_test(1000);
        sim.session.game_options_mut_for_test().game_speed = 1;
        let house = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house, 0, None, true, 0, 10,
            ));
        let id = sim
            .construct_object_limbo_at_height(
                "CLEG",
                "Americans",
                10,
                10,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(125);
        let (actor, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(id)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        actor.position.set_exact_z_leptons_for_test(Some(0));
        actor
            .infantry
            .as_mut()
            .unwrap()
            .set_is_prone_for_test(input["prone"].as_bool().unwrap());
        assert_eq!(
            actor.locomotor.as_ref().unwrap().active_kind(),
            crate::rules::locomotor_type::LocomotorKind::Teleport,
        );
        let producer = input["producer"].as_str().unwrap();
        if producer != "ctor" {
            assert!(
                sim.teleport_move_to(
                    id,
                    crate::sim::movement::target_cell_coord(12, 10, None),
                    &rules,
                    false,
                    None,
                )
                .unwrap()
            );
        }
        let (actor, stage) = sim.substrate.entities.get_mut_with_stage(id).unwrap();
        if producer == "move_stop" {
            super::super::teleport_movement::teleport_stop_moving(actor);
        }
        actor
            .mission_leaf
            .set_infantry_doing_verified(input["doing"].as_i64().unwrap() as i32)
            .unwrap();
        actor
            .foot_speed
            .set_speed_fraction_native_bits(input["fraction"].as_f64().unwrap().to_bits());
        *stage = crate::sim::stage::StageClass::from_native_fixture(
            input["stage"].as_i64().unwrap() as i32,
            0,
            crate::sim::timer::CdTimer::from_raw(17, 91),
            92,
            1,
        );
        let native_moving = row["before"]["request_byte"].as_u64().unwrap() != 0;
        assert_eq!(
            super::super::motion_query::is_moving(actor),
            Some(native_moving),
            "{name}: original ILocomotion+10 input"
        );
        let rng_before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        assert!(
            !sim.infantry_sequencer(id, &rules, &mut crate::sim::world::FrameEffects::default()),
            "{name}: retained owner"
        );
        assert_eq!(
            doing(&sim, id),
            row["after"]["doing"].as_i64().unwrap() as i32,
            "{name}"
        );
        assert_stage(&sim, id, &row["after"], &name);
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng_before,
            "{name}: all three complete RNG states"
        );
        for stream in ["main", "scenario", "mapgen"] {
            assert_eq!(row["rng"][stream]["unchanged"], true);
            assert_eq!(
                row["rng"][stream]["before_hex"],
                row["rng"][stream]["after_hex"]
            );
        }
    }
}

/// An infantryman of a type with all 42 native records of six frames, his
/// action `doing` at stage 7 (its loop over), the prone byte and fear given,
/// Health 100, standing at frame 100.
fn finished_loop(doing: i32, prone: bool, fear: u16) -> Option<(Simulation, RuleSet, u64)> {
    finished_loop_with(doing, prone, fear, true, false)
}

/// The same finished-loop fixture with the type's `Crawls=` byte and the
/// RA2 gate chosen explicitly, so the YR-only `0x0051D77A` refusal can be
/// compared against retail RA2's admission.
fn finished_loop_with(
    doing: i32,
    prone: bool,
    fear: u16,
    crawls: bool,
    ra2: bool,
) -> Option<(Simulation, RuleSet, u64)> {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Infantry\n",
    );
    // Crawls is an ARTMD key (InfantryType +0xEBD), so the fixed art must
    // carry the no-Crawls byte that 0x0051D77A tests.
    let mut text = format!(
        "[E1]\nCrawls={}\nSequence=SuppliedSequence\n[SuppliedSequence]\n",
        if crawls { "yes" } else { "no" }
    );
    for name in crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES {
        text.push_str(&format!("{name}=0,6,0\n"));
    }
    let art = IniFile::from_str(&text);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.set_ra2_for_test(ra2);
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut sim = Simulation::with_seed(0);
    sim.session.set_binary_frame_for_test(100);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    let id = sim
        .construct_object_limbo_at_height(
            "E1",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("infantryman");
    sim.substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    sim.substrate
        .entities
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(100);
    let (entity, stage) = sim.substrate.entities.get_mut_with_stage(id).unwrap();
    let infantry = entity.infantry.as_mut().unwrap();
    infantry.set_is_prone_for_test(prone);
    infantry.set_fear_level_for_test(fear);
    entity
        .mission_leaf
        .set_infantry_doing_verified(doing)
        .ok()?;
    *stage = crate::sim::stage::StageClass::from_native_fixture(
        7,
        0,
        crate::sim::timer::CdTimer::from_raw(17, 91),
        92,
        0,
    );
    Some((sim, rules, id))
}

/// Phase 3 keeps an infantryman whose action's loop is over on its
/// parallel plan when the default arm's request is one `Do_Action` refuses
/// (`combat::parallel_fire`, the default arm). For every action that ends
/// in the default arm, standing and lying down, calm and panicking: where
/// [`forced_do_action_refused`] answers a refusal, the sequencer leaves the
/// world's hash as it was; where it answers none, the sequencer starts
/// another action.
#[test]
fn a_default_arm_refusal_answers_as_the_sequencer_acts() {
    let (mut refused, mut started) = (0, 0);
    for doing in 0..crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES.len() as i32 {
        if !sequencer_takes_default_arm(doing) {
            continue;
        }
        for prone in [false, true] {
            for fear in [0, 250] {
                let Some((mut sim, rules, id)) = finished_loop(doing, prone, fear) else {
                    continue;
                };
                let (actor, status) = sim.substrate.entities.get_with_status(id).unwrap();
                let sequences = sim.interner.animation_sequence_in_category(
                    actor.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    &rules,
                );
                let object = sim.interner.object_type(actor.type_ref(), &rules).unwrap();
                let DefaultArm::Request(requested) = default_arm_request(
                    actor,
                    sim.substrate.entities.attack_target_of(id).is_some(),
                    doing,
                ) else {
                    panic!("Doing {doing}: no designator here");
                };
                let answer = forced_do_action_refused(
                    actor,
                    status.on_bridge(),
                    sequences,
                    object.movement_zone,
                    object.crawls,
                    rules.ra2(),
                    fear,
                    || {
                        crate::sim::movement::air_movement::is_high_flying(
                            actor,
                            status,
                            sim.map.resolved_terrain.as_ref(),
                            Some((&rules, &sim.interner)),
                        )
                    },
                    requested,
                );
                let before = sim.state_hash();
                let uninit = sim.infantry_sequencer(
                    id,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                );
                assert!(!uninit, "Doing {doing}");
                let now = sim.substrate.entities.get(id).unwrap();
                let now_doing = now.mission_leaf.as_infantry().unwrap().doing();
                let case = format!("Doing {doing}, prone {prone}, fear {fear}");
                match answer {
                    Some(true) => {
                        refused += 1;
                        assert_eq!(sim.state_hash(), before, "{case}");
                        assert_eq!(now_doing, doing, "{case}");
                    }
                    Some(false) => {
                        started += 1;
                        assert_ne!(sim.state_hash(), before, "{case}");
                    }
                    None => panic!("{case}: neither amphibious nor a slave"),
                }
            }
        }
    }
    assert!(
        refused >= 4 && started >= 20,
        "{refused} refused, {started} started"
    );
}

/// [`forced_do_action_refused`] answers as `Do_Action` acts on the moving
/// requests too, which the default arm makes while the man walks: Walk and
/// Crawl asked by force of every action, standing and lying down, calm and
/// at fear 250, where Walk becomes Panic (`0x0051D8F5`). Where it answers a
/// refusal, `Do_Action` refuses and leaves the world's hash as it was;
/// where it answers none, `Do_Action` takes the action.
#[test]
fn a_forced_walk_or_crawl_refusal_answers_as_do_action_acts() {
    let (mut refused, mut taken, mut panicked) = (0, 0, 0);
    for doing in 0..crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES.len() as i32 {
        for requested in [DO_WALK, DO_CRAWL] {
            for prone in [false, true] {
                for fear in [0, 250] {
                    let Some((mut sim, rules, id)) = finished_loop(doing, prone, fear) else {
                        continue;
                    };
                    let (actor, status) = sim.substrate.entities.get_with_status(id).unwrap();
                    let sequences = sim.interner.animation_sequence_in_category(
                        actor.type_ref(),
                        crate::rules::object_type::ObjectCategory::Infantry,
                        &rules,
                    );
                    let object = sim.interner.object_type(actor.type_ref(), &rules).unwrap();
                    let answer = forced_do_action_refused(
                        actor,
                        status.on_bridge(),
                        sequences,
                        object.movement_zone,
                        object.crawls,
                        rules.ra2(),
                        fear,
                        || {
                            crate::sim::movement::air_movement::is_high_flying(
                                actor,
                                status,
                                sim.map.resolved_terrain.as_ref(),
                                Some((&rules, &sim.interner)),
                            )
                        },
                        requested,
                    );
                    let before = sim.state_hash();
                    let case =
                        format!("Doing {doing}, asked {requested}, prone {prone}, fear {fear}");
                    let taken_now = sim
                        .infantry_do_action(id, requested, true, &rules)
                        .unwrap_or_else(|error| panic!("{case}: {error}"));
                    match answer {
                        Some(true) => {
                            refused += 1;
                            assert!(!taken_now, "{case}");
                            assert_eq!(sim.state_hash(), before, "{case}");
                        }
                        Some(false) => {
                            taken += 1;
                            assert!(taken_now, "{case}");
                            let now = sim.substrate.entities.get(id).unwrap();
                            let now_doing = now.mission_leaf.as_infantry().unwrap().doing();
                            panicked += usize::from(now_doing == DO_PANIC && requested == DO_WALK);
                        }
                        None => panic!("{case}: neither amphibious nor a slave"),
                    }
                }
            }
        }
    }
    assert!(
        refused >= 4 && taken >= 40 && panicked >= 20,
        "{refused} refused, {taken} taken, {panicked} panicked"
    );
}

/// YR's `0x0051D77A` refuses Down when the type has `Crawls=no`; retail RA2
/// has no such gate, so a dog or Flak trooper still lies down and inherits
/// the `0x00521DBC` no-Crawls 1.5x prone speed. This is the missing link in
/// the player report that fodder no longer makes tanks turn their turrets.
#[test]
fn ra2_admits_down_for_a_non_crawling_type_and_keeps_the_prone_speed_bonus() {
    // The CnCNet client's Red Alert 2 mode skips that test in gamemd too.
    for (ra2, client) in [(false, false), (true, false), (true, true)] {
        let (mut sim, mut rules, id) =
            finished_loop_with(DO_READY, false, 0, false, ra2 && !client)
                .expect("a ready infantryman");
        if client {
            rules.set_recording_for_test(Some(
                crate::rules::recording_rules::RecordingRules::new(
                    crate::rules::cncnet_client::CncnetClient::V9_5_3,
                )
                .with_ra2_mode(true),
            ));
        }
        let before = sim.state_hash();
        let taken = sim
            .infantry_do_action(id, DO_DOWN, true, &rules)
            .unwrap_or_else(|error| panic!("ra2={ra2}: {error}"));
        assert_eq!(taken, ra2, "ra2={ra2}");
        let now = sim.substrate.entities.get(id).unwrap();
        assert_eq!(now.infantry.as_ref().unwrap().is_prone(), ra2, "ra2={ra2}");
        if ra2 {
            assert_ne!(sim.state_hash(), before, "ra2={ra2}: Down was written");
            assert_eq!(
                crate::sim::infantry::apply_prone_speed(
                    crate::util::fixed_math::SimFixed::from_num(10),
                    false,
                    None,
                ),
                crate::util::fixed_math::SimFixed::from_num(15),
                "ra2={ra2}: no-Crawls prone speed"
            );
        } else {
            assert_eq!(sim.state_hash(), before, "ra2={ra2}: Down was refused");
        }
    }
}

#[test]
fn water_remap_sends_secondary_fire_and_prone_to_wet_attack_under_the_land_only_key() {
    for requested in [DO_SECONDARY_FIRE, DO_SECONDARY_PRONE] {
        assert_eq!(remap_water_action(requested, false, true), DO_WET_ATTACK);
        assert_eq!(remap_water_action(requested, false, false), requested);
    }
    // The native rows keep their own targets whatever the key says.
    assert_eq!(remap_water_action(4, false, true), DO_WET_ATTACK);
    assert_eq!(remap_water_action(8, false, false), DO_WET_ATTACK);
    assert_eq!(remap_water_action(DO_WALK, false, false), DO_SWIM);
    assert_eq!(remap_water_action(DO_CRAWL, false, true), DO_SWIM);
    assert_eq!(remap_water_action(DO_READY, false, true), DO_TREAD);
    assert_eq!(remap_water_action(DO_PRONE, false, true), DO_TREAD);
    assert_eq!(remap_water_action(5, false, false), 5);
    assert_eq!(remap_water_action(5, true, false), DO_TREAD);
    assert_eq!(remap_water_action(12, false, true), 21);
    assert_eq!(
        remap_water_action(DO_WET_ATTACK, false, true),
        DO_WET_ATTACK
    );
    assert_eq!(
        remap_water_action(DO_SECONDARY_FIRE, true, false),
        DO_SECONDARY_FIRE
    );
}
