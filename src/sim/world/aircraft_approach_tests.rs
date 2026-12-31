//! Full states0/3 calls, unlike the older selected-range-branch corpus.
use super::tests::{check_aircraft_dispatch, reengagement_fixture_with_art};
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::{build_attacker_snapshot, fire_coord};
use crate::sim::movement::FacingClass;
use crate::sim::snapshot::GameSnapshot;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_next_stable_object_id_for_test;
use crate::util::native_x87::NativeF64Bits;
use serde_json::{Value, json};

fn fixture(input: &Value) -> (Simulation, RuleSet) {
    let flh = input.get("flh").cloned().unwrap_or(json!([0, 0, 0]));
    let elite = input.get("elite_flh").unwrap_or(&flh);
    let art = IniFile::from_str(&format!(
        "[TEST]\nPrimaryFireFLH={},{},{}\nElitePrimaryFireFLH={},{},{}\nTurretOffset={}\n",
        flh[0],
        flh[1],
        flh[2],
        elite[0],
        elite[1],
        elite[2],
        input["turret_offset"].as_i64().unwrap_or(0),
    ));
    let (mut sim, rules) = reengagement_fixture_with_art(input, &art);
    // The native fixture supplies an external AirstrikeClass behind +0x294.
    // Keep that borrowed relationship valid through snapshot restoration.
    let manager_rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=TEST\n[TEST]\nAirstrikeTeam=1\n",
    ))
    .unwrap();
    let aircraft = sim.substrate.entities.get(1).unwrap();
    let manager = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        999,
        0,
        0,
        0,
        0,
        aircraft.owner(),
        crate::sim::combat::Health::new(100),
        aircraft.type_ref(),
        EntityCategory::Aircraft,
        0,
        5,
        true,
    );
    sim.substrate.entities.insert_pair(manager);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 1000);
    Simulation::initialize_airstrike(&sim.interner, &mut sim.substrate, 999, &manager_rules);
    // The oracle's target mark is Object+0x74, which IsHighFlying reads.
    let marked = input["target_marked"].as_bool().unwrap_or(true);
    sim.substrate
        .entities
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(marked);
    let (entity, mission) = sim.substrate.entities.get_mut_with_mission(1).unwrap();
    let state = input["state"].as_u64().unwrap_or(3) as u8;
    mission.set_handler_state(u32::from(state));
    entity.mission_leaf = crate::sim::mission::MissionLeafState::aircraft_raw_for_test(1, state);
    entity.seldom.airstrike.set_test_link(Some(999));
    entity
        .navigation
        .set_nav_com_for_test(input["nav"].as_array().map(|xy| {
            NavTargetRef::cell(
                xy[0].as_u64().unwrap() as u16,
                xy[1].as_u64().unwrap() as u16,
            )
        }));
    let loco = entity.locomotor.as_mut().unwrap();
    loco.fly_runtime_mut()
        .unwrap()
        .set_current_speed_bits_for_test(NativeF64Bits::from_bits(
            input["speed"].as_f64().unwrap_or(1.0).to_bits(),
        ));
    let mut fly = serde_json::to_value(loco.fly_runtime().unwrap()).unwrap();
    fly["moving"] = json!(input["moving"].as_bool().unwrap_or(true));
    *loco.fly_runtime_mut().unwrap() = serde_json::from_value(fly).unwrap();
    drop((entity, mission));
    sim.substrate.entities.set_weapon_burst_for_test(
        1,
        serde_json::from_value(json!({
            "index": input["burst_index"].as_i64().unwrap_or(0),
        }))
        .unwrap(),
    );
    let facing = |key: &str| {
        let mut facing = FacingClass::new(0, 5);
        facing.snap(input[key].as_u64().unwrap_or(0) as u16, 100);
        facing
    };
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.barrel_facing = Some(facing("secondary"));
    drop(entity);
    *sim.substrate.entities.body_facing_mut_for_test(1).unwrap() = facing("primary");
    (sim, rules)
}

fn assert_flh(sim: &Simulation, rules: &RuleSet, row: &Value) {
    if row["flh"].is_null() {
        return;
    }
    let (entity, hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    let body_facing = hot.body_facing();
    let target = hot.attack_target().target().unwrap();
    let snapshot = build_attacker_snapshot(entity, body_facing, hot.mission(), target, None);
    let point = fire_coord::fire_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        rules,
        &fire_coord::FireSource::from(&snapshot),
        rules.object("TEST").unwrap(),
        0,
        sim.substrate.entities.weapon_burst(1).index(),
        Default::default(),
    )
    .coord;
    // `native_flh_world_delta` runs the original affine rotation and
    // Translate stores, so every supplied pose's point is the executable's.
    for (axis, actual) in [point.x, point.y, point.z].into_iter().enumerate() {
        assert_eq!(
            i64::from(actual),
            row["flh"][axis].as_i64().unwrap(),
            "{} FLH axis{axis}",
            row["input"]
        );
    }
}

fn assert_facings(sim: &Simulation, row: &Value) {
    let entity = sim.substrate.entities.get(1).unwrap();
    let body_facing = sim.substrate.entities.body_facing(1).unwrap();
    for (index, facing) in [body_facing, entity.barrel_facing.unwrap()]
        .into_iter()
        .enumerate()
    {
        let value = serde_json::to_value(facing).unwrap();
        assert_eq!(
            json!({
                "destination": value["current"], "previous": value["prev"],
                "start": value["start_frame"], "duration": value["duration_frames"],
                "rate": value["rot_per_frame"],
            }),
            row["facings"][index],
            "{} facing {index}",
            row["input"]
        );
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn aircraft_approach_matches_original_dispatch_and_restored_continuation() {
    let rows: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_approach.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 49);
    for row in rows {
        let (mut sim, rules) = fixture(&row["input"]);
        check_aircraft_dispatch(&mut sim, &row, |world| {
            // GetFLH reads the headings before this visit changes SecondaryFacing.
            assert_flh(world, &rules, &row);
            crate::sim::aircraft::dispatch_mission(
                world,
                1,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
            assert_facings(world, &row);
            let hash = world.state_hash();
            crate::sim::aircraft::dispatch_mission(
                world,
                1,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
            assert_eq!(world.state_hash(), hash, "same-frame dispatch must wait");
        });
    }
}

#[test]
fn aircraft_initial_attack_reaches_live_search_on_the_next_due_visit() {
    let rows: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_reengagement.json",
    ))
    .unwrap();
    let row = rows.iter().find(|r| r["input"]["name"] == "base").unwrap();
    let mut input = row["input"].clone();
    input["state"] = json!(0);
    input["target_marked"] = json!(false); // same supplied Foot membership as search corpus
    let (mut sim, rules) = fixture(&input);
    let rng = sim.scenario_rng.logical_state();
    crate::sim::aircraft::dispatch_mission(
        &mut sim,
        1,
        &rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    );
    let (entity, hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    assert_eq!(
        crate::sim::aircraft::attack_state(entity, hot.mission()),
        Some(1)
    );
    assert_eq!(hot.mission().dispatch_timer().delay(), 1);
    assert!(entity.navigation.nav_com().is_none());
    assert_eq!(sim.scenario_rng.logical_state(), rng);
    let saved = GameSnapshot::save(&sim, 0, 0, "initial attack before search", 0);
    let mut restored = GameSnapshot::load(&saved).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    restored.scenario_rng = sim.scenario_rng.clone();
    for world in [&mut sim, &mut restored] {
        let before = world.state_hash();
        crate::sim::aircraft::dispatch_mission(
            world,
            1,
            &rules,
            &mut crate::sim::world::ObjectAiCtx::default(),
        );
        assert_eq!(world.state_hash(), before);
        world.session.set_binary_frame_for_test(101);
        crate::sim::aircraft::dispatch_mission(
            world,
            1,
            &rules,
            &mut crate::sim::world::ObjectAiCtx::default(),
        );
        let (entity, hot) = world.substrate.entities.get_with_hot(1).unwrap();
        assert_eq!(
            crate::sim::aircraft::attack_state(entity, hot.mission()),
            Some(3)
        );
        assert_eq!(hot.mission().dispatch_timer().start_frame(), 101);
        assert_eq!(
            i64::from(hot.mission().dispatch_timer().delay()),
            row["delay"].as_i64().unwrap()
        );
        let Some(NavTargetRef::Cell { rx, ry }) = entity.navigation.nav_com() else {
            panic!("search must assign its result");
        };
        assert_eq!(json!([rx, ry]), row["nav"]);
        assert_eq!(
            u64::from(world.scenario_rng.next_u32()),
            row["next_random"].as_u64().unwrap()
        );
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
}
