//! Periodic59's position relative to the existing locomotor/Arrival owners.
use super::*;
use crate::sim::movement::ground_pose::set_object_z;
use crate::sim::trigger_runtime::classify_map_triggers;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::clear_tag_dispatch_trace_for_test;
use crate::sim::trigger_runtime::global_variables;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_authored_cell_trigger_tags;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::tag_dispatch_trace_for_test;

#[test]
fn high_flight_cell_tag_is_queried_before_the_locomotor_crosses_the_threshold() {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let actor = sim
        .spawn_object_with_overlay_registry("JUMPJET", "Americans", 15, 15, 0, &rules, &registry)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Move {
            entity_id: actor,
            target_rx: 23,
            target_ry: 15,
        },
        Some(&rules)
    ));
    let map = crate::map::map_file::MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Basic]\nNewINIFormat=4\n\
          [Triggers]\nAIR=Americans,<none>,Air,0,1,1,1,0\n\
          [Events]\nAIR=1,59,0,-1\n[Actions]\nAIR=1,28,0,7,0,0,0,0,A\n\
          [Tags]\nAIR_TAG=2,Air,AIR\n[CellTags]\n15015=AIR_TAG\n",
    )
    .unwrap();
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    );
    install_authored_cell_trigger_tags(
        &sim.session,
        &mut sim.scenario_rng,
        &sim.map.resolved_terrain,
        &mut sim.trigger_runtime,
        &map,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );
    // Controlled prior at a real ascent: the production integration test
    // separately establishes natural construction, liftoff and hover.
    sim.advance_live_object_turn(actor, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();
    set_object_z(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        actor,
        200,
        &rules,
        Some(&registry),
    );
    sim.session.set_binary_frame_for_test(16);
    clear_tag_dispatch_trace_for_test(&mut sim.trigger_runtime);
    sim.advance_live_object_turn(actor, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();
    assert!(
        tag_dispatch_trace_for_test(&sim.trigger_runtime).is_empty(),
        "this visit's pre-Process height is below208"
    );
    let (actor_entity, actor_status) = sim.substrate.entities.get_with_status(actor).unwrap();
    assert!(
        crate::sim::movement::air_movement::is_high_flying(
            actor_entity,
            actor_status,
            sim.map.resolved_terrain.as_ref(),
            Some((&rules, &sim.interner)),
        ),
        "Process crosses208 after the periodic query"
    );
    sim.advance_live_object_turn(actor, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();
    assert_eq!(
        tag_dispatch_trace_for_test(&sim.trigger_runtime)
            .iter()
            .map(|(_, kind)| *kind)
            .collect::<Vec<_>>(),
        vec![59]
    );
    assert!(global_variables(&sim.trigger_runtime)[7]);
    // A real PerCell Arrival is a separate caller even at the same frame.
    sim.per_cell_process(
        actor,
        crate::sim::movement::PerCellReason::Arrival,
        &rules,
        Some(&registry),
        &mut super::super::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        tag_dispatch_trace_for_test(&sim.trigger_runtime)
            .iter()
            .map(|(_, kind)| *kind)
            .collect::<Vec<_>>(),
        vec![59, 1, 59]
    );
}
