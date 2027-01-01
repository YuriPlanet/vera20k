//! Large Planning Mode clicks through the input, packet, replay and frame owners.

use super::*;
use crate::net::event_packet::{EventPacketCodec, NATIVE_EVENT_PACKET_CAPACITY};
use crate::sim::command::{Command, MegaMissionRecord, planning_batch};
use crate::sim::command_queue::{FRAMEINFO_EVENT_OPCODE, FrameInfo};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::replay::{REPLAY_VERSION, ReplayHeader, ReplayLog, ReplayRunner};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::{FrameEffects, Simulation, TickLane};
use std::num::{NonZeroU8, NonZeroU64};
use std::time::Instant;

const LIMIT: usize = 20_000;

fn rules() -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nSight=0\n\
         MovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [Clear]\nTrack=100%\nFoot=100%\nWheel=100%\n",
    ))
    .unwrap()
}

fn install_lockstep(sim: &mut Simulation) {
    let rival = sim.interner().get("Russians").unwrap();
    sim.houses_mut_for_test()
        .insert_for_test(HouseState::new(rival, 0, None, true, 0, 10));
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Wol);
    sim.install_network_timing(10);
    sim.network_command_queues()
        .install_timing(1, NonZeroU8::MIN, [0, 1]);
    sim.network_command_queues().configure_sequenced_clock(30);
}

// Use real spawns so both houses participate in the ordinary defeat and
// ownership checks, even on the first frame of the lockstep test.
fn arena(rules: &RuleSet, size: u16, network: bool) -> (Simulation, InternedId) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, size);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 20,
        off_fc: -256,
        off_100: -256,
        off_104: 512,
        off_108: 512,
    }));
    sim.set_input_delay_ticks(0);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    if network {
        install_lockstep(&mut sim);
        sim.spawn_object("PLANNER", "Russians", size - 3, size - 3, 0, rules)
            .unwrap();
    }
    (sim, owner)
}

fn army(rules: &RuleSet, count: usize, network: bool) -> (Simulation, InternedId, Vec<u64>) {
    let (mut sim, owner) = arena(rules, if count > 1600 { 192 } else { 72 }, network);
    sim.hash_state_every(NonZeroU64::MIN);
    sim.session_mut_for_test().set_binary_frame_for_test(3);
    let width = if count > 1600 { 150 } else { 40 };
    let ids = (0..count as u16)
        .map(|i| {
            sim.spawn_object(
                "PLANNER",
                "Americans",
                24 + i % width,
                24 + i / width,
                0,
                rules,
            )
            .unwrap()
        })
        .collect();
    (sim, owner, ids)
}

fn click(
    sim: &mut Simulation,
    owner: InternedId,
    ids: &[u64],
    cell: (u16, u16),
) -> Result<bool, PlanningRefusal> {
    let orders = ids
        .iter()
        .map(|&entity_id| {
            CommandEnvelope::new(
                owner,
                sim.session().tick(),
                Command::Move {
                    entity_id,
                    target_rx: cell.0,
                    target_ry: cell.1,
                },
            )
        })
        .collect();
    queue_orders_in_sim(sim, owner, ids, orders, Some(PlanningCell::Click(cell)))
}

#[test]
fn no_partial_click_when_backlogged() {
    let (mut sim, owner, ids) = army(&rules(), 300, false);
    let slots = sim.available_local_command_slots();
    let commit = plan_commit_command(sim.client_world()).unwrap();
    assert!(sim.issue_local_commands(std::iter::repeat_n(commit, slots - 2)));
    assert!(matches!(
        click(&mut sim, owner, &ids, (12, 12)),
        Err(PlanningRefusal::Capacity)
    ));
    assert_eq!(sim.available_local_command_slots(), 2);
}

#[test]
fn z_f_drags_keep_unit_destinations_when_the_mouse_is_released_first() {
    drive_formation_route(false);
}

#[test]
fn z_f_drags_keep_the_last_waypoint_when_z_is_released_first() {
    drive_formation_route(true);
}

fn advance_formation_frame(sim: &mut Simulation, rules: &RuleSet) {
    let out = sim
        .advance_app_frame(
            &[],
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::empty(),
        )
        .unwrap();
    assert!(out.tick.frame_committed && out.network_failure.is_none());
}

fn drive_formation_route(release_z_first: bool) {
    use crate::app::input::context_order::queue_formation_line;
    use crate::app::input::hotkeys::HotkeyBindings;
    use crate::app::input::messages::MessageEnv;
    use crate::app::presentation::sidebar_surface::MessageLaneView;
    use crate::app::shell_rules::{RulesSource, ShellRules};
    use crate::sim::runtime::SimRuntime;
    use winit::keyboard::{Key, KeyLocation, ModifiersState};

    let rules = rules();
    let (sim, owner, ids) = army(&rules, 3, false);
    let mut runtime = SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules.clone();
    let mut host = SimHost::without_drivers_for_test();
    host.install(Some(runtime));
    let mut bus = CommandBus {
        sim_runtime: &mut host,
        match_diagnostics: &Default::default(),
        live_network: None,
        messages: &mut Default::default(),
        message_env: MessageEnv {
            bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
            rules_source: RulesSource::MatchThenShell,
            shell_rules: &ShellRules::new(None),
            house_colors: &Default::default(),
            now_ms: 0,
            replay_playback: false,
            lane: MessageLaneView {
                x: 0,
                y: 0,
                width: 640,
                typing: false,
            },
            detailed_eva_text: false,
            campaign_faction_colors: false,
            chat_box: None,
            chat_box_top_left: Default::default(),
        },
    };
    let keys = HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nPlanningMode=90\nFollow=70\n"));
    let mut input = MatchInputState::new(keys);
    input.replace_selection_order(ids.clone(), true);
    let mut audio = MatchAudioState::default();
    let strings = Strings::new(None);
    let z = input.hotkey_bindings().resolve_event(
        &Key::Character("z".into()),
        KeyLocation::Standard,
        ModifiersState::empty(),
    );
    let z_edge = |input: &mut MatchInputState,
                  bus: &mut CommandBus<'_>,
                  audio: &mut MatchAudioState,
                  state| {
        assert!(key_edge(
            input,
            bus,
            audio,
            &strings,
            z,
            KeyCode::KeyZ,
            state,
            false
        ));
    };
    z_edge(&mut input, &mut bus, &mut audio, ElementState::Pressed);
    let center = |x, y| {
        let (left, top) = crate::map::terrain::iso_to_screen(x, y, 0);
        (left + 30.0, top + 15.0)
    };
    // Reverse the drag for the second line. The last drag is a Shift block.
    for (y, left, right, block) in [(25, 24, 26, false), (26, 26, 24, false), (27, 24, 26, true)] {
        let modifiers = if block {
            ModifiersState::SHIFT
        } else {
            ModifiersState::empty()
        };
        let f = input.hotkey_bindings().resolve_event(
            &Key::Character("f".into()),
            KeyLocation::Standard,
            modifiers,
        );
        assert_eq!(f, HotkeyResolution::Command(HotkeyCommand::FormationLine));
        assert!(!key_edge(
            &mut input,
            &mut bus,
            &mut audio,
            &strings,
            f,
            KeyCode::KeyF,
            ElementState::Pressed,
            false
        ));
        let line = input.formation_line_mut();
        line.press_key(KeyCode::KeyF);
        line.begin(center(left, y), ids.len(), block);
        line.extend(center(right, y));
        assert!(line.release_key(KeyCode::KeyF));
        if block && release_z_first {
            z_edge(&mut input, &mut bus, &mut audio, ElementState::Released);
            assert!(input.planning().active());
            assert!(!input.planning().owns_key(KeyCode::KeyZ));
        }
        let path = input.formation_line_mut().finish().unwrap();
        assert!(path.is_order());
        if y == 25 && !release_z_first {
            // A partial line would leave the next drag with incompatible
            // paths. Refuse it as a whole, then retry with everyone mobile.
            bus.sim_runtime
                .write_sim(SimWrite::Command)
                .unwrap()
                .simulation
                .entity_mut_for_test(ids[1])
                .unwrap()
                .set_unit_simple_deploy_for_test(true, false, false);
            assert!(queue_formation_line(
                &mut input,
                &mut bus,
                &mut audio,
                &mut Default::default(),
                &strings,
                &mut Default::default(),
                &path,
            ));
            let sim = &mut bus
                .sim_runtime
                .write_sim(SimWrite::Command)
                .unwrap()
                .simulation;
            assert!(sim.pending_command_snapshot().is_empty());
            sim.entity_mut_for_test(ids[1])
                .unwrap()
                .set_unit_simple_deploy_for_test(false, false, false);
        }
        assert!(queue_formation_line(
            &mut input,
            &mut bus,
            &mut audio,
            &mut Default::default(),
            &strings,
            &mut Default::default(),
            &path,
        ));
        if block {
            if !release_z_first {
                z_edge(&mut input, &mut bus, &mut audio, ElementState::Released);
            }
            break;
        }
        assert!(input.planning().active());
        let sim = &mut bus
            .sim_runtime
            .write_sim(SimWrite::Command)
            .unwrap()
            .simulation;
        advance_formation_frame(sim, &rules);
        let paths = sim.planning_paths(owner);
        let markers: Vec<_> = (25..=y).map(|row| (25, row)).collect();
        assert_eq!(paths.len(), ids.len());
        assert!(
            paths
                .iter()
                .all(|path| path.editing && path.cells == markers)
        );
        assert_eq!(
            sim.planning_selection_check(&ids),
            PlanningSelectionCheck::Admit
        );
        for (&id, x) in ids.iter().zip(24..=26) {
            assert_eq!(sim.planning_move_destination(id), Some((x, y as i16)));
            assert!(
                sim.entities()
                    .get(id)
                    .unwrap()
                    .navigation
                    .nav_com()
                    .is_none()
            );
        }
    }
    assert!(!input.planning().active());
    let sim = &mut bus
        .sim_runtime
        .write_sim(SimWrite::Command)
        .unwrap()
        .simulation;
    let mut visits = [Vec::new(), Vec::new(), Vec::new()];
    for _ in 0..150 {
        advance_formation_frame(sim, &rules);
        for (&id, cells) in ids.iter().zip(&mut visits) {
            let position = &sim.entities().get(id).unwrap().position;
            let cell = (position.rx(), position.ry());
            if cell.1 > 24 && cells.last() != Some(&cell) {
                cells.push(cell);
            }
        }
        if visits.iter().all(|path| path.len() >= 3) {
            break;
        }
    }
    assert_eq!(
        visits,
        [24, 25, 26].map(|x| vec![(x, 25), (x, 26), (x, 27)])
    );
    assert!(sim.planning_paths(owner).is_empty());
}

fn queue_pair(sim: &mut Simulation, owner: InternedId, ids: &[u64]) {
    let orders = ids
        .iter()
        .zip([23, 25])
        .map(|(&entity_id, target_rx)| {
            CommandEnvelope::new(
                owner,
                sim.session().tick(),
                Command::Move {
                    entity_id,
                    target_rx,
                    target_ry: 30,
                },
            )
        })
        .collect();
    assert!(
        queue_orders_in_sim(
            sim,
            owner,
            ids,
            orders,
            Some(PlanningCell::Formation((24, 30)))
        )
        .unwrap()
    );
}

#[test]
fn loading_a_formation_draws_each_active_destination_after_the_plan_is_cleared() {
    crate::test_fixture::on_game_stack(|| {
        use crate::sim::components::{DriveCoord, NavTargetRef};
        use crate::sim::snapshot::GameSnapshot;
        let rules = rules();
        let (mut sim, owner, ids) = army(&rules, 3, false);
        sim.spawn_object("PLANNER", "Russians", 48, 48, 0, &rules)
            .unwrap();
        queue_pair(&mut sim, owner, &ids[..2]);
        let commit = plan_commit_command(sim.client_world()).unwrap();
        assert!(sim.issue_local_command(commit));
        // A third unit receives an ordinary move without a shared marker.
        assert!(sim.apply_command(
            "Americans",
            &Command::Move {
                entity_id: ids[2],
                target_rx: 26,
                target_ry: 30,
            },
            Some(&rules)
        ));
        for _ in 0..14 {
            advance_formation_frame(&mut sim, &rules);
        }
        for &id in &ids {
            sim.entities_mut_for_test().set_selected_for_test(id, true);
        }
        let check_lines = |world: &Simulation, shared: bool| {
            let graph = world.planning_draw_graph(owner, None, None);
            for (&id, x) in ids.iter().zip([23, 25, 26]) {
                let nav = &world.entities().get(id).unwrap().navigation;
                assert_eq!(nav.nav_com(), Some(NavTargetRef::cell(x, 30)));
                let actor = graph.actors.iter().find(|a| a.actor_id == id).unwrap();
                let end = if shared && id != ids[2] { 24 } else { x };
                assert_eq!(
                    actor.current_leg.as_ref().unwrap().target,
                    DriveCoord::cell(end, 30, 0)
                );
            }
        };
        check_lines(&sim, true);
        for custom in [true, false] {
            let mut saved = sim.clone();
            if custom {
                let mode = ScenarioGameMode::Skirmish;
                let policy = mode
                    .stock_rule_policy(None)
                    .with_uses_campaign_diplomacy(true);
                saved.install_session_admission(mode, None, policy);
            }
            assert_eq!(saved.retains_snapshot_continuation(), custom);
            let bytes = GameSnapshot::save(&saved, 0, 0, "Formation", 0);
            let mut resumed = GameSnapshot::load(&bytes)
                .unwrap()
                .restore_references_for_test()
                .unwrap();
            resumed.resolve_type_handles(&rules);
            *resumed.resolved_terrain_mut_for_test() = saved.resolved_terrain().cloned();
            check_lines(&resumed, custom);
            for &id in &ids {
                let mut expected = saved.entities().get(id).unwrap().navigation.clone();
                if !custom {
                    expected.clear_nav_com_aux();
                }
                assert_eq!(resumed.entities().get(id).unwrap().navigation, expected);
            }
        }
    });
}

#[test]
fn same_tick_offline_clicks_and_formation_keep_input_order_through_release() {
    let rules = rules();
    for release in [false, true] {
        let (mut sim, owner, ids) = army(&rules, 2, false);
        let target_id = sim
            .spawn_object("PLANNER", "Russians", 28, 28, 0, &rules)
            .unwrap();
        assert!(click(&mut sim, owner, &ids, (24, 27)).unwrap());
        let attacks = ids
            .iter()
            .map(|&attacker_id| {
                CommandEnvelope::new(
                    owner,
                    sim.session().tick(),
                    Command::Attack {
                        attacker_id,
                        target_id,
                    },
                )
            })
            .collect();
        assert!(queue_orders_in_sim(&mut sim, owner, &ids, attacks, None).unwrap());
        queue_pair(&mut sim, owner, &ids);
        assert!(click(&mut sim, owner, &ids, (24, 33)).unwrap());
        if release {
            let commit = plan_commit_command(sim.client_world()).unwrap();
            assert!(sim.issue_local_command(commit));
        }
        advance_formation_frame(&mut sim, &rules);
        let paths = sim.planning_paths(owner);
        assert_eq!(paths.len(), 2);
        for path in paths {
            assert_eq!(path.editing, !release);
            if release {
                // The first waypoint can already be executing.
                assert!(path.cells.ends_with(&[(28, 28), (24, 30), (24, 33)]));
            } else {
                assert_eq!(path.cells, [(24, 27), (28, 28), (24, 30), (24, 33)]);
            }
        }
    }
}

#[test]
fn campaign_formation_slots_require_player_control_beyond_alliance() {
    let rules = rules();
    let (mut sim, owner, ids) = army(&rules, 2, false);
    queue_pair(&mut sim, owner, &ids);
    advance_formation_frame(&mut sim, &rules);
    let viewer = sim.interner().get("Russians").unwrap();
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Campaign);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(viewer));
    sim.house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("RUSSIANS".into());
    for controlled in [true, false] {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_is_human_for_test(false);
        house.set_player_control_for_test(controlled);
        let graph = sim.planning_draw_graph(viewer, None, None);
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.formation_slots.len(), if controlled { 2 } else { 0 });
        for &id in &ids {
            let actor = graph.actors.iter().find(|a| a.actor_id == id).unwrap();
            let target = actor.connection.as_ref().unwrap().target;
            assert_eq!(target == graph.nodes[0].coord, !controlled);
        }
    }
}

#[test]
fn formation_waypoints_keep_distinct_goals_across_packets_and_shared_clicks() {
    let rules = rules();
    let (mut sim, owner, ids) = army(&rules, 75, true);
    let mut peer = sim.clone();
    let rival = peer.interner().get("Russians").unwrap();
    peer.session_mut_for_test()
        .set_current_house_for_test(Some(rival));
    for row in [10, 15] {
        let orders = ids
            .iter()
            .enumerate()
            .map(|(i, &entity_id)| {
                CommandEnvelope::new(
                    owner,
                    sim.session().tick(),
                    Command::Move {
                        entity_id,
                        target_rx: 12 + i as u16 % 25,
                        target_ry: row + i as u16 / 25,
                    },
                )
            })
            .collect();
        assert!(
            queue_orders_in_sim(
                &mut sim,
                owner,
                &ids,
                orders,
                Some(PlanningCell::Formation((24, row + 1)))
            )
            .unwrap()
        );
        assert!(deliver(&mut sim, &mut peer).1 > 1);
        for _ in 0..2 {
            for world in [&mut sim, &mut peer] {
                advance_formation_frame(world, &rules);
            }
            assert_eq!(sim.state_hash(), peer.state_hash());
        }
        assert_eq!(sim.planning_connect_actors(&ids[..1]), ids);
        for (i, &actor) in ids.iter().enumerate() {
            assert_eq!(
                sim.planning_move_destination(actor),
                Some((12 + i as i16 % 25, row as i16 + i as i16 / 25))
            );
        }
    }
    // A normal click from one member still extends the whole shared route.
    assert!(click(&mut sim, owner, &ids[..1], (20, 20)).unwrap());
    execute_at_current_frame(&mut sim, &rules);
    let paths = sim.planning_paths(owner);
    assert_eq!(paths.len(), ids.len());
    assert!(
        paths
            .iter()
            .all(|p| p.cells == [(24, 11), (24, 16), (20, 20)])
    );
}

#[test]
fn formation_batches_preserve_mixed_move_orders_and_reject_oversized_counts() {
    use crate::sim::combat::TargetKind;
    let (sim, owner, ids) = army(&rules(), 24, false);
    let original: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, &entity_id)| {
            let x = 14 + i as u16;
            let order = if i < 12 {
                Command::Move {
                    entity_id,
                    target_rx: x,
                    target_ry: 12,
                }
            } else {
                Command::AttackMove {
                    entity_id,
                    target: None,
                    destination: Some(TargetKind::Cell(x, 12)),
                }
            };
            sim.encode_planning_order_record(owner, &order, Some((26, 12)))
                .unwrap()
        })
        .collect();
    let packed = planning_batch::pack_formation(
        original
            .iter()
            .cloned()
            .map(|r| CommandEnvelope::synchronized(r, 0))
            .collect(),
    );
    assert!(packed.len() < original.len());
    let mut expanded = Vec::new();
    for cmd in packed {
        let Command::SynchronizedRecord { mut record } = cmd.payload else {
            panic!()
        };
        assert!(planning_batch::is_formation(&record));
        record.set_frame_stamp(51);
        expanded.extend(planning_batch::unpack(&record).unwrap());
        record.payload_mut()[5] = u8::MAX;
        assert!(planning_batch::unpack(&record).is_none());
    }
    assert_eq!(expanded, original);
}

#[test]
fn packed_orders_round_trip_sparse_ids_and_preserve_distinct_clicks() {
    let (sim, owner, mut ids) = army(&rules(), 600, false);
    ids.reverse();
    ids.swap(18, 19);
    let original: Vec<_> = ids
        .iter()
        .map(|&entity_id| {
            let order = if entity_id % 301 == 0 {
                Command::Move {
                    entity_id,
                    target_rx: 7,
                    target_ry: 9,
                }
            } else {
                Command::Move {
                    entity_id,
                    target_rx: 12,
                    target_ry: 11,
                }
            };
            sim.encode_planning_order_record(owner, &order, Some((12, 11)))
                .unwrap()
        })
        .collect();
    let packed = planning_batch::pack(
        original
            .iter()
            .cloned()
            .map(|r| CommandEnvelope::synchronized(r, 0))
            .collect(),
    );
    let mut expanded = Vec::new();
    for cmd in packed {
        let Command::SynchronizedRecord { mut record } = cmd.payload else {
            panic!()
        };
        record.set_frame_stamp(51);
        expanded.extend(planning_batch::unpack(&record).unwrap());
        record.payload_mut()[5] = 0;
        assert!(planning_batch::unpack(&record).is_none());
    }
    assert_eq!(expanded, original);
}

// Split a click over two execution frames with the production packet codec.
// Return bytes and packet count, including the frame headers.
fn deliver(sim: &mut Simulation, other: &mut Simulation) -> (usize, usize) {
    let mut total = (0, 0);
    let frame = sim.session().binary_frame() as i32;
    while sim.pending_local_command_count() > 0 {
        let mut queues = sim.network_command_queues();
        let records = queues.local_records().unwrap();
        let header = FrameInfo {
            house_id: 1,
            event_frame: frame + i32::from(total.1 > 0),
            checksum: 0,
            timing_word: 0,
            delay: 0,
        };
        let packet = EventPacketCodec::default()
            .encode_packet(&records, header, frame, NATIVE_EVENT_PACKET_CAPACITY)
            .unwrap();
        assert!(!packet.mirrors.is_empty());
        queues.commit_local_mirrors(&packet.mirrors).unwrap();
        let mut received = Vec::new();
        EventPacketCodec::default()
            .decode_packet(&packet.bytes, |record| {
                if record.opcode() != FRAMEINFO_EVENT_OPCODE {
                    assert!(
                        other
                            .network_command_queues()
                            .admit_received(record.clone())
                    );
                    received.push(record);
                }
                true
            })
            .unwrap();
        assert_eq!(packet.mirrors, received);
        total.0 += packet.bytes.len();
        total.1 += 1;
    }
    total
}

fn shared_waypoints(count: usize, network: bool) {
    let rules = rules();
    let (mut sim, owner, ids) = army(&rules, count + 1, network);
    let mut peer = network.then(|| sim.clone());
    if let Some(peer) = peer.as_mut() {
        let rival = peer.interner().get("Russians").unwrap();
        peer.session_mut_for_test()
            .set_current_house_for_test(Some(rival));
    }
    let mut playback = sim.clone();
    let mut log = ReplayLog::new(ReplayHeader {
        version: REPLAY_VERSION,
        tick_hz: 30,
        seed: sim.session().seed(),
        map_name: sim.session().map_name().to_owned(),
        rules_hash: 0,
        pixel_conversion_bounds: sim.session().pixel_conversion_bounds(),
    });
    let selected = &ids[..count];
    let mut applied = Vec::new();
    let mut packets = (0, 0);
    let mut cells = Vec::new();
    for cell in [(12, 12), (18, 18)] {
        let start = Instant::now();
        assert!(click(&mut sim, owner, selected, cell).unwrap());
        let encode = start.elapsed();
        if let Some(peer) = peer.as_mut() {
            let sent = deliver(&mut sim, peer);
            if count == LIMIT {
                assert!(sent.1 > 1);
            }
            packets.0 += sent.0;
            packets.1 += sent.1;
        }
        let transfer = start.elapsed() - encode;
        for _ in 0..if network { 2 } else { 1 } {
            let mut out = sim
                .advance_app_frame(
                    &[],
                    &rules,
                    33,
                    TickLane::Ordinary,
                    &mut FrameEffects::empty(),
                )
                .unwrap();
            assert!(out.tick.frame_committed && out.network_failure.is_none());
            log.record_tick(
                out.tick.tick,
                out.take_admitted_commands(),
                out.tick.state_hash,
            );
            if let Some(peer) = peer.as_mut() {
                let other = peer
                    .advance_app_frame(
                        &[],
                        &rules,
                        33,
                        TickLane::Ordinary,
                        &mut FrameEffects::empty(),
                    )
                    .unwrap();
                assert_eq!(out.tick.state_hash.unwrap(), other.tick.state_hash.unwrap());
            }
        }
        eprintln!(
            "units={count} network={network} cell={cell:?} encode={encode:?} transfer={transfer:?} frames including hashes and peers={:?}",
            start.elapsed() - encode - transfer
        );
        cells.push(cell);
        let paths = sim.planning_paths(owner);
        assert_eq!(paths.len(), count);
        assert!(
            paths
                .iter()
                .zip(selected)
                .all(|(p, &id)| p.actor_id == id && p.cells == cells && p.editing)
        );
        assert_eq!(sim.planning_connect_actors(&[selected[0]]), selected);
        if count == LIMIT {
            assert!(matches!(
                click(&mut sim, owner, &ids[count..], cell),
                Err(PlanningRefusal::Capacity)
            ));
        }
    }
    let start = Instant::now();
    assert!(sim.issue_local_command(plan_commit_command(sim.client_world()).unwrap()));
    if let Some(peer) = peer.as_mut() {
        deliver(&mut sim, peer);
    }
    for _ in 0..6 {
        let mut observe =
            |_: &Simulation, record: &crate::sim::command::CommandRecord, accepted: bool| {
                if let Some((order, 2)) = MegaMissionRecord::decode_planned(record) {
                    assert!(accepted, "rejected dispatch {}", order.source_id);
                    applied.push(order.source_id as u64);
                }
            };
        let mut out = sim
            .advance_app_frame(
                &[],
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::empty().with_command_applied(&mut observe),
            )
            .unwrap();
        assert!(out.tick.frame_committed && out.network_failure.is_none());
        log.record_tick(
            out.tick.tick,
            out.take_admitted_commands(),
            out.tick.state_hash,
        );
        if let Some(peer) = peer.as_mut() {
            let other = peer
                .advance_app_frame(
                    &[],
                    &rules,
                    33,
                    TickLane::Ordinary,
                    &mut FrameEffects::empty(),
                )
                .unwrap();
            assert_eq!(out.tick.state_hash.unwrap(), other.tick.state_hash.unwrap());
        }
        if applied.len() >= count {
            break;
        }
    }
    eprintln!(
        "units={count} network={network} commit and dispatch={:?} wire={packets:?}",
        start.elapsed()
    );
    assert_eq!(applied.len(), count);
    assert_eq!(applied, selected);
    assert!(selected.iter().all(|&id| {
        sim.entities()
            .get(id)
            .unwrap()
            .navigation
            .nav_com()
            .is_some()
    }));
    let remaining = sim.planning_paths(owner);
    assert_eq!(remaining.len(), count);
    assert!(
        remaining
            .iter()
            .all(|p| p.cells == [(18, 18)] && !p.editing)
    );
    let mut bytes = Vec::new();
    log.write_json(&mut bytes).unwrap();
    let replay = ReplayLog::decode_json(&bytes).unwrap();
    let hashes = ReplayRunner::run_fixture(&mut playback, &replay, Some(&rules), None, 33);
    assert_eq!(
        hashes,
        log.ticks.iter().map(|t| t.state_hash).collect::<Vec<_>>()
    );
    assert_eq!(sim.state_hash(), playback.state_hash());
}

#[test]
fn packetized_waypoints_execute_and_replay() {
    shared_waypoints(1300, true);
}

fn execute_at_current_frame(sim: &mut Simulation, rules: &RuleSet) {
    let frame = sim.session().binary_frame() as i32;
    let mut queues = sim.network_command_queues();
    let records: Vec<_> = queues
        .local_records()
        .unwrap()
        .into_iter()
        .cloned()
        .map(|mut record| {
            record.set_frame_stamp(frame);
            record
        })
        .collect();
    queues.commit_local_mirrors(&records).unwrap();
    let out = sim
        .advance_app_frame(
            &[],
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::empty(),
        )
        .unwrap();
    assert!(out.tick.frame_committed && out.network_failure.is_none());
}

#[test]
fn restamped_small_and_large_clicks_keep_separate_groups_and_order() {
    let rules = rules();
    let (mut sim, owner, ids) = army(&rules, 130, true);
    assert!(click(&mut sim, owner, &ids[..1], (12, 12)).unwrap());
    sim.session_mut_for_test().set_binary_frame_for_test(4);
    assert!(click(&mut sim, owner, &ids[1..], (12, 12)).unwrap());
    execute_at_current_frame(&mut sim, &rules);
    assert_eq!(sim.planning_connect_actors(&ids[..1]), &ids[..1]);
    assert_eq!(sim.planning_connect_actors(&ids[1..2]), &ids[1..]);

    // A small edit followed by a large edit for the same actor must
    // reach that actor's path in the order the player issued them.
    let (mut sim, owner, ids) = army(&rules, 130, true);
    assert!(click(&mut sim, owner, &ids[..1], (14, 14)).unwrap());
    assert!(click(&mut sim, owner, &ids, (18, 18)).unwrap());
    execute_at_current_frame(&mut sim, &rules);
    let paths = sim.planning_paths(owner);
    let first = paths.iter().find(|p| p.actor_id == ids[0]).unwrap();
    assert_eq!(first.cells, [(14, 14), (18, 18)]);
}

#[test]
fn unarmed_group_can_close_a_patrol_across_multiple_batches() {
    let rules = rules();
    let (mut sim, owner, ids) = army(&rules, 510, true);
    assert!(!sim.techno_can_attack_move(ids[0], &rules));
    for cell in [(12, 12), (18, 18)] {
        assert!(click(&mut sim, owner, &ids, cell).unwrap());
        execute_at_current_frame(&mut sim, &rules);
    }
    let commands = ids
        .iter()
        .map(|&id| {
            let order = sim.encode_plan_connect_record(owner, id, (12, 12)).unwrap();
            CommandEnvelope::synchronized(order, sim.session().tick())
        })
        .collect();
    assert!(submit_plan_click(&mut sim, commands, None).unwrap());
    execute_at_current_frame(&mut sim, &rules);
    let paths = sim.planning_paths(owner);
    assert_eq!(paths.len(), ids.len());
    assert!(paths.iter().all(|p| p.loop_start == Some(0)));
}

#[test]
#[ignore = "20,000-unit planning and replay stress test"]
fn full_army_offline_and_lockstep() {
    for network in [false, true] {
        shared_waypoints(LIMIT, network);
    }
}

// A free two-cell lane for every tank exercises actual movement, completion
// and idle continuation, independently of collisions at a shared destination.
fn drive_lanes(rows: u16, network: bool) {
    let rules = rules();
    let (mut sim, owner) = arena(&rules, 320, network);
    sim.hash_state_every(NonZeroU64::new(1000).unwrap());
    let start = Instant::now();
    let mut lanes = Vec::new();
    for row in 0..rows {
        for column in 0..100 {
            let (x, y) = (4 + 3 * column, 4 + row);
            let id = sim
                .spawn_object("PLANNER", "Americans", x, y, 0, &rules)
                .unwrap();
            lanes.push((id, x, y));
        }
    }
    let spawn = start.elapsed();
    let mut peer = network.then(|| sim.clone());
    if let Some(other) = peer.as_mut() {
        let rival = other.interner().get("Russians").unwrap();
        other
            .session_mut_for_test()
            .set_current_house_for_test(Some(rival));
    }
    let step = |sim: &mut Simulation, peer: &mut Option<Simulation>| {
        let out = sim
            .advance_app_frame(
                &[],
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::empty(),
            )
            .unwrap();
        assert!(out.tick.frame_committed && out.network_failure.is_none());
        if let Some(other) = peer.as_mut() {
            let remote = other
                .advance_app_frame(
                    &[],
                    &rules,
                    33,
                    TickLane::Ordinary,
                    &mut FrameEffects::empty(),
                )
                .unwrap();
            assert!(remote.tick.frame_committed && remote.network_failure.is_none());
            assert_eq!(
                out.multiplayer_checksum.unwrap().checksum.unwrap().value,
                remote.multiplayer_checksum.unwrap().checksum.unwrap().value
            );
        }
    };
    for delta in [1, 2] {
        for &(id, x, y) in &lanes {
            assert!(click(&mut sim, owner, &[id], (x + delta, y)).unwrap());
        }
        if let Some(other) = peer.as_mut() {
            deliver(&mut sim, other);
            step(&mut sim, &mut peer);
        }
        step(&mut sim, &mut peer);
        let paths = sim.planning_paths(owner);
        assert_eq!(paths.len(), lanes.len());
        assert!(paths.iter().all(|p| p.cells.len() == usize::from(delta)));
    }
    let edits = start.elapsed() - spawn;
    eprintln!(
        "{} moving units spawn={spawn:?}, edit={edits:?}",
        lanes.len()
    );
    assert!(sim.issue_local_command(plan_commit_command(sim.client_world()).unwrap()));
    if let Some(other) = peer.as_mut() {
        deliver(&mut sim, other);
    }
    let mut first = vec![false; lanes.len()];
    let mut arrived = 0;
    for frame in 1..=120 {
        step(&mut sim, &mut peer);
        arrived = 0;
        for (i, &(id, x, y)) in lanes.iter().enumerate() {
            let unit = sim.entities().get(id).unwrap();
            let cell = (unit.position.rx(), unit.position.ry());
            first[i] |= cell == (x + 1, y);
            if first[i] && cell == (x + 2, y) && unit.navigation.nav_com().is_none() {
                arrived += 1;
            }
        }
        if arrived == lanes.len() {
            eprintln!(
                "network={network} {arrived} units finished both legs in {frame} frames, {:?}",
                start.elapsed() - spawn - edits
            );
            break;
        }
    }
    assert_eq!(
        arrived,
        lanes.len(),
        "{} saw first leg",
        first.iter().filter(|&&b| b).count()
    );
    assert!(sim.planning_paths(owner).is_empty());
    if let Some(other) = peer.as_ref() {
        assert_eq!(sim.state_hash(), other.state_hash());
        assert!(other.planning_paths(owner).is_empty());
    }
}

#[test]
#[ignore = "20,000 spawned units driving two legs"]
fn full_army_moves_through_both_waypoints() {
    for network in [false, true] {
        drive_lanes(200, network);
    }
}
