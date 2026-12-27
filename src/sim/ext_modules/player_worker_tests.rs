//! The offline Copilot run by a Wasm guest.

use super::*;
use crate::sim::ext_modules::offline_async::{Config, WorkerPhase, player_worker::PlayerWorker};
use crate::sim::world::{FrameEffects, TickLane};
use std::time::{Duration, Instant};

fn config() -> Config { Config { snapshot_interval: 1, max_observation_lag: 600, mailbox_capacity: 8 } }
fn mover(_scene: &Arena, actor: u64, result: i64) -> Vec<u8> {
    super::super::offline_async_tests::mover(actor, 1, cell_ref(12, 10), result)
}
fn step(scene: &mut Arena, worker: &mut PlayerWorker, selected: std::collections::BTreeSet<u64>, manual: bool) {
    worker.before_frame(&mut scene.sim, &scene.rules, selected, manual).unwrap();
    let mut observer = |sim: &Simulation, record: &crate::sim::command::CommandRecord, applied| {
        worker.observe_native(sim, record, applied);
    };
    let result = scene.sim.advance_app_frame(&[], &scene.rules, 67, TickLane::Ordinary,
        &mut FrameEffects::empty().with_command_applied(&mut observer)).unwrap();
    assert!(result.tick.frame_committed && result.network_failure.is_none());
    worker.finish_frame(result.tick.frame_committed);
}
fn wait(mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !ready() { assert!(Instant::now() < end); std::thread::sleep(Duration::from_millis(2)); }
}
fn drive(scene: &mut Arena, worker: &mut PlayerWorker, selected: std::collections::BTreeSet<u64>) {
    let end = Instant::now() + Duration::from_secs(5);
    while worker.diagnostics().acknowledged == 0 {
        assert!(Instant::now() < end, "Copilot diagnostics: {:?}", worker.diagnostics());
        step(scene, worker, selected.clone(), false);
        std::thread::sleep(Duration::from_millis(2));
    }
}
#[test]
fn player_worker_move_is_acknowledged_before_it_reaches_its_cell() {
    let mut scene = local_scene(false);
    let actor = scene.hidden_enemy;
    let bytes = mover(&scene, actor, 4);
    let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
    let xy = |scene: &Arena| crate::sim::movement::ground_pose::position_world_xy(
        &scene.sim.entities().get(actor).unwrap().position);
    let start = xy(&scene);
    drive(&mut scene, &mut worker, Default::default());
    let d = worker.diagnostics();
    let at_ack = xy(&scene);
    let target = crate::sim::movement::target_cell_coord(12, 10, None);
    let target_xy = [target.x, target.y];
    let mut reached_at = None;
    for step_no in 1..=256 {
        let e = scene.sim.entities().get(actor).unwrap();
        if xy(&scene) == target_xy && e.navigation.nav_com().is_none() {
            reached_at = Some(step_no);
            break;
        }
        step(&mut scene, &mut worker, Default::default(), false);
    }
    let e = scene.sim.entities().get(actor).unwrap();
    let end = xy(&scene);
    eprintln!("worker goal trace: start={start:?} at_ack={at_ack:?} target={target_xy:?} final={end:?} final_cell=({},{}) reached_after_ack={reached_at:?} nav={:?} diagnostics={d:?}",
        e.position.rx(), e.position.ry(), e.navigation.nav_com());
    assert_eq!((d.submitted, d.admitted, d.applied, d.acknowledged, d.indeterminate), (1, 1, 1, 1, 0));
    assert_ne!(at_ack, target_xy, "Applied/ACK must not be treated as arrival");
    assert!(reached_at.is_some(), "worker-issued Move must reach the fixed target");
    assert_eq!(end, target_xy, "final position must be the fixed target");
    assert_eq!(e.navigation.nav_com(), None, "native destination must clear on arrival");
}
#[test]
fn player_worker_is_refused_in_a_replay() {
    let mut scene = local_scene(false);
    let bytes = mover(&scene, scene.hidden_enemy, 4);
    let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
    scene.sim.set_debug_session_context(crate::sim::cheats::DebugSessionContext::Replay);
    assert!(PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).is_err());
    assert!(worker.edit_intent(&scene.sim, crate::sim::ext_modules::player_proxy::PlayerEdit::All).is_err());
}
#[test]
fn player_worker_fault_reaches_the_player_once() {
    let mut scene = local_scene(false);
    let bytes = wat::parse_str(r#"(module
        (import "vera:copilot@1.0" "copilot_intents" (func (param i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (func (export "on_frame") unreachable))"#).unwrap();
    let mut session = crate::sim::ext_modules::player_proxy::Session::default();
    session.start(&scene.sim, &bytes, Permissions::FORCES).unwrap();
    assert_eq!(session.take_fault(), None);
    let run_until_stopped = |scene: &mut Arena, session: &mut crate::sim::ext_modules::player_proxy::Session| wait(|| {
        session.before_frame(&mut scene.sim, &scene.rules, Default::default(), false);
        scene.sim.advance_app_frame(&[], &scene.rules, 67, TickLane::Ordinary, &mut FrameEffects::empty()).unwrap();
        session.finish_frame(true);
        !session.active()
    });
    run_until_stopped(&mut scene, &mut session);
    let fault = session.take_fault().expect("the reason it stopped");
    eprintln!("copilot fault: {fault}");
    assert!(fault.starts_with("module stopped: ") && !fault.contains("backtrace"), "{fault}");
    assert_eq!(session.take_fault(), None);
    session.stop();
    assert_eq!(session.take_fault(), None, "the player's own stop is no fault");
    session.start(&scene.sim, &bytes, Permissions::FORCES).unwrap();
    run_until_stopped(&mut scene, &mut session);
    wait(|| session.start(&scene.sim, &bytes, Permissions::FORCES).is_ok());
    assert_eq!(session.take_fault(), None, "a new start leaves the old reason behind");
    session.stop();
}
/// Order 6 is the deploy key: an MCV of the player's own becomes its yard,
/// while a tank, the yard itself and another player's MCV are refused.
#[test]
fn player_worker_deploys_the_players_own_mcv_and_nothing_else() {
    let mut scene = local_scene(false);
    let mut spawn = |kind: &str, house: &str, x| scene.sim.spawn_object(kind, house, x, 14, 0, &scene.rules).unwrap();
    let (mcv, foreign) = (spawn("MCV", "Americans", 14), spawn("MCV", "Russians", 20));
    scene.sim.resolve_type_handles(&scene.rules);
    let deploy = |scene: &mut Arena, actor: u64, result: i64| {
        let bytes = super::super::offline_async_tests::order_guest(6, actor, 1, 0, result, 1);
        let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
        drive(scene, &mut worker, Default::default());
        worker
    };
    let kind = |scene: &Arena, id| scene.sim.entities().get(id)
        .map(|e| scene.sim.interner().resolve(e.type_ref()).to_owned());
    for actor in [scene.hidden_enemy, foreign] {
        let before = kind(&scene, actor);
        let d = deploy(&mut scene, actor, 5).diagnostics();
        assert_eq!((d.admitted, d.refused, d.acknowledged), (0, 1, 1), "{before:?}");
        assert_eq!(kind(&scene, actor), before);
    }
    // The deploy key does nothing for a unit a Chrono Legionnaire holds.
    let authority = PlayerAuthority::bind(&scene.sim, Policy::OfflineOnly).unwrap();
    let warp = |scene: &mut Arena, warped| scene.sim.entities_mut_for_test().status_mut(mcv).unwrap()
        .set_warped_out_for_test(warped);
    warp(&mut scene, true);
    assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &Command::DeployMcv { entity_id: mcv }),
        Err(Refusal::NativeRefused)));
    warp(&mut scene, false);
    let mut worker = deploy(&mut scene, mcv, 4);
    let d = worker.diagnostics();
    assert_eq!((d.admitted, d.applied, d.refused, d.acknowledged), (1, 1, 0, 1));
    let owner = scene.sim.houses().order()[1];
    let yard = |scene: &Arena| scene.sim.entities().iter_sorted().map(|(id, e)| (id, e.owner()))
        .find(|&(id, house)| house == owner && kind(scene, id).as_deref() == Some("YARD"));
    for _ in 0..256 {
        if yard(&scene).is_some() { break; }
        step(&mut scene, &mut worker, Default::default(), false);
    }
    let (yard, _) = yard(&scene).expect("the MCV became its yard");
    assert_eq!(kind(&scene, mcv).filter(|kind| kind == "MCV"), None);
    let d = deploy(&mut scene, yard, 5).diagnostics();
    assert_eq!((d.admitted, d.refused, d.acknowledged), (0, 1, 1), "a yard does not pack up from the deploy key");
}
#[test]
fn player_worker_foreign_actor_receives_refusal() {
    let mut scene = local_scene(false);
    let bytes = mover(&scene, scene.own, 5);
    let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
    drive(&mut scene, &mut worker, Default::default());
    let d = worker.diagnostics();
    eprintln!("copilot foreign refusal: {d:?}");
    assert_eq!((d.admitted,d.applied,d.refused,d.acknowledged),(0,0,1,1));
}
#[test]
fn player_worker_manual_barrier_refuses_old_snapshot_after_release() {
    let mut scene = local_scene(false);
    let actor = scene.hidden_enemy;
    let bytes = mover(&scene, actor, 5);
    let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
    worker.pause_for_test(true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while worker.diagnostics().phase != WorkerPhase::Thinking {
        assert!(Instant::now() < deadline, "Copilot did not consume snapshot: {:?}", worker.diagnostics());
        step(&mut scene, &mut worker, Default::default(), false);
        std::thread::sleep(Duration::from_millis(2));
    }
    let before = scene.sim.session().binary_frame();
    // Native manual Stop really enters OutList while Guest is thinking.
    let owner = scene.sim.houses().order()[1];
    let record = scene.sim.encode_stop_record(owner, actor).unwrap();
    let tick = scene.sim.session().tick();
    assert!(scene.sim.issue_local_command(CommandEnvelope::synchronized(record, tick)));
    step(&mut scene, &mut worker, [actor].into_iter().collect(), false);
    step(&mut scene, &mut worker, Default::default(), false);
    assert_eq!(scene.sim.session().binary_frame(), before + 2);
    worker.pause_for_test(false);
    drive(&mut scene, &mut worker, Default::default());
    let d = worker.diagnostics();
    eprintln!("copilot manual barrier: {d:?}");
    assert_eq!((d.admitted,d.applied,d.refused,d.acknowledged),(0,0,1,1));
    assert!(d.manual_barriers >= 2);
}
#[test]
fn player_worker_manual_stop_holds_actor_on_fresh_observation() {
    let mut scene = local_scene(false);
    let actor = scene.hidden_enemy;
    let bytes = mover(&scene, actor, 5);
    let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
    let owner = scene.sim.houses().order()[1];
    let record = scene.sim.encode_stop_record(owner, actor).unwrap();
    let tick = scene.sim.session().tick();
    assert!(scene.sim.issue_local_command(CommandEnvelope::synchronized(record, tick)));
    step(&mut scene, &mut worker, Default::default(), false);
    assert_eq!(worker.diagnostics().published, 0, "manual event wins the frame");
    drive(&mut scene, &mut worker, Default::default());
    let d = worker.diagnostics();
    eprintln!("copilot persistent manual hold: {d:?}");
    assert_eq!((d.admitted, d.applied, d.refused, d.acknowledged), (0, 0, 1, 1));
}
#[test]
fn player_worker_beacon_guest_reads_intents_and_moves() {
    let mut scene=local_scene(false);
    let actor=scene.hidden_enemy;
    let bytes=intent_mover(1,false);
    let mut worker=PlayerWorker::start(&scene.sim,&bytes,Permissions::FORCES,config()).unwrap();
    worker.delegate(&scene.sim,ForceScope::Only([actor].into_iter().collect()),Permissions::FORCES).unwrap();
    assert!(worker.delegate(&scene.sim,ForceScope::AllOwned,Permissions::PRODUCTION).is_err());
    assert!(worker.delegate(&scene.sim,ForceScope::Only([scene.own].into_iter().collect()),Permissions::FORCES).is_err());
    let initial=crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
    for _ in 0..5 { step(&mut scene,&mut worker,Default::default(),false); }
    assert_eq!(worker.diagnostics().submitted,0,"Guest cannot choose a target before intent exists");
    worker.mark(&scene.sim,(12,10),75).unwrap();
    drive(&mut scene,&mut worker,Default::default());
    let d=worker.diagnostics();
    assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged),(1,1,1,0,1));
    for _ in 0..256 {
        if crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position)[0]>initial[0] {break;}
        step(&mut scene,&mut worker,Default::default(),false);
    }
    let final_xy=crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
    assert!(final_xy[0]>initial[0]);
    use crate::sim::ext_modules::player_proxy::PlayerEdit;
    assert!(worker.edit_intent(&scene.sim,PlayerEdit::CyclePriority).unwrap().ends_with("priority 100"));
    assert!(worker.edit_intent(&scene.sim,PlayerEdit::SetCell(5,6)).unwrap().ends_with("(5,6), priority 100"));
    assert!(worker.edit_intent(&scene.sim,PlayerEdit::CyclePriority).unwrap().ends_with("priority 25"));
    worker.edit_intent(&scene.sim,PlayerEdit::Clear).unwrap();
    assert!(worker.edit_intent(&scene.sim,PlayerEdit::Clear).is_err());
    eprintln!("I6 real beacon Guest: {d:?}; physical {initial:?} -> {final_xy:?}; intent canceled");
}

#[test]
fn player_worker_stale_grant_refused_then_regrant_uses_updated_beacon() {
    let mut scene=local_scene(false);
    let actor=scene.hidden_enemy;
    let bytes=intent_mover(2,true);
    let mut worker=PlayerWorker::start(&scene.sim,&bytes,Permissions::FORCES,config()).unwrap();
    let scope=ForceScope::Only([actor].into_iter().collect());
    worker.delegate(&scene.sim,scope.clone(),Permissions::FORCES).unwrap();
    worker.mark(&scene.sim,(8,10),25).unwrap();
    worker.pause_for_test(true);
    let deadline=Instant::now()+Duration::from_secs(5);
    while worker.diagnostics().phase!=WorkerPhase::Thinking {
        assert!(Instant::now()<deadline);
        step(&mut scene,&mut worker,Default::default(),false);
        std::thread::sleep(Duration::from_millis(2));
    }
    let observed=worker.diagnostics().grant_generation;
    let start=crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
    worker.pause_delegation(&scene.sim).unwrap();
    worker.mark(&scene.sim,(12,10),75).unwrap();
    worker.delegate(&scene.sim,scope,Permissions::FORCES).unwrap();
    assert!(worker.diagnostics().grant_generation>observed);
    worker.pause_for_test(false);
    let deadline=Instant::now()+Duration::from_secs(5);
    while worker.diagnostics().acknowledged<2 {
        assert!(Instant::now()<deadline,"I6 diagnostics: {:?}",worker.diagnostics());
        step(&mut scene,&mut worker,Default::default(),false);
        std::thread::sleep(Duration::from_millis(2));
    }
    let d=worker.diagnostics();
    assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged,d.stale_grant_refused),(2,1,1,1,2,1));
    for _ in 0..256 {
        if crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position)[0]>start[0] {break;}
        step(&mut scene,&mut worker,Default::default(),false);
    }
    let end=crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
    assert!(end[0]>start[0],"updated eastward beacon, never the old westward proposal");
    eprintln!("I6 stale grant refused: observed={observed} current={} {d:?}; physical {start:?} -> {end:?}",d.grant_generation);
}

#[test]
fn player_worker_network_rejected_and_stop_does_not_join() {
    let mut scene = local_scene(false);
    let bytes = mover(&scene, scene.hidden_enemy, 4);
    let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
    worker.pause_for_test(true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while worker.diagnostics().phase != WorkerPhase::Thinking {
        assert!(Instant::now() < deadline, "Copilot did not consume snapshot: {:?}", worker.diagnostics());
        step(&mut scene, &mut worker, Default::default(), false);
        std::thread::sleep(Duration::from_millis(2));
    }
    scene.sim.install_session_mode(ScenarioGameMode::Lan);
    assert!(worker.before_frame(&mut scene.sim, &scene.rules, Default::default(), false).is_err());
    let retired = worker.stop();
    wait(|| retired.finished());
    assert!(PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).is_err());
    assert_eq!(scene.sim.pending_local_command_count(), 0);
}
