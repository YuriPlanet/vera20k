//! LAN and peer-to-peer UDP frame-exchange tests through the production frame
//! boundary: delayed commands, WOL timing and adaptive delay, shared houses and
//! mass orders under backpressure.

use super::*;

#[test]
fn retail_infantry_plan_finishes_both_moves_over_lan() {
    use crate::sim::command::Command;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let scene = || {
        let mut sim = Simulation::with_seed(73);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        for (index, name) in ["Alpha", "Beta"].iter().enumerate() {
            let owner = sim.interner_mut_for_test().intern(name);
            sim.houses_mut_for_test()
                .register(HouseState::new(owner, index as u8, None, true, 0, 10));
        }
        let owner = sim.interner().get("Alpha").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Lan);
        sim.session_mut_for_test().install_network_timing(10);
        sim.session_mut_for_test()
            .install_network_command_timing(0, std::num::NonZeroU8::new(5).unwrap(), [0, 1]);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        let actor = sim.spawn_object("E1", "Alpha", 12, 12, 0, &rules).unwrap();
        sim.spawn_object("E1", "Beta", 28, 28, 0, &rules).unwrap();
        (sim, owner, actor)
    };
    let (mut a, owner, actor) = scene();
    let (mut b, _, _) = scene();
    let (a_live, b_live) = pair(73);
    let (a_boundary, b_boundary) = (Boundary::new(a_live), Boundary::new(b_live));
    for target_rx in [13, 14] {
        let record = a
            .encode_planning_order_record(
                owner,
                &Command::Move {
                    entity_id: actor,
                    target_rx,
                    target_ry: 12,
                },
                None,
            )
            .unwrap();
        assert!(a.issue_local_command(CommandEnvelope::synchronized(record, a.session().tick())));
    }
    for frame in 0..=180 {
        if frame == 15 {
            // The ordinary orders must reach both peers before the player
            // commits. The generated flag2 events then use DoList directly.
            for sim in [&a, &b] {
                assert_eq!(sim.planning_paths(owner)[0].cells, [(13, 12), (14, 12)]);
            }
            let record = a.encode_plan_commit_record(owner).unwrap();
            assert!(a.issue_local_command(CommandEnvelope::synchronized(record, a.session().tick())));
        }
        let start = Instant::now();
        let mut completed = [false; 2];
        let mut checksums = [None; 2];
        while !completed.iter().all(|done| *done) {
            for (index, (sim, boundary)) in [(&mut a, &a_boundary), (&mut b, &b_boundary)]
                .into_iter()
                .enumerate()
            {
                if completed[index] {
                    continue;
                }
                boundary
                    .advance_clock(1000 + frame * 10 + (start.elapsed().as_millis() / 16) as u32);
                let output = production_frame(sim, &rules, boundary);
                assert!(output.network_failure.is_none());
                if let Some(sync) = output.multiplayer_checksum {
                    checksums[index] = Some(sync.checksum.unwrap().value);
                }
                completed[index] = output.tick.frame_committed;
            }
            assert!(start.elapsed() < STALL_LIMIT, "plan frame {frame} stalled");
            std::thread::yield_now();
        }
        assert_eq!(checksums[0], checksums[1], "plan frame {frame} CRC");
    }
    for (sim, boundary) in [(&a, &a_boundary), (&b, &b_boundary)] {
        let applied = boundary.applied.borrow();
        let generated: Vec<_> = applied
            .iter()
            .filter(|(_, record, _)| record.opcode() == 4 && record.payload()[22] == 2)
            .collect();
        assert_eq!(
            generated.len(),
            2,
            "both planned moves must survive dispatch"
        );
        assert!(generated.iter().all(|(_, _, ok)| *ok));
        let entity = sim.entities().get(actor).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (14, 12));
        assert!(sim.planning_paths(owner).is_empty());
    }
}

/// One person watching AI play runs the match through the relay when the
/// lobby marked its certificate, so that others can watch it; any other
/// one-human match keeps local input. A LAN match never runs on the relay's
/// clock, and a certificate naming another number of players refuses the match.
#[test]
fn a_one_human_match_orders_through_the_relay_only_when_the_lobby_marked_it() {
    use crate::net::udp::{
        CertificatePacing, RelayTicket,
        test_support::{SecretKey, derive_packet_key},
    };
    let key = SecretKey::new([31; 32]);
    let ticket = RelayTicket {
        room: [27; 16],
        player: [1; 16],
        source: 0,
        generation: 1,
        expires: 300,
        nonce: [3; 16],
    }
    .sign(&key)
    .unwrap();
    let relay_wire = |alone| {
        let mut wire = transport();
        wire.enable_relay(
            SocketAddrV4::new(Ipv4Addr::LOCALHOST, 9),
            &ticket,
            *derive_packet_key(&key, &ticket).expose_for_https(),
            [29; 32],
        )
        .unwrap();
        let certificate = OrderingCertificate {
            room: [27; 16],
            sources_mask: 1,
            tick_hz: 30,
            expires: 86_500,
            pacing: CertificatePacing::On,
            ordered_alone: alone,
        };
        wire.set_ordering_certificate(certificate.sign(&key).unwrap())
            .unwrap();
        wire
    };
    let rate = NonZeroU32::new(1).unwrap();
    for alone in [false, true] {
        let wire = relay_wire(alone);
        assert_eq!(relay_clock(LiveCommandMode::Lan, &wire, 1), Ok(None));
        assert_eq!(
            relay_clock(LiveCommandMode::Wol, &wire, 2),
            Err(StartupError::ClockRoster),
            "marked: {alone}"
        );
        let clock = relay_clock(LiveCommandMode::Wol, &wire, 1).unwrap();
        let agreement =
            StartupAgreement::new([(0, 0)], [0], 73, 10, 30, rate, 0, 0, "", "").unwrap();
        let live =
            LiveCommandSession::new(agreement, wire, 0, 73, rate, LiveCommandMode::Wol, clock)
                .unwrap();
        assert_eq!(live.uses_sequenced_lockstep(), alone, "marked: {alone}");
    }
}

#[test]
fn solo_wol_commands_apply_without_ahead_or_batching_across_timing_updates() {
    let (mut sim, rules, actor) = stop_scene();
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Wol);
    sim.session_mut_for_test().install_network_timing(40);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .game_speed = 1;
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    sim.session_mut_for_test()
        .install_network_command_timing(0, std::num::NonZeroU8::new(10).unwrap(), [0]);
    let rate = NonZeroU32::new(10).unwrap();
    let agreement =
        StartupAgreement::new([(0, 0)], [0], 73, 40, 30, rate, sim.state_hash(), 0, "", "")
            .unwrap();
    let mut live = LiveCommandSession::new(
        agreement,
        transport(),
        0,
        73,
        rate,
        LiveCommandMode::Wol,
        None,
    )
    .unwrap();
    live.configure_precalculated_timing(40, 45);
    let mut boundary = Boundary::new(live);
    boundary.process_millis = Some(60);
    let owner = sim.interner().get("Alpha").unwrap();
    assert!(sim.issue_local_command(CommandEnvelope::synchronized(
        sim.encode_stop_record(owner, actor).unwrap(),
        0,
    )));
    for _ in 0..2 {
        production_frame(&mut sim, &rules, &boundary);
    }
    let stops = || {
        boundary
            .applied
            .borrow()
            .iter()
            .filter_map(|(frame, record, ok)| {
                crate::sim::command::StopRecord::decode(record).map(|_| (*frame, *ok))
            })
            .collect::<Vec<_>>()
    };
    // Frame0 primes the network queue; the first dispatchable frame is1.
    assert_eq!(stops(), [(1, true)]);
    assert_eq!(sim.session().network_max_ahead_frames(), Some(40));
    assert_eq!(
        sim.session()
            .network_command_timing()
            .unwrap()
            .frames_per_second(),
        45
    );
    // Reach the real adaptive-timing gate without injecting TIMING records.
    for _ in 0..5 {
        assert!(
            sim.issue_local_command(CommandEnvelope::synchronized(
                crate::sim::command::GameSpeedRecord {
                    house_id: 0,
                    frame: 2,
                    speed: 1
                }
                .encode()
                .unwrap(),
                sim.session().tick(),
            ))
        );
    }
    for frame in 2..=512 {
        if frame == 257 {
            boundary.process_millis = Some(1);
        }
        production_frame(&mut sim, &rules, &boundary);
        assert_eq!(sim.session().binary_frame(), frame + 1);
        if frame == 256 {
            assert_eq!(
                sim.session()
                    .network_command_timing()
                    .unwrap()
                    .frames_per_second(),
                16
            );
        }
    }
    assert_eq!(
        sim.session()
            .network_command_timing()
            .unwrap()
            .frames_per_second(),
        45
    );
    let issued = sim.session().binary_frame();
    assert!(sim.issue_local_command(CommandEnvelope::synchronized(
        sim.encode_stop_record(owner, actor).unwrap(),
        sim.session().tick(),
    )));
    production_frame(&mut sim, &rules, &boundary);
    assert_eq!(stops(), [(1, true), (issued, true)]);
    assert_eq!(sim.session().network_max_ahead_frames(), Some(40));
    assert_eq!(
        sim.session()
            .network_command_timing()
            .unwrap()
            .frame_send_rate()
            .get(),
        10
    );
}

#[test]
fn originally_multiplayer_wol_keeps_its_delay_after_the_last_peer_leaves() {
    let (mut sim, rules, actor) = stop_scene();
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Wol);
    sim.session_mut_for_test()
        .install_network_command_timing(0, std::num::NonZeroU8::new(5).unwrap(), [0, 1]);
    let mut wire = transport();
    let peer = transport();
    wire.connections_mut()
        .add_peer(1, peer.primary_addr().unwrap())
        .unwrap();
    let rate = NonZeroU32::new(5).unwrap();
    let mut live = LiveCommandSession::new(
        fixture_agreement(&wire, 0, 73, rate),
        wire,
        0,
        73,
        rate,
        LiveCommandMode::Wol,
        None,
    )
    .unwrap();
    certify_native_probe_fixture(&mut live);
    let boundary = Boundary::new(live);
    // The first Queue_AI visit clears peer progress; supply its native
    // response after entering that real initial wait, before peer departure.
    production_frame(&mut sim, &rules, &boundary);
    {
        let mut live = boundary.live.borrow_mut();
        let probe = live
            .exchange
            .frame_probe(1, 0, 10, 73, live.policy)
            .unwrap();
        live.exchange
            .receive(1, &probe, 73, &mut sim.network_command_queues(), 0)
            .unwrap();
    }
    production_frame(&mut sim, &rules, &boundary);
    assert!(!boundary.live.borrow().startup_pending());
    assert!(boundary.live.borrow_mut().remove_peer(1));
    let owner = sim.interner().get("Alpha").unwrap();
    assert!(sim.issue_local_command(CommandEnvelope::synchronized(
        sim.encode_stop_record(owner, actor).unwrap(),
        sim.session().tick(),
    )));
    for _ in 1..=15 {
        production_frame(&mut sim, &rules, &boundary);
    }
    let stops = boundary
        .applied
        .borrow()
        .iter()
        .filter_map(|(frame, record, ok)| {
            crate::sim::command::StopRecord::decode(record).map(|_| (*frame, *ok))
        })
        .collect::<Vec<_>>();
    assert_eq!(stops, [(15, true)]);
}

#[test]
fn two_udp_clients_execute_the_delayed_stop_through_the_production_frame_boundary() {
    let (a_live, b_live) = pair(73);
    let a_boundary = Boundary::new(a_live);
    let b_boundary = Boundary::new(b_live);
    let (mut a, rules, actor) = stop_scene();
    let (mut b, _, second_actor) = stop_scene();
    assert_eq!(actor, second_actor);
    let owner = a.interner().get("Alpha").unwrap();
    let command = a.encode_stop_record(owner, actor).unwrap();
    assert!(a.issue_local_command(CommandEnvelope::synchronized(command, 0)));
    let mut executed = [0; 2];
    for frame in 0..=10 {
        if frame == 10 {
            for sim in [&mut a, &mut b] {
                sim.entity_mut_for_test(actor)
                    .unwrap()
                    .navigation
                    .set_nav_list_for_test(
                        vec![crate::sim::components::NavTargetRef::cell(21, 20)],
                        false,
                    );
            }
        }
        let start = Instant::now();
        let mut completed = [false; 2];
        let mut checksums = [None; 2];
        while !completed.iter().all(|done| *done) {
            for (index, (sim, boundary)) in [(&mut a, &a_boundary), (&mut b, &b_boundary)]
                .into_iter()
                .enumerate()
            {
                if completed[index] {
                    continue;
                }
                boundary
                    .advance_clock(1000 + frame * 100 + (start.elapsed().as_millis() / 16) as u32);
                let output = production_frame(sim, &rules, boundary);
                if let Some(sync) = output.multiplayer_checksum {
                    checksums[index] = Some(sync.checksum.unwrap().value);
                }
                if output.tick.frame_committed {
                    completed[index] = true;
                    executed[index] += output.tick.executed_commands;
                }
            }
            assert!(start.elapsed() < STALL_LIMIT, "frame{frame} stalled");
            std::thread::yield_now();
        }
        assert_eq!(checksums[0], checksums[1], "frame{frame} CRC");
        assert_eq!(executed, if frame < 10 { [0, 0] } else { [1, 1] });
    }
    for sim in [&a, &b] {
        assert!(
            sim.entities()
                .get(actor)
                .unwrap()
                .navigation
                .nav_list()
                .is_empty()
        );
        assert_eq!(sim.session().binary_frame(), 11);
    }
}

#[test]
fn two_udp_clients_sharing_a_house_both_command_it() {
    use crate::sim::command::StopRecord;
    // VERA shared control: senders 0 and 1 both control Alpha.
    let (a_live, b_live) = pair(73);
    let boundaries = [Boundary::new(a_live), Boundary::new(b_live)];
    let (a, rules, actor) = stop_scene();
    let (b, _, _) = stop_scene();
    let mut worlds = [a, b];
    for (source, sim) in (0..).zip(&mut worlds) {
        let alpha = sim.interner().get("Alpha").unwrap();
        sim.session_mut_for_test()
            .install_shared_house_sources(vec![0, 0], Some(source));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(alpha));
        let stop = sim.encode_stop_record(alpha, actor).unwrap();
        assert_eq!(stop.house_id(), source);
        assert!(sim.issue_local_command(CommandEnvelope::synchronized(stop, 0)));
    }
    advance_shared_house_pair(&mut worlds, &rules, &boundaries, 0..=10);
    // Each client ran both players' orders for Alpha on the same frame.
    for boundary in &boundaries {
        let mut stops: Vec<_> = boundary
            .applied
            .borrow()
            .iter()
            .filter_map(|(frame, record, ok)| {
                StopRecord::decode(record).map(|stop| (*frame, stop.house_id, *ok))
            })
            .collect();
        stops.sort();
        assert_eq!(stops, [(10, 0, true), (10, 1, true)]);
    }
}

fn advance_shared_house_pair(
    worlds: &mut [Simulation; 2],
    rules: &RuleSet,
    boundaries: &[Boundary; 2],
    frames: std::ops::RangeInclusive<u32>,
) {
    for frame in frames {
        let start = Instant::now();
        let mut completed = [false; 2];
        let mut checksums = [None; 2];
        while !completed.iter().all(|done| *done) {
            for index in 0..2 {
                if completed[index] {
                    continue;
                }
                boundaries[index]
                    .advance_clock(1000 + frame * 100 + (start.elapsed().as_millis() / 16) as u32);
                let output = production_frame(&mut worlds[index], rules, &boundaries[index]);
                if let Some(sync) = output.multiplayer_checksum {
                    checksums[index] = Some(sync.checksum.unwrap().value);
                }
                completed[index] = output.tick.frame_committed;
            }
            assert!(start.elapsed() < STALL_LIMIT, "frame{frame} stalled");
            std::thread::yield_now();
        }
        assert_eq!(checksums[0], checksums[1], "frame{frame} CRC");
    }
}

#[test]
fn shared_house_udp_keeps_each_sources_third_party_scope() {
    use crate::sim::command::{
        ARCHIVE_OPCODE, ArchiveRecord, Command, IDLE_OPCODE, MEGAMISSION_OPCODE, MegaMissionOrder,
        MegaMissionRecord, MegaMissionTarget, ObjectAction, ObjectActionRecord, ProductionEvent,
        ProductionRecord, REPAIR_OPCODE, RepairRecord, StopRecord, TARGET_HOUSE_OPCODE,
        TargetHouseRecord,
    };
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel, ControlScope};
    use crate::sim::mission::MissionType;
    use crate::sim::production::ProductionCategory;

    let (left, right) = pair(73);
    let boundaries = [Boundary::new(left), Boundary::new(right)];
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(STOP_SCENE_RULES);
    ini.merge(&IniFile::from_str(
        "[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n\
         [VehicleTypes]\n1=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=4\nCost=500\nTechLevel=1\nOwner=Americans\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
         [BuildingTypes]\n0=GAWEAP\n1=GAPOWR\n\
         [GAWEAP]\nStrength=400\nOwner=Americans\nFactory=UnitType\nWeaponsFactory=yes\n\
         [GAPOWR]\nStrength=400\n",
    ));
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.set_buildup_control_for_test("GAPOWR", [0, 17, 3]);
    let (a, [_, beta_unit]) = stop_scene_with_rules(&rules);
    let (b, [_, other_beta_unit]) = stop_scene_with_rules(&rules);
    assert_eq!(other_beta_unit, beta_unit);
    let mut worlds = [a, b];
    let grants = vec![
        ControlGrant {
            source: 0,
            house: 1,
            level: ControlGrantLevel::FullControl,
        },
        ControlGrant {
            source: 1,
            house: 1,
            level: ControlGrantLevel::UnitsOnly,
        },
        ControlGrant {
            source: 0,
            house: 2,
            level: ControlGrantLevel::UnitsOnly,
        },
    ];
    let add_targets = |sim: &mut Simulation| {
        let americans = sim.interner_mut_for_test().intern("Americans");
        for name in ["Alpha", "Beta"] {
            let house = sim.interner().get(name).unwrap();
            sim.houses_mut_for_test()
                .get_mut(&house)
                .unwrap()
                .set_country_for_test(Some(americans));
        }
        let gamma = sim.interner_mut_for_test().intern("Gamma");
        sim.houses_mut_for_test()
            .register(HouseState::new(gamma, 2, None, false, 0, 10));
        let unit = sim
            .spawn_object("AMCV", "Gamma", 40, 40, 0, &rules)
            .unwrap();
        let factory = sim
            .spawn_object("GAWEAP", "Beta", 30, 30, 0, &rules)
            .expect("buildable ground admits the Beta factory");
        let power_plant = sim
            .spawn_object("GAPOWR", "Beta", 30, 40, 0, &rules)
            .expect("buildable ground admits the Beta power plant");
        // DoList runs staged MEGAMISSIONs after ARCHIVE for the same
        // source. A Foot move clears the ArchiveTarget it just set.
        let beta_archiver = sim.spawn_object("AMCV", "Beta", 26, 25, 0, &rules).unwrap();
        let gamma_archiver = sim
            .spawn_object("AMCV", "Gamma", 41, 40, 0, &rules)
            .unwrap();
        (unit, factory, power_plant, beta_archiver, gamma_archiver)
    };
    let targets = add_targets(&mut worlds[0]);
    assert_eq!(add_targets(&mut worlds[1]), targets);
    let (gamma_unit, factory, power_plant, beta_archiver, gamma_archiver) = targets;
    for (source, sim) in (0..).zip(&mut worlds) {
        let alpha = sim.interner().get("Alpha").unwrap();
        sim.session_mut_for_test()
            .install_shared_house_sources(vec![0, 0], Some(source));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(alpha));
        sim.install_control_grants(grants.clone()).unwrap();
        assert!(!sim.apply_command(
            "Alpha",
            &Command::ToggleRepair { entity_id: factory },
            Some(&rules),
        ));
        let beta_house = sim.interner().get("Beta").unwrap();
        assert_eq!(
            sim.control_scope_for_source(source, beta_house),
            if source == 0 {
                ControlScope::FullControl
            } else {
                ControlScope::UnitsOnly
            },
        );
        assert_eq!(
            sim.find_factory(
                &rules,
                beta_house,
                rules.object("MTNK").unwrap(),
                false,
                true,
                true,
            ),
            Some(factory),
            "Beta's factory can build the targeted vehicle"
        );
        // The UDP path also carries commands that a remote source must refuse.
        for record in [
            sim.encode_stop_record(alpha, beta_unit).unwrap(),
            sim.encode_repair_record(alpha, factory).unwrap(),
            sim.encode_stop_record(alpha, gamma_unit).unwrap(),
            sim.encode_object_action_record(
                alpha,
                &Command::SellBuilding {
                    entity_id: power_plant,
                },
            )
            .unwrap(),
        ] {
            assert_eq!(record.house_id(), source);
            assert!(sim.issue_local_command(CommandEnvelope::synchronized(record, 0)));
        }
        for entity_id in [beta_unit, gamma_unit] {
            let record = sim
                .encode_megamission_record(
                    alpha,
                    &Command::Move {
                        entity_id,
                        target_rx: 45,
                        target_ry: 44,
                    },
                )
                .unwrap();
            assert_eq!(record.house_id(), source);
            assert!(sim.issue_local_command(CommandEnvelope::synchronized(record, 0)));
        }
        let production = sim
            .encode_production_record(
                alpha,
                ProductionEvent::Produce,
                sim.interner().get("MTNK").unwrap(),
                &rules,
            )
            .unwrap();
        let targeted = TargetHouseRecord::encode(1, &production).unwrap();
        assert_eq!(targeted.house_id(), source);
        assert!(sim.issue_local_command(CommandEnvelope::synchronized(targeted, 0)));
        if source == 1 {
            assert!(sim.issue_local_command(CommandEnvelope::new(
                alpha,
                0,
                Command::SetRally {
                    rx: 35,
                    ry: 35,
                    producer_ids: vec![factory],
                },
            )));
            for entity in [beta_archiver, gamma_archiver] {
                let mut record =
                    CommandRecord::encode(ARCHIVE_OPCODE, i32::from(source), 0, &[]).unwrap();
                ArchiveRecord {
                    house_id: source,
                    frame: 0,
                    entity_id: i32::try_from(entity).unwrap(),
                    target: MegaMissionTarget::Object {
                        id: i32::try_from(factory).unwrap(),
                    },
                }
                .write_into(&mut record)
                .unwrap();
                assert!(sim.issue_local_command(CommandEnvelope::synchronized(record, 0)));
            }
        }
        sim.publish_scenario_started();
    }
    assert_eq!(worlds[0].state_hash(), worlds[1].state_hash());
    advance_shared_house_pair(&mut worlds, &rules, &boundaries, 0..=4);
    let add_delta = |sim: &mut Simulation| {
        assert!(sim.session().started());
        let house = sim.interner_mut_for_test().intern("Delta");
        sim.houses_mut_for_test()
            .register(HouseState::new(house, 3, None, false, 0, 10));
        sim.spawn_object("AMCV", "Delta", 48, 48, 0, &rules)
            .expect("the new House's unit must be a live command target")
    };
    let late_unit = add_delta(&mut worlds[0]);
    assert_eq!(add_delta(&mut worlds[1]), late_unit);
    for (source, sim) in (0..).zip(&mut worlds) {
        let alpha = sim.interner().get("Alpha").unwrap();
        let stop = sim.encode_stop_record(alpha, late_unit).unwrap();
        assert_eq!(stop.house_id(), source);
        assert!(sim.issue_local_command(CommandEnvelope::synchronized(stop, sim.session().tick())));
        if source == 1 {
            for entity_id in [beta_unit, gamma_unit] {
                let plan = sim
                    .encode_planning_order_record(
                        alpha,
                        &Command::Move {
                            entity_id,
                            target_rx: 47,
                            target_ry: 46,
                        },
                        None,
                    )
                    .unwrap();
                assert_eq!(plan.house_id(), source);
                assert!(
                    sim.issue_local_command(CommandEnvelope::synchronized(
                        plan,
                        sim.session().tick()
                    ))
                );
            }
        }
    }
    advance_shared_house_pair(&mut worlds, &rules, &boundaries, 5..=10);
    for sim in &worlds {
        use crate::sim::combat::TargetKind;

        assert_eq!(
            sim.entities().get(factory).unwrap().archive_target(),
            Some(TargetKind::Cell(35, 35))
        );
        assert_eq!(
            sim.entities().get(beta_archiver).unwrap().archive_target(),
            Some(TargetKind::Entity(factory))
        );
        assert_eq!(
            sim.entities().get(gamma_archiver).unwrap().archive_target(),
            None
        );
        assert_eq!(
            sim.entities()
                .get(power_plant)
                .unwrap()
                .mission
                .effective()
                .known(),
            Some(MissionType::Selling)
        );
    }
    advance_shared_house_pair(&mut worlds, &rules, &boundaries, 11..=15);
    for boundary in &boundaries {
        let applied = boundary.applied.borrow();
        let outcome = |source, opcode, subject| {
            applied.iter().find_map(|(frame, record, ok)| {
                if record.house_id() != source || record.opcode() != opcode {
                    return None;
                }
                let actor = StopRecord::decode(record)
                    .map(|event| event.entity_id)
                    .or_else(|| RepairRecord::decode(record).map(|event| event.entity_id))
                    .or_else(|| ObjectActionRecord::decode(record).map(|event| event.entity_id))
                    .or_else(|| MegaMissionRecord::decode(record).map(|event| event.source_id))
                    .or_else(|| ArchiveRecord::decode(record).map(|event| event.entity_id))?;
                (u64::try_from(actor).ok() == Some(subject)).then_some((*frame, *ok))
            })
        };
        assert_eq!(outcome(0, IDLE_OPCODE, beta_unit), Some((10, true)));
        assert_eq!(outcome(1, IDLE_OPCODE, beta_unit), Some((10, true)));
        assert_eq!(outcome(0, REPAIR_OPCODE, factory), Some((10, true)));
        assert_eq!(outcome(1, REPAIR_OPCODE, factory), Some((10, false)));
        assert_eq!(outcome(0, IDLE_OPCODE, gamma_unit), Some((10, true)));
        assert_eq!(outcome(1, IDLE_OPCODE, gamma_unit), Some((10, false)));
        assert_eq!(outcome(0, MEGAMISSION_OPCODE, beta_unit), Some((10, true)));
        assert_eq!(outcome(1, MEGAMISSION_OPCODE, beta_unit), Some((10, true)));
        assert_eq!(outcome(0, MEGAMISSION_OPCODE, gamma_unit), Some((10, true)));
        assert_eq!(
            outcome(1, MEGAMISSION_OPCODE, gamma_unit),
            Some((10, false))
        );
        let movement = |source, actor| {
            applied
                .iter()
                .filter(|(frame, record, _)| *frame == 10 && record.house_id() == source)
                .filter_map(|(_, record, _)| MegaMissionRecord::decode(record))
                .find(|event| u64::try_from(event.source_id).ok() == Some(actor))
                .unwrap()
                .order
        };
        assert_ne!(
            movement(0, beta_unit),
            movement(0, gamma_unit),
            "both of the permitted units participate in formation spread"
        );
        assert_eq!(
            movement(1, beta_unit),
            MegaMissionOrder::Move {
                target_x: 45,
                target_y: 44
            },
            "the denied formation member cannot shift the permitted move"
        );
        // Sell also reaches one of the inner actor-ownership checks.
        let sell = ObjectAction::Sell.opcode();
        assert_eq!(outcome(0, sell, power_plant), Some((10, true)));
        assert_eq!(outcome(1, sell, power_plant), Some((10, false)));
        assert_eq!(outcome(1, ARCHIVE_OPCODE, factory), Some((10, true)));
        assert_eq!(outcome(1, ARCHIVE_OPCODE, beta_archiver), Some((10, true)));
        assert_eq!(
            outcome(1, ARCHIVE_OPCODE, gamma_archiver),
            Some((10, false))
        );
        assert_eq!(outcome(0, IDLE_OPCODE, late_unit), Some((15, false)));
        assert_eq!(outcome(1, IDLE_OPCODE, late_unit), Some((15, false)));

        let plans: Vec<_> = applied
            .iter()
            .filter(|(frame, record, _)| *frame == 15 && record.house_id() == 1)
            .filter_map(|(_, record, accepted)| {
                let (event, flag) = MegaMissionRecord::decode_planned(record)?;
                (flag == 1).then_some((u64::try_from(event.source_id).ok()?, *accepted))
            })
            .collect();
        assert_eq!(plans, [(beta_unit, true), (gamma_unit, false)]);

        let mut targeted: Vec<_> = applied
            .iter()
            .filter(|(_, record, _)| record.opcode() == TARGET_HOUSE_OPCODE)
            .map(|(frame, record, accepted)| {
                let event = TargetHouseRecord::decode(record).unwrap();
                assert_eq!(event.target_house, 1);
                assert_eq!(
                    ProductionRecord::decode(&event.command).unwrap().event,
                    ProductionEvent::Produce
                );
                (*frame, record.house_id(), *accepted)
            })
            .collect();
        targeted.sort_unstable();
        assert_eq!(targeted, [(10, 0, true), (10, 1, false)]);
    }
    assert_eq!(worlds[0].state_hash(), worlds[1].state_hash());
    for sim in &worlds {
        let alpha = sim.interner().get("Alpha").unwrap();
        let beta = sim.interner().get("Beta").unwrap();
        let gamma = sim.interner().get("Gamma").unwrap();
        let factories = sim.production().factories();
        assert!(factories.view(alpha, ProductionCategory::Vehicle).is_none());
        let production = factories.view(beta, ProductionCategory::Vehicle).unwrap();
        assert_eq!(
            production.object.map(|product| product.type_id),
            sim.interner().get("MTNK")
        );
        assert!(production.queue.is_empty());
        let paths = sim.planning_paths(beta);
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].actor_id, beta_unit);
        assert_eq!(paths[0].cells, [(47, 46)]);
        assert!(sim.planning_paths(gamma).is_empty());
    }
}
