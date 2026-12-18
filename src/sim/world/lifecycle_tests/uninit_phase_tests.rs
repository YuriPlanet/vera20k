//! Death-phase boundary tests: logical UnInit leaves the dead row in its
//! store until the frame-tail pending-delete drain physically removes it.

use super::*;

#[test]
fn uninit_keeps_logically_dead_entity_until_pending_delete_drain() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
    assert!(sim.in_logic_vector(1));
    let target = TargetKind::Entity(1);
    assert!(crate::sim::combat::target_present(
        Some(target),
        &sim.substrate.entities,
        &sim.terrain_objects
    ));

    sim.lifecycle_test_events.clear();
    sim.uninit(1);

    // Phase 1, logical death: the row stays resolvable for destructor
    // callbacks, but no live-object pass treats it as a live subject.
    let (_, status) = sim
        .substrate
        .entities
        .get_with_status(1)
        .expect("logically dead row remains until the pending-delete drain");
    assert!(!status.is_object_alive());
    assert!(status.is_dying());
    assert!(!status.is_active());
    assert!(!status.is_live_on_map(true));
    assert!(!status.reachable_in_cell_list(true));
    assert!(!sim.substrate.entities.is_ai_alive(1));
    assert!(!sim.substrate.entities.mission_handler_due(1, 0));
    assert!(!sim.in_logic_vector(1));
    assert!(sim.object_is_pending_delete(1));
    assert!(!crate::sim::combat::target_present(
        Some(target),
        &sim.substrate.entities,
        &sim.terrain_objects
    ));

    let events = &sim.lifecycle_test_events;
    let removal = events
        .iter()
        .position(|event| {
            matches!(
                *event,
                LifecycleTestEvent::UninitRemovalNotifyBoundary {
                    stable_id: 1,
                    object_alive: true,
                    cell_marked: true,
                    resolvable: true,
                }
            )
        })
        .expect("UnInit pre-hook runs before logical death");
    let alive_cleared = events
        .iter()
        .position(|event| *event == LifecycleTestEvent::UninitAliveCleared { stable_id: 1 })
        .expect("logical death clears Alive");
    let queued = events
        .iter()
        .position(|event| *event == LifecycleTestEvent::PendingDeleteQueued { stable_id: 1 })
        .expect("logical death queues pending delete");
    assert!(removal < alive_cleared);
    assert!(alive_cleared < queued);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, LifecycleTestEvent::DeferredDeleteSelected { .. }))
    );

    // Phase 2, physical removal: the single drain finalizes the dead row once.
    sim.process_pending_delete();
    assert!(sim.substrate.entities.get(1).is_none());
    assert!(!sim.object_is_pending_delete(1));
    let events = &sim.lifecycle_test_events;
    let selected = events
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::DeferredDeleteSelected {
                    ticket: DeferredDeleteTicket::Object(1)
                }
            )
        })
        .expect("drain selects the queued death");
    let finalized = events
        .iter()
        .position(|event| *event == LifecycleTestEvent::FinalizedCommon { stable_id: 1 })
        .expect("destructor finalizes the removed object");
    assert!(queued < selected);
    assert!(selected < finalized);
}
