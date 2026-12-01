use super::*;
use crate::sim::house_state::HouseState;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::master_frame::pending_network_failure;
use crate::sim::world::network_commands::network_command_queues;
use crate::sim::world::network_commands::network_timing_host_house;
use crate::sim::world::sim_construction::resolve_type_handles;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_quit_requested_for_test;
use crate::sim::world::world_commands::can_issue_local_command;
use crate::sim::world::world_commands::encode_megamission_record;
use crate::sim::world::world_commands::encode_remove_player_record;

fn native_dolist_world() -> Simulation {
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Human");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    sim.session.set_game_mode(ScenarioGameMode::Wol);
    sim.session.install_network_timing(10);
    sim.session.game_options_mut_for_test().game_speed = 3;
    sim
}

#[test]
fn campaign_large_move_batch_reaches_every_actor_after_snapshot() {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    sim.session.set_game_mode(ScenarioGameMode::Campaign);
    sim.session.set_current_house_for_test(Some(owner));
    let actors: Vec<_> = (0..33)
        .flat_map(|y| (0..33).map(move |x| (x, y)))
        .filter_map(|(x, y)| {
            sim.spawn_object_with_overlay_registry(
                "PLANNER",
                "Americans",
                x,
                y,
                0,
                &rules,
                &registry,
            )
        })
        .take(300)
        .collect();
    assert_eq!(actors.len(), 300);
    let mut previous_destinations = Vec::new();
    // Two successive clicks must reach actors beyond both native limits (128/256).
    for (x, y) in [(19, 17), (10, 12)] {
        let commands: Vec<_> = actors
            .iter()
            .map(|&entity_id| {
                let record = encode_megamission_record(
                    &sim.substrate.entities,
                    &sim.session,
                    &sim.houses,
                    owner,
                    &Command::Move {
                        entity_id,
                        target_rx: x,
                        target_ry: y,
                    },
                )
                .unwrap();
                CommandEnvelope::synchronized(record, 0)
            })
            .collect();
        let mut expected: Vec<_> = commands
            .iter()
            .cloned()
            .map(QueuedCommand::from_envelope)
            .collect();
        assert!(issue_local_commands(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            commands
        ));
        let terrain = (*sim.resolved_terrain).clone();
        let path = (*sim.path_grid).clone();
        let saved = crate::util::save_codec::serialize(&sim).unwrap();
        sim = crate::util::save_codec::deserialize(&saved).unwrap();
        // Map-derived caches are rebuilt by the production save loader.
        *sim.resolved_terrain = terrain;
        *sim.path_grid = path;
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        // This test covers delivery, not the formation algorithm: ask its
        // production owner for the destinations the entire batch should get.
        adjust_staged_megamission_destinations(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            sim.zone_grid.as_ref(),
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            &mut expected,
            &rules,
            None,
        );
        let destinations: Vec<_> = expected
            .iter()
            .map(|command| {
                let record = command.record().expect("expected an encoded move");
                let crate::sim::command::MegaMissionOrder::Move { target_x, target_y } =
                    crate::sim::command::MegaMissionRecord::decode(record)
                        .unwrap()
                        .order
                else {
                    panic!("expected a move order");
                };
                Some(crate::sim::components::NavTargetRef::cell(
                    target_x as u16,
                    target_y as u16,
                ))
            })
            .collect();
        transfer_local_commands(
            &sim.session,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
        );
        let (executed, _) = sim.apply_due_commands(&[], &rules, 0, &mut Default::default());
        assert_eq!(executed, actors.len());
        for (index, &actor) in actors.iter().enumerate() {
            let actual = sim.entities().get(actor).unwrap().navigation.nav_com();
            assert_eq!(
                actual, destinations[index],
                "actor {actor}, click ({x}, {y})"
            );
            if !previous_destinations.is_empty() {
                assert_ne!(
                    actual, previous_destinations[index],
                    "actor {actor} retained the first click's destination"
                );
            }
        }
        previous_destinations = destinations;
        assert!(sim.pending_commands.is_empty());
    }
}

#[test]
fn full_campaign_queue_rejects_a_batch_without_accepting_a_prefix() {
    let mut sim = native_dolist_world();
    sim.session.set_game_mode(ScenarioGameMode::Campaign);
    let capacity = available_local_command_slots(
        &sim.session,
        &sim.houses,
        &sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
    );
    assert!(capacity >= 30_000, "a 30,000-unit click fits");
    let record = crate::sim::command::CommandRecord::encode(0xff, 0, 0, &[]).unwrap();
    let event = CommandEnvelope::synchronized(record, 0);
    assert!(issue_local_commands(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        std::iter::repeat_n(event.clone(), capacity - 1)
    ));
    assert!(!issue_local_commands(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        [event.clone(), event.clone()]
    ));
    assert_eq!(sim.pending_local_command_count(), capacity - 1);
    transfer_local_commands(
        &sim.session,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    );
    assert_eq!(
        available_local_command_slots(
            &sim.session,
            &sim.houses,
            &sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots
        ),
        1
    );
    assert!(issue_local_command(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        event.clone()
    ));
    transfer_local_commands(
        &sim.session,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    );
    assert_eq!(sim.pending_commands.native_len(), capacity);
    assert_eq!(sim.issue_local_command_receipt(event),LocalCommandAdmission::Capacity);
    assert_eq!(sim.pending_commands.native_len(),capacity);
    assert_eq!(sim.pending_local_command_count(),0);
}

#[test]
fn borrowed_execution_observer_reports_actual_timing_acceptance() {
    use crate::sim::command::{
        PROCESS_TIME_OPCODE, ProcessTimeRecord, TIMING_OPCODE, TimingRecord,
    };
    use std::cell::RefCell;
    use std::num::NonZeroU8;
    let mut sim = native_dolist_world();
    for (index, name) in [(1, "Publisher"), (2, "Unadmitted")] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, index, None, true, 0, 10));
    }
    network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    )
    .install_timing(1, NonZeroU8::new(5).unwrap(), [0, 1]);
    for house in [0, 1] {
        admit_native_command_record(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            TimingRecord {
                house_id: house,
                frame: 0,
                frames_per_second: if house == 1 { 45 } else { 60 },
                max_ahead: 10,
                frame_send_rate: NonZeroU8::new(5).unwrap(),
            }
            .encode()
            .unwrap(),
        );
    }
    for house in [0, 2] {
        admit_native_command_record(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            ProcessTimeRecord {
                house_id: house,
                frame: 0,
                milliseconds: 12,
            }
            .encode()
            .unwrap(),
        );
    }
    let observed = RefCell::new(Vec::new());
    let mut observer = |sim: &Simulation, record: &crate::sim::command::CommandRecord, applied| {
        observed.borrow_mut().push((
            record.opcode(),
            record.house_id(),
            applied,
            network_timing_host_house(&sim.session, &sim.houses),
            sim.session
                .network_command_timing()
                .unwrap()
                .frames_per_second(),
        ));
    };
    sim.advance_master_frame(
        &[],
        RuleSet::empty_for_test(),
        None,
        33,
        crate::sim::world::TickLane::Ordinary,
        false,
        &mut FrameEffects::default().with_command_applied(&mut observer),
    )
    .unwrap();
    let rows = observed.into_inner();
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .any(|row| row.0 == TIMING_OPCODE && row.1 == 0 && !row.2)
    );
    assert!(
        rows.iter()
            .any(|row| row.0 == PROCESS_TIME_OPCODE && row.1 == 0 && row.2)
    );
    assert!(
        rows.iter()
            .any(|row| row.0 == PROCESS_TIME_OPCODE && row.1 == 2 && !row.2)
    );
    assert!(
        rows.iter()
            .any(|row| *row == (TIMING_OPCODE, 1, true, Some(1), 45))
    );
    assert_eq!(
        sim.session
            .network_command_timing()
            .unwrap()
            .maximum_processing_millis([0]),
        Some(12)
    );
    assert_eq!(
        sim.session
            .network_command_timing()
            .unwrap()
            .maximum_processing_millis([2]),
        None
    );
}

#[test]
fn admitted_host_timing_retimes_future_events_and_resets_for_new_match() {
    use crate::sim::command::{CommandRecord, ProcessTimeRecord, TimingRecord};
    use std::num::NonZeroU8;
    let mut sim = native_dolist_world();
    let guest = sim.interner.intern("Host");
    sim.houses
        .register(HouseState::new(guest, 1, None, true, 0, 10));
    sim.session.install_network_timing(10);
    sim.session
        .install_network_command_timing(1, NonZeroU8::new(5).unwrap(), [0, 1]);
    sim.session.game_options_mut_for_test().fog_of_war = true;
    for (house_id, max_ahead) in [(0, 200), (1, 30)] {
        admit_native_command_record(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            TimingRecord {
                house_id,
                frame: 0,
                frames_per_second: 45,
                max_ahead,
                frame_send_rate: NonZeroU8::new(10).unwrap(),
            }
            .encode()
            .unwrap(),
        );
        admit_native_command_record(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            ProcessTimeRecord {
                house_id,
                frame: 0,
                milliseconds: 10 + house_id as u16,
            }
            .encode()
            .unwrap(),
        );
    }
    // A malformed zero-rate record cannot cause a divide-by-zero or clear the
    // valid host's window. The source0 TIMING above is likewise not authoritative.
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        CommandRecord::encode(0x20, 1, 0, &[0; 5]).unwrap(),
    );
    sim.admit_native_command_record(
        crate::sim::command::GameSpeedRecord {
            house_id: 0,
            frame: 5,
            speed: 6,
        }
        .encode()
        .unwrap(),
    );
    sim.advance_tick(&[], None, None, None, 33);
    assert_eq!(sim.session.network_max_ahead_frames(), Some(20));
    assert_eq!(sim.pending_commands.retime_window().bounds(), (0, 20));
    assert_eq!(
        sim.session
            .network_command_timing()
            .unwrap()
            .frames_per_second(),
        45
    );
    assert_eq!(
        sim.session
            .network_command_timing()
            .unwrap()
            .maximum_processing_millis([0, 1]),
        Some(11)
    );
    sim.advance_tick(&[], None, None, None, 33);
    assert!(sim.pending_commands.iter().any(|entry| {
        entry
            .record()
            .is_some_and(|record| record.opcode() == 0x0d && record.frame_stamp() == 20)
    }));
    assert_eq!(sim.session.game_options().game_speed, 3);
    let saved = crate::util::save_codec::serialize(&sim.session).unwrap();
    let restored: crate::sim::scenario_session::ScenarioSession =
        crate::util::save_codec::deserialize(&saved).unwrap();
    assert_eq!(
        restored.network_command_timing(),
        sim.session.network_command_timing()
    );
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    assert!(sim.session.network_command_timing().is_none());
    sim.session.set_game_mode(ScenarioGameMode::Wol);
    sim.session.install_network_timing(10);
    network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    )
    .install_timing(0, NonZeroU8::new(5).unwrap(), [0, 1]);
    assert_eq!(sim.pending_commands.retime_window().bounds(), (0, 0));
    let fresh = sim.session.network_command_timing().unwrap();
    assert_eq!(fresh.frames_per_second(), 30);
    assert_eq!(fresh.maximum_processing_millis([0, 1]), None);
}

#[test]
fn lan_timing_uses_live_house_order_instead_of_the_setup_host() {
    use crate::sim::command::TimingRecord;
    use std::num::NonZeroU8;
    let mut sim = native_dolist_world();
    let first = sim.houses.order()[0];
    let other = sim.interner.intern("SetupHost");
    sim.houses
        .register(HouseState::new(other, 1, None, true, 0, 10));
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    sim.session.install_network_timing(10);
    sim.session
        .install_network_command_timing(1, NonZeroU8::new(5).unwrap(), [0, 1]);
    assert_eq!(
        network_command_queues(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands
        )
        .timing_host_house(),
        Some(0)
    );
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        TimingRecord {
            house_id: 0,
            frame: 0,
            max_ahead: 10,
            frames_per_second: 45,
            frame_send_rate: NonZeroU8::new(5).unwrap(),
        }
        .encode()
        .unwrap(),
    );
    sim.advance_tick(&[], None, None, None, 33);
    assert_eq!(
        sim.session
            .network_command_timing()
            .unwrap()
            .frames_per_second(),
        45
    );
    sim.houses
        .get_mut(&first)
        .unwrap()
        .set_is_defeated_for_test(true);
    assert_eq!(
        network_command_queues(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands
        )
        .timing_host_house(),
        Some(1)
    );
}

#[test]
fn wol_defeat_keeps_the_publisher_until_shared_exit_or_removal() {
    use crate::sim::command::{ExitRecord, TimingRecord};
    use std::num::NonZeroU8;
    let mut sim = native_dolist_world();
    for (index, name) in [(1, "Publisher"), (2, "Survivor")] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, index, None, true, 0, 10));
    }
    let publisher = sim.houses.order()[1];
    let survivor = sim.houses.order()[2];
    sim.session.set_current_house_for_test(Some(survivor));
    sim.session.install_network_timing(10);
    sim.session
        .install_network_command_timing(1, NonZeroU8::new(5).unwrap(), [0, 1, 2]);
    sim.houses
        .get_mut(&publisher)
        .unwrap()
        .set_is_defeated_for_test(true);
    assert_eq!(
        network_command_queues(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands
        )
        .timing_host_house(),
        Some(1)
    );
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        TimingRecord {
            house_id: 1,
            frame: 0,
            max_ahead: 10,
            frames_per_second: 45,
            frame_send_rate: NonZeroU8::new(5).unwrap(),
        }
        .encode()
        .unwrap(),
    );
    sim.advance_tick(&[], None, None, None, 33);
    assert_eq!(
        sim.session
            .network_command_timing()
            .unwrap()
            .frames_per_second(),
        45
    );
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        ExitRecord {
            house_id: 1,
            frame: 1,
        }
        .encode()
        .unwrap(),
    );
    sim.advance_tick(&[], None, None, None, 33);
    assert!(sim.houses[&publisher].left_game());
    assert_eq!(
        network_command_queues(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands
        )
        .timing_host_house(),
        Some(0)
    );

    let removed = encode_remove_player_record(&sim.session, &sim.houses, survivor, 0).unwrap();
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        removed,
    );
    for (house_id, frames_per_second) in [(1, 60), (2, 25)] {
        admit_native_command_record(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            TimingRecord {
                house_id,
                frame: 2,
                max_ahead: 10,
                frames_per_second,
                frame_send_rate: NonZeroU8::new(5).unwrap(),
            }
            .encode()
            .unwrap(),
        );
    }
    sim.advance_tick(&[], None, None, None, 33);
    assert_eq!(
        network_command_queues(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands
        )
        .timing_host_house(),
        Some(2)
    );
    let timing = sim.session.network_command_timing().unwrap();
    assert_eq!(timing.frames_per_second(), 25);
    assert!(!timing.admits_source(0) && !timing.admits_source(1));

    // A source already removed by the loading wait must not fail installation
    // or make a connected-but-defeated stale publisher authoritative again.
    network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    )
    .install_timing(1, NonZeroU8::new(5).unwrap(), [2]);
    assert_eq!(
        network_command_queues(
            &sim.substrate.entities,
            &mut sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands
        )
        .timing_host_house(),
        Some(2)
    );
}

#[test]
fn native_frame_and_house_override_carrier_metadata() {
    let mut sim = native_dolist_world();
    let record = crate::sim::command::GameSpeedRecord {
        house_id: 0,
        frame: 2,
        speed: 6,
    }
    .encode()
    .unwrap();
    let mut carrier = CommandEnvelope::synchronized(record, u64::MAX);
    carrier.owner = InternedId::from_index(u32::MAX);
    queue_command(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        carrier,
    );
    for _ in 0..2 {
        sim.advance_tick(&[], None, None, None, 33);
        assert_eq!(sim.session.game_options().game_speed, 3);
    }
    let result = sim.advance_tick(&[], None, None, None, 33);
    assert_eq!(sim.session.game_options().game_speed, 6);
    assert_eq!(result.executed_commands, 1);
    assert!(sim.pending_commands.is_empty());
}

#[test]
fn group_move_spreads_only_units_that_can_receive_the_order() {
    use crate::sim::command::CommandRecord;
    use crate::sim::components::NavTargetRef;
    use crate::sim::world::TickLane;
    use std::cell::RefCell;

    let run = |transfer_second, enslave_second| {
        let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=MOVER\n[MOVER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        );
        let owner = sim.interner.intern("Americans");
        let other = sim.interner.intern("British");
        for (index, house) in [(0, owner), (1, other)] {
            sim.houses
                .register(HouseState::new(house, index, None, true, 0, 10));
        }
        sim.session.set_game_mode(ScenarioGameMode::Lan);
        sim.session.set_current_house_for_test(Some(other));
        let units = [16, 15].map(|x| {
            sim.spawn_object_with_overlay_registry(
                "MOVER",
                "Americans",
                x,
                15,
                0,
                &rules,
                &registry,
            )
            .unwrap()
        });
        for entity_id in units {
            let record = encode_megamission_record(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                owner,
                &Command::Move {
                    entity_id,
                    target_rx: 19,
                    target_ry: 17,
                },
            )
            .unwrap();
            assert!(
                network_command_queues(
                    &sim.substrate.entities,
                    &mut sim.session,
                    &sim.houses,
                    &mut sim.pending_commands,
                    &mut sim.local_commands,
                    &sim.dispatch_reserved_slots,
                    &mut sim.frame_command_admissions,
                    *sim.replaying_recorded_commands
                )
                .admit_received(record)
            );
        }
        if transfer_second {
            sim.change_owner_with_rules(
                units[1],
                other,
                &rules,
                Some(&registry),
                &mut FrameEffects::default(),
            );
        }
        if enslave_second {
            *sim.entity_mut_for_test(units[1]).unwrap().seldom.slave =
                crate::sim::slave_manager::SlaveLink::for_test(Some(units[0]), Vec::new());
        }
        let observed = RefCell::new(Vec::new());
        let mut observe =
            |_: &Simulation, _: &CommandRecord, applied| observed.borrow_mut().push(applied);
        sim.advance_master_frame(
            &[],
            &rules,
            Some(&registry),
            33,
            TickLane::Ordinary,
            false,
            &mut FrameEffects::default().with_command_applied(&mut observe),
        )
        .unwrap();
        assert_eq!(
            observed.into_inner(),
            [true, !(transfer_second || enslave_second)]
        );
        units.map(|id| sim.entities().get(id).unwrap().navigation.nav_com())
    };

    assert_eq!(
        run(false, false),
        [
            Some(NavTargetRef::cell(20, 17)),
            Some(NavTargetRef::cell(19, 17))
        ],
        "both owned units get distinct group destinations",
    );
    assert_eq!(
        run(true, false),
        [Some(NavTargetRef::cell(19, 17)), None],
        "the remaining unit keeps the clicked destination",
    );
    assert_eq!(
        run(false, true),
        [Some(NavTargetRef::cell(19, 17)), None],
        "a slave contributes no formation slot",
    );
}

#[test]
fn native_speed_projection_uses_the_record_frame_instead_of_diagnostic_tick() {
    for (frame, diagnostic_tick, expected) in [(0, u64::MAX, 6), (2, 0, 3), (-1, 0, 3)] {
        let mut sim = native_dolist_world();
        let record = crate::sim::command::GameSpeedRecord {
            house_id: 0,
            frame,
            speed: 6,
        }
        .encode()
        .unwrap();
        queue_command(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            CommandEnvelope::synchronized(record.clone(), diagnostic_tick),
        );
        let diagnostic = pending_command_snapshot(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.pending_commands,
            &sim.local_commands,
        );
        assert_eq!(diagnostic[0].execute_tick, diagnostic_tick);
        assert_eq!(
            projected_in_game_options_speed(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                &sim.pending_commands,
                &sim.local_commands
            ),
            Some(expected)
        );
        assert_eq!(
            pending_command_snapshot(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                &sim.pending_commands,
                &sim.local_commands
            ),
            diagnostic
        );
        let replay = sim
            .pending_commands
            .iter()
            .next()
            .unwrap()
            .replay_envelope();
        assert_eq!(replay.execute_tick, diagnostic_tick);
        assert!(
            matches!(replay.payload, Command::SynchronizedRecord { record: retained } if retained == record)
        );
    }
}

#[test]
fn processed_native_records_do_not_reapply_to_input_projections() {
    let mut sim = native_dolist_world();
    let record = crate::sim::command::GameSpeedRecord {
        house_id: 0,
        frame: 0,
        speed: 6,
    }
    .encode()
    .unwrap();
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        record,
    );
    sim.pending_commands
        .iter_mut()
        .next()
        .unwrap()
        .mark_processed();
    assert_eq!(
        projected_in_game_options_speed(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.pending_commands,
            &sim.local_commands
        ),
        Some(3)
    );
}

#[test]
fn late_native_record_stays_unmarked_behind_a_future_head() {
    let mut sim = native_dolist_world();
    for (frame, speed) in [(3, 6), (-1, 4)] {
        assert!(
            sim.admit_native_command_record(
                crate::sim::command::GameSpeedRecord {
                    house_id: 0,
                    frame,
                    speed,
                }
                .encode()
                .unwrap()
            )
        );
    }
    sim.advance_tick(&[], None, None, None, 33);
    assert_eq!(sim.session.game_options().game_speed, 3);
    assert_eq!(sim.pending_commands.len(), 2);
    assert!(
        !sim.pending_commands
            .iter()
            .nth(1)
            .unwrap()
            .record()
            .unwrap()
            .is_processed()
    );
    let saved = serde_json::to_vec(&sim).unwrap();
    let mut restored: Simulation = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.pending_commands.len(), 2);
    for _ in 0..3 {
        restored.advance_tick(&[], None, None, None, 33);
    }
    assert_eq!(restored.session.game_options().game_speed, 6);
    assert!(restored.pending_commands.is_empty());
}

#[test]
fn processed_native_tail_survives_snapshot_without_executing_twice() {
    let mut sim = native_dolist_world();
    for (frame, speed) in [(3, 6), (0, 4)] {
        sim.admit_native_command_record(
            crate::sim::command::GameSpeedRecord {
                house_id: 0,
                frame,
                speed,
            }
            .encode()
            .unwrap(),
        );
    }
    sim.advance_tick(&[], None, None, None, 33);
    assert_eq!(sim.session.game_options().game_speed, 4);
    assert_eq!(sim.pending_commands.len(), 2);
    assert!(
        sim.pending_commands
            .iter()
            .nth(1)
            .unwrap()
            .record()
            .unwrap()
            .is_processed()
    );
    let saved = serde_json::to_vec(&sim).unwrap();
    let mut restored: Simulation = serde_json::from_slice(&saved).unwrap();
    assert!(
        restored
            .pending_commands
            .iter()
            .nth(1)
            .unwrap()
            .record()
            .unwrap()
            .is_processed()
    );
    for _ in 0..3 {
        restored.advance_tick(&[], None, None, None, 33);
    }
    assert_eq!(restored.session.game_options().game_speed, 6);
    assert!(restored.pending_commands.is_empty());
}

#[test]
fn future_native_admission_is_recorded_once_and_replays_at_its_raw_frame() {
    let mut live = native_dolist_world();
    let initial = serde_json::to_vec(&live).unwrap();
    admit_native_command_record(
        &live.session,
        &mut live.pending_commands,
        &live.local_commands,
        &live.dispatch_reserved_slots,
        &mut live.frame_command_admissions,
        crate::sim::command::GameSpeedRecord {
            house_id: 0,
            frame: 2,
            speed: 6,
        }
        .encode()
        .unwrap(),
    );
    let mut replay: Simulation = serde_json::from_slice(&initial).unwrap();
    for frame in 0..4 {
        let mut output = live
            .advance_app_frame(
                &[],
                RuleSet::empty_for_test(),
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let recorded = output.take_admitted_commands();
        assert_eq!(recorded.len(), usize::from(frame == 0));
        let replayed = replay.take_due_replay_commands(recorded);
        replay
            .advance_app_frame(
                &replayed,
                RuleSet::empty_for_test(),
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert_eq!(
            live.session.game_options().game_speed,
            replay.session.game_options().game_speed
        );
        assert_eq!(*live.pending_commands, *replay.pending_commands);
    }
}

#[test]
fn production_dolist_preserves_unknown_records_and_enforces_its_capacity() {
    let mut sim = native_dolist_world();
    sim.session.set_game_mode(ScenarioGameMode::Campaign);
    let record = crate::sim::command::CommandRecord::encode(0xff, -1, 10, &[0xaa]).unwrap();
    let capacity = crate::sim::command_queue::SINGLE_PLAYER_DOLIST_CAPACITY;
    for _ in 0..capacity {
        assert!(admit_native_command_record(
            &sim.session,
            &mut sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            record.clone()
        ));
    }
    assert!(!admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        record
    ));
    assert_eq!(sim.pending_commands.native_len(), capacity);
    sim.advance_tick(&[], None, None, None, 33);
    assert_eq!(sim.pending_commands.native_len(), capacity);
}

#[test]
fn frame_info_failure_resumes_only_the_remaining_tail_after_acknowledgement() {
    use std::cell::Cell;
    struct NetworkBoundary {
        published: Cell<Option<u32>>,
        compared: Cell<usize>,
    }
    impl crate::sim::world::NetworkCommandBoundary for NetworkBoundary {
        fn record_frame_checksum(&mut self, frame: u32, _checksum: u32) {
            self.published.set(Some(frame));
        }
        fn compare_frame_info(
            &self,
            _record: &crate::sim::command::CommandRecord,
            current_frame: i32,
        ) -> Result<bool, crate::sim::world::NetworkCommandError> {
            assert_eq!(self.published.get(), Some(current_frame as u32));
            self.compared.set(self.compared.get() + 1);
            Err(crate::sim::command_queue::ChecksumMismatch {
                house_id: 0,
                event_frame: current_frame,
                delay: 0,
                history_index: 0,
                local_checksum: 1,
                remote_checksum: 2,
            }
            .into())
        }
    }
    for terminal in [false, true] {
        let mut sim = native_dolist_world();
        set_quit_requested_for_test(&mut sim.quit_requested, terminal);
        // Ordinary work before the failing event stands. The staged copy is
        // marked but never executed; failure/later entries remain unmarked.
        sim.admit_native_command_record(
            crate::sim::command::GameSpeedRecord {
                house_id: 0,
                frame: 0,
                speed: 4,
            }
            .encode()
            .unwrap(),
        );
        sim.admit_native_command_record(
            crate::sim::command::CommandRecord::encode(4, 0, 0, &[0; 23]).unwrap(),
        );
        sim.admit_native_command_record(
            crate::sim::command::CommandRecord::encode(0x1c, 0, 0, &[0; 7]).unwrap(),
        );
        sim.admit_native_command_record(
            crate::sim::command::GameSpeedRecord {
                house_id: 0,
                frame: 0,
                speed: 6,
            }
            .encode()
            .unwrap(),
        );
        let mut boundary = NetworkBoundary {
            published: Cell::new(None),
            compared: Cell::new(0),
        };
        let output = sim
            .advance_app_frame(
                &[],
                RuleSet::empty_for_test(),
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default().with_network_commands(&mut boundary),
            )
            .unwrap();
        assert!(output.network_failure.is_some());
        assert_eq!(boundary.compared.get(), 1);
        assert!(!output.tick.frame_committed);
        assert!(output.admitted_commands.is_empty());
        assert_eq!(sim.session.binary_frame(), 0);
        assert_eq!(sim.session.game_options().game_speed, 4);
        assert_eq!(sim.dispatch_reserved_slots.total, 0);
        let flags: Vec<_> = sim
            .pending_commands
            .iter()
            .map(|entry| entry.record().unwrap().is_processed())
            .collect();
        assert_eq!(flags, [true, true, false, false]);
        assert_eq!(
            output
                .lifecycle_outputs
                .iter()
                .filter(|event| matches!(event, crate::sim::world::LifecycleOutput::LogicVisit))
                .count(),
            1
        );
        let mut restored = if terminal {
            // EXIT is an existing process-local latch, deliberately not saved.
            sim
        } else {
            let saved = serde_json::to_vec(&sim).unwrap();
            serde_json::from_slice::<Simulation>(&saved).unwrap()
        };
        // The pending native call frame survives a snapshot and blocks Logic.
        assert!(pending_network_failure(restored.frame_continuation.as_ref()).is_some());
        assert!(
            restored
                .advance_app_frame(
                    &[],
                    RuleSet::empty_for_test(),
                    33,
                    crate::sim::world::TickLane::Ordinary,
                    &mut FrameEffects::default()
                )
                .is_err()
        );
        let resumed = restored
            .resume_after_network_failure(RuleSet::empty_for_test(), &mut FrameEffects::default())
            .unwrap();
        assert!(resumed.network_failure.is_none());
        assert_eq!(resumed.tick.frame_committed, !terminal);
        assert_eq!(restored.session.binary_frame(), u32::from(!terminal));
        assert_eq!(resumed.tick.executed_commands, 1);
        assert_eq!(resumed.admitted_commands.len(), 4);
        assert!(
            !resumed
                .lifecycle_outputs
                .iter()
                .any(|event| matches!(event, crate::sim::world::LifecycleOutput::LogicVisit))
        );
        assert_eq!(restored.session.game_options().game_speed, 4);
        assert_eq!(
            restored.pending_commands.len(),
            4,
            "failure never retires DoList"
        );
        assert!(
            restored
                .resume_after_network_failure(
                    RuleSet::empty_for_test(),
                    &mut FrameEffects::default()
                )
                .is_err()
        );
    }
}

#[test]
fn frame_info_without_its_process_owner_is_not_silently_acknowledged() {
    let mut sim = native_dolist_world();
    sim.admit_native_command_record(
        crate::sim::command::CommandRecord::encode(0x1c, 0, 0, &[0; 7]).unwrap(),
    );
    let error = sim
        .advance_app_frame(
            &[],
            RuleSet::empty_for_test(),
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .err()
        .expect("missing callback fails");
    assert!(error.cause.contains("network session checksum owner"));
    assert_eq!(sim.pending_commands.len(), 1);
    assert_eq!(sim.session.binary_frame(), 0);
}

#[test]
fn synchronized_tail_admits_human_or_player_controlled_houses_only() {
    // Execute_DoList 0x64C4E2..0x64C50D scans registered Houses and tests
    // IsHuman || PlayerControl before any EventClass payload executes.
    for mode in [0, 3, 4, 5] {
        let mut sim = Simulation::new();
        sim.session
            .set_game_mode(ScenarioGameMode::from_game_mode(mode));
        let human = sim.interner.intern("Human");
        let ai = sim.interner.intern("Computer");
        let controlled = sim.interner.intern("PlayerControl");
        let unregistered = sim.interner.intern("Unregistered");
        for (index, owner, is_human, player_control) in [
            (0, human, true, false),
            (1, ai, false, false),
            (2, controlled, false, true),
        ] {
            let mut house = HouseState::new(owner, index, None, is_human, 0, 10);
            house.set_player_control_for_test(player_control);
            sim.houses.register(house);
        }
        let commands = [(unregistered, 6), (controlled, 4), (ai, 5), (human, 3)]
            .map(|(owner, speed)| CommandEnvelope::new(owner, 1, Command::LiveGameSpeed { speed }));
        let result = sim.advance_tick(&commands, Some(RuleSet::empty_for_test()), None, None, 67);
        assert_eq!(result.executed_commands, 2, "mode {mode}");
        assert_eq!(
            sim.session.game_options().game_speed,
            4,
            "registered House order, mode {mode}"
        );

        // The direct EventClass payload owner is independent of the queue
        // admission gate; do not hide that policy inside individual actions.
        assert!(
            (sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                "Computer",
                &Command::LiveGameSpeed { speed: 5 },
                RuleSet::empty_for_test(),
                None,
                &mut FrameEffects::default()
            ))
            .is_ok()
        );
        assert_eq!(sim.session.game_options().game_speed, 5);
    }
}

/// GAMESPEED stores the speed before any House check (`0x004C794E`), then
/// names its House, if it has one (`0x004C7954..0x004C796A`).
#[test]
fn a_game_speed_event_names_its_house_if_it_has_one() {
    let mut sim = Simulation::new();
    let human = sim.interner.intern("Human");
    sim.houses
        .register(HouseState::new(human, 0, None, true, 0, 10));
    for (owner, speed) in [("Human", 4), ("Unregistered", 5)] {
        assert!(
            sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                owner,
                &Command::LiveGameSpeed { speed },
                RuleSet::empty_for_test(),
                None,
                &mut FrameEffects::default()
            )
            .is_ok()
        );
    }
    assert_eq!(sim.session.game_options().game_speed, 5);
    let named: Vec<_> = sim
        .take_sound_events_for_test()
        .into_iter()
        .filter_map(|event| match event {
            crate::sim::world::SimSoundEvent::GameSpeedChanged { house } => Some(house),
            _ => None,
        })
        .collect();
    assert_eq!(named, [human]);
}

#[test]
fn speed_projection_matches_ingress_then_eligible_event_tails() {
    let mut sim = Simulation::new();
    let human = sim.interner.intern("Human");
    let ai = sim.interner.intern("Computer");
    sim.houses
        .register(HouseState::new(human, 0, None, true, 0, 10));
    sim.houses
        .register(HouseState::new(ai, 1, None, false, 0, 10));
    // Local Options does not use the EventClass gate. All such ingress runs
    // before the tail, even when a later House supplied the local setting.
    queue_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        [
            CommandEnvelope::new(human, 1, Command::LiveGameSpeed { speed: 4 }),
            CommandEnvelope::new(ai, 1, Command::SetGameSpeed { speed: 2 }),
            CommandEnvelope::new(ai, 1, Command::LiveGameSpeed { speed: 6 }),
        ],
    );
    assert_eq!(
        projected_in_game_options_speed(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.pending_commands,
            &sim.local_commands
        ),
        Some(4)
    );
    let due = take_due_commands(&sim.session, &mut sim.pending_commands);
    let result = sim.advance_tick(&due, Some(RuleSet::empty_for_test()), None, None, 67);
    assert_eq!(result.executed_commands, 2);
    assert_eq!(sim.session.game_options().game_speed, 4);
}

#[test]
fn options_opens_only_after_accepted_local_dispatch_and_never_during_replay() {
    let make = || {
        let mut sim = Simulation::new();
        let local = sim.interner.intern("Local");
        let peer = sim.interner.intern("Peer");
        sim.houses
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.houses
            .register(HouseState::new(peer, 1, None, true, 0, 10));
        sim.session.set_current_house_for_test(Some(local));
        (sim, local, peer)
    };
    let (mut sim, local, peer) = make();
    let capacity = available_local_command_slots(
        &sim.session,
        &sim.houses,
        &sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
    );
    let stop = CommandEnvelope::new(local, 0, Command::Stop { entity_id: 999 });
    assert!(issue_local_commands(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        std::iter::repeat_n(stop, capacity)
    ));
    assert!(!queue_options_request(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands
    ));
    let mut full = sim
        .advance_app_frame(
            &[],
            RuleSet::empty_for_test(),
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert!(
        !full
            .lifecycle_outputs
            .contains(&crate::sim::world::LifecycleOutput::OptionsRequested)
    );
    assert_eq!(full.take_admitted_commands().len(), capacity);

    assert!(queue_options_request(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands
    ));
    assert!(
        !sim.lifecycle_outputs
            .take()
            .contains(&crate::sim::world::LifecycleOutput::OptionsRequested)
    );
    let peer_event = CommandEnvelope::new(peer, 1, Command::OpenOptions);
    let mut output = sim
        .advance_app_frame(
            &[peer_event],
            RuleSet::empty_for_test(),
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(
        output
            .lifecycle_outputs
            .iter()
            .filter(|event| **event == crate::sim::world::LifecycleOutput::OptionsRequested)
            .count(),
        1
    );
    let recorded = output.take_admitted_commands();
    let (mut replay, _, _) = make();
    replay.session.set_tick_for_test(1);
    let due = replay.take_due_replay_commands(recorded);
    let replay_output = replay
        .advance_app_frame(
            &due,
            RuleSet::empty_for_test(),
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert!(
        !replay_output
            .lifecycle_outputs
            .contains(&crate::sim::world::LifecycleOutput::OptionsRequested)
    );
}

#[test]
fn latency_event_occupies_a_slot_and_publishes_its_unclamped_session_write() {
    let mut sim = Simulation::new();
    let local = sim.interner.intern("Local");
    sim.houses
        .register(HouseState::new(local, 0, None, true, 0, 10));
    let free = available_local_command_slots(
        &sim.session,
        &sim.houses,
        &sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
    ) - 1;
    let stop = CommandEnvelope::new(local, 0, Command::Stop { entity_id: 999 });
    assert!(issue_local_commands(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        std::iter::repeat_n(stop, free)
    ));
    assert!(issue_local_command(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        CommandEnvelope::new(local, 0, Command::SetLatencyFudge { value: -17 })
    ));
    assert!(!issue_local_command(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        CommandEnvelope::new(local, 0, Command::LiveGameSpeed { speed: 6 })
    ));
    let output = sim
        .advance_app_frame(
            &[],
            RuleSet::empty_for_test(),
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert!(output.lifecycle_outputs.contains(
        &crate::sim::world::LifecycleOutput::LatencyFudgeChanged {
            owner: local,
            value: -17
        }
    ));
    assert_eq!(sim.session.game_options().game_speed, 1);
}

#[test]
fn local_extensions_keep_paid_selection_order_without_using_event_slots() {
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Local");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let selection = crate::sim::superweapon::PaidSuperWeaponSelection {
        source: sim.interner.intern("Source"),
        destination: sim.interner.intern("Destination"),
        sequence: 1,
    };
    let free = available_local_command_slots(
        &sim.session,
        &sim.houses,
        &sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
    ) - 1;
    let stop = CommandEnvelope::new(owner, 0, Command::Stop { entity_id: 999 });
    assert!(issue_local_commands(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        std::iter::repeat_n(stop, free)
    ));
    let begin = CommandEnvelope::new(
        owner,
        0,
        Command::BeginPaidSuperWeapon {
            selection,
            target_rx: 10,
            target_ry: 10,
        },
    );
    let cancel = CommandEnvelope::new(owner, 0, Command::CancelPaidSuperWeapon { selection });
    assert!(issue_local_command(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        begin.clone()
    ));
    assert_eq!(
        projected_paid_super_weapon_selection(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            &sim.pending_commands,
            &sim.local_commands,
            owner,
            RuleSet::empty_for_test()
        ),
        Some((selection, true))
    );
    assert!(
        issue_local_command(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            cancel.clone()
        ),
        "local cancellation is not a native event"
    );
    assert_eq!(
        projected_paid_super_weapon_selection(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            &sim.pending_commands,
            &sim.local_commands,
            owner,
            RuleSet::empty_for_test()
        ),
        None
    );
    assert!(
        !issue_local_command(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            begin.clone()
        ),
        "all native slots are occupied"
    );
    let transferred = take_frame_commands_for_test(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    );
    assert_eq!(&transferred[free..], &[begin.clone(), cancel.clone()]);

    issue_local_commands(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        [cancel, begin],
    );
    assert_eq!(
        projected_paid_super_weapon_selection(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            &sim.pending_commands,
            &sim.local_commands,
            owner,
            RuleSet::empty_for_test()
        ),
        Some((selection, true)),
        "the inverse order selects the source"
    );
}

#[test]
fn replay_keeps_future_local_work_on_the_admitted_scheduler() {
    let make = || {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Local");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        let future = CommandEnvelope::new(owner, 2, Command::LiveGameSpeed { speed: 4 });
        assert!(issue_local_command(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.pending_commands,
            &mut sim.local_commands,
            &sim.dispatch_reserved_slots,
            &mut sim.frame_command_admissions,
            *sim.replaying_recorded_commands,
            future.clone()
        ));
        (sim, future)
    };
    let (mut live, future) = make();
    let first = live
        .advance_app_frame(
            &[],
            RuleSet::empty_for_test(),
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(first.admitted_commands, [future.clone()]);
    assert_eq!(
        pending_command_snapshot(
            &live.substrate.entities,
            &live.session,
            &live.houses,
            &live.pending_commands,
            &live.local_commands
        ),
        [future.clone()]
    );
    let (mut replay, _) = make();
    let due = replay.take_due_replay_commands([]);
    replay
        .advance_app_frame(
            &due,
            RuleSet::empty_for_test(),
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(
        pending_command_snapshot(
            &replay.substrate.entities,
            &replay.session,
            &replay.houses,
            &replay.pending_commands,
            &replay.local_commands
        ),
        [future.clone()]
    );
    let due = replay.take_due_replay_commands([future.clone()]);
    assert_eq!(due, [future]);
    replay
        .advance_app_frame(
            &due,
            RuleSet::empty_for_test(),
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert_eq!(replay.session.game_options().game_speed, 4);
    assert!(
        pending_command_snapshot(
            &replay.substrate.entities,
            &replay.session,
            &replay.houses,
            &replay.pending_commands,
            &replay.local_commands
        )
        .is_empty()
    );
}

/// VERA shared control: senders 0 and 1 share House 0. A teammate's EXIT
/// retires only its timing row and neither ends the House nor quits this
/// process; the last sender's EXIT leaves the House.
#[test]
fn a_shared_house_leaves_only_with_its_last_sender() {
    use crate::sim::command::ExitRecord;
    use std::num::NonZeroU8;
    let mut sim = native_dolist_world();
    let shared = sim.houses.order()[0];
    let rival = sim.interner.intern("Rival");
    sim.houses
        .register(HouseState::new(rival, 1, None, true, 0, 10));
    sim.session
        .install_shared_house_sources(vec![0, 0, 1], Some(0));
    sim.session.set_current_house_for_test(Some(shared));
    network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    )
    .install_timing(0, NonZeroU8::new(5).unwrap(), [0, 1, 2]);

    let exit = |house_id, frame| ExitRecord { house_id, frame }.encode().unwrap();
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        exit(1, 0),
    );
    sim.advance_tick(&[], None, None, None, 33);
    assert!(!sim.houses[&shared].left_game() && !sim.houses[&shared].is_to_die());
    assert!(!sim.houses[&rival].left_game());
    assert!(!sim.quit_requested());
    assert_eq!(take_departed_senders(&mut sim.departed_senders), [1]);
    let timing = sim.session.network_command_timing().unwrap();
    assert!(timing.admits_source(0) && !timing.admits_source(1));

    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        exit(0, 1),
    );
    sim.advance_tick(&[], None, None, None, 33);
    assert!(sim.houses[&shared].left_game());
    assert!(sim.quit_requested());
}

#[test]
fn a_shared_house_survives_one_players_surrender() {
    use crate::sim::command::{CommandRecord, DESTRUCT_OPCODE, ExitRecord};
    use std::num::NonZeroU8;
    let mut sim = native_dolist_world();
    let shared = sim.houses.order()[0];
    // A rival keeps the House from winning, and DESTRUCT never flags a winner.
    let rival = sim.interner.intern("Rival");
    sim.houses
        .register(HouseState::new(rival, 1, None, true, 0, 10));
    sim.session
        .install_shared_house_sources(vec![0, 0, 1], Some(0));
    sim.session.set_current_house_for_test(Some(shared));
    network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    )
    .install_timing(0, NonZeroU8::new(5).unwrap(), [0, 1, 2]);
    let destruct =
        |sender, frame| CommandRecord::encode(DESTRUCT_OPCODE, sender, frame, &[]).unwrap();
    let exit = |house_id, frame| ExitRecord { house_id, frame }.encode().unwrap();

    // Surrender's OK and B6's Leave beside Observe queue DESTRUCT, then EXIT.
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        destruct(1, 0),
    );
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        exit(1, 0),
    );
    sim.advance_tick(&[], None, None, None, 33);
    let house = &sim.houses[&shared];
    assert!(!house.is_to_die() && !house.is_defeated() && !house.has_lost());
    assert!(!house.left_game());

    // The last player's DESTRUCT ends the House, as in gamemd.
    admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        destruct(0, 1),
    );
    sim.advance_tick(&[], None, None, None, 33);
    let house = &sim.houses[&shared];
    assert!(house.is_to_die() || house.has_lost());
}

/// Source: `BuildingClass::Can_Repair @ 0x00452630` reads `ClickRepairable=`
/// (`+0x157A`); `EventClass::Execute 0x004C6ED2` (the REPAIR receiver) does not
/// recheck it. The wrench cursor's producer does, so a REPAIR event delivered
/// without it must be refused by the receiver too.
#[test]
fn a_repair_order_obeys_click_repairable_at_the_receiver() {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[BuildingTypes]\n0=NO\n1=YES\n2=WHOLE\n3=DEPLOYED\n[VehicleTypes]\n0=MOBILE\n[NO]\nStrength=100\nClickRepairable=no\n\
         [YES]\nStrength=100\nClickRepairable=yes\n\
         [WHOLE]\nStrength=100\nClickRepairable=yes\n\
         [DEPLOYED]\nStrength=100\nClickRepairable=yes\nUndeploysInto=MOBILE\n",
    ))
    .unwrap();
    let name = "Americans";
    let mut sim = Simulation::new();
    let owner = sim.interner.intern(name);
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    for (id, kind, health) in [
        (1, "NO", 50),
        (2, "YES", 50),
        (3, "WHOLE", 100),
        (4, "DEPLOYED", 50),
    ] {
        let kind = sim.interner.intern(kind);
        sim.substrate.entities.insert(
            crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                id,
                12,
                12,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(health),
                kind,
                EntityCategory::Structure,
                0,
                5,
                false,
            ),
        );
    }
    let repair = |entity_id| Command::ToggleRepair { entity_id };
    assert!(!sim.apply_command(name, &repair(1), Some(&rules)));
    assert!(!sim.entities().get(1).unwrap().building.repairing.is_on());
    assert!(sim.apply_command(name, &repair(2), Some(&rules)));
    assert!(sim.entities().get(2).unwrap().building.repairing.is_on());
    // The native receiver admits a whole building too; the gate is the
    // wrench's type permission, not the per-frame `can_repair_building` test.
    assert!(sim.apply_command(name, &repair(3), Some(&rules)));
    assert!(!sim.apply_command(name, &repair(4), Some(&rules)));
    assert!(!sim.entities().get(4).unwrap().building.repairing.is_on());
}

/// Source: `BuildingClass::CanSell @ 0x004494C0` reads `Unsellable=`
/// (`Type+0x1579`); `EventClass::Execute 0x004C6F12` (the SELL receiver) does
/// not recheck it. The sell cursor's producer does, so a SELL command
/// delivered without it — a replayed record, a synchronized record, a
/// delegated FullControl command or a captured object — must be refused by
/// the receiver too. A sellable building still takes the order.
#[test]
fn a_sell_order_obeys_unsellable_at_the_receiver() {
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[BuildingTypes]\n0=NOSELL\n1=CANSELL\n\
         [NOSELL]\nStrength=1000\nUnsellable=yes\n\
         [CANSELL]\nStrength=1000\nUnsellable=no\n",
    ))
    .unwrap();
    // Give both a Buildup so `Sell_Back` itself would take the order; the
    // only difference the receiver sees is `Unsellable=`.
    rules.set_buildup_control_for_test("NOSELL", [0, 25, 2]);
    rules.set_buildup_control_for_test("CANSELL", [0, 25, 2]);
    let name = "Americans";
    let mut sim = Simulation::new();
    let owner = sim.interner.intern(name);
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    for (id, kind) in [(1, "NOSELL"), (2, "CANSELL")] {
        let kind = sim.interner.intern(kind);
        sim.substrate.entities.insert(
            crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                id,
                12,
                12,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(1000),
                kind,
                EntityCategory::Structure,
                0,
                5,
                false,
            ),
        );
    }
    let selling = |sim: &Simulation, id| {
        sim.entities().get(id).is_some_and(|building| {
            building.mission.effective().known() == Some(crate::sim::mission::MissionType::Selling)
        })
    };
    // The command reaches the receiver directly, with no cursor admission.
    assert!(!sim.apply_command(name, &Command::SellBuilding { entity_id: 1 }, Some(&rules)));
    assert!(!selling(&sim, 1));
    assert!(sim.apply_command(name, &Command::SellBuilding { entity_id: 2 }, Some(&rules)));
    assert!(selling(&sim, 2));
}

/// A ground click sends SELL for an `UndeploysInto=` building without asking
/// `Unsellable=` (`BuildingClass::Active_Click_With_Cell`,
/// `0x004437AD..0x004437F0`), so retail `YAREFN` (`Unsellable=yes`,
/// `UndeploysInto=SMIN`) still packs up through the receiver.
#[test]
fn a_deployed_slave_miner_still_packs_up_through_the_sell_receiver() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    assert!(rules.object("YAREFN").unwrap().unsellable);
    // This INI fixture loads no SHPs: a Buildup binding lets `Sell_Back` take
    // the order (`+0x6E9`).
    rules.set_buildup_control_for_test("YAREFN", [0, 29, 1]);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4437AD);
    sim.resolve_type_handles(&rules);
    let yard = sim
        .spawn_object("YAREFN", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let sale = Command::SellBuilding { entity_id: yard };
    assert!(sim.apply_command("Americans", &sale, Some(&rules)));
    let mission = sim
        .entities()
        .get(yard)
        .unwrap()
        .mission
        .effective()
        .known();
    assert_eq!(mission, Some(crate::sim::mission::MissionType::Selling));
}

/// `TechnoClass::IsControllable @ 0x00700C40` (vt+0xA0) is false for an
/// enslaved object (`SlaveOwner +0x2DC`), which is why the click producers
/// drop one. A command that reaches the receiver anyway — a replayed native
/// record or an injected order — must still be refused. A freed slave is a
/// normal unit and stays orderable.
#[test]
fn an_enslaved_unit_refuses_its_own_orders_and_bunker_ejection() {
    let (mut sim, rules, _registry) = super::super::entry_test_fixture::fixture_with_rules("");
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let free = sim
        .spawn_object("ENGINEER", "Americans", 8, 8, 0, &rules)
        .unwrap();
    let enslaved = sim
        .spawn_object("ENGINEER", "Americans", 10, 8, 0, &rules)
        .unwrap();
    *sim.entity_mut_for_test(enslaved).unwrap().seldom.slave =
        crate::sim::slave_manager::SlaveLink::for_test(Some(free), Vec::new());
    // EjectBunker names the bunker but issues the order to its occupant.
    let bunker_type = sim.interner.intern("GAPOWR");
    sim.substrate.entities.insert(
        crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
            3,
            12,
            12,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(100),
            bunker_type,
            EntityCategory::Structure,
            0,
            5,
            false,
        ),
    );
    sim.entity_mut_for_test(3)
        .unwrap()
        .bunker
        .set_bunker_occupant_for_test(Some(enslaved));

    let move_order = |entity_id| Command::Move {
        entity_id,
        target_rx: 14,
        target_ry: 8,
    };
    assert!(sim.apply_command("Americans", &move_order(free), Some(&rules)));
    assert!(!sim.apply_command("Americans", &move_order(enslaved), Some(&rules)));
    assert!(!can_issue_local_command(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &move_order(enslaved),
        &rules
    ));
    assert!(!sim.apply_command(
        "Americans",
        &Command::EjectBunker { bunker_id: 3 },
        Some(&rules),
    ));
}
