//! Uninit and pointer expiry tests: transport cargo teardown, the global
//! pointer expiry walk over targets, navigation and particle links, and
//! duplicate uninit handling.

use super::*;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::world::lifecycle::reveal_particle_system;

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

    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(2)));
    let listener = sim.substrate.entities.get_mut(1).unwrap();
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
    assert!(sim.substrate.entities.attack_target_of(1).is_none());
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

    sim.substrate
        .entities
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(2)));
    let (listener, mission) = sim.substrate.entities.get_mut_with_mission(1).unwrap();
    listener
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Entity(3)));
    listener
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::Cell { rx: 7, ry: 8 }));
    mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Attack),
        suspended: MissionId::from_known(MissionType::Guard),
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 100,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(100),
    });
    sim.substrate
        .entities
        .passive_scan_mut_for_test(1)
        .unwrap()
        .timer_mut_for_test()
        .arm(100, 20);

    let mut expected_rng = sim.scenario_rng.clone();
    let delay = expected_rng.next_range_u32_inclusive(4, 8);
    sim.uninit_with_rules(2, &rules);

    let (listener, listener_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
    let scan = sim.substrate.entities.passive_scan(1).unwrap();
    assert_eq!(scan.timer().start_frame(), 105);
    assert_eq!(scan.timer().duration(), delay);
    assert_eq!(
        listener_hot.mission().current(),
        MissionId::from_known(MissionType::Guard)
    );
    assert_eq!(listener_hot.mission().suspended(), MissionId::NONE);
    assert_eq!(
        sim.substrate.entities.attack_target_of(1),
        Some(TargetKind::Entity(3))
    );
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
fn completed_empty_smoke_limbo_clears_every_matching_techno_before_late_drain() {
    let mut sim = Simulation::new();
    for id in [1, 2, 3] {
        insert_entity(&mut sim, id, EntityCategory::Structure);
    }
    for id in [4, 5] {
        insert_particle_system(&mut sim, id);
        assert!(reveal_particle_system(
            &mut sim.substrate,
            &mut sim.lifecycle_test_events,
            id
        ));
    }
    sim.substrate
        .particle_systems
        .get_mut(4)
        .unwrap()
        .set_owner_entity_for_test(Some(1));
    for (id, smoke_id) in [(1, 4), (2, 4), (3, 5)] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .damage_smoke_system_id
            .set_for_test(Some(smoke_id));
    }
    let rng = [
        sim.scenario_rng.native_state_hex(),
        sim.main_rng.native_state_hex(),
        sim.mapgen_rng.native_state_hex(),
    ];

    sim.retire_particle_system(4, super::UninitContext::default());
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .damage_smoke_system_id
            .system(),
        Some(4)
    );
    assert!(sim.substrate.pending_delete.is_empty());

    let system = sim.substrate.particle_systems.get_mut(4).unwrap();
    system.set_done_spawning_for_test(true);
    system
        .particles_mut_for_test()
        .push(crate::sim::particles::Particle::test_fixture(
            crate::rules::particle_type::ParticleTypeId(0),
            IVec3::ZERO,
        ));
    sim.retire_particle_system(4, super::UninitContext::default());
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .damage_smoke_system_id
            .system(),
        Some(4)
    );
    assert!(sim.substrate.pending_delete.is_empty());

    sim.substrate
        .particle_systems
        .get_mut(4)
        .unwrap()
        .particles_mut_for_test()
        .clear();
    sim.lifecycle_test_events.clear();
    sim.retire_particle_system(4, super::UninitContext::default());

    for id in [1, 2] {
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .damage_smoke_system_id
                .system(),
            None,
            "the expiry callback clears every exact match, not only the producer"
        );
    }
    assert_eq!(
        sim.substrate
            .entities
            .get(3)
            .unwrap()
            .seldom
            .damage_smoke_system_id
            .system(),
        Some(5)
    );
    let system = sim.substrate.particle_systems.get(4).unwrap();
    assert!(!system.alive());
    assert!(system.in_limbo());
    assert!(!sim.in_logic_vector(system.stable_id()));
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![4]);
    assert_eq!(sim.substrate.display.layer_of(4), None);
    let visited = sim
        .lifecycle_test_events
        .iter()
        .filter_map(|event| match event {
            LifecycleTestEvent::UninitRemovalListenerVisited {
                expired_id: 4,
                listener_id,
                target_alive,
                target_in_limbo,
            } => Some((*listener_id, *target_alive, *target_in_limbo)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        visited,
        vec![
            (1, true, false),
            (2, true, false),
            (3, true, false),
            (4, true, false),
            (5, true, false)
        ]
    );

    sim.retire_particle_system(4, super::UninitContext::default());
    assert_eq!(
        sim.substrate.pending_delete.object_ids(),
        vec![4],
        "the Alive gate prevents repeat AI retirement"
    );
    sim.lifecycle_test_events.clear();
    sim.process_pending_delete();
    assert!(sim.substrate.particle_systems.get(4).is_none());
    assert_eq!(
        sim.substrate
            .entities
            .get(3)
            .unwrap()
            .seldom
            .damage_smoke_system_id
            .system(),
        Some(5)
    );
    assert!(
        sim.lifecycle_test_events.iter().any(|event| matches!(
            event,
            LifecycleTestEvent::UninitRemovalListenerVisited {
                expired_id: 4,
                target_alive: false,
                target_in_limbo: true,
                ..
            }
        )),
        "the physical destructor repeats the shared expiry callback after Limbo"
    );
    assert_eq!(
        [
            sim.scenario_rng.native_state_hex(),
            sim.main_rng.native_state_hex(),
            sim.mapgen_rng.native_state_hex(),
        ],
        rng,
    );
}

// Ares simulates this Smoke system itself (hooks 0x62DF05, 0x62FD60) and
// builds no ParticleClass children.
#[test]
fn particle_system_physical_disposal_removes_retained_child_air_entries() {
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[Particles]\n0=Smoke\n[Smoke]\nBehavesLike=Smoke\nMaxEC=80\n\
             [ParticleSystems]\n0=SmokeSys\n[SmokeSys]\nBehavesLike=Smoke\nHoldsWhat=Smoke\n",
        ))
        .unwrap();
    let mut sim = Simulation::new();
    let system_id = spawn_particle_system(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.alpha_shapes,
        crate::rules::particle_system_type::ParticleSystemTypeId(0),
        IVec3::new(500, 700, 90),
        None,
        None,
        IVec3::ZERO,
        None,
        &rules,
    )
    .unwrap();
    assert!(crate::sim::particles::system_ai::tick_particle_system(
        &mut sim,
        &rules,
        system_id,
        crate::sim::world::UninitContext::new(&rules)
    ));
    let child_id = sim.particle_systems().get(system_id).unwrap().particles()[0].stable_id();
    assert_eq!(
        sim.substrate.display.layer_of(child_id),
        Some(super::display_layers::DisplayLayer::AIR)
    );
    assert!(!sim.live_object_order_snapshot().contains(&child_id));
    let rng = [
        sim.scenario_rng.native_state_hex(),
        sim.main_rng.native_state_hex(),
        sim.mapgen_rng.native_state_hex(),
    ];

    sim.finalize_and_remove_common(system_id, super::UninitContext::new(&rules), 1);

    assert!(sim.substrate.particle_systems.get(system_id).is_none());
    assert_eq!(sim.substrate.display.layer_of(system_id), None);
    assert_eq!(sim.substrate.display.layer_of(child_id), None);
    assert!(!sim.live_object_order_snapshot().contains(&system_id));
    assert_eq!(
        [
            sim.scenario_rng.native_state_hex(),
            sim.main_rng.native_state_hex(),
            sim.mapgen_rng.native_state_hex(),
        ],
        rng
    );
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

/// Whether a ship with `SensorsSight=` (or without) keeps a target of `house`
/// when that goes out of sight. Losing it cuts the ship's scan timer short.
fn keeps_a_departed(house: &str, phobos: bool, sensors: u8, target: &str, gone: bool) -> bool {
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(
        &crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[VehicleTypes]\n0=SUB\n1=SQD\n[BuildingTypes]\n0=HUT\n\
             [SUB]\nStrength=600\nArmor=heavy\nSight=5\nSensorsSight={sensors}\n\
             [SQD]\nStrength=200\nArmor=heavy\nSight=5\n\
             [HUT]\nStrength=200\nArmor=wood\n"
        )),
    )
    .unwrap();
    rules.set_phobos_for_test(phobos);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 11);
    sim.fog = crate::sim::vision::FogState::new(32, 32);
    let hunter = sim
        .spawn_object("SUB", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let prey = sim.spawn_object(target, house, 12, 10, 0, &rules).unwrap();
    let house = sim.substrate.entities.get(hunter).unwrap().owner();
    assert_eq!(sim.fog.has_sensor_for_house(house, 12, 10), sensors > 0);
    sim.substrate
        .entities
        .attack_target_mut_for_test(hunter)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(prey)));
    sim.session.set_binary_frame_for_test(105);
    sim.substrate
        .entities
        .passive_scan_mut_for_test(hunter)
        .unwrap()
        .timer_mut_for_test()
        .arm(100, 30);
    if gone {
        sim.uninit_with_rules(prey, &rules);
    } else {
        let _ = sim.techno_limbo_with_rules(prey, &rules);
    }
    let kept = sim.substrate.entities.attack_target_of(hunter) == Some(TargetKind::Entity(prey));
    let scan = sim.substrate.entities.passive_scan(hunter).unwrap();
    assert_eq!(scan.timer().start_frame() == 100, kept);
    kept
}

/// Phobos (hook at `0x005F530B`) has a unit that leaves the map alive, such as
/// a squid that grabs a ship, announce that it is only out of sight, so ships
/// that detect it keep it as their target.
#[test]
fn with_phobos_a_unit_that_leaves_the_map_stays_the_target_of_who_detects_it() {
    assert!(keeps_a_departed("Russians", true, 5, "SQD", false));
    assert!(!keeps_a_departed("Russians", false, 5, "SQD", false));
    assert!(!keeps_a_departed("Russians", true, 0, "SQD", false));
    // A building is announced as removed, and so is a unit that is deleted.
    assert!(!keeps_a_departed("Russians", true, 5, "HUT", false));
    assert!(!keeps_a_departed("Russians", true, 5, "SQD", true));
    // One of its own house needs no sensors.
    assert!(keeps_a_departed("Americans", true, 0, "SQD", false));
    assert!(!keeps_a_departed("Americans", false, 0, "SQD", false));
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

/// A unit whose saved target is the one it is shooting, when that target
/// leaves the map alive (it boards a transport). The stock Restore
/// (`0x00707A51`) aims at it again; Ares' hook at 0x707A47 forgets it first,
/// and forgets no other saved target.
#[test]
fn ares_restores_no_attack_on_the_target_that_just_left() {
    for (ares, saved, restored) in [(false, 2, Some(2)), (true, 2, None), (true, 3, Some(3))] {
        let mut rules = receiver_authority_rules();
        rules.set_ares_for_test(ares);
        let mut sim = Simulation::with_seed(0x1234);
        for id in 1..=3 {
            insert_entity(&mut sim, id, EntityCategory::Unit);
        }
        let _ = sim.try_reveal_entity(2, request(9, 11, PlacementEvidence::MarkSucceeded));
        sim.substrate
            .entities
            .attack_target_mut_for_test(1)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(2)));
        let (listener, mission) = sim.substrate.entities.get_mut_with_mission(1).unwrap();
        listener
            .seldom
            .suspended_attack_target
            .set_for_test(Some(TargetKind::Entity(saved)));
        mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Attack),
            suspended: MissionId::from_known(MissionType::Hunt),
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        sim.techno_limbo_with_rules(2, &rules);
        let (listener, listener_hot) = sim.substrate.entities.get_with_hot(1).unwrap();
        assert_eq!(
            listener_hot.mission().current().known(),
            Some(MissionType::Hunt)
        );
        assert_eq!(
            sim.substrate.entities.attack_target_of(1),
            restored.map(TargetKind::Entity),
            "Ares {ares}, saved {saved}"
        );
        assert_eq!(
            listener.seldom.suspended_attack_target.target(),
            (saved == 3).then_some(TargetKind::Entity(3))
        );
    }
}
