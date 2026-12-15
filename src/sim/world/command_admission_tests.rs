use super::*;
use crate::sim::house_state::HouseState;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::master_frame::pending_network_failure;
use crate::sim::world::sim_construction::resolve_type_handles;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_quit_requested_for_test;
use crate::sim::world::world_commands::can_issue_local_command;
use crate::sim::world::world_commands::encode_megamission_record;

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
            sim.replaying_recorded_commands,
            commands
        ));
        let terrain = sim.map.resolved_terrain.clone();
        let path = sim.map.path_grid.clone();
        let saved = crate::util::save_codec::serialize(&sim).unwrap();
        sim = crate::util::save_codec::deserialize(&saved).unwrap();
        // Map-derived caches are rebuilt by the production save loader.
        sim.map.resolved_terrain = terrain;
        sim.map.path_grid = path;
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        // This test covers delivery, not the formation algorithm: ask its
        // production owner for the destinations the entire batch should get.
        adjust_staged_megamission_destinations(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities, &sim.substrate.slave_managers,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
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
            sim.replaying_recorded_commands,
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
            sim.replaying_recorded_commands,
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
        assert_eq!(live.pending_commands, replay.pending_commands);
    }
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
            sim.replaying_recorded_commands,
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
    sim.entity_mut_for_test(enslaved)
        .unwrap()
        .set_slave_for_test(crate::sim::slave_manager::SlaveLink::for_test(
            Some(free),
            Vec::new(),
        ));
    // EjectBunker names the bunker but issues the order to its occupant.
    let bunker_type = sim.interner.intern("GAPOWR");
    sim.substrate.entities.insert_pair(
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
        &sim.bombs,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &move_order(enslaved),
        &rules
    ));
    assert!(!sim.apply_command(
        "Americans",
        &Command::EjectBunker { bunker_id: 3 },
        Some(&rules),
    ));
}
