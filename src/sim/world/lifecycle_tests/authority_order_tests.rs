//! Lifecycle authority ordering tests: reveal, logic-vector membership,
//! conceal and uninit commit their steps in native order, and the ordered
//! drain removes entities and anims together.

use super::*;
use crate::sim::world::lifecycle::conceal_particle_system;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::register_live_object;
use crate::sim::world::lifecycle::reveal_particle_system;
use crate::sim::world::sim_navigation_rebuild::rebuild_logic_membership;
use crate::sim::world::sim_object_admission::debug_assert_logic_membership_consistent;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_object_admission::set_logic_order_for_test;

#[cfg(tests_sim_world_c_o)]
#[test]
fn lifecycle_authority_reveal_mark_failure_keeps_adjusted_coords_alive_limbo() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);

    assert_eq!(
        sim.try_reveal_entity(1, request(10, 20, PlacementEvidence::MarkFailed)),
        RevealOutcome::Failed(RevealFailure::MarkFailed)
    );
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        (
            entity.position.rx(),
            entity.position.ry(),
            entity.position.z()
        ),
        (10, 20, 2)
    );
    assert!(entity.lifecycle.object_alive());
    assert!(entity.lifecycle.in_limbo());
    assert!(!entity.lifecycle.cell_marked());
    assert!(!entity.seldom.in_logic_vector.is_member());
    assert_eq!(
        *sim.lifecycle_test_events,
        vec![
            LifecycleTestEvent::RevealLimboCleared,
            LifecycleTestEvent::RevealCoordinatesCommitted,
            LifecycleTestEvent::MarkPut,
        ]
    );
}

#[cfg(tests_sim_world_c_o)]
#[test]
fn lifecycle_authority_reveal_early_reject_commits_nothing() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    let before = sim.substrate.entities.get(1).unwrap().position;

    assert_eq!(
        sim.try_reveal_entity(1, request(10, 20, PlacementEvidence::RejectedEarly)),
        RevealOutcome::Failed(RevealFailure::RejectedEarly)
    );
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        (entity.position.rx(), entity.position.ry()),
        (before.rx(), before.ry())
    );
    assert!(entity.lifecycle.in_limbo());
    assert!(sim.lifecycle_test_events.is_empty());
}

#[cfg(tests_sim_world_c_o)]
#[test]
fn lifecycle_authority_reveal_rejects_an_already_marked_limbo_object() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    let before = sim.substrate.entities.get(1).unwrap().position;
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .lifecycle
        .set_cell_marked_for_test(true);

    assert_eq!(
        sim.try_reveal_entity(1, request(10, 20, PlacementEvidence::MarkSucceeded)),
        RevealOutcome::Failed(RevealFailure::RejectedEarly)
    );
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        (entity.position.rx(), entity.position.ry()),
        (before.rx(), before.ry())
    );
    assert!(entity.lifecycle.in_limbo());
    assert!(entity.lifecycle.cell_marked());
    assert!(sim.lifecycle_test_events.is_empty());
}

#[cfg(tests_sim_world_c_o)]
#[test]
fn lifecycle_authority_logic_append_failure_leaves_flag_clear() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    sim.substrate.logic.force_next_insert_failure_for_test();

    register_live_object(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        1,
    );
    assert!(sim.live_object_order_snapshot().is_empty());
    assert!(
        !sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .in_logic_vector
            .is_member()
    );
    assert!(sim.lifecycle_test_events.is_empty());
}

#[cfg(tests_sim_world_c_o)]
#[test]
fn particle_logic_membership_uses_the_object_local_guard_and_rebuilds_it() {
    let mut sim = Simulation::new();
    insert_particle_system(&mut sim, 7);

    assert!(reveal_particle_system(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        7
    ));
    assert!(
        sim.substrate
            .particle_systems
            .get(7)
            .unwrap()
            .in_logic_vector()
    );
    assert_eq!(sim.live_object_order_snapshot(), vec![7]);

    assert!(reveal_particle_system(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        7
    ));
    assert_eq!(sim.live_object_order_snapshot(), vec![7]);

    sim.substrate
        .particle_systems
        .get_mut(7)
        .unwrap()
        .set_in_logic_vector_for_test(false);
    rebuild_logic_membership(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
    );
    assert!(
        sim.substrate
            .particle_systems
            .get(7)
            .unwrap()
            .in_logic_vector()
    );
    debug_assert_logic_membership_consistent(
        &sim.substrate.logic,
        &sim.substrate.entities,
        &sim.substrate.anims,
        &sim.substrate.voxel_anims,
        &sim.substrate.spotlights,
        &sim.substrate.particle_systems,
        &sim.terrain_objects,
        &sim.projectiles,
        &sim.waves,
        sim.map.smudge_grid.as_ref(),
    );

    assert!(conceal_particle_system(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        7
    ));
    assert!(
        !sim.substrate
            .particle_systems
            .get(7)
            .unwrap()
            .in_logic_vector()
    );
    assert!(sim.live_object_order_snapshot().is_empty());
}

#[cfg(tests_sim_world_c_o)]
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

#[cfg(tests_sim_world_c_o)]
#[test]
fn lifecycle_authority_set_logic_order_for_test_synchronizes_all_membership_flags() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Unit);
    insert_anim(&mut sim, 3, false);
    insert_particle_system(&mut sim, 4);

    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        vec![3, 4, 1],
    );
    assert_eq!(sim.live_object_order_snapshot(), vec![3, 4, 1]);
    assert!(sim.substrate.anims.get(3).unwrap().in_logic_vector());
    assert!(
        sim.substrate
            .particle_systems
            .get(4)
            .unwrap()
            .in_logic_vector()
    );
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .in_logic_vector
            .is_member()
    );
    assert!(
        !sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .in_logic_vector
            .is_member()
    );
    debug_assert_logic_membership_consistent(
        &sim.substrate.logic,
        &sim.substrate.entities,
        &sim.substrate.anims,
        &sim.substrate.voxel_anims,
        &sim.substrate.spotlights,
        &sim.substrate.particle_systems,
        &sim.terrain_objects,
        &sim.projectiles,
        &sim.waves,
        sim.map.smudge_grid.as_ref(),
    );

    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.map.smudge_grid.as_ref(),
        vec![2],
    );
    assert_eq!(sim.live_object_order_snapshot(), vec![2]);
    assert!(!sim.substrate.anims.get(3).unwrap().in_logic_vector());
    assert!(
        !sim.substrate
            .particle_systems
            .get(4)
            .unwrap()
            .in_logic_vector()
    );
    assert!(
        !sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .in_logic_vector
            .is_member()
    );
    assert!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .in_logic_vector
            .is_member()
    );
    debug_assert_logic_membership_consistent(
        &sim.substrate.logic,
        &sim.substrate.entities,
        &sim.substrate.anims,
        &sim.substrate.voxel_anims,
        &sim.substrate.spotlights,
        &sim.substrate.particle_systems,
        &sim.terrain_objects,
        &sim.projectiles,
        &sim.waves,
        sim.map.smudge_grid.as_ref(),
    );
}
