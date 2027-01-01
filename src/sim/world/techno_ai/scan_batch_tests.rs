//! Rust regression tests for the batched target scans ([`super`]). A batched
//! answer is checked against the object's own scan on the same world; no
//! native behavior is claimed.
use super::*;
use crate::sim::mission::MissionType;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::shroud_refresh::refresh_object_sight;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::{FrameEffects, ObjectAiCtx};

/// Put `id` on `mission`.
fn on_mission(sim: &mut Simulation, id: u64, mission: MissionType) {
    sim.substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
        .set_current_for_test(MissionId::from_known(mission), 0);
}

/// A production-admitted tank whose next due mission visit is Hunt.
fn hunting_tank_scene(rules: &RuleSet) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 626);
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    sim.session.game_options_mut_for_test().short_game = false;
    let hunter = sim
        .spawn_object("MTNK", "Americans", 12, 12, 0, rules)
        .unwrap();
    sim.session.set_binary_frame_for_test(100);
    sim.mission_queue_exact(
        hunter,
        MissionId::from_known(MissionType::Hunt),
        1,
        100,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    )
    .unwrap();
    refresh_object_sight(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        hunter,
        rules,
        0,
        &mut FrameEffects::default(),
    );
    (sim, hunter)
}

/// Run `hunter`'s mission handler; answers its target.
fn run_mission(sim: &mut Simulation, rules: &RuleSet, hunter: u64) -> Option<TargetKind> {
    super::super::mission_handlers::dispatch_foot_mission(
        sim,
        hunter,
        rules,
        &mut ObjectAiCtx::default(),
    )
    .unwrap();
    assert!(
        sim.substrate
            .entities
            .mission(hunter)
            .unwrap()
            .dispatch_timer()
            .delay()
            > 0,
        "Hunt ran"
    );
    sim.substrate.entities.attack_target_of(hunter)
}

/// An object whose scan cannot be due ([`scan_may_be_due`]) costs the pass's
/// look-ahead zero id-index lookups when `LogicVector` carries its cached
/// `EntitySlot`: a guarding tank whose targeting timer still runs is passed
/// before the Area Guard and Hunt handlers look it up again.
#[test]
fn a_tank_whose_scan_cannot_be_due_is_looked_up_once() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 626);
    let tank = sim
        .spawn_object("MTNK", "Americans", 12, 12, 0, rules)
        .unwrap();
    on_mission(&mut sim, tank, MissionType::Guard);
    sim.session.set_binary_frame_for_test(100);
    sim.substrate
        .entities
        .passive_scan_mut_for_test(tank)
        .unwrap()
        .timer_mut_for_test()
        .arm(100, 30);
    batch_target_scans(&mut sim.scan_batch);
    let before = sim.substrate.entities.lookups_for_test().0;
    sim.answer_batched_work(rules, None);
    assert_eq!(sim.substrate.entities.lookups_for_test().0 - before, 0);
}

/// The module's sim-scale deviation: Foot::Mission_Hunt scans at its turn
/// (`0x004D5392`), so natively a hunter sees a hostile an earlier turn of the
/// same pass admits. Its batched answer saw the pass begin, before the
/// hostile, so this run of its handler finds nothing; the answer for its next
/// run, a later pass's, sees the hostile.
#[test]
fn a_hunter_sees_a_hostile_admitted_during_the_pass_at_its_next_run() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let (mut serial, hunter) = hunting_tank_scene(rules);
    let (mut batched, _) = hunting_tank_scene(rules);
    batch_target_scans(&mut batched.scan_batch);
    batched.answer_batched_work(rules, None);
    // The hostile sleeps, so only the hunter's scan targets it.
    let admit = |sim: &mut Simulation| {
        let id = sim
            .spawn_object("HTNK", "Russians", 14, 12, 0, rules)
            .unwrap();
        on_mission(sim, id, MissionType::Sleep);
        id
    };
    let hostile = admit(&mut serial);
    assert_eq!(admit(&mut batched), hostile);
    assert_eq!(
        run_mission(&mut serial, rules, hunter),
        Some(TargetKind::Entity(hostile))
    );
    assert_eq!(run_mission(&mut batched, rules, hunter), None);
    assert_eq!(
        batched_scans_used(batched.scan_batch.as_ref()),
        1,
        "the answer is taken"
    );

    finish_batched_scans(&mut batched.scan_batch);
    let now = batched.session.binary_frame();
    let next_run = now
        + batched
            .substrate
            .entities
            .mission(hunter)
            .unwrap()
            .dispatch_timer()
            .remaining_if_pending(now)
            .expect("Hunt runs again later") as u32;
    let grid = path_grid_snapshot(&batched.map.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    // Whole frames through the handler's next run; a frame commits its
    // number only after its pass.
    while batched.session.binary_frame() <= next_run {
        let outcome = batched.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        assert!(outcome.frame_committed);
    }
    assert_eq!(
        batched.substrate.entities.attack_target_of(hunter),
        Some(TargetKind::Entity(hostile))
    );
    assert_eq!(
        batched_scans_used(batched.scan_batch.as_ref()),
        2,
        "the next run's answer"
    );
}

#[test]
fn tethered_scanners_use_the_live_turn_and_a_new_link_invalidates_a_pick() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let (mut sim, hunter) = hunting_tank_scene(rules);
    let partner = sim
        .spawn_object("MTNK", "Americans", 14, 12, 0, rules)
        .unwrap();
    batch_target_scans(&mut sim.scan_batch);
    sim.substrate
        .entities
        .get_mut(hunter)
        .unwrap()
        .attach_tether(partner);
    sim.answer_batched_work(rules, None);
    assert!(
        sim.scan_batch
            .as_ref()
            .unwrap()
            .answer_for(hunter)
            .is_none()
    );
    finish_batched_scans(&mut sim.scan_batch);
    sim.substrate
        .entities
        .get_mut(hunter)
        .unwrap()
        .release_tether();
    sim.answer_batched_work(rules, None);
    assert!(
        sim.scan_batch
            .as_ref()
            .unwrap()
            .answer_for(hunter)
            .is_some()
    );
    sim.substrate
        .entities
        .get_mut(hunter)
        .unwrap()
        .attach_tether(partner);
    let used = batched_scans_used(sim.scan_batch.as_ref());
    let _ = run_mission(&mut sim, rules, hunter);
    assert_eq!(batched_scans_used(sim.scan_batch.as_ref()), used);
}

/// A hit during the pass can move the hunter's house's enemy (ReceiveDamage
/// `0x00701E68` -> `HouseClass::UpdateAngerNodes @ 0x00504790`), whose
/// objects `Calculate_Threat_Score @ 0x0070CD10` favours with
/// `EnemyHouseThreatBonus=`. The pass-start answer scored the old enemy, so
/// the hunter scans live and picks as native does at its turn.
#[test]
fn a_hunter_whose_house_changes_enemy_during_the_pass_scans_live() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    // Two sleeping tanks of two hostile houses, two cells west and east.
    let scene = || {
        let (mut sim, hunter) = hunting_tank_scene(rules);
        let arabs = sim.interner.intern("Arabs");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                arabs, 0, None, false, 0, 10,
            ));
        let west = sim
            .spawn_object("HTNK", "Russians", 10, 12, 0, rules)
            .unwrap();
        let east = sim.spawn_object("HTNK", "Arabs", 14, 12, 0, rules).unwrap();
        for id in [west, east] {
            on_mission(&mut sim, id, MissionType::Sleep);
        }
        (sim, hunter, west, east)
    };
    let set_enemy = |sim: &mut Simulation, enemy: &str| {
        let (owner, enemy) = (sim.interner.intern("Americans"), sim.interner.intern(enemy));
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .assign_enemy(Some(enemy));
    };
    let (mut serial, hunter, west, east) = scene();
    let (mut batched, ..) = scene();
    set_enemy(&mut batched, "Russians");
    batch_target_scans(&mut batched.scan_batch);
    batched.answer_batched_work(rules, None);
    let batch = batched.scan_batch.as_ref().unwrap();
    let answered = batch.answer_for(hunter);
    assert_eq!(
        answered.and_then(|answer| answer.outcome.object()),
        Some(west),
        "the pass-start answer picks the Russians' tank"
    );
    // An earlier turn's hit moves the enemy to the Arabs.
    set_enemy(&mut serial, "Arabs");
    set_enemy(&mut batched, "Arabs");
    assert_eq!(
        run_mission(&mut serial, rules, hunter),
        Some(TargetKind::Entity(east))
    );
    assert_eq!(
        run_mission(&mut batched, rules, hunter),
        Some(TargetKind::Entity(east))
    );
    assert_eq!(
        batched_scans_used(batched.scan_batch.as_ref()),
        0,
        "the answer is not taken"
    );
}

/// A deployed GI (`DeployFire=yes`) on Guard whose handler and targeting
/// timer fall due together: the pass answers the targeting slot's scan, and
/// the deploy shim's in-place rescan before it (`0x00521320` ->
/// `0x0051F330`, mask 1 around its own coordinate) asks the same mask and
/// coordinate. The batch makes no answer for the shim's call, so it scans
/// live and finds a hostile admitted after the pass began.
#[test]
fn a_deployed_gi_rescans_live_beside_its_slots_answer() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 626);
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    sim.session.game_options_mut_for_test().short_game = false;
    let gi = sim
        .spawn_object("E1", "Americans", 12, 12, 0, rules)
        .unwrap();
    on_mission(&mut sim, gi, MissionType::Guard);
    sim.session.set_binary_frame_for_test(100);
    let actor = sim.substrate.entities.get_mut(gi).unwrap();
    actor.mission_leaf = crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, 28);
    sim.substrate
        .entities
        .passive_scan_mut_for_test(gi)
        .unwrap()
        .timer_mut_for_test()
        .arm(100, 0);
    refresh_object_sight(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        gi,
        rules,
        0,
        &mut FrameEffects::default(),
    );
    batch_target_scans(&mut sim.scan_batch);
    sim.answer_batched_work(rules, None);
    let slot_answer = |sim: &Simulation| {
        let batch = sim.scan_batch.as_ref().unwrap();
        let answer = batch.answer_for(gi)?;
        Some((answer.call, answer.mask, answer.scan_coord))
    };
    let waiting = Some((ScanCall::Turn, ScanMission::Guard, None));
    assert_eq!(slot_answer(&sim), waiting, "the slot's answer");
    let hostile = sim
        .spawn_object("E2", "Russians", 14, 12, 0, rules)
        .unwrap();
    on_mission(&mut sim, hostile, MissionType::Sleep);
    super::super::mission_handlers::dispatch_foot_mission(
        &mut sim,
        gi,
        rules,
        &mut ObjectAiCtx::default(),
    )
    .unwrap();
    assert_eq!(
        sim.substrate.entities.attack_target_of(gi),
        Some(TargetKind::Entity(hostile))
    );
    assert_eq!(slot_answer(&sim), waiting, "the answer waits for the slot");
}

/// A save keeps the setting, in the bytes the retired empty struct wrote, but
/// not a pass's answers; a game saved without batching resumes without it.
#[test]
fn a_save_keeps_the_setting_and_drops_the_answers() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let (mut sim, _) = hunting_tank_scene(rules);
    batch_target_scans(&mut sim.scan_batch);
    sim.answer_batched_work(rules, None);
    assert!(sim.scan_batch.as_ref().unwrap().has_answers());
    assert_eq!(
        crate::util::save_codec::serialize(&sim.scan_batch).unwrap(),
        vec![1]
    );
    let load = |sim: &Simulation| {
        let bytes = crate::sim::snapshot::GameSnapshot::save(sim, 0, 0, "scan_batch", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        restored.restore_after_snapshot_load().unwrap();
        restored
    };
    let restored = load(&sim);
    let batch = restored.scan_batch.as_ref().expect("still batching");
    assert!(!batch.has_answers());
    let serial = crate::sim::arena_fixture::rival_arena(rules, 626);
    assert!(
        load(&serial).scan_batch.is_none(),
        "a serial game stays serial"
    );
}

/// `frames` whole frames, with scans batched, of a `size` arena that `setup`
/// fills, on a worker pool of `threads`: each frame's state hash, and the
/// answers scans took.
fn batched_frames(
    rules: &RuleSet,
    size: u16,
    threads: usize,
    frames: usize,
    setup: impl Fn(&mut Simulation) + Sync,
) -> (Vec<u64>, usize) {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 626, size);
        sim.session.set_game_mode(ScenarioGameMode::Skirmish);
        sim.session.game_options_mut_for_test().short_game = false;
        let grid = path_grid_snapshot(&sim.map.path_grid)
            .map(|grid| (*grid).clone())
            .unwrap();
        setup(&mut sim);
        batch_target_scans(&mut sim.scan_batch);
        let hashes = (0..frames)
            .map(|_| {
                let outcome = sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
                assert!(
                    outcome.frame_committed,
                    "the requested frame actually advances"
                );
                sim.state_hash()
            })
            .collect();
        (hashes, batched_scans_used(sim.scan_batch.as_ref()))
    })
}

/// Two hunting companies of 150 riflemen: each Hunt scan walks more objects
/// than `greatest_threat::flat_scores` scores one by one, so it scores them
/// side by side inside the batch's side-by-side answers, and every frame's
/// state hash is still the same on one worker thread as on four.
#[test]
fn nested_side_by_side_hunt_scans_do_not_depend_on_the_thread_count() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &fixture.rules;
    let companies = |sim: &mut Simulation| {
        for i in 0..15u16 {
            for j in 0..10u16 {
                for (house, x) in [("Americans", 4), ("Russians", 30)] {
                    let id = sim
                        .spawn_object("E1", house, x + j, 4 + 2 * i, 0, rules)
                        .unwrap();
                    on_mission(sim, id, MissionType::Hunt);
                }
            }
        }
    };
    let (one, used) = batched_frames(rules, 48, 1, 10, companies);
    assert!(used > 0, "the hunters' scans take batched answers");
    assert_eq!(batched_frames(rules, 48, 4, 10, companies), (one, used));
}

/// A `GuardRange=` unit whose mask-1 batched scan picked an enemy beyond weapon
/// range (within guard range) reuses its batched scan while neither the scanner
/// nor the pick has moved, and falls back to live scan if the pick moves.
#[test]
fn guard_range_pick_beyond_weapon_range_reuses_batched_scan_while_unmoved() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Weapons]\n0=Gun\n\
         [Gun]\nDamage=25\nROF=30\nRange=4\nProjectile=Shell\nSpeed=100\nWarhead=AP\n\
         [Shell]\nInviso=yes\n\
         [VehicleTypes]\n0=GUARD\n\
         [GUARD]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSight=10\nGuardRange=9\n\
         Primary=Gun\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .expect("guard rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 627);
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    sim.session.game_options_mut_for_test().short_game = false;
    sim.session.set_binary_frame_for_test(100);
    let scanner = sim
        .spawn_object("GUARD", "Americans", 10, 10, 0, &rules)
        .unwrap();
    // 7 cells away: beyond weapon Range=4, inside GuardRange=9.
    let enemy = sim
        .spawn_object("GUARD", "Russians", 17, 10, 0, &rules)
        .unwrap();
    on_mission(&mut sim, scanner, MissionType::Guard);
    on_mission(&mut sim, enemy, MissionType::Sleep);
    batch_target_scans(&mut sim.scan_batch);
    let scan_coord = {
        let e = sim.substrate.entities.get(scanner).unwrap();
        let c = crate::sim::movement::ground_pose::position_world_coord(&e.position);
        Some([c.x, c.y, c.z])
    };
    let run_direct = |sim: &mut Simulation| {
        sim.answer_team_patrol_scans(&[scanner], &rules, None);
    };
    run_direct(&mut sim);
    let planned = sim
        .scan_batch
        .as_ref()
        .unwrap()
        .answer_for(scanner)
        .unwrap();
    assert_eq!(planned.checked, Some(true));
    // Access for an AI visit marks the scanner. Its unchanged selection
    // and range inputs can still be checked against the worker's key.
    let _ = sim.substrate.entities.get_mut(scanner).unwrap();
    assert!(!sim.substrate.entities.unchanged_in_pass(scanner));
    assert!(sim.substrate.entities.unchanged_in_pass(enemy));
    let taken = take_batched_scan(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        &mut sim.scan_batch,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        ScanCall::Direct,
        &rules,
        scanner,
        ScanMission::Guard,
        scan_coord,
    );
    assert_eq!(
        taken.and_then(|o| o.object()),
        Some(enemy),
        "unmoved GuardRange pick beyond weapon range must reuse batched direct scan"
    );

    // If the pick moves after the batch, `check_range` re-engages and rejects
    // the stale out-of-weapon-range pick so the caller rescans live.
    run_direct(&mut sim);
    sim.substrate
        .entities
        .get_mut(enemy)
        .unwrap()
        .position
        .set_rx_for_test(18);
    let rejected = take_batched_scan(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        &mut sim.scan_batch,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        ScanCall::Direct,
        &rules,
        scanner,
        ScanMission::Guard,
        scan_coord,
    );
    assert!(
        rejected.is_none(),
        "moved GuardRange pick beyond weapon range must reject stale answer"
    );

    // Even while rearming, an unmoved GuardRange pick beyond weapon range is
    // still reused (`check_range == false`), whereas a moved one is rejected
    // via CanFireAt despite Rearm preceding T61.
    let (entity, rearm_timer) = sim
        .substrate
        .entities
        .get_mut_with_rearm_timer(scanner)
        .unwrap();
    entity.rearm_after_fire(rearm_timer, 100, 30, &[], 0, false);
    run_direct(&mut sim);
    let rearm_unmoved = take_batched_scan(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        &mut sim.scan_batch,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        ScanCall::Direct,
        &rules,
        scanner,
        ScanMission::Guard,
        scan_coord,
    );
    assert_eq!(
        rearm_unmoved.and_then(|o| o.object()),
        Some(enemy),
        "rearming GuardRange scanner must still reuse unmoved pick beyond weapon range"
    );
    run_direct(&mut sim);
    sim.substrate
        .entities
        .get_mut(enemy)
        .unwrap()
        .position
        .set_rx_for_test(19);
    let rearm_moved = take_batched_scan(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        &mut sim.scan_batch,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        ScanCall::Direct,
        &rules,
        scanner,
        ScanMission::Guard,
        scan_coord,
    );
    assert!(
        rearm_moved.is_none(),
        "rearming GuardRange scanner must reject moved pick beyond weapon range"
    );

    // Negative control: Hunt picks beyond weapon range by design
    // (`check_range == false`), so a rearming Foot Hunt scan still reuses its
    // out-of-range batched pick even if the pick moves further away.
    sim.plan_team_patrols(&rules, None, |_, reads, scans| {
        scans.push_answer_for_test(reads.unwrap().direct(scanner, ScanMission::Hunt));
    });
    sim.substrate
        .entities
        .get_mut(enemy)
        .unwrap()
        .position
        .set_rx_for_test(20);
    let hunt_taken = take_batched_scan(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        &mut sim.scan_batch,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        ScanCall::Direct,
        &rules,
        scanner,
        ScanMission::Hunt,
        scan_coord,
    );
    assert_eq!(
        hunt_taken.and_then(|o| o.object()),
        Some(enemy),
        "rearming Hunt scan skips weapon-range rejection and reuses distant pick"
    );
}

#[test]
fn rearming_scanner_rejects_moved_batched_pick_beyond_weapon_range() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Weapons]\n0=AAGun\n\
         [AAGun]\nDamage=30\nROF=16\nRange=12\nProjectile=AAShell\nSpeed=100\nWarhead=AP\n\
         [AAShell]\nAA=yes\nAG=no\nInviso=yes\n\
         [BuildingTypes]\n0=AATUR\n\
         [AATUR]\nStrength=800\nArmor=steel\nSight=10\nPrimary=AAGun\nIsBaseDefense=yes\n\
         Turret=yes\nROT=10\nFoundation=1x1\n\
         [InfantryTypes]\n0=FLYER\n\
         [FLYER]\nStrength=200\nArmor=flak\nSpeed=6\nSight=8\nCost=600\nPoints=20\nThreatPosed=20\n\
         Primary=AAGun\nJumpJet=yes\nJumpjetHeight=500\n\
         Locomotor={92612C46-F71F-11D1-AC9F-006008055BB5}\n",
    ))
    .expect("aa turret rules");
    // Keep the Range=12 scan radius strictly on-map so detached_stamps does
    // not drop the batched answer for off-map Dummy lookups.
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 628, 48);
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    sim.session.game_options_mut_for_test().short_game = false;
    sim.session.set_binary_frame_for_test(100);
    let turret = sim
        .spawn_object("AATUR", "Americans", 20, 20, 0, &rules)
        .unwrap();
    // 10 cells horizontal at height ~520 leptons (~2612 leptons 3D <= 3072).
    let flyer = sim
        .spawn_object_at_height("FLYER", "Russians", 30, 20, 0, 5, &rules)
        .unwrap();
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, flyer);
    sim.substrate.display.submit(
        flyer,
        Some(crate::sim::world::display_layers::DisplayLayer::TOP),
    );
    on_mission(&mut sim, turret, MissionType::Guard);
    on_mission(&mut sim, flyer, MissionType::Sleep);
    // Keep the turret actively rearming so GetFireError returns Rearm before T61.
    let (entity, rearm_timer) = sim
        .substrate
        .entities
        .get_mut_with_rearm_timer(turret)
        .unwrap();
    entity.rearm_after_fire(rearm_timer, 100, 16, &[], 0, false);
    batch_target_scans(&mut sim.scan_batch);
    let scan_coord = {
        let (e, status) = sim.substrate.entities.get_with_status(turret).unwrap();
        Some(direct_scan_coord(
            sim.map.resolved_terrain.as_ref(),
            e,
            status.on_bridge(),
        ))
    };
    let run_direct = |sim: &mut Simulation| {
        sim.answer_team_patrol_scans(&[turret], &rules, None);
    };
    let take_one = |sim: &mut Simulation| {
        take_batched_scan(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.bombs,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &*sim.team_script_vm,
            &sim.houses,
            &mut sim.scan_batch,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            ScanCall::Direct,
            &rules,
            turret,
            ScanMission::Guard,
            scan_coord,
        )
    };

    // Negative control: while rearming and still in range, GetFireError returns
    // Rearm, yet take_batched_scan still reuses the valid in-range pick.
    run_direct(&mut sim);
    assert!(
        sim.scan_batch.as_ref().unwrap().has_answers(),
        "batched direct scan must produce an answer on-map"
    );
    assert_eq!(
        sim.selected_weapon_fire_error(&rules, turret, TargetKind::Entity(flyer), true),
        FireError::Rearm
    );
    assert_eq!(
        take_one(&mut sim).and_then(|o| o.object()),
        Some(flyer),
        "rearming scanner must still accept an in-range batched pick"
    );

    // Move the airborne target beyond Range=12 (13 cells horizontal + height
    // ~520 leptons => ~3368 leptons 3D > 3072). GetFireError still reports
    // Rearm before T61, so take_batched_scan must consult CanFireAt and reject
    // the stale pick.
    run_direct(&mut sim);
    assert!(sim.scan_batch.as_ref().unwrap().has_answers());
    sim.substrate
        .entities
        .get_mut(flyer)
        .unwrap()
        .position
        .set_rx_for_test(33);
    assert_eq!(
        sim.selected_weapon_fire_error(&rules, turret, TargetKind::Entity(flyer), true),
        FireError::Rearm,
        "Rearm precedes T61 InRange in GetFireError"
    );
    assert!(
        take_one(&mut sim).is_none(),
        "rearming scanner must reject a batched pick that moved out of weapon range"
    );
}

#[test]
fn harvester_can_guard_area_require_target_scan_obeys_threat_delay() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::retail_ini_fixture::{
        retail_battle_rules, retail_battle_rules_with_map_patch,
    };
    use crate::sim::capture_manager::CaptureManagerState;

    let Some(base) = retail_battle_rules() else {
        return;
    };
    let weapon = base
        .rules
        .object("MTNK")
        .and_then(|object| object.weapon_list.first().cloned().flatten())
        .expect("retail MTNK has a primary weapon");
    let Some(fixture) = retail_battle_rules_with_map_patch(&IniFile::from_str(&format!(
        "[HARV]\nHarvester.CanGuardArea=yes\nHarvester.CanGuardArea.RequireTarget=yes\nPrimary={weapon}\n"
    ))) else {
        return;
    };
    let mut rules = fixture.rules;
    rules.set_phobos_for_test(true);
    let harv = rules.object("HARV").unwrap();
    assert!(harv.harvester_can_guard_area);
    assert!(harv.harvester_can_guard_area_require_target);
    assert!(harv.weapon_list.first().is_some_and(Option::is_some));

    let run =
        |frame: u32| -> bool {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 626);
            sim.session.set_game_mode(ScenarioGameMode::Skirmish);
            sim.session.set_binary_frame_for_test(100);
            let harvester = sim
                .spawn_object("HARV", "Americans", 12, 12, 0, &rules)
                .unwrap();
            let victim = sim
                .spawn_object("MTNK", "Americans", 13, 12, 0, &rules)
                .unwrap();
            let controller = sim
                .spawn_object("MTNK", "Russians", 30, 30, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(controller)
                .unwrap()
                .set_capture_manager_for_test(Box::new(
                    CaptureManagerState::with_victims_for_test(1, false, &[]),
                ));
            let original_owner = sim.substrate.entities.get(victim).unwrap().owner();
            let controller_owner = sim.substrate.entities.get(controller).unwrap().owner();
            assert_ne!(original_owner, controller_owner);
            assert!(sim.capture_unit_with_ring(
                controller,
                victim,
                None,
                120,
                &rules,
                None,
                &mut FrameEffects::default(),
            ));
            assert_eq!(
                sim.substrate.entities.get(victim).unwrap().owner(),
                controller_owner,
                "capture changes owner"
            );
            crate::sim::arena_fixture::discover(&mut sim, victim);
            on_mission(&mut sim, harvester, MissionType::AreaGuard);
            sim.session.set_binary_frame_for_test(frame);
            super::super::mission_handlers::dispatch_foot_mission(
                &mut sim,
                harvester,
                &rules,
                &mut ObjectAiCtx::default(),
            )
            .unwrap();
            sim.substrate
                .entities
                .mission(harvester)
                .unwrap()
                .current()
                .known()
                == Some(MissionType::AreaGuard)
        };

    assert!(
        !run(100),
        "during ThreatDelay the RequireTarget scan is empty and queues Harvest"
    );
    assert!(
        run(220),
        "on the threat frame the RequireTarget scan finds the controlled enemy and keeps AreaGuard"
    );
}

#[test]
fn a_disguise_blink_invalidates_an_adaptive_guards_idle_scan() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
    sim.session.set_game_mode(ScenarioGameMode::Skirmish);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.get("Russians").unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, rules, 0, 0);
    let target = sim
        .spawn_object("MGTK", "Americans", 16, 16, 64, rules)
        .unwrap();
    let scanner = sim
        .spawn_object("HTNK", "Russians", 18, 16, 64, rules)
        .unwrap();
    sim.session.set_binary_frame_for_test(100);
    on_mission(&mut sim, scanner, MissionType::Guard);
    crate::sim::cloak_disguise::update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        target,
        rules,
    )
    .unwrap();
    batch_target_scans(&mut sim.scan_batch);
    sim.answer_team_patrol_scans(&[scanner], rules, None);
    let planned = sim
        .scan_batch
        .as_ref()
        .unwrap()
        .answer_for(scanner)
        .unwrap();
    assert!(planned.outcome.met_idle_disguise());
    let c = crate::sim::movement::ground_pose::position_world_coord(
        &sim.substrate.entities.get(scanner).unwrap().position,
    );
    let scan_coord = Some([c.x, c.y, c.z]);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .existing_disguise_for_test()
        .start_fire_blink(100, 5);
    note_disguise_blink_started(&mut sim.scan_batch);
    let taken = take_batched_scan(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        &mut sim.scan_batch,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        ScanCall::Direct,
        rules,
        scanner,
        ScanMission::Guard,
        scan_coord,
    );
    assert!(taken.is_none(), "rescan instead of reusing a stale miss");
}
