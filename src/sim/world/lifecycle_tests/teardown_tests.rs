//! Destruction teardown tests: constructor-complete Foot destructors, the
//! deferred delete queue, receiver fatal limbo and the smudge clearing a
//! dying structure performs.

use super::*;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;

#[test]
fn building_destructor_power_owner_uses_unsampled_health_and_game_state_gate() {
    use crate::sim::power_system::PowerState;

    for (game_state, expected_dirty) in [(1, true), (0, false)] {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        insert_entity(&mut sim, 1, EntityCategory::Structure);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.health.set_for_test(100);
        assert!(entity.sample_building_health_for_power());
        entity.health.set_for_test(40);
        sim.power_states
            .map_mut_for_test()
            .insert(owner, PowerState::settled_for_test());

        sim.finalize_and_remove_common(1, super::UninitContext::default(), game_state);

        let power = &sim.power_states[&owner];
        assert_eq!(power.power_recheck_for_test(), expected_dirty);
        assert!(!power.radar_recheck_for_test());
    }
}

#[test]
fn deferred_queue_indexes_and_saved_continuation_handle_twenty_thousand_identities() {
    use super::{DeferredDeleteQueue, DeferredDeleteTicket};
    use std::hash::Hasher;

    // Native725C70 ordering is pinned by the mixed executable histories in
    // trigger_runtime_native_tests. This protects the representation at the
    // target scale: holes, duplicates and later appends cross every index
    // growth boundary, then the serialized order must resume identically.
    let mut queue = DeferredDeleteQueue::default();
    for id in 0..20_000 {
        queue.queue_object(id);
        if id % 13 == 0 {
            queue.queue_object(id);
        }
    }
    for id in (0..20_000).step_by(3) {
        queue.remove_object(id);
    }
    queue.queue_tag(31);
    queue.queue_trigger(47);
    queue.queue_overlay(20_001).unwrap();
    queue.assert_consistent_for_test();
    let bytes = save_codec::serialize(&queue).unwrap();
    let mut restored: DeferredDeleteQueue = save_codec::deserialize(&bytes).unwrap();
    restored.assert_consistent_for_test();
    assert_eq!(queue, restored);

    for id in 20_002..40_002 {
        queue.queue_object(id);
        restored.queue_object(id);
        if id % 7 == 0 {
            queue.remove_object(id - 20_002);
            restored.remove_object(id - 20_002);
        }
    }
    queue.remove(DeferredDeleteTicket::Tag(31));
    restored.remove(DeferredDeleteTicket::Tag(31));
    queue.finish_drain();
    restored.finish_drain();
    queue.assert_consistent_for_test();
    restored.assert_consistent_for_test();
    assert_eq!(queue, restored);
    assert_eq!(
        save_codec::serialize(&queue).unwrap(),
        save_codec::serialize(&restored).unwrap()
    );
    let hash = |queue: &DeferredDeleteQueue| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        queue.hash_state(&mut hasher);
        hasher.finish()
    };
    assert_eq!(hash(&queue), hash(&restored));
}

#[test]
fn receiver_fatal_limbo_clears_elevated_ground_occupation() {
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 16, 16, 4, None);
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    assert!(matches!(
        sim.try_reveal_entity(1, common_raw_request(3, 4, 4, 128, 128)),
        RevealOutcome::Revealed { .. }
    ));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0x20);
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0);

    commit_receiver_authority_lethal_hit(&mut sim, 1);

    assert!(sim.substrate.entities.get(1).unwrap().lifecycle.in_limbo());
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(3, 4),
        0,
        "fatal Limbo must clear the elevated ground plane marked by Reveal"
    );
}

#[test]
fn receiver_fatal_limbo_clears_sparse_map_dummy_reservation() {
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 16, 16, 0, None);
    let allocated: Vec<_> = (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .filter(|&cell| cell != (9, 9))
        .collect();
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .test_set_native_allocated_cells(&allocated);
    insert_reservation_building(&mut sim, 41, "Americans", 10, 10, &"1x1".into(), 1);
    assert!(matches!(
        sim.try_reveal_entity(41, common_raw_request(10, 10, 0, 128, 128)),
        RevealOutcome::Revealed { .. }
    ));
    assert_ne!(sim.substrate.base_reservations.dummy_mask(), 0);

    commit_receiver_authority_lethal_hit(&mut sim, 41);

    assert!(sim.substrate.entities.get(41).unwrap().lifecycle.in_limbo());
    assert_eq!(
        sim.substrate.base_reservations.dummy_mask(),
        0,
        "fatal Limbo must resolve the same sparse-map CellClass identity as Reveal"
    );
}

#[test]
fn uninit_clears_aircraft_bridge_occupation() {
    let mut sim = Simulation::new();
    install_common_raw_terrain(&mut sim, 8, 8, 1, Some((3, 4)));
    install_fly_aircraft(&mut sim, 1, SimFixed::from_num(0));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_on_bridge(true);
    assert!(matches!(
        sim.try_reveal_entity(1, common_raw_request(3, 4, 5, 128, 128)),
        RevealOutcome::Revealed { .. }
    ));
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0x40);

    // UnInit itself, not Aircraft ReceiveDamage: fatal Aircraft damage
    // starts a crash and does not immediately UnInit.
    sim.uninit_with_context(1, super::UninitContext::default());

    assert!(sim.substrate.entities.get(1).unwrap().lifecycle.in_limbo());
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(3, 4), 0);
}

#[test]
fn gsi_04_11_structure_mark_clears_full_smudge_footprints_and_refinery_hole() {
    let mut sim = Simulation::with_seed(1);
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[SmudgeTypes]\n0=EMPTY\n1=TWO\n2=ONE\n3=DISTANT\n[TWO]\nWidth=2\nHeight=2\n",
        ))
        .unwrap();
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        crate::map::resolved_terrain::test_flat_ground_grid(16),
    );
    let stable_id = 41;
    insert_reservation_building(
        &mut sim,
        stable_id,
        "Americans",
        5,
        5,
        &"3x3Refinery".into(),
        0,
    );

    let mut grid = crate::sim::smudge_grid::SmudgeGrid::new(16, 16);
    for (rx, ry, frame_offset) in [(4, 5, 0), (5, 5, 1), (4, 6, 2), (5, 6, 3)] {
        grid.test_force_set(
            rx,
            ry,
            crate::sim::smudge_grid::SmudgeCell {
                type_id: Some(1),
                frame_offset,
            },
        );
    }
    grid.test_force_set(
        7,
        6,
        crate::sim::smudge_grid::SmudgeCell {
            type_id: Some(2),
            frame_offset: 0,
        },
    );
    grid.test_force_set(
        9,
        9,
        crate::sim::smudge_grid::SmudgeCell {
            type_id: Some(3),
            frame_offset: 0,
        },
    );
    let _ = grid.drain_dirty();
    sim.map.smudge_grid = Some(grid);

    assert!(matches!(
        sim.try_reveal_entity_with_context(
            stable_id,
            request(5, 5, PlacementEvidence::MarkSucceeded),
            super::UninitContext::new(&rules),
        ),
        RevealOutcome::Revealed { .. }
    ));

    let grid = sim.map.smudge_grid.as_ref().unwrap();
    for cell in [(4, 5), (5, 5), (4, 6), (5, 6), (7, 6)] {
        assert!(grid.cell(cell.0, cell.1).type_id.is_none(), "cell {cell:?}");
    }
    assert!(
        grid.cell(9, 9).type_id.is_some(),
        "a footprint outside the full refinery rectangle survives"
    );
    let expected = vec![(4, 5), (5, 5), (4, 6), (5, 6), (7, 6)];
    assert_eq!(sim.dirty_cells.tactical_for_test(), expected);
    assert!(sim.dirty_cells.radar().is_empty());
    assert_eq!(sim.dirty_cells.radar_generation(), 0);
    assert_eq!(grid.cell(5, 5).frame_offset, 1);
    assert_eq!(grid.cell(5, 6).frame_offset, 3);
}
