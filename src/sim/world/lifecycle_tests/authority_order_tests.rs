//! Lifecycle authority ordering tests: reveal, logic-vector membership,
//! conceal and uninit commit their steps in native order, and the ordered
//! drain removes entities and anims together.

use super::*;
use crate::sim::world::lifecycle::conceal_particle_system;
#[test]
fn lifecycle_authority_reveal_mark_failure_keeps_adjusted_coords_alive_limbo() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);

    assert_eq!(
        sim.try_reveal_entity(1, request(10, 20, PlacementEvidence::MarkFailed)),
        RevealOutcome::Failed(RevealFailure::MarkFailed)
    );
    let (entity, status) = sim.substrate.entities.get_with_status(1).unwrap();
    assert_eq!(
        (
            entity.position.rx(),
            entity.position.ry(),
            entity.position.z()
        ),
        (10, 20, 2)
    );
    assert!(status.is_object_alive());
    assert!(status.in_limbo());
    assert!(!status.cell_marked());
    assert!(!sim.in_logic_vector(entity.stable_id()));
    assert_eq!(
        *sim.lifecycle_test_events,
        vec![
            LifecycleTestEvent::RevealLimboCleared,
            LifecycleTestEvent::RevealCoordinatesCommitted,
            LifecycleTestEvent::MarkPut,
        ]
    );
}

#[test]
fn lifecycle_authority_reveal_early_reject_commits_nothing() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    let before = sim.substrate.entities.get(1).unwrap().position;

    assert_eq!(
        sim.try_reveal_entity(1, request(10, 20, PlacementEvidence::RejectedEarly)),
        RevealOutcome::Failed(RevealFailure::RejectedEarly)
    );
    let (entity, status) = sim.substrate.entities.get_with_status(1).unwrap();
    assert_eq!(
        (entity.position.rx(), entity.position.ry()),
        (before.rx(), before.ry())
    );
    assert!(status.in_limbo());
    assert!(sim.lifecycle_test_events.is_empty());
}

#[test]
fn lifecycle_authority_reveal_rejects_an_already_marked_limbo_object() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    let before = sim.substrate.entities.get(1).unwrap().position;
    sim.substrate
        .entities
        .status_mut_for_test(1)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);

    assert_eq!(
        sim.try_reveal_entity(1, request(10, 20, PlacementEvidence::MarkSucceeded)),
        RevealOutcome::Failed(RevealFailure::RejectedEarly)
    );
    let (entity, status) = sim.substrate.entities.get_with_status(1).unwrap();
    assert_eq!(
        (entity.position.rx(), entity.position.ry()),
        (before.rx(), before.ry())
    );
    assert!(status.in_limbo());
    assert!(status.cell_marked());
    assert!(sim.lifecycle_test_events.is_empty());
}

#[test]
fn lifecycle_authority_logic_append_failure_leaves_the_object_unscheduled() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    sim.substrate.logic.force_next_insert_failure_for_test();
    assert!(!sim.register_live_object(1));
    assert!(sim.live_object_order_snapshot().is_empty());
    assert!(sim.substrate.entities.contains(1) && !sim.in_logic_vector(1));
    assert!(sim.lifecycle_test_events.is_empty());
    assert!(sim.register_live_object(1));
    assert_eq!(sim.live_object_order_snapshot(), vec![1]);
}

#[test]
fn particle_registration_is_idempotent_before_and_after_order_restore() {
    let mut sim = Simulation::new();
    insert_particle_system(&mut sim, 7);
    for _ in 0..2 {
        assert!(sim.reveal_particle_system(7));
        assert!(sim.in_logic_vector(7));
        assert_eq!(sim.live_object_order_snapshot(), vec![7]);
    }
    sim.set_logic_order_for_test(vec![7]);
    assert!(sim.in_logic_vector(7));
    assert!(sim.reveal_particle_system(7));
    assert_eq!(sim.live_object_order_snapshot(), vec![7]);
    sim.object_stores_for_test().debug_assert_membership();

    assert!(conceal_particle_system(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        7
    ));
    assert!(sim.substrate.particle_systems.contains_key(7));
    assert!(!sim.in_logic_vector(7));
    assert!(sim.live_object_order_snapshot().is_empty());
}

#[test]
fn lifecycle_authority_uninit_removal_boundary_sees_alive_marked_target() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    let _ = sim.reveal(1);
    sim.lifecycle_test_events.clear();

    sim.uninit(1);
    let removal = sim
        .lifecycle_test_events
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
        .expect("removal boundary");
    let conceal = sim
        .lifecycle_test_events
        .iter()
        .position(|event| *event == LifecycleTestEvent::ConcealDeselected)
        .expect("common Conceal");
    assert!(removal < conceal);
}

#[test]
fn replacing_turn_order_updates_every_lookup() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Unit);
    insert_anim(&mut sim, 3, false);
    insert_particle_system(&mut sim, 4);

    for order in [vec![3, 4, 1], vec![2]] {
        sim.set_logic_order_for_test(order.clone());
        assert_eq!(sim.live_object_order_snapshot(), order);
        for id in 1..=4 {
            assert!(sim.object_stores_for_test().get(id).is_some());
            assert_eq!(sim.in_logic_vector(id), order.contains(&id));
        }
        sim.object_stores_for_test().debug_assert_membership();
    }
}
