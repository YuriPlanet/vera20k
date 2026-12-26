//! Original-instruction witnesses for the aircraft release lifecycle: the
//! pending ammo charge, its debit on Commence, and a strike that releases
//! nothing.

use super::dispatch_mission;
use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::ammo::TechnoAmmo;
use crate::sim::combat::TargetKind;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;
use crate::sim::mission::leaf::MissionLeafState;
use crate::sim::mission::{MissionCom, MissionId};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::Simulation;
use crate::sim::world::object_ai_post_movement_promote_one;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/aircraft_attack_release.json")
}

fn fixture(input: &Value) -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=150\nSpeed=8\nAmmo=2\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    // The snapshot envelope restores Scenario RNG to its native seed-zero
    // state; these prefixes consume no RNG. Keep that independent load policy
    // out of the state/continuation comparison.
    let mut sim = Simulation::with_seed(0);
    let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 10, 10);
    entity.set_category_for_test(EntityCategory::Aircraft);
    entity.mission_leaf =
        MissionLeafState::aircraft_raw_for_test(u8::from(input["latch_6d2"].as_bool().unwrap()), 1);
    let mut ammo = TechnoAmmo::new(2);
    ammo.set_current_for_test(input["ammo"].as_i64().unwrap() as i32);
    if input["pending"].as_bool().unwrap() {
        ammo.begin_release();
    }
    entity.install_ammo_for_test(Some(ammo));
    entity.locomotor = Some(LocomotorState::from_object_type(
        rules.object("ORCA").unwrap(),
        0,
    ));
    // Supply the post-Commence selector just as the original-prefix oracle
    // does. Assign's independent request policy is not under test here.
    let raw = input["mission"].as_i64().unwrap_or(1) as i32;
    let mut hot = crate::sim::entity_store::HotRow::constructed(0, 100);
    *hot.mission_mut_for_test() = MissionCom::at_frame(0);
    hot.mission_mut_for_test()
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_raw(raw),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
    sim.substrate.entities.insert_with_hot_for_test(entity, hot);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 2);
    sim.interner = test_interner();
    sim.set_logic_order_for_test(vec![1]);
    (sim, rules)
}

fn assert_native(sim: &Simulation, row: &Value) {
    let entity = sim.substrate.entities.get(1).unwrap();
    let ammo = entity.ammo().unwrap();
    assert_eq!(
        ammo.current(),
        row["ammo"].as_i64().unwrap() as i32,
        "{row}"
    );
    assert_eq!(
        ammo.release_pending(),
        row["pending"].as_bool().unwrap(),
        "{row}"
    );
    assert_eq!(
        entity.mission_leaf.as_aircraft().unwrap().action_latch() != 0,
        row["latch_6d2"].as_bool().unwrap(),
        "{row}"
    );
}

#[test]
fn aircraft_mission_entry_debits_match_original_instructions_and_save_restore() {
    let corpus = corpus();
    let rows = corpus["entries"].as_array().unwrap();
    assert_eq!(rows.len(), 72);
    for row in rows {
        let (mut sim, rules) = fixture(&row["input"]);
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_handler_state(row["input"]["state"].as_u64().unwrap() as u32);
        let saved = GameSnapshot::save(&sim, 0, 0, "pending aircraft release", 0);
        let mut restored = GameSnapshot::load(&saved).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(sim.state_hash(), restored.state_hash());
        for world in [&mut sim, &mut restored] {
            dispatch_mission(
                world,
                1,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
            assert_native(world, row);
        }
        assert_eq!(sim.state_hash(), restored.state_hash());
    }
}

#[test]
fn aircraft_ai_consumes_pending_after_commence_using_native_current_mission() {
    let corpus = corpus();
    let rows = corpus["ai_entries"].as_array().unwrap();
    assert_eq!(rows.len(), 144);
    for row in rows {
        let (mut sim, rules) = fixture(&row["input"]);
        // Deliberately contradictory handler state: the original AI reads
        // the current mission, not Mission+0xBC or target presence.
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_handler_state(4);
        object_ai_post_movement_promote_one(
            &mut sim.substrate,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            &rules,
        );
        assert_native(&sim, row);
        object_ai_post_movement_promote_one(
            &mut sim.substrate,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            &rules,
        );
        assert_native(&sim, row); // the cleared pending flag prevents a second debit
    }
}

#[test]
fn aircraft_queued_order_debit_observes_successful_and_blocked_commence() {
    for action in [false, true] {
        let input = serde_json::json!({"ammo":2,"pending":true,"latch_6d2":action});
        let (mut sim, rules) = fixture(&input);
        sim.mission_queue_exact(
            1,
            MissionId::from_raw(2),
            0,
            0,
            &crate::sim::mission::authority::LiveReadyInputProvider {
                rules: crate::rules::ruleset::RuleSet::empty_for_test(),
            },
        )
        .unwrap();
        object_ai_post_movement_promote_one(
            &mut sim.substrate,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            &rules,
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        let ammo = entity.ammo().unwrap();
        assert_eq!(
            sim.substrate.entities.mission(1).unwrap().current().raw(),
            if action { 1 } else { 2 }
        );
        assert_eq!(ammo.current(), if action { 2 } else { 1 });
        assert_eq!(ammo.release_pending(), action);
    }
}

#[test]
fn aircraft_pending_charge_is_hashed_and_init_does_not_clear_it() {
    let input = serde_json::json!({"ammo":2,"pending":false,"latch_6d2":true});
    let (mut sim, rules) = fixture(&input);
    let before = sim.state_hash();
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.ammo_mut().unwrap().begin_release();
    assert_ne!(before, sim.state_hash());
    dispatch_mission(
        &mut sim,
        1,
        &rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    );
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(entity.ammo().unwrap().release_pending());
    assert_eq!(entity.ammo().unwrap().current(), 2);
    assert_eq!(entity.mission_leaf.as_aircraft().unwrap().action_latch(), 0);
}

/// A strike whose GetFireError fails releases nothing. This Orca has no
/// weapon (native GetFireError answers CANT, `0x006FC31C`), so state 4 takes
/// its default arm (`0x00418544`): a loaded aircraft that does not strafe
/// moves on to state 5.
#[test]
fn failed_strike_fire_error_releases_nothing() {
    let input = serde_json::json!({"ammo":1,"pending":false,"latch_6d2":false});
    let (mut sim, rules) = fixture(&input);
    let (_, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(1).unwrap();
    hot.mission_mut().set_handler_state(4);
    hot.attack_target_mut()
        .set_for_test(Some(TargetKind::Cell(10, 9)));
    dispatch_mission(
        &mut sim,
        1,
        &rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    );
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(entity.ammo().unwrap().current(), 1);
    assert!(!entity.ammo().unwrap().release_pending());
    assert_eq!(
        crate::sim::aircraft::attack_state(entity, sim.substrate.entities.mission(1).unwrap()),
        Some(5)
    );
    assert!(sim.substrate.entities.attack_target_of(1).is_some());
}
