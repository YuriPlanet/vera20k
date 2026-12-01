//! Uninit and pointer expiry tests: transport cargo teardown, the global
//! pointer expiry walk over targets, navigation and particle links, and
//! duplicate uninit handling.

use super::*;

#[test]
fn lifecycle_authority_transport_uninits_passengers_in_cargo_order_before_carrier_notify() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Infantry);
    insert_entity(&mut sim, 3, EntityCategory::Infantry);
    let _ = sim.reveal(1);
    let mut cargo = PassengerCargo::new(5, 1.0);
    cargo.board_forced_chain(&[(2, 1.0)]);
    cargo.board_forced_chain(&[(3, 1.0)]);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::transport(cargo));
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
    sim.substrate
        .entities
        .get_mut(3)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
    sim.lifecycle_test_events.clear();

    sim.uninit(1);
    // Cargo list order is head-first: `CargoClass::AddPassenger @ 0x004733A0`
    // prepends, so the passenger boarded last (3) is walked first.
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![3, 2, 1]);
    let notify_order = sim
        .lifecycle_test_events
        .iter()
        .filter_map(|event| match event {
            LifecycleTestEvent::UninitRemovalNotifyBoundary { stable_id, .. } => Some(*stable_id),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(notify_order, vec![3, 2, 1]);
    assert!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .passenger_role()
            .is_none()
    );
    assert!(
        sim.substrate
            .entities
            .get(3)
            .unwrap()
            .passenger_role()
            .is_none()
    );
    let cargo = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .passenger_role()
        .cargo()
        .unwrap();
    assert!(cargo.passengers().is_empty());
    assert!(cargo.passenger_sizes().is_empty());
    assert_eq!(cargo.total_size(), 0);
    // A Unit's Cargo teardown has no Building occupant cursor to reset.
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .passenger_role()
            .occupants()
            .fire_index(),
        0
    );
}

#[test]
fn pointer_expiry_clears_live_target_and_navigation_refs() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Unit);
    let _ = sim.try_reveal_entity(2, request(9, 11, PlacementEvidence::MarkSucceeded));

    let listener = sim.substrate.entities.get_mut(1).unwrap();
    listener
        .attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    listener
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    listener
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::Object { id: 2 }));
    listener
        .navigation
        .set_nav_com_aux_for_test(Some(NavTargetRef::Object { id: 2 }));
    listener
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::Object { id: 2 }));
    listener.navigation.set_nav_queue_for_test(vec![
        NavTargetRef::Object { id: 2 },
        NavTargetRef::Cell { rx: 7, ry: 8 },
        NavTargetRef::Object { id: 2 },
    ]);
    sim.uninit(2);

    let listener = sim.substrate.entities.get(1).unwrap();
    assert!(listener.attack_target.target().is_none());
    assert!(listener.seldom.suspended_attack_target.target().is_none());
    assert!(listener.navigation.suspended_nav_com().is_none());
    assert!(listener.navigation.nav_com_aux().is_none());
    assert!(listener.navigation.nav_com().is_none());
    assert_eq!(
        listener.navigation.nav_queue(),
        vec![NavTargetRef::Cell { rx: 7, ry: 8 }]
    );
}

#[test]
fn target_expiry_rearms_passive_scan_and_restores_suspended_mission() {
    let rules = receiver_authority_rules();
    let mut sim = Simulation::with_seed(0x1234);
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Unit);
    insert_entity(&mut sim, 3, EntityCategory::Unit);
    let _ = sim.try_reveal_entity(2, request(9, 11, PlacementEvidence::MarkSucceeded));
    sim.session.set_binary_frame_for_test(105);

    let listener = sim.substrate.entities.get_mut(1).unwrap();
    listener
        .attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    listener
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Entity(3)));
    listener
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::Cell { rx: 7, ry: 8 }));
    listener.passive_scan.timer_mut_for_test().arm(100, 20);
    listener.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Attack),
        suspended: MissionId::from_known(MissionType::Guard),
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 100,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(100),
    });

    let mut expected_rng = sim.scenario_rng.clone();
    let delay = expected_rng.next_range_u32_inclusive(4, 8);
    sim.uninit_with_rules(2, &rules);

    let listener = sim.substrate.entities.get(1).unwrap();
    assert_eq!(listener.passive_scan.timer().start_frame(), 105);
    assert_eq!(listener.passive_scan.timer().duration(), delay);
    assert_eq!(
        listener.mission.current(),
        MissionId::from_known(MissionType::Guard)
    );
    assert_eq!(listener.mission.suspended(), MissionId::NONE);
    assert_eq!(listener.attack_target.target(), Some(TargetKind::Entity(3)));
    assert_eq!(
        listener.navigation.nav_com(),
        Some(NavTargetRef::Cell { rx: 7, ry: 8 })
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
}

#[test]
fn techno_spark_pointer_expiry_is_exact_and_independent_of_control() {
    use super::lifecycle::PointerExpiryControl;
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/welding.json");
    let rows: Vec<_> = native["lifecycle_cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["receiver"] == "owner" && row["input"]["expired"].is_string())
        .collect();
    assert_eq!(rows.len(), 4);
    for row in rows {
        let control = if row["input"]["removed"] == 0 {
            PointerExpiryControl::DetachAll
        } else {
            PointerExpiryControl::Uninit
        };
        let mut sim = Simulation::new();
        insert_entity(&mut sim, 3, EntityCategory::Unit);
        sim.substrate
            .entities
            .get_mut(3)
            .unwrap()
            .seldom
            .spark_particle_system
            .set_for_test(Some(1));
        let before = [
            sim.main_rng.native_state_hex(),
            sim.scenario_rng.native_state_hex(),
            sim.mapgen_rng.native_state_hex(),
        ];
        assert_eq!(row["before"]["spark_link"], "system");
        let expired = if row["input"]["expired"] == "system" {
            1
        } else {
            2
        };
        sim.notify_entity_pointer_expired(
            3,
            expired,
            None,
            true,
            1,
            false,
            None,
            control,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut super::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(3)
                .unwrap()
                .seldom
                .spark_particle_system
                .system()
                .map(|_| "system"),
            row["after"]["spark_link"].as_str()
        );
        assert_eq!(
            [
                sim.main_rng.native_state_hex(),
                sim.scenario_rng.native_state_hex(),
                sim.mapgen_rng.native_state_hex(),
            ],
            before
        );
        assert_eq!(row["rng_unchanged"], true);
    }
}

#[test]
fn expiring_mixed_size_passenger_updates_transport_total_exactly() {
    let mut sim = Simulation::new();
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    insert_entity(&mut sim, 2, EntityCategory::Infantry);
    insert_entity(&mut sim, 3, EntityCategory::Infantry);
    let mut cargo = PassengerCargo::new(5, 0.0);
    cargo.board_forced_chain(&[(2, 3.0)]);
    cargo.board_forced_chain(&[(3, 1.0)]);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::transport(cargo));
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
    sim.substrate
        .entities
        .get_mut(3)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));

    sim.uninit(2);

    let cargo = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .passenger_role()
        .cargo()
        .unwrap();
    assert_eq!(cargo.passengers(), vec![3]);
    assert_eq!(cargo.passenger_sizes(), vec![1.0]);
    assert_eq!(cargo.total_size(), 1);
}

#[test]
fn gsi_05_03_duplicate_uninit_repeats_direct_expiry_and_queue_but_finalizes_once() {
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    // As its construction would: Add_Tracking.
    crate::sim::house_tracking::HouseTracking::register_object(
        &mut sim.substrate,
        &mut sim.houses,
        1,
    );
    let _ = sim.reveal(1);

    sim.lifecycle_test_events.clear();
    sim.uninit(1);
    assert_eq!(
        sim.lifecycle_test_events
            .iter()
            .filter(|event| matches!(
                event,
                LifecycleTestEvent::UninitRemovalNotifyBoundary { stable_id: 1, .. }
            ))
            .count(),
        1
    );
    assert_eq!(
        sim.lifecycle_test_events
            .iter()
            .filter(|event| matches!(
                event,
                LifecycleTestEvent::ConcealDestroyNotifyBoundary { stable_id: 1, .. }
            ))
            .count(),
        1
    );
    assert_eq!(
        sim.lifecycle_test_events
            .iter()
            .filter(|event| matches!(
                event,
                LifecycleTestEvent::UninitRemovalListenerVisited { expired_id: 1, .. }
            ))
            .count(),
        2,
        "the first active UnInit performs its direct dispatch and Conceal's Destroy dispatch"
    );

    let repeat_start = sim.lifecycle_test_events.len();
    sim.uninit(1);
    let repeated_events = &sim.lifecycle_test_events[repeat_start..];
    // Removed_From_Game ran once (the first Limbo); the tracking waits for
    // the destructor at the drain.
    let tracking = sim.houses.get(&owner).unwrap().tracking();
    assert_eq!(tracking.active_for_test().0, 0);
    assert_eq!(tracking.units_for_test(), 1);
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .kill_record
            .is_recorded()
    );
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![1, 1]);
    let direct = repeated_events
        .iter()
        .position(|event| {
            *event
                == LifecycleTestEvent::UninitRemovalNotifyBoundary {
                    stable_id: 1,
                    object_alive: false,
                    cell_marked: false,
                    resolvable: true,
                }
        })
        .expect("repeat UnInit direct expiry boundary");
    let direct_listener = repeated_events
        .iter()
        .position(|event| {
            *event
                == LifecycleTestEvent::UninitRemovalListenerVisited {
                    expired_id: 1,
                    listener_id: 1,
                    target_alive: false,
                    target_in_limbo: true,
                }
        })
        .expect("repeat UnInit direct expiry dispatch");
    let conceal_return = repeated_events
        .iter()
        .position(|event| {
            *event
                == LifecycleTestEvent::ConcealAlreadyLimboReturn {
                    stable_id: 1,
                    object_alive: false,
                    resolvable: true,
                }
        })
        .expect("repeat Limbo reached Conceal's InLimbo return");
    assert!(direct < direct_listener && direct_listener < conceal_return);
    let alive_clear = repeated_events
        .iter()
        .position(|event| *event == LifecycleTestEvent::UninitAliveCleared { stable_id: 1 })
        .expect("repeat UnInit clears Alive");
    let queued = repeated_events
        .iter()
        .position(|event| *event == LifecycleTestEvent::PendingDeleteQueued { stable_id: 1 })
        .expect("repeat UnInit queues deletion");
    assert!(conceal_return < alive_clear && alive_clear < queued);
    assert_eq!(
        repeated_events
            .iter()
            .filter(|event| matches!(
                event,
                LifecycleTestEvent::UninitAliveCleared { stable_id: 1 }
            ))
            .count(),
        1
    );
    assert_eq!(
        repeated_events
            .iter()
            .filter(|event| matches!(
                event,
                LifecycleTestEvent::PendingDeleteQueued { stable_id: 1 }
            ))
            .count(),
        1
    );
    assert_eq!(
        repeated_events
            .iter()
            .filter(|event| matches!(
                event,
                LifecycleTestEvent::UninitRemovalListenerVisited { expired_id: 1, .. }
            ))
            .count(),
        1,
        "the repeated UnInit adds exactly one direct expiry dispatch"
    );
    assert!(
        !repeated_events.iter().any(|event| matches!(
            event,
            LifecycleTestEvent::ConcealDestroyNotifyBoundary { stable_id: 1, .. }
        )),
        "Conceal's InLimbo return occurs before Destroy"
    );

    sim.lifecycle_test_events.clear();
    sim.process_pending_delete();
    assert!(!sim.substrate.entities.contains(1));
    assert!(sim.substrate.pending_delete.is_empty());
    assert_eq!(
        *sim.lifecycle_test_events,
        vec![
            LifecycleTestEvent::PendingDeleteDrainStarted,
            LifecycleTestEvent::DeferredDeleteSelected {
                ticket: super::DeferredDeleteTicket::Object(1),
            },
            // The Unit destructor's own Limbo (`0x0073584F`), already in limbo.
            LifecycleTestEvent::ConcealAlreadyLimboReturn {
                stable_id: 1,
                object_alive: false,
                resolvable: true,
            },
            LifecycleTestEvent::UninitRemovalListenerVisited {
                expired_id: 1,
                listener_id: 1,
                target_alive: false,
                target_in_limbo: true,
            },
            LifecycleTestEvent::FinalizedCommon { stable_id: 1 },
        ]
    );
}

/// UnInit records the destruction once; the tracking leaves with the
/// destructor at the drain, once however often the object was queued.
#[test]
fn lifecycle_authority_uninit_records_once_and_the_drain_removes_the_tracking() {
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    insert_entity(&mut sim, 1, EntityCategory::Unit);
    crate::sim::house_tracking::HouseTracking::register_object(
        &mut sim.substrate,
        &mut sim.houses,
        1,
    );

    sim.uninit(1);
    sim.uninit(1);
    assert_eq!(
        sim.houses.get(&owner).unwrap().tracking().units_for_test(),
        1
    );
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .kill_record
            .is_recorded()
    );
    sim.flush_pending_delete();
    assert_eq!(
        sim.houses.get(&owner).unwrap().tracking().units_for_test(),
        0
    );
}
