//! Original automatic Guard-family producer and class caller comparisons.
//! Supplied prior state is shared with the existing Stop/action fixture;
//! native outputs establish expected behavior, timers and complete RNG state.

use serde_json::Value;

use super::{dispatch_foot_mission, infantry_automatic_guard_delay};
use crate::sim::deploy_tests::{assert_native_deploy_state, native_deploy_fixture};
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::finish_walk_navigation;

pub(super) fn corpus() -> Value {
    serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_auto_deploy.json",
    ))
    .unwrap()
}

#[test]
fn native_automatic_guard_admission_stop_order_and_signed_caller_returns() {
    let data = corpus();
    let rows = data["automatic_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 90);
    for row in rows {
        let (mut sim, rules, id) = native_deploy_fixture(row);
        let now = sim.session.binary_frame();
        // The original receipt starts at the class handler, after MissionAI's
        // due gate. Supply that admission through the timer's owning fixture.
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .write_dispatch_epilogue(now as i32, 0);
        let expected = row["return_signed"].as_i64().unwrap() as i32;
        if row["input"]["caller"] == false {
            let mission = MissionId::from_raw(row["input"]["mission"].as_i64().unwrap() as i32)
                .known()
                .unwrap();
            assert_eq!(
                infantry_automatic_guard_delay(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.object_placement_scope,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &*sim.team_script_vm,
                    &sim.houses,
                    &sim.map,
                    &sim.ares_firestorm,
                    &sim.trigger_runtime,
                    &sim.ext_modules,
                    id,
                    &rules,
                    mission
                ),
                expected
            );
        } else {
            dispatch_foot_mission(&mut sim, id, &rules, &mut Default::default()).unwrap();
            assert_eq!(
                sim.substrate
                    .entities
                    .mission(id)
                    .unwrap()
                    .dispatch_timer(),
                MissionDispatchTimer::from_raw(now as i32, expected),
                "{}: class caller's single timer epilogue",
                row["input"]["name"]
            );
        }
        assert_native_deploy_state(&sim, id, row);
        assert_eq!(row["original_text_and_vtables_unchanged"], true);
    }
}

#[test]
fn pending_deploy_survives_snapshot_and_paid_head_completion() {
    use crate::sim::snapshot::GameSnapshot;

    let data = corpus();
    let row = data["automatic_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "Guard_moving_paid_head")
        .unwrap();
    let (mut sim, rules, id) = native_deploy_fixture(row);
    dispatch_foot_mission(&mut sim, id, &rules, &mut Default::default()).unwrap();
    assert_native_deploy_state(&sim, id, row);
    let pending_hash = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission_leaf
        .set_infantry_pending_deploy(0);
    assert_ne!(sim.state_hash(), pending_hash);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission_leaf
        .set_infantry_pending_deploy(1);
    let bytes = GameSnapshot::save(&sim, 0, 0, "automatic-deploy", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    let actor = restored.substrate.entities.get(id).unwrap();
    assert_eq!(
        actor.mission_leaf.as_infantry().unwrap().pending_deploy(),
        1
    );
    assert!(actor.locomotor.as_ref().unwrap().step_head().is_some());
    assert!(
        actor
            .locomotor
            .as_ref()
            .unwrap()
            .walk_destination()
            .is_none()
    );
    // The existing paid-head completion owner releases Head_To and invokes
    // the original-compared Stop callback. Orders/restore add no latch reset.
    finish_walk_navigation(
        restored.playfield_bounds(),
        restored.playfield_size_height(),
        restored.object_placement_scope_depth(),
        &mut restored.substrate,
        &mut restored.interner,
        &restored.terrain_objects,
        &restored.session,
        &restored.debug_tools,
        &mut restored.scenario_rng,
        &restored.fog,
        &restored.house_alliances,
        &mut restored.lifecycle_test_events,
        &mut restored.sound_events,
        &*restored.team_script_vm,
        &restored.houses,
        restored.map.zone_grid.as_ref(),
        &restored.map.path_grid,
        &restored.map.resolved_terrain,
        &restored.map.shared_cell_dummy,
        restored.map.overlay_grid.as_ref(),
        &restored.ares_firestorm,
        &restored.ares_tunnels,
        &restored.trigger_runtime,
        id,
        &rules,
    )
    .unwrap();
    let actor = restored.substrate.entities.get(id).unwrap();
    assert_eq!(
        actor.mission_leaf.as_infantry().unwrap().pending_deploy(),
        0
    );
    assert_eq!(actor.mission_leaf.as_infantry().unwrap().doing(), 27);
    assert!(actor.locomotor.as_ref().unwrap().step_head().is_none());
    assert!(actor.mission_leaf.as_unit().is_none());
}
