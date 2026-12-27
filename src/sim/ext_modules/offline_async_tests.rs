//! Bot seats whose guest runs on its own thread.

use super::*;
use crate::sim::ext_modules::{offline_async as worker, ingress::recent_receipts, house_ref};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::ext_state::DispatchState;
use std::time::{Duration, Instant};

fn tick(scene: &mut Arena) {
    scene.sim.advance_tick(&[], Some(&scene.rules), None, Some(scene.rules.overlay_registry()), 67);
}
fn offline(scene: &mut Arena) {
    scene.sim.install_session_mode(ScenarioGameMode::Skirmish);
    // This arena has ordinary MTNK vehicles but no buildings or BaseUnit.
    // The default Short Game would legitimately eliminate both houses
    // at the first eligible House update, revoking the async seat.
    // Use normal elimination rules for these vehicle-only gameplay probes.
    scene.sim.session_mut_for_test().game_options_mut_for_test().short_game = false;
}

fn live_diagnostics(scene: &Arena, seat: u8) -> worker::Diagnostics {
    worker::diagnostics(&scene.sim, seat).unwrap_or_else(|| {
        let status = scene.sim.ext_modules().status();
        let houses: Vec<_> = scene.sim.houses().order().iter()
            .map(|owner| {
                let house = scene.sim.houses().get(owner).unwrap();
                (house.is_defeated(), house.is_human(), house.player_control())
            })
            .collect();
        panic!("async seat {seat} missing at frame {}; module status={status:?}; short_game={}; houses (defeated,human,player_control)={houses:?}",
            scene.sim.session().binary_frame(), scene.sim.session().game_options().short_game);
    })
}
fn config() -> worker::Config {
    worker::Config { snapshot_interval: 1, max_observation_lag: 600,
        mailbox_capacity: 8 }
}
fn quiet() -> Vec<u8> {
    wat::parse_str(r#"(module (memory (export "memory") 1) (func (export "on_frame")))"#).unwrap()
}
// This real Wasm guest checks the detached wire header and its implicit
// seat/frame, submits exactly one Move (retry on Busy), then polls and
// acknowledges only the expected terminal receipt. It never uses the
// synchronous order API or the native diagnostic receipt journal.
pub(super) fn mover(actor: u64, seat: usize, target: i64, terminal_code: i64) -> Vec<u8> {
    mover_count(actor,seat,target,terminal_code,1)
}
pub(super) fn mover_count(actor:u64,seat:usize,target:i64,terminal_code:i64,count:u32)->Vec<u8> {
    order_guest(0,actor,seat,target,terminal_code,count)
}
/// Gives `actor` the order `kind` `count` times, each once the one before has
/// ended with the receipt `terminal_code`.
pub(super) fn order_guest(kind:i32,actor:u64,seat:usize,target:i64,terminal_code:i64,count:u32)->Vec<u8> {
    let expected_seat = house_ref(seat);
    let global = REF_GLOBAL << REF_KIND_SHIFT;
    let seat_prop = property_id("SeatHouse").unwrap();
    wat::parse_str(format!(r#"(module
      (import "vera:sim@1.0" "frame" (func $frame (result i32)))
      (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
      (import "vera:copilot@1.0" "snapshot_capture" (func $snap (param i32 i32 i32) (result i32)))
      (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
      (import "vera:copilot@1.0" "async_receipt" (func $receipt (param i64 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (global $ticket (mut i64) (i64.const 0))
      (global $done (mut i32) (i32.const 0))
      (func (export "on_frame")
        (if (i32.ge_u (global.get $done) (i32.const {count})) (then (return)))
        (if (call $snap (i32.const 1024) (i32.const 64000) (i32.const 0)) (then unreachable))
        (if (i32.ne (i32.load (i32.const 1024)) (i32.const 1)) (then unreachable))
        (if (i32.ne (i32.load (i32.const 1028)) (call $frame)) (then unreachable))
        (if (i64.ne (i64.load (i32.const 1032)) (i64.const {expected_seat})) (then unreachable))
        (if (call $get (i64.const {global}) (i32.const {seat_prop}) (i32.const 32)) (then unreachable))
        (if (i64.ne (i64.load (i32.const 32)) (i64.const {expected_seat})) (then unreachable))
        (if (i32.eqz (call $get (i64.const 4) (i32.const {seat_prop}) (i32.const 32))) (then unreachable))
        (if (i64.eqz (global.get $ticket))
          (then
            (i32.store (i32.const 256) (i32.const {kind}))
            (i32.store (i32.const 260) (i32.const 1))
            (i64.store (i32.const 264) (i64.const {target}))
            (i64.store (i32.const 272) (i64.const 0))
            (i64.store (i32.const 280) (i64.const {actor}))
            (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
            (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
              (then (global.set $ticket (i64.load (i32.const 8))))))
          (else
            (if (call $receipt (global.get $ticket) (i32.const 0) (i32.const 16)) (then unreachable))
            (if (i64.ge_s (i64.load (i32.const 16)) (i64.const 4))
              (then
                (if (i64.ne (i64.load (i32.const 16)) (i64.const {terminal_code})) (then unreachable))
                (if (call $receipt (global.get $ticket) (i32.const 1) (i32.const 24)) (then unreachable))
                (if (i64.eq (i64.load (i32.const 24)) (i64.const {terminal_code}))
                  (then
                    (global.set $done (i32.add (global.get $done) (i32.const 1)))
                    (global.set $ticket (i64.const 0))))))))))"#)).unwrap()
}
fn wait_until(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !predicate() {
        assert!(Instant::now() < deadline, "worker did not reach expected state");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn drive_until_ack(scene: &mut Arena, seats: &[u8]) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !seats.iter().all(|&seat| worker::diagnostics(&scene.sim, seat)
        .is_some_and(|d| d.acknowledged == 1))
    {
        for &seat in seats {
            let _ = live_diagnostics(scene, seat);
        }
        assert!(Instant::now() < deadline, "worker command/receipt not completed; module status={:?}",
            scene.sim.ext_modules().status());
        tick(scene);
        std::thread::sleep(Duration::from_millis(2));
    }
}
#[test]
fn async_idle_stalled_worker_does_not_block_simulation_and_real_move_receipt() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    let guest = mover(scene.own, 0, cell_ref(5, 5), 4);
    worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
    // No safe point, no snapshot and no on_frame. The worker stays idle.
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Idle));
    assert_eq!(live_diagnostics(&scene, 0).callbacks, 0);
    worker::pause_for_test(&scene.sim, 0, true);
    tick(&mut scene);
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Thinking));
    let before = scene.sim.session().binary_frame();
    for _ in 0..5 {
        tick(&mut scene);
        let _ = live_diagnostics(&scene, 0);
        let owner = scene.sim.houses().order()[0];
        assert!(!scene.sim.houses().get(&owner).unwrap().is_defeated(),
            "vehicle-only arena must survive normal elimination while worker is stalled");
    }
    assert_eq!(scene.sim.session().binary_frame().wrapping_sub(before), 5);
    let d = live_diagnostics(&scene, 0);
    assert_eq!(d.callbacks, 0);
    assert!(d.published >= 5 && d.replaced >= 3);
    assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
    worker::pause_for_test(&scene.sim, 0, false);
    drive_until_ack(&mut scene, &[0]);
    let d = live_diagnostics(&scene, 0);
    assert_eq!((d.submitted, d.native_queued, d.completed, d.acknowledged), (1, 1, 1, 1));
    let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
    assert_eq!(page.receipts.len(), 1);
    let receipt = page.receipts[0].receipt;
    assert_eq!(receipt.state, DispatchState::ReceiverResults);
    assert_eq!((receipt.applied, receipt.refused), (1, 0));
    assert!(worker::stop(&mut scene.sim, 0));
    assert!(!worker::stop(&mut scene.sim, 0));
    assert!(worker::diagnostics(&scene.sim, 0).is_none());
}
#[test]
fn async_finite_wasm_compute_then_real_move() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    let actor = scene.own;
    let target = cell_ref(5, 5);
    let guest = wat::parse_str(format!(r#"(module
        (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (global $sent (mut i32) (i32.const 0))
        (func (export "on_frame") (local $i i32) (local $acc i32)
          (if (global.get $sent) (then (return)))
          (local.set $i (i32.const 1000000))
          (loop $compute
            (local.set $acc (i32.xor (i32.mul (local.get $acc) (i32.const 1664525)) (local.get $i)))
            (local.set $i (i32.sub (local.get $i) (i32.const 1)))
            (br_if $compute (local.get $i)))
          (i32.store (i32.const 48) (local.get $acc))
          (i32.store (i32.const 256) (i32.const 0))
          (i32.store (i32.const 260) (i32.const 1))
          (i64.store (i32.const 264) (i64.const {target}))
          (i64.store (i32.const 280) (i64.const {actor}))
          (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
          (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
            (then (global.set $sent (i32.const 1))))))"#)).unwrap();
    worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
    let start = scene.sim.session().binary_frame();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "compute+move did not complete");
        tick(&mut scene);
        let _ = live_diagnostics(&scene, 0);
        let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
        if let Some(r) = page.receipts.first() {
            assert_eq!((r.receipt.applied, r.receipt.refused), (1, 0));
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(scene.sim.session().binary_frame().wrapping_sub(start) >= 2);
    // No platform-independent latency assertion. This is functional,
    // not a performance comparison against a normal game workload.
    let d = live_diagnostics(&scene, 0);
    assert_eq!(d.submitted, 1);
    eprintln!("compute probe: {d:?}");
}

#[test]
fn async_two_seats_have_separate_snapshots_and_native_receipts() {
    let mut scene = two_standard_arena();
    offline(&mut scene);
    let owner = scene.sim.houses().order()[1];
    let house = scene.sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_is_human_for_test(false);
    house.set_player_control_for_test(false);
    let a = mover(scene.own, 0, cell_ref(5, 5), 4);
    let b = mover(scene.visible_enemy, 1, cell_ref(7, 7), 4);
    worker::install(&mut scene.sim, &scene.rules, 0, &a, config()).unwrap();
    worker::install(&mut scene.sim, &scene.rules, 1, &b, config()).unwrap();
    drive_until_ack(&mut scene, &[0, 1]);
    for seat in 0..=1 {
        let d = live_diagnostics(&scene, seat);
        assert_eq!((d.submitted, d.native_queued, d.completed, d.acknowledged), (1, 1, 1, 1));
        let page = recent_receipts(&scene.sim, seat, 0, 16).unwrap();
        assert_eq!(page.receipts.len(), 1);
        let r = page.receipts[0].receipt;
        assert_eq!(r.ticket.source, ModuleSource::Bot(seat));
        assert_eq!(r.ticket.house, usize::from(seat));
        assert_eq!((r.applied, r.refused), (1, 0));
    }
}
#[test]
fn async_foreign_actor_refused_before_native_dispatch() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    let guest = mover(scene.visible_enemy, 0, cell_ref(5, 5), 5);
    worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
    drive_until_ack(&mut scene, &[0]);
    let d = live_diagnostics(&scene, 0);
    assert_eq!((d.submitted, d.native_queued, d.native_refused, d.completed), (1, 0, 1, 1));
    assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
}
#[test]
fn async_checkpoint_busy_refuses_save_and_resume_keeps_worker() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Idle));
    worker::pause_for_test(&scene.sim, 0, true);
    tick(&mut scene);
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Thinking));
    let request = worker::request_checkpoint(&mut scene.sim, 0).unwrap();
    assert_eq!(worker::request_checkpoint(&mut scene.sim, 0).unwrap(), request);
    let frame = scene.sim.session().binary_frame();
    for _ in 0..3 { tick(&mut scene); }
    assert_eq!(scene.sim.session().binary_frame().wrapping_sub(frame), 3);
    assert_eq!(worker::checkpoint_status(&scene.sim, 0).unwrap(), worker::CheckpointStatus::Waiting);
    assert!(crate::util::save_codec::serialize(scene.sim.ext_modules()).is_err());
    let save_error = crate::sim::snapshot::GameSnapshot::save_validated_with_presentation(
        &scene.sim, 0, scene.rules.simulation_config_hash(), "busy async checkpoint", 0,
        &[], &[], None, None, None, None).unwrap_err();
    assert!(save_error.to_string().contains("settled checkpoint"), "{save_error}");
    assert!(worker::resume_checkpoint(&mut scene.sim, 0));
    worker::pause_for_test(&scene.sim, 0, false);
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.callbacks > 0));
    let request2 = worker::request_checkpoint(&mut scene.sim, 0).unwrap();
    assert!(request2 > request);
    wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
        Ok(worker::CheckpointStatus::Ready { next_sequence: 0, .. })));
    assert!(crate::util::save_codec::serialize(scene.sim.ext_modules()).is_ok());
    assert!(worker::resume_checkpoint(&mut scene.sim, 0));
    assert_eq!(worker::checkpoint_status(&scene.sim, 0).unwrap(), worker::CheckpointStatus::Running);
    assert!(worker::stop(&mut scene.sim, 0));
}

// Two native moves with an explicit guest-side sequence and init
// sentinel. Save after first ack, before phase 1 can submit. After load
// the guest must not rerun Init or reissue ticket 1.
fn checkpoint_mover(actor: u64, second_frame: u32) -> Vec<u8> {
    let target1 = cell_ref(5, 5);
    let target2 = cell_ref(7, 7);
    wat::parse_str(format!(r#"(module
      (import "vera:sim@1.0" "frame" (func $frame (result i32)))
      (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
      (import "vera:copilot@1.0" "async_receipt" (func $receipt (param i64 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (global $phase (mut i32) (i32.const 0))
      (global $ticket (mut i64) (i64.const 0))
      (func (export "vera_init")
        (i32.store (i32.const 64) (i32.add (i32.load (i32.const 64)) (i32.const 1))))
      (func (export "on_frame")
        (if (i32.ne (i32.load (i32.const 64)) (i32.const 1)) (then unreachable))
        (if (i32.ge_u (global.get $phase) (i32.const 2)) (then (return)))
        (if (i32.and (i32.eq (global.get $phase) (i32.const 1))
                     (i32.lt_u (call $frame) (i32.const {second_frame})))
            (then (return)))
        (if (i64.eqz (global.get $ticket))
          (then
            (i32.store (i32.const 256) (i32.const 0))
            (i32.store (i32.const 260) (i32.const 1))
            (i64.store (i32.const 264)
                (select (i64.const {target1}) (i64.const {target2}) (i32.eqz (global.get $phase))))
            (i64.store (i32.const 272) (i64.const 0))
            (i64.store (i32.const 280) (i64.const {actor}))
            (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
            (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
              (then
                (if (i64.ne (i64.load (i32.const 8))
                       (i64.add (i64.extend_i32_u (global.get $phase)) (i64.const 1)))
                    (then unreachable))
                (global.set $ticket (i64.load (i32.const 8))))))
          (else
            (if (call $receipt (global.get $ticket) (i32.const 0) (i32.const 16)) (then unreachable))
            (if (i64.ge_s (i64.load (i32.const 16)) (i64.const 4))
              (then
                (if (i64.ne (i64.load (i32.const 16)) (i64.const 4)) (then unreachable))
                (if (call $receipt (global.get $ticket) (i32.const 1) (i32.const 24)) (then unreachable))
                (if (i64.eq (i64.load (i32.const 24)) (i64.const 4))
                  (then
                    (global.set $phase (i32.add (global.get $phase) (i32.const 1)))
                    (global.set $ticket (i64.const 0))))))))))"#)).unwrap()
}

#[test]
fn async_checkpoint_roundtrip_restores_guest_and_next_native_ticket() {
    let mut scene = arena_with_overlay(BotSeatPolicy::StandardPlayer, true);
    offline(&mut scene);
    // Keep the second proposal well after the explicit save barrier.
    let second_frame = scene.sim.session().binary_frame().saturating_add(100);
    let guest = checkpoint_mover(scene.own, second_frame);
    worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
    drive_until_ack(&mut scene, &[0]);
    worker::request_checkpoint(&mut scene.sim, 0).unwrap();
    wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
        Ok(worker::CheckpointStatus::Ready { next_sequence: 1, generation: 1, .. })));
    assert!(scene.sim.session().binary_frame() < second_frame);
    let original = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
    assert_eq!(original.receipts.len(), 1);
    assert_eq!((original.receipts[0].receipt.applied, original.receipts[0].receipt.refused), (1, 0));
    use crate::sim::{drivers::SimDrivers, snapshot::GameSnapshot};
    let terrain = scene.sim.resolved_terrain().unwrap().clone();
    let speed = scene.sim.terrain_speed_config().clone();
    // The overlay authority is serialized, not reconstructed from the
    // external terrain template. Check it on both sides of the codec.
    let expected_overlay_size = (terrain.width(), terrain.height());
    let expected_cells = usize::from(terrain.width()) * usize::from(terrain.height());
    let check_overlay = |sim: &Simulation| {
        let grid = sim.overlay_grid().expect("roundtrip fixture must carry OverlayGrid");
        assert_eq!((grid.width(), grid.height()), expected_overlay_size);
        assert_eq!(grid.cell_storage_len(), expected_cells);
        assert_eq!(grid.retained_neighbor_counts().len(), expected_cells);
    };
    check_overlay(&scene.sim);
    let bytes = GameSnapshot::save_validated(&scene.sim, 0, scene.rules.simulation_config_hash(),
        "settled async checkpoint", 0);
    let mut snapshot = GameSnapshot::load(&bytes).unwrap();
    check_overlay(&snapshot.sim);
    snapshot.attach_drivers(SimDrivers { ext: Some(crate::sim::ext_modules::driver()), ..SimDrivers::NONE });
    scene.sim = snapshot.restore_checkpoint_map_for_test(
        &scene.rules, scene.rules.overlay_registry(), terrain, speed)
        .expect("restore complete map authority and async checkpoint");
    check_overlay(&scene.sim);
    scene.sim.resolve_type_handles(&scene.rules);
    let restored = live_diagnostics(&scene, 0);
    assert_eq!((restored.generation, restored.submitted, restored.acknowledged), (2, 1, 1));
    assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
    let deadline = Instant::now() + Duration::from_secs(10);
    while live_diagnostics(&scene, 0).acknowledged != 2 {
        assert!(Instant::now() < deadline, "restored guest did not complete ticket 2");
        tick(&mut scene);
        std::thread::sleep(Duration::from_millis(2));
    }
    let d = live_diagnostics(&scene, 0);
    assert_eq!((d.submitted, d.acknowledged, d.native_queued, d.completed), (2, 2, 1, 1));
    let after = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
    assert_eq!(after.receipts.len(), 1, "only the second proposal can enter the restored native receiver");
    assert_eq!((after.receipts[0].receipt.applied, after.receipts[0].receipt.refused), (1, 0));
    worker::request_checkpoint(&mut scene.sim, 0).unwrap();
    wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
        Ok(worker::CheckpointStatus::Ready { next_sequence: 2, generation: 2, .. })));
}

#[test]
fn async_checkpoint_unacked_native_receipt_blocks_save_and_fault_falls_back() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    let actor = scene.own;
    let target = cell_ref(5, 5);
    let trap_frame = scene.sim.session().binary_frame().saturating_add(80);
    let guest = wat::parse_str(format!(r#"(module
        (import "vera:sim@1.0" "frame" (func $frame (result i32)))
        (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (global $sent (mut i32) (i32.const 0))
        (func (export "on_frame")
          (if (i32.ge_u (call $frame) (i32.const {trap_frame})) (then unreachable))
          (if (global.get $sent) (then (return)))
          (i32.store (i32.const 256) (i32.const 0))
          (i32.store (i32.const 260) (i32.const 1))
          (i64.store (i32.const 264) (i64.const {target}))
          (i64.store (i32.const 272) (i64.const 0))
          (i64.store (i32.const 280) (i64.const {actor}))
          (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
          (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
            (then (global.set $sent (i32.const 1))))))"#)).unwrap();
    worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while live_diagnostics(&scene, 0).completed != 1 {
        assert!(Instant::now() < deadline);
        tick(&mut scene);
        std::thread::sleep(Duration::from_millis(2));
    }
    worker::request_checkpoint(&mut scene.sim, 0).unwrap();
    assert_eq!(worker::checkpoint_status(&scene.sim, 0).unwrap(), worker::CheckpointStatus::Waiting);
    assert!(crate::util::save_codec::serialize(scene.sim.ext_modules()).is_err());
    assert_eq!(live_diagnostics(&scene, 0).acknowledged, 0);
    while worker::diagnostics(&scene.sim, 0).is_some() {
        assert!(Instant::now() < deadline, "worker with a possibly executed command must fall back");
        tick(&mut scene);
        std::thread::sleep(Duration::from_millis(2));
    }
    let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
    assert_eq!(page.receipts.len(), 1);
    assert_eq!((page.receipts[0].receipt.applied, page.receipts[0].receipt.refused), (1, 0));
    assert!(scene.sim.ext_modules().status().iter().any(|(source, reason)| *source == ModuleSource::Bot(0)
        && reason.as_deref().is_some_and(|s| s.contains("generation 1") && s.contains("unreachable"))));
}

#[test]
fn async_checkpoint_recovery_uses_new_epoch_and_retained_guest_state() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    let trap_start = scene.sim.session().binary_frame().saturating_add(16);
    let trap_end = trap_start + 16;
    let guest = wat::parse_str(format!(r#"(module
        (import "vera:sim@1.0" "frame" (func $frame (result i32)))
        (memory (export "memory") 1)
        (global $count (mut i32) (i32.const 0))
        (func (export "vera_init") (i32.store (i32.const 64) (i32.const 42)))
        (func (export "on_frame")
          (if (i32.ne (i32.load (i32.const 64)) (i32.const 42)) (then unreachable))
          (if (i32.and (i32.ge_u (call $frame) (i32.const {trap_start}))
                       (i32.lt_u (call $frame) (i32.const {trap_end}))) (then unreachable))
          (if (i32.ge_u (call $frame) (i32.const {trap_end}))
            (then (if (i32.eqz (global.get $count)) (then unreachable))))
          (global.set $count (i32.add (global.get $count) (i32.const 1)))))"#)).unwrap();
    worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
    tick(&mut scene);
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.callbacks > 0));
    worker::request_checkpoint(&mut scene.sim, 0).unwrap();
    wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
        Ok(worker::CheckpointStatus::Ready { next_sequence: 0, .. })));
    assert!(worker::resume_checkpoint(&mut scene.sim, 0));
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Idle));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let before = live_diagnostics(&scene, 0);
        if before.phase == worker::WorkerPhase::Faulted { break; }
        assert!(Instant::now() < deadline, "expected real guest trap");
        tick(&mut scene);
        // Observe each published callback's completion or fault before
        // the next owner tick could consume the fault and restart.
        if live_diagnostics(&scene, 0).published > before.published {
            wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d|
                d.phase == worker::WorkerPhase::Faulted || d.callbacks > before.callbacks));
        }
    }
    // The next owner safe point is after the transient bad frame range.
    // This fixture advances the binary clock; the trap itself and the
    // restored guest callback are both actual Wasm execution.
    scene.sim.session_mut_for_test().set_binary_frame_for_test(trap_end + 1);
    tick(&mut scene);
    let replacement = live_diagnostics(&scene, 0);
    assert_eq!((replacement.generation, replacement.restart_attempts), (2, 1));
    tick(&mut scene);
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.callbacks > 0));
    assert!(scene.sim.ext_modules().status().iter().any(|(source, reason)|
        *source == ModuleSource::Bot(0) && reason.is_none()));
    assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
}

#[test]
fn async_stopped_marker_roundtrip_keeps_native_fallback() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
    assert!(worker::stop(&mut scene.sim, 0));
    let loaded = restored_arena(&scene);
    assert!(worker::diagnostics(&loaded, 0).is_none());
    assert!(loaded.ext_modules().status().iter().any(|(source, reason)|
        *source == ModuleSource::Bot(0) && reason.as_deref().is_some_and(|r| r.contains("offline async AI stopped"))));
}

#[test]
fn async_checkpoint_restore_rejects_wrong_version_and_grant() {
    use crate::sim::ext_modules::{ExtRuntimeBackend, ext_runtime};
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
    worker::request_checkpoint(&mut scene.sim, 0).unwrap();
    wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
        Ok(worker::CheckpointStatus::Ready { .. })));
    let mut saved = ExtRuntimeBackend::snapshot_slots(ext_runtime(scene.sim.ext_modules()).unwrap()).unwrap().remove(0);
    let version = b"VERA.ASYNC.CP".len();
    saved.bytes[version] = 255;
    assert!(worker::restore_controller(scene.sim.session(), scene.sim.houses(),
        scene.sim.ext_modules().claims(), &saved).is_err());
    saved.bytes[version] = 1;
    saved.source = ModuleSource::Bot(1);
    assert!(worker::restore_controller(scene.sim.session(), scene.sim.houses(),
        scene.sim.ext_modules().claims(), &saved).is_err());
    saved.source = ModuleSource::Bot(0);
    scene.sim.install_session_mode(ScenarioGameMode::Lan);
    assert!(worker::restore_controller(scene.sim.session(), scene.sim.houses(),
        scene.sim.ext_modules().claims(), &saved).is_err());
}

#[test]
fn async_short_game_elimination_revokes_vehicle_only_seat() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    scene.sim.session_mut_for_test().game_options_mut_for_test().short_game = true;
    let owner = scene.sim.houses().order()[0];
    assert!(!scene.sim.houses().get(&owner).unwrap().is_defeated());
    worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
    // The actual House update and owner safe point must revoke a defeated
    // seat. Do not simulate defeat or remove the controller in the test.
    for _ in 0..6 {
        tick(&mut scene);
        if scene.sim.houses().get(&owner).unwrap().is_defeated()
            && worker::diagnostics(&scene.sim, 0).is_none()
        {
            break;
        }
    }
    assert!(scene.sim.houses().get(&owner).unwrap().is_defeated(),
        "Short Game must eliminate this base-less vehicle-only house");
    assert!(worker::diagnostics(&scene.sim, 0).is_none());
    let status = scene.sim.ext_modules().status();
    assert!(status.iter().any(|(source, reason)| *source == ModuleSource::Bot(0)
        && reason.as_deref().is_some_and(|s| s.contains("async seat authority revoked"))),
        "expected authority revocation after actual defeat; status={status:?}");
}
#[test]
fn async_network_rejected_and_revocation_fails_closed() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    scene.sim.install_session_mode(ScenarioGameMode::Lan);
    assert!(worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).is_err());
    offline(&mut scene);
    worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
    let owner = scene.sim.houses().order()[0];
    scene.sim.houses_mut_for_test().get_mut(&owner).unwrap().set_player_control_for_test(true);
    // run the actual module phase without the rest of the game changing
    // player-control flags as part of scenario initialization.
    scene.sim.run_ext_module_phase_impl(&scene.rules, None, &mut crate::sim::world::FrameEffects::default());
    assert!(worker::diagnostics(&scene.sim, 0).is_none());
    assert!(crate::sim::ext_modules::ext_slots(scene.sim.ext_modules()).iter()
        .any(|s| s.source == ModuleSource::Bot(0) && s.disabled.is_some()));
}
#[test]
fn async_trap_falls_back_and_save_marker_refuses_resume() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    offline(&mut scene);
    let guest = wat::parse_str(r#"(module (memory (export "memory") 1)
        (func (export "on_frame") unreachable))"#).unwrap();
    worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
    let error = crate::util::save_codec::serialize(scene.sim.ext_modules()).unwrap_err();
    assert!(error.to_string().contains("settled checkpoint"), "{error}");
    tick(&mut scene);
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Faulted));
    tick(&mut scene);
    let replacement = live_diagnostics(&scene, 0);
    assert_eq!((replacement.generation, replacement.restart_attempts), (2, 1));
    tick(&mut scene);
    wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Faulted));
    tick(&mut scene);
    assert!(worker::diagnostics(&scene.sim, 0).is_none());
    assert!(crate::sim::ext_modules::ext_slots(scene.sim.ext_modules()).iter()
        .any(|s| s.source == ModuleSource::Bot(0) && s.disabled.is_some()));
}
