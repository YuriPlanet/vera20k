//! Rust regression tests for the batched path searches ([`super`]) and the
//! Find_Path redirects they leave to the Foot. A batched answer is checked
//! against Find_Path's own search on the same world; no native behavior is
//! claimed for it.
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::components::NavTargetRef;
use crate::sim::movement::FacingClass;
use crate::sim::movement::foot_path::find_path_goal_for_answer;
use crate::sim::movement::foot_path::find_path_target_answer;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::FrameEffects;
use crate::sim::world::batch_target_scans;
use crate::sim::world::path_grid_snapshot;
use crate::util::fixed_math::SIM_ONE;

impl Simulation {
    /// A pass's searches alone, within `bounds`.
    fn answer_searches_within(&mut self, rules: &RuleSet, bounds: RepathBounds) {
        let nothing = (0, |_: &Simulation, _: usize| None::<()>);
        self.answer_path_searches_within(rules, bounds, nothing);
    }
}

const EAST: u16 = 0x4000;
const WEST: u16 = 0xC000;
const WEST_STEP: u8 = 6;
/// A code-2 re-path at urgency 1, as a Foot whose blockage timer has not run
/// out asks it.
const CODE2: WaitingRequest = WaitingRequest::Code2Ladder { urgency: 1 };

/// A tank, a tank that cannot move, an armed tank, an infantryman and a
/// one-cell building.
fn rules() -> RuleSet {
    // This synthetic scene needs native buildable Clear ground and the
    // explicitly intended one-cell HUT foundation in the fixed ART reader.
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n1=STUCK\n2=GUNTANK\n[InfantryTypes]\n0=E1\n\
         [BuildingTypes]\n0=HUT\n\
         [TANK]\nStrength=300\nSpeed=6\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [STUCK]\nStrength=300\nSpeed=0\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [GUNTANK]\nStrength=300\nSpeed=6\nPrimary=TankGun\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [TankGun]\nDamage=10\nROF=20\nRange=4\nProjectile=InvisibleAll\nWarhead=HITWH\n\
         [InvisibleAll]\nInviso=yes\nAA=yes\nAG=yes\n\
         [HITWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [E1]\nStrength=100\nSpeed=4\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [HUT]\nStrength=100\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("[HUT]\nFoundation=1x1\n"))
        .expect("batch rules")
}

/// The flat arena with an overlay grid, which the batch needs.
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x4D3920);
    *sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    let grid = path_grid_snapshot(&sim.map.path_grid)
        .map(|grid| (*grid).clone())
        .expect("arena grid");
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, type_name: &str, cell: (u16, u16)) -> u64 {
    sim.spawn_object_at_height(type_name, "Americans", cell.0, cell.1, 0, 0, rules)
        .expect("spawns")
}

fn send(sim: &mut Simulation, rules: &RuleSet, id: u64, cell: (u16, u16)) {
    sim.assign_destination_represented(
        id,
        Some(NavTargetRef::cell(cell.0, cell.1)),
        rules,
        &mut FrameEffects::default(),
    )
    .expect("takes the destination");
}

/// A Foot rolling at full speed along `facing`.
fn rolling(sim: &mut Simulation, id: u64, facing: u16) {
    let foot = sim.substrate.entities.get_mut(id).unwrap();
    foot.foot_speed.set_speed_fraction(SIM_ONE);
    foot.body_facing = FacingClass::new(facing, 0);
}

/// A tank at (10,10) and an infantryman at (10,14), both rolling east toward
/// cells ten east, each with huts north and south of its next cell and, in
/// that cell, a friendly tank rolling west into the mover's own cell: the
/// code-2 chain from there runs back through the mover. Lifted, the mover
/// clears it and the straight route is cheapest; listed, it jams and the
/// route goes round the huts.
fn jam(rules: &RuleSet) -> (Simulation, [u64; 2]) {
    let (mut sim, _) = arena(rules);
    let mut movers = [0; 2];
    for (mover, (type_name, y)) in [("TANK", 10), ("E1", 14)].into_iter().enumerate() {
        spawn(&mut sim, rules, "HUT", (11, y - 1));
        spawn(&mut sim, rules, "HUT", (11, y + 1));
        let id = spawn(&mut sim, rules, type_name, (10, y));
        send(&mut sim, rules, id, (20, y));
        rolling(&mut sim, id, EAST);
        let blocker = spawn(&mut sim, rules, "TANK", (11, y));
        send(&mut sim, rules, blocker, (2, y));
        rolling(&mut sim, blocker, WEST);
        // A path west, replayed by the urgency-2 markers.
        sim.substrate
            .entities
            .get_mut(blocker)
            .unwrap()
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![WEST_STEP; 3]);
        movers[mover] = id;
    }
    (sim, movers)
}

/// When Find_Nearby_Passable_Cell finds no cell near a code-7 target,
/// Find_Path heads for the zero cell it returns (0x004D3DD8..0x004D3E03 has
/// no invalid-cell test). With no cell allocated there, as on retail maps,
/// that is the shared Dummy, which GetCell stamps (0x004D3DF1) before the
/// destination setter reads it. The search cannot reach it, and the frame
/// goes on (#4269).
#[test]
fn a_code7_redirect_without_a_nearby_cell_heads_for_the_zero_cell() {
    use crate::sim::movement::fresh_oracle_seam;
    let rules = rules();
    let (mut sim, [tank, _]) = jam(&rules);
    spawn(&mut sim, &rules, "HUT", (20, 10));
    let allocated: Vec<_> = (0..32)
        .flat_map(|y| (0..32).map(move |x| (x, y)))
        .filter(|&cell| cell != (0, 0))
        .collect();
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    terrain.test_set_native_allocated_cells(&allocated);
    let request =
        code2_ladder_request(sim.playfield_bounds(), &sim.substrate.entities, tank, 1).unwrap();
    let answer = find_path_target_answer(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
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
        sim.map.zone_grid.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        tank,
        request.destination,
        &rules,
    )
    .unwrap();
    assert_eq!(answer, Some(7), "the hut on the destination answers code 7");
    let cell = |coord: DriveCoord| (coord.x / 256, coord.y / 256);
    fresh_oracle_seam::install_nearby_only(vec![None, None]);
    // An earlier miss left the Dummy at another cell.
    let dummy = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .shared_cell_dummy();
    dummy.stamp_coord(5, 6);
    let goal = find_path_goal_for_answer(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        tank,
        request.destination,
        7,
        &rules,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    let moving_to = sim
        .substrate
        .entities
        .get(tank)
        .unwrap()
        .locomotor
        .as_ref()
        .and_then(|loco| loco.selected_drive_runtime())
        .and_then(|runtime| runtime.retained())
        .and_then(|drive| drive.destination());
    let found = sim.foot_find_path(&request, &rules, None, &mut FrameEffects::default());
    let (_, unused) = fresh_oracle_seam::finish();
    assert_eq!(goal.map(cell), Ok((0, 0)));
    assert_eq!(
        moving_to.map(cell),
        Some((0, 0)),
        "Move_To reads the stamped Dummy"
    );
    assert_eq!(found, Ok(crate::sim::movement::FindPathResult::Failed));
    assert_eq!(unused, 0, "each Find_Path asked for one nearby cell");
}

/// Whole frames do not depend on the thread count, nor on the thread that
/// runs them taking searches itself: tanks and infantrymen crossing each
/// other's rows re-path through the batch, with the pass's target scans
/// answered beside the searches, and every frame's state hash is the same on
/// one worker thread, on four, and off the pool, where the calling thread
/// takes items beside the workers.
#[test]
fn whole_frames_do_not_depend_on_the_thread_count() {
    let rules = rules();
    let frames = || {
        let (mut sim, grid) = arena(&rules);
        for i in 0..12u16 {
            let tank = spawn(&mut sim, &rules, "TANK", (2 + 2 * i, 4));
            send(&mut sim, &rules, tank, (29 - 2 * i, 4));
            let infantry = spawn(&mut sim, &rules, "E1", (4, 3 + 2 * i));
            send(&mut sim, &rules, infantry, (4, 29 - 2 * i));
        }
        batch_path_searches(&mut sim.path_batch);
        batch_target_scans(&mut sim.scan_batch);
        let hashes: Vec<u64> = (0..150)
            .map(|_| {
                sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
                sim.state_hash()
            })
            .collect();
        (hashes, sim.path_batch.as_ref().unwrap().used)
    };
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("a worker pool");
        pool.install(&frames)
    };
    let (one, used) = run(1);
    assert!(
        used.iter().all(|&kind| kind > 0),
        "the crossing movers route and re-path through the batch: {used:?}"
    );
    assert_eq!(run(4), (one.clone(), used));
    assert_eq!(frames(), (one, used), "off the pool");
}

/// A saved game keeps the batching and the Foots waiting for the next
/// frame's batch; this frame's answers are not saved.
#[test]
fn registrations_survive_a_save_and_answers_do_not() {
    let rules = rules();
    let (mut sim, [tank, infantry]) = jam(&rules);
    batch_path_searches(&mut sim.path_batch);
    assert!(crate::sim::world::Simulation::defer_path_search(
        &mut sim.path_batch,
        &sim.map.resolved_terrain,
        &sim.map.overlay_grid,
        &sim.substrate.entities,
        tank,
        CODE2
    ));
    sim.answer_batched_work(&rules, None);
    assert!(crate::sim::world::Simulation::defer_path_search(
        &mut sim.path_batch,
        &sim.map.resolved_terrain,
        &sim.map.overlay_grid,
        &sim.substrate.entities,
        infantry,
        WaitingRequest::NoQueue
    ));
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "path_batch", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("the save loads")
        .sim;
    let batch = restored.path_batch.as_ref().expect("still batching");
    assert_eq!(batch.pending, [(infantry, WaitingRequest::NoQueue)]);
    assert!(batch.ready.is_empty());
    let serial = crate::sim::snapshot::GameSnapshot::save(&arena(&rules).0, 0, 0, "serial", 0);
    let serial = crate::sim::snapshot::GameSnapshot::load(&serial).expect("the save loads");
    assert!(
        serial.sim.path_batch.is_none(),
        "a serial game stays serial"
    );
}

const NORTH_EAST_STEP: u8 = 1;
const SOUTH_EAST_STEP: u8 = 3;

/// The cell a coordinate lies in.
fn cell_of(coord: DriveCoord) -> (i32, i32) {
    (coord.x / 256, coord.y / 256)
}

/// Walk's Process for `id`, as the object pass runs it.
fn process_walk(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    sim.process_active_locomotor(
        id,
        rules,
        &mut crate::sim::world::ObjectAiCtx {
            effects: FrameEffects::default(),
            overlay_registry: Some(rules.overlay_registry()),
        },
    )
    .expect("Process runs");
}

/// Drive's outer `Process_Movement` for `id`.
fn process_drive(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    sim.run_track_process_movement(
        id,
        super::super::track_process::TrackFamily::Drive,
        super::super::track_fresh::ProcessMovementArgs::OUTER,
        rules,
        &mut FrameEffects::default(),
    )
    .expect("Process_Movement runs");
}

/// The cell the Drive Foot's current track heads for, if it is on one.
fn drive_head_cell(sim: &Simulation, id: u64) -> Option<(i32, i32)> {
    sim.substrate
        .entities
        .get(id)?
        .locomotor
        .as_ref()?
        .track_head(super::super::track_process::TrackFamily::Drive)
        .map(cell_of)
}

/// Sends `tank`, which stands at (10,10) facing east, to `destination` with
/// batching on, lets its first route's request wait, and, when `saved` names
/// a recursion, waits it as that recursion instead, as a save of a build
/// whose recursions waited holds one. The batch then answers it.
fn answered_first_route(
    sim: &mut Simulation,
    rules: &RuleSet,
    tank: u64,
    destination: (u16, u16),
    saved: Option<WaitingRequest>,
) {
    send(sim, rules, tank, destination);
    rolling(sim, tank, EAST);
    batch_path_searches(&mut sim.path_batch);
    process_drive(sim, rules, tank);
    let pending = &mut sim.path_batch.as_mut().unwrap().pending;
    assert_eq!(*pending, [(tank, WaitingRequest::NoQueue)]);
    if let Some(request) = saved {
        pending[0].1 = request;
    }
    sim.answer_batched_work(rules, None);
}

/// An unarmed tank at (10,10) sent to (12,10), whose first route the batch
/// answers straight east before an enemy that cannot move takes (11,10), so
/// the enemy refuses the answered route's first step (code 7, Unit
/// 0x0073FB71..0x0073FB90 refuses only an unarmed Unit).
fn refused_first_step(rules: &RuleSet, saved: Option<WaitingRequest>) -> (Simulation, u64) {
    let (mut sim, _) = arena(rules);
    let tank = spawn(&mut sim, rules, "TANK", (10, 10));
    answered_first_route(&mut sim, rules, tank, (12, 10), saved);
    sim.spawn_object_at_height("STUCK", "Russians", 11, 10, 0, 0, rules)
        .expect("spawns");
    (sim, tank)
}

/// A HUT at (11,11) and an enemy that cannot move at (12,11) leave an armed
/// tank at (10,10) sent to (12,11) one two-step route, east and then
/// south-east into the enemy, which refuses the turn with code 5
/// (0x0073FB71..0x0073FB90 refuses only an unarmed Unit). The batch has
/// answered that route.
fn refused_turn(rules: &RuleSet, saved: Option<WaitingRequest>) -> (Simulation, u64) {
    let (mut sim, _) = arena(rules);
    spawn(&mut sim, rules, "HUT", (11, 11));
    sim.spawn_object_at_height("STUCK", "Russians", 12, 11, 0, 0, rules)
        .expect("spawns");
    let tank = spawn(&mut sim, rules, "GUNTANK", (10, 10));
    answered_first_route(&mut sim, rules, tank, (12, 11), saved);
    (sim, tank)
}

/// A Drive retry recursion searches in its own call, as native's does, so a
/// tank whose first step is refused finds its way round in the same frame:
/// the refusal retries (0x4B3BF6..0x4B3C21, then the 0x4B4541 tail, which
/// expires the timer), the retry's Process_Movement(0, 0) makes the no-queue
/// request (0x4B4552), whose search sees the enemy, and the tank turns toward
/// the new route's first step (0x4B3408..0x4B3458). Its next Process starts
/// along that route.
#[test]
fn a_drive_retry_recursion_searches_in_its_own_call() {
    let rules = rules();
    let (mut sim, tank) = refused_first_step(&rules, None);
    let steps = search_steps();
    process_drive(&mut sim, &rules, tank);

    let batch = sim.path_batch.as_ref().unwrap();
    assert!(batch.pending.is_empty(), "the recursion does not wait");
    assert_eq!(batch.used, [1, 0], "only the first request took an answer");
    assert!(
        search_steps() > steps,
        "the recursion searches in its own call"
    );
    let frame = sim.session.binary_frame();
    let foot = sim.substrate.entities.get(tank).unwrap();
    let route = foot.navigation.path_replay().remaining_directions();
    assert!(
        matches!(
            route,
            [NORTH_EAST_STEP, SOUTH_EAST_STEP] | [SOUTH_EAST_STEP, NORTH_EAST_STEP]
        ),
        "the new route goes round the enemy: {route:?}"
    );
    assert_eq!(
        foot.body_facing_current(frame),
        u16::from(route[0]) << 13,
        "the tank turns toward the new route's first step"
    );
    process_drive(&mut sim, &rules, tank);
    assert_eq!(
        drive_head_cell(&sim, tank),
        Some((12, 10)),
        "the next Process starts along the new route"
    );
}

/// Drive's second-stage code-4/5 re-entry, Process_Movement(1, 1) once it
/// cleared the path (0x4B41B3..0x4B41F7), searches in its own call, as
/// native's does, and the new route's first track runs straight
/// (0x4B3F7D..0x4B3F93) instead of turning into the same refusal.
#[test]
fn a_drive_reentry_runs_the_new_route_straight_in_its_own_call() {
    let rules = rules();
    let (mut sim, tank) = refused_turn(&rules, None);
    let steps = search_steps();
    process_drive(&mut sim, &rules, tank);

    let batch = sim.path_batch.as_ref().unwrap();
    assert!(batch.pending.is_empty(), "the re-entry does not wait");
    assert_eq!(batch.used, [1, 0], "only the first request took an answer");
    assert!(
        search_steps() > steps,
        "the re-entry searches in its own call"
    );
    let foot = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(
        foot.navigation.path_replay().remaining_directions(),
        [SOUTH_EAST_STEP],
        "the straight track takes one word"
    );
    assert_eq!(drive_head_cell(&sim, tank), Some((11, 10)));
}

/// Walk's admission retry, Process(0) (0x75B716, 0x75BABB, 0x75BC04),
/// searches in its own call, as native's does, so an unarmed infantryman
/// whose answered route runs into an enemy that cannot move finds his way
/// round in the same frame.
#[test]
fn a_walk_retry_recursion_searches_in_its_own_call() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let infantry = spawn(&mut sim, &rules, "E1", (10, 14));
    send(&mut sim, &rules, infantry, (12, 14));
    batch_path_searches(&mut sim.path_batch);
    process_walk(&mut sim, &rules, infantry);
    assert_eq!(
        sim.path_batch.as_ref().unwrap().pending,
        [(infantry, WaitingRequest::NoQueue)]
    );
    sim.answer_batched_work(&rules, None);
    sim.spawn_object_at_height("STUCK", "Russians", 11, 14, 0, 0, &rules)
        .expect("spawns");
    let steps = search_steps();
    process_walk(&mut sim, &rules, infantry);

    let batch = sim.path_batch.as_ref().unwrap();
    assert!(
        batch.pending.is_empty(),
        "the recursion does not wait: {:?}",
        batch.pending
    );
    assert_eq!(batch.used, [1, 0], "only the first request took an answer");
    assert!(
        search_steps() > steps,
        "the recursion searches in its own call"
    );
    let foot = sim.substrate.entities.get(infantry).unwrap();
    let route = foot.navigation.path_replay().directions();
    assert!(
        matches!(
            route,
            [NORTH_EAST_STEP, SOUTH_EAST_STEP] | [SOUTH_EAST_STEP, NORTH_EAST_STEP]
        ),
        "the new route goes round the enemy: {route:?}"
    );
}

/// A retry recursion waiting in a save of a build whose recursions waited
/// resumes with the retry spent when its request takes the answer: the enemy
/// refuses the answered route's first step, and with the retry spent the
/// tank stops (0x4B3C26..0x4B3C62) instead of retrying again.
#[test]
fn a_saved_retry_recursion_resumes_with_the_retry_spent() {
    let rules = rules();
    let (mut sim, tank) = refused_first_step(&rules, Some(WaitingRequest::RetryRecursion));
    let steps = search_steps();
    process_drive(&mut sim, &rules, tank);

    assert_eq!(
        search_steps(),
        steps,
        "the resumed request searches no more"
    );
    let foot = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(foot.navigation.nav_com(), None, "the refused step stops it");
    assert!(
        sim.path_batch.as_ref().unwrap().pending.is_empty(),
        "no retry waits"
    );
}

/// A code-4/5 re-entry waiting in a save of a build whose recursions waited
/// resumes with argument 3 set when its request takes the answer, so the new
/// route's first track runs straight. Without the resume, the answered
/// route's turn would be refused again and the re-entry would search.
#[test]
fn a_saved_reentry_runs_the_new_route_straight() {
    let rules = rules();
    let reentry = WaitingRequest::StraightReentry { allow_retry: true };
    let (mut sim, tank) = refused_turn(&rules, Some(reentry));
    let steps = search_steps();
    process_drive(&mut sim, &rules, tank);

    assert_eq!(
        search_steps(),
        steps,
        "the resumed request searches no more"
    );
    let foot = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(
        foot.navigation.path_replay().remaining_directions(),
        [SOUTH_EAST_STEP],
        "the straight track takes one word"
    );
    assert!(sim.path_batch.as_ref().unwrap().pending.is_empty());
}

/// Over the cap a pass takes the registrations from the next turn on,
/// wrapping round to the lowest ids, and moves the turn to the first one it
/// leaves out; under it a pass takes them all and keeps the turn.
#[test]
fn a_capped_pass_takes_its_turn_round_the_ids() {
    let pending = |ids: &[u64]| -> Vec<(u64, WaitingRequest)> {
        ids.iter()
            .map(|&id| (id, WaitingRequest::NoQueue))
            .collect()
    };
    let ids = |turn: (Vec<(u64, WaitingRequest)>, Vec<(u64, WaitingRequest)>)| {
        let ids = |turn: Vec<(u64, WaitingRequest)>| -> Vec<u64> {
            turn.into_iter().map(|(id, _)| id).collect()
        };
        (ids(turn.0), ids(turn.1))
    };
    let mut next = 5;
    let turn = take_turn(pending(&[2, 4, 6]), &mut next, 3);
    assert_eq!(ids(turn), (vec![6, 2, 4], vec![]));
    assert_eq!(next, 5, "a pass under the cap keeps the turn");
    let five = [2, 4, 6, 8, 10];
    let turn = take_turn(pending(&five), &mut next, 3);
    assert_eq!(ids(turn), (vec![6, 8, 10], vec![2, 4]));
    assert_eq!(next, 2);
    let turn = take_turn(pending(&five), &mut next, 3);
    assert_eq!(ids(turn), (vec![2, 4, 6], vec![8, 10]));
    assert_eq!(next, 8);
    let turn = take_turn(pending(&five), &mut next, 3);
    assert_eq!(ids(turn), (vec![8, 10, 2], vec![4, 6]));
    assert_eq!(next, 4);
}

/// An urgency-2 code-2 re-path, as a Foot past its blockage timer asks it.
const URGENT: WaitingRequest = WaitingRequest::Code2Ladder { urgency: 2 };

/// Eight infantrymen with routes across the arena, each answered alone.
fn eight_ladders(rules: &RuleSet) -> (Simulation, Vec<u64>) {
    let (mut sim, _) = arena(rules);
    let ladders = (0..8u16)
        .map(|i| {
            let infantry = spawn(&mut sim, rules, "E1", (1, 3 + 3 * i));
            send(&mut sim, rules, infantry, (30, 24 - 3 * i));
            infantry
        })
        .collect();
    batch_path_searches(&mut sim.path_batch);
    (sim, ladders)
}

/// Registers `request` for each of `ids`.
fn register_as(sim: &mut Simulation, ids: &[u64], request: WaitingRequest) {
    for &id in ids {
        assert!(crate::sim::world::Simulation::defer_path_search(
            &mut sim.path_batch,
            &sim.map.resolved_terrain,
            &sim.map.overlay_grid,
            &sim.substrate.entities,
            id,
            request
        ));
    }
}

/// Re-path turns of `budget` expansions each, with no limit for one re-path.
fn within(budget: u64) -> RepathBounds {
    RepathBounds {
        limit: u64::MAX,
        limit_from: 1,
        pass: [budget; 2],
    }
}

/// A pass answers its code-2 re-paths at each urgency in their turn's order
/// while the ones before stay under the turn's budget of expansions; the
/// rest register again at their urgency, and the next pass starts the turn
/// at the first of them. Which ones it answers does not depend on the
/// threads (one worker takes the re-paths past the budget only after it is
/// spent, and skips them).
#[test]
fn a_pass_answers_each_urgencys_repaths_within_its_budget() {
    for (repath, other) in [(URGENT, CODE2), (CODE2, URGENT)] {
        answers_repaths_within_the_budget(repath, other);
    }
}

/// [`a_pass_answers_each_urgencys_repaths_within_its_budget`] for code-2
/// re-paths `repath`, whose Foots ask `other` when they register again.
fn answers_repaths_within_the_budget(repath: WaitingRequest, other: WaitingRequest) {
    let WaitingRequest::Code2Ladder { urgency } = repath else {
        unreachable!("a code-2 re-path");
    };
    let rules = rules();
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("a worker pool");
        pool.install(|| {
            let (mut sim, ladders) = eight_ladders(&rules);
            // Without a budget every re-path is answered; alone, each makes
            // the expansions it makes in the batch.
            register_as(&mut sim, &ladders, repath);
            sim.answer_searches_within(&rules, within(u64::MAX));
            assert_eq!(sim.path_batch.as_ref().unwrap().answered, ladders);
            let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
            let counts = sim.movement_pass_cache.current_blocker_plane();
            let dummy = sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .shared_cell_dummy();
            let alone: Vec<(Option<BatchedSearch>, u64)> = ladders
                .iter()
                .map(|&id| {
                    let before = search_steps();
                    let answer = dummy.detached(|| {
                        batched_search(
                            sim.playfield_bounds(),
                            sim.playfield_size_height(),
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
                            sim.map.zone_grid.as_ref(),
                            sim.map.path_grid.as_deref(),
                            sim.map.resolved_terrain.as_ref(),
                            sim.map.overlay_grid.as_ref(),
                            &sim.ares_firestorm,
                            id,
                            repath,
                            &rules,
                            &grid,
                            counts,
                            None,
                            None,
                        )
                    });
                    (answer, search_steps() - before)
                })
                .collect();
            assert!(
                alone
                    .iter()
                    .all(|(answer, steps)| answer.is_some() && *steps > 0),
                "every re-path searches"
            );

            // The first two stay under the budget and the third reaches it.
            finish_batched_path_searches(&mut sim.path_batch);
            register_as(&mut sim, &ladders, repath);
            let budget = alone[0].1 + alone[1].1 + 1;
            sim.answer_searches_within(&rules, within(budget));
            let batch = sim.path_batch.as_ref().unwrap();
            assert_eq!(batch.answered, ladders[..3]);
            for (id, (answer, _)) in ladders.iter().zip(&alone).take(3) {
                assert_eq!(batch.ready[id].answer, *answer, "{id}'s answer");
            }
            for &id in &ladders[3..] {
                assert!(
                    crate::sim::world::Simulation::defer_path_search(
                        &mut sim.path_batch,
                        &sim.map.resolved_terrain,
                        &sim.map.overlay_grid,
                        &sim.substrate.entities,
                        id,
                        other
                    ),
                    "{id} registers again"
                );
                let pending = &sim.path_batch.as_ref().unwrap().pending;
                assert_eq!(pending.last(), Some(&(id, repath)), "{id} keeps {urgency}");
            }

            // The next pass starts the turn at the first one left out, ahead
            // of a lower id that registers anew, and answers it whatever its
            // budget.
            finish_batched_path_searches(&mut sim.path_batch);
            register_as(&mut sim, &ladders[..1], repath);
            sim.answer_searches_within(&rules, within(1));
            let batch = sim.path_batch.as_ref().unwrap();
            assert_eq!(batch.answered, [ladders[3]]);
            let waiting: Vec<_> = batch
                .left_out_code2
                .iter()
                .map(|(&id, &u)| (id, u))
                .collect();
            let mut expected: Vec<_> = ladders[4..].iter().map(|&id| (id, urgency)).collect();
            expected.insert(0, (ladders[0], urgency));
            assert_eq!(waiting, expected);
            (
                ladders,
                alone
                    .into_iter()
                    .map(|(_, steps)| steps)
                    .collect::<Vec<_>>(),
            )
        })
    };
    assert_eq!(run(1), run(4), "urgency {urgency}");
}

/// However the registrations change between passes, a Foot registered at
/// every pass is taken within one sweep of the ids, from any turn.
#[test]
fn a_foot_registered_every_pass_gets_its_turn_within_one_sweep() {
    let (limit, top, foot) = (3usize, 30u64, 17u64);
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut draw = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for start in 0..top + 2 {
        let mut next = start;
        let mut passes = 0;
        loop {
            passes += 1;
            let mut ids: Vec<u64> = (1..=top).filter(|_| draw() % 3 == 0).collect();
            if !ids.contains(&foot) {
                ids.push(foot);
                ids.sort_unstable();
            }
            let pending = ids.into_iter().map(|id| (id, WaitingRequest::NoQueue));
            if take_turn(pending.collect(), &mut next, limit)
                .0
                .iter()
                .any(|&(id, _)| id == foot)
            {
                break;
            }
            assert!(
                passes <= top.div_ceil(limit as u64) as usize,
                "from turn {start}: still waiting after {passes} passes"
            );
        }
    }
}
