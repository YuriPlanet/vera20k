//! The local player's authority, grants and manual priority.

use super::*;
use crate::sim::ext_modules::player_proxy::{PlayerAuthority, Policy, Refusal};
use crate::sim::scenario_session::ScenarioGameMode;

fn local_scene(network: bool) -> Arena {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    scene.sim.install_session_mode(if network { ScenarioGameMode::Lan } else { ScenarioGameMode::Skirmish });
    let local = scene.sim.houses().order()[1];
    let session = scene.sim.session_mut_for_test();
    session.set_current_house_for_test(Some(local));
    session.game_options_mut_for_test().short_game = false;
    if network {
        session.install_network_timing(10);
        session.install_network_command_timing(1, std::num::NonZeroU8::new(1).unwrap(), [1]);
    }
    scene.sim.ext_modules_mut().set_automation_allowed_for_test(true);
    // A world the app plays: batched paths and scans, separate turn streams.
    scene.sim.prepare_authored_replay_world();
    assert!(scene.sim.replay_presentation_enabled());
    scene
}

fn movement(actor: u64) -> Command {
    Command::Move { entity_id: actor, target_rx: 12, target_ry: 10 }
}

/// "Allow automation" gates the Copilot as it gates `client_send_order`:
/// off, no controller binds, and one that was bound can no longer order.
#[test]
fn player_proxy_needs_the_allow_automation_switch() {
    let mut scene = local_scene(false);
    let policy = Policy::OfflineOnly;
    let authority = PlayerAuthority::bind(&scene.sim, policy).unwrap();
    scene.sim.ext_modules_mut().set_automation_allowed_for_test(false);
    assert_eq!(PlayerAuthority::bind(&scene.sim, policy), Err(Refusal::AutomationNotAllowed));
    assert!(Copilot::new(&scene.sim, policy).is_err());
    assert_eq!(PlayerAuthority::bind(&scene.sim, Policy::RoomApprovedPlayer), Err(Refusal::Policy));
    let command = movement(scene.hidden_enemy);
    assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &command),
        Err(Refusal::AutomationNotAllowed)));
    assert_eq!(scene.sim.pending_local_command_count(), 0);
    // On a LAN every player accepted the module itself; that room's
    // switch stays off for every other module.
    let mut scene = local_scene(true);
    scene.sim.ext_modules_mut().set_automation_allowed_for_test(false);
    PlayerAuthority::bind(&scene.sim, Policy::RoomApprovedPlayer).unwrap();
}

#[test]
fn player_proxy_manual_orders_hold_only_what_they_command() {
    let scene = local_scene(false);
    let actor = scene.hidden_enemy;
    let owner = scene.sim.houses().order()[1];
    let left = |payload: Command| {
        let mut pilot = enabled(&scene, Permissions::ALL, ForceScope::AllOwned);
        pilot.hold_manual_order(&scene.sim, &CommandEnvelope::new(owner, 0, payload)).unwrap();
        let kind = scene.sim.interner().get("MTNK").unwrap();
        let grant = pilot.generation();
        (pilot.stage(grant, 0, movement(actor)).is_ok(),
         pilot.stage(grant, 0, Command::QueueProduction { type_id: kind }).is_ok())
    };
    assert_eq!(left(Command::OpenOptions), (true, true), "the menu commands nothing");
    assert_eq!(left(Command::DeployMcv { entity_id: actor }), (false, true));
    assert_eq!(left(Command::DeployMcv { entity_id: scene.visible_enemy }), (true, true));
    assert_eq!(left(Command::ExitMatch), (false, false));
    let mut pilot = enabled(&scene, Permissions::ALL, ForceScope::AllOwned);
    for gone in 1_000_000..1_010_000 {
        let entry = CommandEnvelope::new(owner, 0, Command::Stop { entity_id: gone });
        pilot.hold_manual_order(&scene.sim, &entry).expect("dead units leave room");
    }
}

/// The queue shows the sidebar's orders, planning mode's and those of a dead
/// unit as records.
#[test]
fn player_proxy_manual_records_hold_only_what_they_command() {
    use crate::sim::command::{CommandRecord, PlaceRecord, ProductionEvent, ProductionRecord, SpecialPlaceRecord};
    let scene = local_scene(false);
    let actor = scene.hidden_enemy;
    let owner = scene.sim.houses().order()[1];
    let stop = |id| scene.sim.encode_stop_record(owner, id).unwrap();
    let header = stop(actor);
    let (house_id, frame) = (header.house_id(), header.frame_stamp());
    let kind = scene.sim.interner().get("MTNK").unwrap();
    // Whether the queue's entry is the player's, then what the Copilot may
    // still order: the unit, production, placement, special weapons.
    let left = |record: CommandRecord| {
        let mut pilot = enabled(&scene, Permissions::ALL, ForceScope::AllOwned);
        let entry = CommandEnvelope::synchronized(record, 0);
        pilot.hold_manual_order(&scene.sim, &entry).unwrap();
        let grant = pilot.generation();
        let own = pilot.own_order(&entry);
        let mut may = |command| pilot.stage(grant, 0, command).is_ok();
        (own, [may(movement(actor)), may(Command::QueueProduction { type_id: kind }),
            may(Command::PlaceReadyBuilding { type_id: kind, rx: 12, ry: 10 }),
            may(Command::LaunchSuperWeapon { sw_type_id: kind, target_rx: 12, target_ry: 10 })])
    };
    let place = |type_index, x, y| {
        let mut record = header.clone();
        PlaceRecord { house_id, frame, rtti: 1, type_index, naval: 0, x, y }.write_into(&mut record);
        record
    };
    let mut cameo = header.clone();
    ProductionRecord { house_id, frame, event: ProductionEvent::Produce, rtti: 1, type_index: 0, naval: 0 }
        .write_into(&mut cameo);
    let special = SpecialPlaceRecord { house_id, frame, type_index: 0, cell: (12, 10) }.encode().unwrap();
    let planning = CommandRecord::encode(0x2B, i32::from(house_id), frame, header.payload()).unwrap();
    let here = scene.sim.encode_presence_record(owner, true, 0).unwrap();
    assert_eq!(left(cameo), (true, [true, false, true, true]));
    assert_eq!(left(place(0, 12, 10)), (true, [true, true, false, true]));
    assert_eq!(left(place(-1, 0, 0)), (false, [true; 4]), "a finished unit leaves by itself");
    assert_eq!(left(here), (false, [true; 4]), "the game says by itself that its player is here");
    assert_eq!(left(special), (true, [true, true, true, false]));
    assert_eq!(left(planning), (true, [false, true, true, true]));
    assert_eq!(left(stop(actor)), (true, [false, true, true, true]));
    assert_eq!(left(stop(scene.visible_enemy)), (true, [true; 4]));
}

#[test]
fn player_proxy_authority_refuses_unapproved_network_and_foreign_actor() {
    let mut scene = local_scene(true);
    assert!(matches!(PlayerAuthority::bind(&scene.sim, Policy::Disabled), Err(Refusal::Policy)));
    assert!(matches!(PlayerAuthority::bind(&scene.sim, Policy::OfflineOnly), Err(Refusal::Policy)));
    let authority = PlayerAuthority::bind(&scene.sim, Policy::RoomApprovedPlayer).unwrap();
    assert_eq!(authority.source(), 1);
    assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &movement(scene.own)), Err(Refusal::GoneOrForeign)));
    assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &Command::ExitMatch), Err(Refusal::Unsupported)));
    assert_eq!(scene.sim.pending_local_command_count(), 0);
    scene.sim.session_mut_for_test().set_current_house_for_test(None);
    assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &movement(scene.hidden_enemy)), Err(Refusal::Authority)));
    assert_eq!(scene.sim.pending_local_command_count(), 0);
}

#[test]
fn player_proxy_deploy_waits_for_berserk_to_expire() {
    let mut scene = local_scene(false);
    let sim = &mut scene.sim;
    let mcv = sim.spawn_object("MCV", "Americans", 15, 15, 0, &scene.rules).unwrap();
    sim.resolve_type_handles(&scene.rules);
    let authority = PlayerAuthority::bind(sim, Policy::OfflineOnly).unwrap();
    let deploy = Command::DeployMcv { entity_id: mcv };
    assert!(sim.entities_mut_for_test().apply_psychedelic(mcv, 1, true));
    assert!(matches!(
        authority.issue(sim, &scene.rules, &deploy),
        Err(Refusal::NativeRefused)
    ));
    assert_eq!(sim.pending_local_command_count(), 0);
    assert!(sim.entities_mut_for_test().count_down_berserk(mcv));
    authority.issue(sim, &scene.rules, &deploy).unwrap();
    assert_eq!(sim.pending_local_command_count(), 1);
}

#[test]
fn player_proxy_native_outlist_uses_local_sender_and_existing_codec() {
    let mut scene = local_scene(true);
    let authority = PlayerAuthority::bind(&scene.sim, Policy::RoomApprovedPlayer).unwrap();
    let command = movement(scene.hidden_enemy);
    let record = authority.issue(&mut scene.sim, &scene.rules, &command).unwrap();
    assert_eq!(record.house_id(), 1);
    assert_eq!(record.opcode(), crate::sim::command::MEGAMISSION_OPCODE);
    let decoded = scene.sim.decode_native_command_record(&record, scene.sim.session().tick()).unwrap();
    assert_eq!(decoded.owner, scene.sim.houses().order()[1]);
    assert_eq!(decoded.payload, command);
    assert_eq!(scene.sim.pending_local_command_count(), 1);
    assert_eq!(scene.sim.pending_command_snapshot()[0].payload, command);
}

use crate::sim::ext_modules::player_proxy::{Admission, Copilot, Domain, ForceScope, Grant, Permissions};

fn enabled(scene: &Arena, allowed: Permissions, scope: ForceScope) -> Copilot {
    let mut pilot = Copilot::new(&scene.sim, Policy::OfflineOnly).unwrap();
    pilot.configure(Grant { allowed, forces: scope, exclude_selected: true }).unwrap();
    pilot.autoplay(true).unwrap();
    pilot
}

#[test]
fn player_proxy_manual_override_cancels_old_tickets_and_is_unit_scoped() {
    let mut scene = local_scene(false);
    let a = scene.hidden_enemy;
    let b = scene.visible_enemy;
    let frame = scene.sim.session().binary_frame();
    let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::Only([a,b].into_iter().collect()));
    let first = pilot.stage(pilot.generation(), frame, movement(a)).unwrap();
    let second = pilot.stage(pilot.generation(), frame, movement(b)).unwrap();
    pilot.hold_actor(a).unwrap();
    pilot.release_actor(a);
    let results = pilot.flush(&mut scene.sim, &scene.rules);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].ticket, first);
    assert!(matches!(&results[0].admission, Admission::Refused(Refusal::ManualPriority)));
    assert_eq!(results[1].ticket, second);
    assert!(matches!(&results[1].admission, Admission::Queued(_)));
    assert_eq!(scene.sim.pending_local_command_count(), 1);
    pilot.selected([a].into_iter().collect()).unwrap();
    assert_eq!(pilot.stage(pilot.generation(), frame, movement(a)), Err(Refusal::ManualPriority));
    pilot.selected(Default::default()).unwrap();
    assert_eq!(pilot.stage(pilot.generation(), frame, movement(scene.own)), Err(Refusal::Scope));
}

#[test]
fn player_proxy_intents_cover_the_full_visible_force() {
    use vera20k_wasm_ext_abi::{copilot_intents_v1 as wire, snapshot_v1};
    use crate::sim::ext_modules::player_proxy::ObservationFailure;

    let scene = local_scene(false);
    let mut pilot = enabled(&scene, Permissions::ALL, ForceScope::AllOwned);
    let max = snapshot_v1::MAX_VISIBLE_ROWS;
    let actors: Vec<u64> = (1..=max as u64 + 1).collect();
    for count in [4096, 4097, 20_000, max] {
        let ids = &actors[..count];
        pilot.selected(ids.iter().copied().collect()).unwrap();
        let bytes = pilot.encode_intents(17, ids).unwrap();
        assert!(bytes.len() <= wire::MAX_BYTES);
        assert_eq!(&bytes[24..28], &(count as u32).to_le_bytes());
        assert_eq!(bytes.len(), wire::HEADER_BYTES + 8 * count);
        assert_eq!(&bytes[bytes.len() - 8..], &ids[count - 1].to_le_bytes());
    }
    assert_eq!(pilot.selected(actors.iter().copied().collect()), Err(Refusal::Capacity));
    assert!(matches!(pilot.encode_intents(17, &actors), Err(ObservationFailure::Status(Status::Refused))));
}

#[test]
fn player_proxy_grant_epoch_rejects_old_proposals_and_autoplay_never_escalates() {
    let mut scene = local_scene(false);
    let frame = scene.sim.session().binary_frame();
    let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
    let generation = pilot.generation();
    let first = pilot.stage(generation, frame, movement(scene.hidden_enemy)).unwrap();
    assert_eq!(pilot.enable(Permissions::ALL), Err(Refusal::NotDelegated));
    pilot.autoplay(false).unwrap();
    pilot.autoplay(true).unwrap();
    assert_eq!(pilot.stage(generation, frame, movement(scene.hidden_enemy)), Err(Refusal::StaleGrant));
    let results = pilot.flush(&mut scene.sim, &scene.rules);
    assert_eq!(results[0].ticket, first);
    assert!(matches!(&results[0].admission, Admission::Refused(Refusal::StaleGrant)));
    let next = pilot.stage(pilot.generation(), frame, movement(scene.hidden_enemy)).unwrap();
    assert!(next.sequence > first.sequence);
    pilot.revoke();
    assert!(matches!(&pilot.flush(&mut scene.sim, &scene.rules)[0].admission, Admission::Refused(Refusal::Policy)));
    assert_eq!(pilot.autoplay(true), Err(Refusal::Policy));
    assert_eq!(scene.sim.pending_local_command_count(), 0);
}

#[test]
fn player_proxy_existing_manual_native_order_precedes_staged_proposal() {
    let mut scene = local_scene(false);
    let frame = scene.sim.session().binary_frame();
    let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
    let a = scene.hidden_enemy;
    pilot.stage(pilot.generation(), frame, movement(a)).unwrap();
    let owner = scene.sim.houses().order()[1];
    let manual = scene.sim.encode_stop_record(owner, a).unwrap();
    let tick = scene.sim.session().tick();
    assert!(scene.sim.issue_local_command(CommandEnvelope::synchronized(manual, tick)));
    let results = pilot.flush(&mut scene.sim, &scene.rules);
    assert!(matches!(&results[0].admission, Admission::Refused(Refusal::ManualPriority)));
    assert_eq!(scene.sim.pending_local_command_count(), 1);
    pilot.hold_domain(Domain::Forces);
    assert_eq!(pilot.stage(pilot.generation(), frame, movement(a)), Err(Refusal::ManualPriority));
    pilot.release_domain(Domain::Forces);
    assert!(pilot.stage(pilot.generation(), frame, movement(a)).is_ok());
}

#[test]
fn player_proxy_observation_hides_unknown_entities_and_lists_the_mark() {
    let mut scene = local_scene(false);
    let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
    let local = scene.sim.houses().order()[1];
    // Explicit legal view; the Russian is outside the human's shroud.
    *scene.sim.fog_mut_for_test() = FogState::new(32, 32);
    let before = pilot.observe(&scene.sim, &scene.rules).unwrap();
    assert!(before.object(scene.hidden_enemy as i64).is_some());
    assert!(before.object(scene.own as i64).is_none());
    let frame = scene.sim.session().binary_frame();
    pilot.stage(pilot.generation(), frame, Command::Attack { attacker_id: scene.hidden_enemy, target_id: scene.own }).unwrap();
    assert!(matches!(&pilot.flush(&mut scene.sim, &scene.rules)[0].admission, Admission::Refused(Refusal::GoneOrForeign)));
    let mut fog = FogState::new(32, 32);
    fog.mark_visible_for_owner(local, 4, 4);
    *scene.sim.fog_mut_for_test() = fog;
    let after = pilot.observe(&scene.sim, &scene.rules).unwrap();
    assert!(after.object(scene.own as i64).is_some());
    assert!(before.object(scene.own as i64).is_none(), "retained image is immutable");
    assert_eq!(pilot.mark(&scene.sim, (12, 10), 101), Err(Refusal::Unsupported));
    assert_eq!(pilot.mark(&scene.sim, (u16::MAX, 10), 50), Err(Refusal::GoneOrForeign));
    let first = pilot.mark(&scene.sim, (12, 10), 50).unwrap();
    let moved = pilot.mark(&scene.sim, (5, 6), 75).unwrap();
    assert_eq!(moved.id, first.id);
    let image = pilot.observe_with_intents(&scene.sim, &scene.rules).unwrap();
    let bytes = image.intent_bytes().unwrap();
    assert_eq!(u32::from_le_bytes(bytes[20..24].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(bytes[44..48].try_into().unwrap()), 75);
    assert_eq!(i64::from_le_bytes(bytes[56..64].try_into().unwrap()), cell_ref(5, 6));
    let seen = pilot.generation();
    pilot.clear_beacon().unwrap();
    assert!(pilot.generation() > seen, "a proposal that saw the mark is stale");
    assert!(pilot.mark(&scene.sim, (5, 6), 20).unwrap().id > first.id);
    pilot.revoke();
    assert!(pilot.observe(&scene.sim, &scene.rules).is_err());
    assert_eq!(pilot.mark(&scene.sim, (5, 6), 20), Err(Refusal::Policy));
}

#[test]
fn player_proxy_rechecks_transferred_actor_and_future_observation_at_flush() {
    let mut scene = local_scene(false);
    let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
    let actor = scene.hidden_enemy;
    let frame = scene.sim.session().binary_frame();
    pilot.stage(pilot.generation(), frame.saturating_add(1), movement(scene.visible_enemy)).unwrap();
    pilot.stage(pilot.generation(), frame, movement(actor)).unwrap();
    let foreign = scene.sim.houses().order()[0];
    scene.sim.change_owner(actor, foreign);
    let results = pilot.flush(&mut scene.sim, &scene.rules);
    assert!(matches!(&results[0].admission, Admission::Refused(Refusal::StaleObservation)));
    assert!(matches!(&results[1].admission, Admission::Refused(Refusal::GoneOrForeign)));
    assert_eq!(scene.sim.pending_local_command_count(), 0);
}

#[test]
fn player_proxy_network_record_bytes_admit_on_second_replica() {
    use crate::sim::command::CommandRecord;
    let mut a = local_scene(true);
    let mut b = local_scene(true);
    let mut pilot = Copilot::new(&a.sim, Policy::RoomApprovedPlayer).unwrap();
    pilot.configure(Grant { allowed: Permissions::FORCES, forces: ForceScope::AllOwned, exclude_selected: true }).unwrap();
    pilot.autoplay(true).unwrap();
    let frame = a.sim.session().binary_frame();
    let ticket = pilot.stage(pilot.generation(), frame, movement(a.hidden_enemy)).unwrap();
    let mut results = pilot.flush(&mut a.sim, &a.rules);
    assert_eq!(results[0].ticket, ticket);
    let Admission::Queued(record) = results.remove(0).admission else { panic!("expected native OutList admission"); };
    let received = CommandRecord::decode_exact(record.as_bytes()).unwrap();
    assert_eq!(received.house_id(), 1);
    // Real native codec and receiver queue, not a second AI decision.
    // This is an in-process transport seam, not a socket/relay test.
    assert!(b.sim.admit_native_command_record(received));
    assert_eq!(a.sim.pending_command_snapshot()[0].payload, b.sim.pending_command_snapshot()[0].payload);
    assert_eq!(b.sim.pending_command_snapshot()[0].owner, b.sim.houses().order()[1]);
}

#[test]
fn player_proxy_native_move_and_ordinary_input_converge_offline() {
    use crate::sim::command::{CommandRecord, MegaMissionRecord, MegaMissionOrder};
    use crate::sim::movement::ground_pose::position_world_xy;
    use crate::sim::world::{FrameEffects, TickLane};

    let mut a = local_scene(false);
    let mut b = local_scene(false);
    let actor = a.hidden_enemy;
    assert_eq!(actor, b.hidden_enemy);
    assert_eq!(a.sim.state_hash(), b.sim.state_hash());
    let mut pilot = enabled(&a, Permissions::FORCES, ForceScope::AllOwned);
    pilot.stage(pilot.generation(), a.sim.session().binary_frame(), movement(actor)).unwrap();
    let mut results = pilot.flush(&mut a.sim, &a.rules);
    assert_eq!(results.len(), 1);
    let Admission::Queued(proxy_record) = results.remove(0).admission else {
        panic!("expected proxy OutList admission");
    };
    let owner = b.sim.houses().order()[1];
    let ordinary = b.sim.encode_megamission_record(owner, &movement(actor)).unwrap();
    assert_eq!(proxy_record.as_bytes(), ordinary.as_bytes(), "native input bytes");
    let source = ordinary.house_id();
    let tick = b.sim.session().tick();
    assert!(b.sim.issue_local_command(CommandEnvelope::synchronized(ordinary, tick)));
    let start_cell = {
        let e = a.sim.entities().get(actor).unwrap();
        (e.position.rx(), e.position.ry())
    };
    let xy = |scene: &Arena| position_world_xy(&scene.sim.entities().get(actor)
        .expect("move actor remains alive").position);
    let start_xy = xy(&a);
    assert_eq!(start_xy, xy(&b));
    let mut receipts: [Vec<(u32, bool)>; 2] = Default::default();
    let mut first_motion = None;
    let mut first_crossing = None;
    // Speed=4 is ten whole leptons/frame before acceleration/braking.
    // A cell is 256 leptons; the 500-lepton slowdown distance and the
    // 0.3 speed floor make a 32-frame cell-crossing deadline invalid.
    // Keep 32 frames as a diagnostic point; require real receiver success,
    // physical movement and a cell crossing by a bounded later deadline.
    const FRAME_LIMIT: u32 = 256;
    for step in 1..=FRAME_LIMIT {
        for (scene, receipt) in [&mut a, &mut b].into_iter().zip(receipts.iter_mut()) {
            let mut observe = |sim: &Simulation, record: &CommandRecord, applied: bool| {
                if let Some(move_record) = MegaMissionRecord::decode(record) {
                    if move_record.house_id == source && u64::try_from(move_record.source_id).ok() == Some(actor)
                        && matches!(move_record.order, MegaMissionOrder::Move { .. })
                    {
                        receipt.push((sim.session().binary_frame(), applied));
                    }
                }
            };
            let out = scene.sim.advance_app_frame(&[], &scene.rules, 67, TickLane::Ordinary,
                &mut FrameEffects::empty().with_command_applied(&mut observe)).unwrap();
            assert!(out.tick.frame_committed && out.network_failure.is_none(), "frame {step}");
        }
        assert_eq!(a.sim.state_hash(), b.sim.state_hash(), "frame {step}");
        assert_eq!(receipts[0], receipts[1], "native receiver results at frame {step}");
        assert!(receipts[0].len() <= 1, "native Move executed more than once");
        assert!(receipts[0].iter().all(|&(_, applied)| applied), "native Move refused");
        let pos = xy(&a);
        assert_eq!(pos, xy(&b), "physical XY at frame {step}");
        if pos != start_xy && first_motion.is_none() { first_motion = Some(step); }
        let e = a.sim.entities().get(actor).unwrap();
        if (e.position.rx(), e.position.ry()) != start_cell && first_crossing.is_none() {
            first_crossing = Some(step);
        }
        if step == 32 {
            eprintln!("proxy move at 32: start_xy={start_xy:?} xy={pos:?} cell=({},{}) receipts={:?} nav={:?}",
                e.position.rx(), e.position.ry(), receipts[0], e.navigation.nav_com());
        }
        // Always run the original 32 frames; extend only if needed.
        if step >= 32 && first_crossing.is_some() { break; }
    }
    let end_xy = xy(&a);
    let e = a.sim.entities().get(actor).unwrap();
    eprintln!("proxy move result: receipts={:?} first_motion={first_motion:?} first_crossing={first_crossing:?} start_xy={start_xy:?} end_xy={end_xy:?} cell=({},{}) nav={:?}",
        receipts[0], e.position.rx(), e.position.ry(), e.navigation.nav_com());
    assert_eq!(receipts[0].len(), 1, "native receiver must apply exactly one Move");
    assert!(first_motion.is_some(), "native Move must produce physical lepton motion");
    assert!(first_crossing.is_some(), "native Move must cross a cell within {FRAME_LIMIT} frames");
    assert!(end_xy[0] > start_xy[0], "native Move must progress toward the east target");
    assert_ne!((e.position.rx(), e.position.ry()), start_cell, "native move must leave its starting cell");
}

#[test]
fn player_proxy_revoke_after_admission_preserves_inflight_and_blocks_new() {
    use crate::sim::movement::ground_pose::position_world_xy;
    use crate::sim::world::{FrameEffects, TickLane};

    let mut scene = local_scene(false);
    let actor = scene.hidden_enemy;
    let xy = |scene: &Arena| position_world_xy(&scene.sim.entities().get(actor)
        .expect("move actor remains alive").position);
    let target = crate::sim::movement::target_cell_coord(12, 10, None);
    let target_xy = [target.x, target.y];
    let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
    let frame = scene.sim.session().binary_frame();
    let ticket = pilot.stage(pilot.generation(), frame, movement(actor)).unwrap();
    let mut results = pilot.flush(&mut scene.sim, &scene.rules);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].ticket, ticket);
    assert!(matches!(results.remove(0).admission, Admission::Queued(_)));
    assert_eq!(scene.sim.pending_local_command_count(), 1);
    pilot.revoke();
    assert_eq!(scene.sim.pending_local_command_count(), 1,
        "revocation must not retract an already admitted native command");
    assert_eq!(pilot.stage(pilot.generation(), frame, movement(actor)), Err(Refusal::Policy));
    let mut reached_at = None;
    for step in 1..=512 {
        let out = scene.sim.advance_app_frame(&[], &scene.rules, 67, TickLane::Ordinary,
            &mut FrameEffects::empty()).unwrap();
        assert!(out.tick.frame_committed && out.network_failure.is_none(), "frame {step}");
        let e = scene.sim.entities().get(actor).unwrap();
        if xy(&scene) == target_xy && e.navigation.nav_com().is_none() {
            reached_at = Some(step);
            break;
        }
    }
    let e = scene.sim.entities().get(actor).unwrap();
    let end = xy(&scene);
    eprintln!("copilot revoke trace: start=[2688, 2688] target={target_xy:?} final={end:?} final_cell=({},{}) reached_at={reached_at:?} nav={:?} pending={}",
        e.position.rx(), e.position.ry(), e.navigation.nav_com(), scene.sim.pending_local_command_count());
    assert!(reached_at.is_some(), "an admitted in-flight Move must remain effective after revocation");
    assert_eq!(end, target_xy, "revocation must not fabricate rollback of admitted movement");
    assert_eq!(e.navigation.nav_com(), None, "native destination must clear on arrival");
    assert_eq!(scene.sim.pending_local_command_count(), 0);
    assert_eq!(pilot.stage(pilot.generation(), frame, movement(actor)), Err(Refusal::Policy));
}

#[test]
fn player_proxy_four_domains_are_independent_and_queue_is_bounded() {
    let mut scene = local_scene(false);
    let frame = scene.sim.session().binary_frame();
    let ty = scene.sim.interner().get("MTNK").unwrap();
    let mut pilot = enabled(&scene, Permissions::ALL, ForceScope::AllOwned);
    let commands = [
        (Permissions::PRODUCTION, Command::QueueProduction { type_id: ty }),
        (Permissions::PLACEMENT, Command::PlaceReadyBuilding { type_id: ty, rx: 6, ry: 6 }),
        (Permissions::FORCES, movement(scene.hidden_enemy)),
        (Permissions::ABILITIES, Command::LaunchSuperWeapon { sw_type_id: ty, target_rx: 6, target_ry: 6 }),
    ];
    // Only stage: the fixture deliberately has no factory or superweapon.
    // Native validation is a separate owner-side admission step.
    for (permission, _) in &commands {
        pilot.enable(*permission).unwrap();
        for (candidate, command) in &commands {
            let result = pilot.stage(pilot.generation(), frame, command.clone());
            assert_eq!(result.is_ok(), candidate == permission);
            if candidate != permission { assert_eq!(result, Err(Refusal::NotDelegated)); }
        }
        pilot.autoplay(false).unwrap();
        assert!(matches!(&pilot.flush(&mut scene.sim, &scene.rules)[0].admission, Admission::Refused(Refusal::StaleGrant)));
    }
    pilot.enable(Permissions::FORCES).unwrap();
    for _ in 0..64 {
        pilot.stage(pilot.generation(), frame, movement(scene.hidden_enemy)).unwrap();
    }
    assert_eq!(pilot.stage(pilot.generation(), frame, movement(scene.hidden_enemy)), Err(Refusal::Capacity));
    pilot.autoplay(false).unwrap();
    let results = pilot.flush(&mut scene.sim, &scene.rules);
    assert_eq!(results.len(), 64);
    assert!(results.iter().all(|r| matches!(&r.admission, Admission::Refused(Refusal::StaleGrant))));
    assert_eq!(scene.sim.pending_local_command_count(), 0);
}

#[test]
fn player_proxy_revoked_native_network_source_cannot_admit_proposals() {
    let mut scene = local_scene(true);
    let mut pilot = Copilot::new(&scene.sim, Policy::RoomApprovedPlayer).unwrap();
    pilot.configure(Grant { allowed: Permissions::FORCES, forces: ForceScope::AllOwned, exclude_selected: true }).unwrap();
    pilot.autoplay(true).unwrap();
    pilot.stage(pilot.generation(), scene.sim.session().binary_frame(), movement(scene.hidden_enemy)).unwrap();
    // A new roster no longer admits this process's local source.
    scene.sim.session_mut_for_test().install_network_command_timing(0, std::num::NonZeroU8::new(1).unwrap(), [0]);
    let results = pilot.flush(&mut scene.sim, &scene.rules);
    assert!(matches!(&results[0].admission, Admission::Refused(Refusal::Authority)));
    assert_eq!(scene.sim.pending_local_command_count(), 0);
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn intent_mover(count:u32,refused_first:bool)->Vec<u8> {
    let refused_first=u32::from(refused_first);
    wat::parse_str(format!(r#"(module
      (import "vera:sim@1.0" "frame" (func $frame (result i32)))
      (import "vera:copilot@1.0" "copilot_intents" (func $intent (param i32 i32 i32) (result i32)))
      (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
      (import "vera:copilot@1.0" "async_receipt" (func $receipt (param i64 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (global $ticket (mut i64) (i64.const 0))
      (global $done (mut i32) (i32.const 0))
      (func (export "on_frame") (local $expected i64)
        (if (i32.ge_u (global.get $done) (i32.const {count})) (then (return)))
        (if (i64.eqz (global.get $ticket))
          (then
            (if (call $intent (i32.const 1024) (i32.const 36000) (i32.const 0)) (then unreachable))
            (if (i32.ne (i32.load (i32.const 1024)) (i32.const 1)) (then unreachable))
            (if (i32.ne (i32.load (i32.const 1028)) (call $frame)) (then unreachable))
            (if (i64.eqz (i64.load (i32.const 1032))) (then unreachable))
            (if (i32.ne (i32.load (i32.const 1040)) (i32.const 4)) (then (return)))
            (if (i32.ne (i32.load (i32.const 1044)) (i32.const 1)) (then (return)))
            (if (i32.ne (i32.load (i32.const 1048)) (i32.const 1)) (then (return)))
            (if (i32.ne (i32.load (i32.const 0)) (i32.const 72)) (then unreachable))
            (if (i32.ne (i32.load (i32.const 1064)) (i32.const 3)) (then unreachable))
            (if (i32.ne (i32.load (i32.const 1072)) (i32.const 2)) (then (return)))
            (i32.store (i32.const 256) (i32.const 0))
            (i32.store (i32.const 260) (i32.const 1))
            (i64.store (i32.const 264) (i64.load (i32.const 1080)))
            (i64.store (i32.const 272) (i64.const 0))
            (i64.store (i32.const 280) (i64.load (i32.const 1088)))
            (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
            (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
              (then (global.set $ticket (i64.load (i32.const 8))))))
          (else
            (if (call $receipt (global.get $ticket) (i32.const 0) (i32.const 16)) (then unreachable))
            (if (i64.ge_s (i64.load (i32.const 16)) (i64.const 4))
              (then
                (local.set $expected (i64.const 4))
                (if (i32.lt_u (global.get $done) (i32.const {refused_first}))
                  (then (local.set $expected (i64.const 5))))
                (if (i64.ne (i64.load (i32.const 16)) (local.get $expected)) (then unreachable))
                (if (call $receipt (global.get $ticket) (i32.const 1) (i32.const 24)) (then unreachable))
                (if (i64.eq (i64.load (i32.const 24)) (local.get $expected))
                  (then
                    (global.set $done (i32.add (global.get $done) (i32.const 1)))
                    (global.set $ticket (i64.const 0))))))))))"#)).unwrap()
}

#[path = "player_worker_tests.rs"]
mod worker_integration;

#[path = "external_bridge_tests.rs"]
mod external_bridge_integration;

#[path = "network_copilot_tests.rs"]
mod network_guest_chain;
