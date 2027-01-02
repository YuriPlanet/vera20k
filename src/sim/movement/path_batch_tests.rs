//! Rust regression tests for the batched path searches ([`super`]) and the
//! Find_Path redirects they search toward or leave to the Foot. A batched
//! answer is checked against Find_Path's own search on the same world; no
//! native behavior is claimed for it.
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
use crate::util::fixed_math::{SIM_ONE, SimFixed};

impl Simulation {
    fn search_inputs<'a>(
        &'a self,
        rules: &'a RuleSet,
        facts: Option<&'a EntryFacts>,
    ) -> SearchInputs<'a> {
        SearchInputs::new(
            self.entry_reads(rules).prepared(facts),
            &self.map,
            &self.movement_pass_cache,
            &self.approach_threat_memos,
            self.playfield_size_height(),
        )
    }

    fn search_only(&self, work: &PathTurn, rules: &RuleSet) -> PathAnswers {
        let rng =
            crate::sim::world::rng_state(&self.scenario_rng, &self.main_rng, &self.mapgen_rng);
        let answers = self
            .search_inputs(rules, entry_facts(&self.path_batch))
            .run_path_turn(
                self.path_batch.as_ref(),
                work,
                &mut [],
                |_: &mut ()| unreachable!(),
            );
        assert_eq!(
            rng,
            crate::sim::world::rng_state(&self.scenario_rng, &self.main_rng, &self.mapgen_rng)
        );
        answers
    }

    /// Exercise the batch's correction decisions and the real destination
    /// setter without running an unrelated movement tick.
    fn apply_formation_requests(&mut self, rules: &RuleSet) {
        let moves = self.path_batch.as_mut().unwrap().formation_moves(
            &self.substrate.entities,
            &self.substrate.occupancy,
            self.map.path_grid.as_deref(),
            &*self.team_script_vm,
            self.session.binary_frame(),
            rules,
        );
        for (id, target) in moves {
            assert!(self.set_unit_destination(
                id,
                target,
                rules,
                false,
                &mut FrameEffects::default()
            ));
        }
    }

    /// A pass's searches alone, within `bounds`.
    fn answer_searches_within(&mut self, rules: &RuleSet, limits: [usize; LANES]) {
        if let Some(work) = self.prepare_path_turn(rules, limits) {
            let answers = self.search_only(&work, rules);
            self.commit_path_turn(rules, work, answers);
        }
    }
}

const EAST: u16 = 0x4000;
const WEST: u16 = 0xC000;
const WEST_STEP: u8 = 6;
/// A code-2 re-path at urgency 1, as a Foot whose blockage timer has not run
/// out asks it.
const CODE2: WaitingRequest = WaitingRequest::Code2Ladder { urgency: 1 };

/// A tank, a tank that cannot move, an armed tank, a tank with two turrets,
/// an infantryman, an engineer and a one-cell building.
fn rules() -> RuleSet {
    rules_with_general("")
}

fn rules_with_general(general: &str) -> RuleSet {
    // This synthetic scene needs native buildable Clear ground and the
    // explicitly intended one-cell HUT foundation in the fixed ART reader.
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n1=STUCK\n2=GUNTANK\n3=IFV\n\
         [InfantryTypes]\n0=E1\n1=ENGR\n\
         [BuildingTypes]\n0=HUT\n\
         [TANK]\nStrength=300\nSpeed=6\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [STUCK]\nStrength=300\nSpeed=0\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [GUNTANK]\nStrength=300\nSpeed=6\nPrimary=TankGun\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [IFV]\nStrength=200\nSpeed=6\nTurretCount=2\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [TankGun]\nDamage=10\nROF=20\nRange=4\nProjectile=InvisibleAll\nWarhead=HITWH\n\
         [InvisibleAll]\nInviso=yes\nAA=yes\nAG=yes\n\
         [HITWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [E1]\nStrength=100\nSpeed=4\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [ENGR]\nStrength=75\nSpeed=4\nEngineer=yes\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [HUT]\nStrength=100\n",
    );
    if !general.is_empty() {
        ini.merge(&IniFile::from_str(general));
    }
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("[HUT]\nFoundation=1x1\n"))
        .expect("batch rules")
}

/// The flat arena with an overlay grid, which the batch needs.
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x4D3920);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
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
    let (foot, body_facing) = sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
    foot.foot_speed.set_speed_fraction(SIM_ONE);
    *body_facing = FacingClass::new(facing, 0);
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
        &sim.entry_reads(&rules),
        sim.playfield_size_height(),
        sim.map.zone_grid.as_ref(),
        tank,
        request.destination,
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
        &*sim.team_script_vm,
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

/// A tank at (10,10) sent to (20,10), where a HUT then stands, so Find_Path
/// answers code 7 there and redirects, with `set` applied; registered and
/// answered by the pass when `batched`. Returns the sim and the tank.
fn redirected(
    rules: &RuleSet,
    batched: bool,
    set: impl FnOnce(&mut crate::sim::entity_store::EntityStore, u64),
) -> (Simulation, u64) {
    let (mut sim, _) = arena(rules);
    let tank = spawn(&mut sim, rules, "TANK", (10, 10));
    send(&mut sim, rules, tank, (20, 10));
    spawn(&mut sim, rules, "HUT", (20, 10));
    set(&mut sim.substrate.entities, tank);
    if batched {
        batch_path_searches(&mut sim.path_batch);
        register_as(&mut sim, &[tank], WaitingRequest::NoQueue);
        sim.answer_searches_within(rules, ROUTES_PER_TURN);
    }
    (sim, tank)
}

/// The answer the pass left `foot`, if any.
fn has_answer(sim: &Simulation, foot: u64) -> bool {
    sim.path_batch.as_ref().unwrap().ready[&foot]
        .answer
        .is_some()
}

/// A request whose Find_Path redirects is searched toward the redirect's
/// cell (0x004D3A92..0x004D3E0A). The Foot's own Find_Path redirects as it
/// would, takes the answer, and leaves the route and NavCom its own search
/// leaves without the batch.
#[test]
fn a_redirected_request_takes_the_answer_its_own_search_finds() {
    let rules = rules();
    let run = |batched: bool| {
        let (mut sim, tank) = redirected(&rules, batched, |_, _| {});
        if batched {
            assert!(has_answer(&sim, tank), "the pass answers the request");
        }
        let request = no_queue_request(sim.playfield_bounds(), &sim.substrate.entities, tank)
            .expect("the tank has its destination");
        let found = sim.foot_find_path(&request, &rules, None, &mut FrameEffects::default());
        if batched {
            assert_eq!(
                sim.path_batch.as_ref().unwrap().used,
                [1, 0],
                "Find_Path takes the answer"
            );
        }
        let foot = sim.substrate.entities.get(tank).unwrap();
        let route = foot
            .navigation
            .path_replay()
            .remaining_directions()
            .to_vec();
        (found, foot.navigation.nav_com(), route)
    };
    let (found, nav_com, route) = run(true);
    assert_eq!(found, Ok(crate::sim::movement::FindPathResult::Route));
    assert!(
        nav_com.is_some_and(|nav_com| nav_com != NavTargetRef::cell(20, 10)),
        "the redirect retargets NavCom: {nav_com:?}"
    );
    assert!(!route.is_empty(), "a route");
    assert_eq!((found, nav_com, route), run(false));
}

/// A Unit that enters compares each blocker with its NavCom (Unit
/// `0x0073F5EF`), which the redirect retargets before the search, so the
/// pass leaves its redirected request to its own Find_Path; a Unit on Guard
/// does not read NavCom and gets its answer.
#[test]
fn a_redirect_leaves_a_nav_com_readers_request_to_its_find_path() {
    let rules = rules();
    for (mission, enters) in [(MissionType::Enter, true), (MissionType::Guard, false)] {
        let (sim, tank) = redirected(&rules, true, |entities, tank| {
            entities
                .mission_mut_for_test(tank)
                .unwrap()
                .set_current_for_test(MissionId::from_known(mission), 0);
        });
        assert_eq!(has_answer(&sim, tank), !enters, "{mission:?}");
    }
}

/// A code-7 redirect whose Find_Nearby_Passable_Cell finds nothing heads for
/// the zero cell, the shared Dummy on retail maps, which the redirect
/// stamps; the pass leaves that request to the Foot's own Find_Path. The
/// supplied answer is read on the pass's only worker.
#[test]
fn a_redirect_to_the_zero_cell_is_left_to_the_foot() {
    use crate::sim::movement::fresh_oracle_seam;
    let rules = rules();
    crate::sim::parallel::on_single_worker_for_test(|| {
        fresh_oracle_seam::install_nearby_only(vec![None]);
        let (sim, tank) = redirected(&rules, true, |_, _| {});
        let (_, unused) = fresh_oracle_seam::finish();
        assert_eq!(unused, 0, "the pass asked for a nearby cell");
        assert!(!has_answer(&sim, tank));
    });
}

/// A redirect is one turn. Its expansion count still includes finding
/// the new destination at either urgency.
#[test]
fn a_redirected_repath_counts_its_redirects_expansions() {
    let rules = rules();
    let setup = || {
        let (mut sim, tank) = redirected(&rules, false, |_, _| {});
        let plain = spawn(&mut sim, &rules, "TANK", (10, 14));
        send(&mut sim, &rules, plain, (20, 14));
        batch_path_searches(&mut sim.path_batch);
        (sim, tank, plain)
    };
    for repath in [CODE2, URGENT] {
        let (mut sim, tank, _) = setup();
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        sim.movement_pass_cache.blocker_plane(
            &mut sim.substrate.entities,
            None,
            &grid,
            sim.map.resolved_terrain.as_ref(),
            &sim.terrain_objects,
            sim.map.overlay_grid.as_ref(),
            &sim.interner,
            &rules,
        );
        let dummy = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .shared_cell_dummy();
        let before = search_steps();
        let answer = dummy.detached(|| {
            batched_search(
                &sim.search_inputs(&rules, None),
                tank,
                repath,
                GroupRoute::default(),
                None,
            )
        });
        let all = search_steps() - before;
        let answer = answer.expect("the redirect's search finds a route");
        assert_ne!(
            answer.key.goal,
            (20, 10),
            "the search heads for the redirect"
        );
        assert!(all > 0, "the redirect's search expands");
        for limit in 1..=2 {
            let (mut sim, tank, plain) = setup();
            register_as(&mut sim, &[tank, plain], repath);
            sim.answer_searches_within(&rules, [limit, limit, 0]);
            let batch = sim.path_batch.as_ref().unwrap();
            assert_eq!(batch.answered, [tank, plain][..limit], "{repath:?}");
            assert_eq!(batch.ready[&tank].answer.as_ref(), Some(&answer));
            let steps = batch.stats.stats().steps;
            if limit == 1 {
                assert_eq!(steps, all);
            } else {
                assert!(steps > all);
            }
        }
    }
}

/// Whole frames do not depend on the thread count, nor on the thread that
/// runs them taking searches itself: tanks and infantrymen crossing each
/// other's rows re-path through the batch, with the pass's target scans
/// answered beside the searches, and every frame's state hash is the same on
/// one worker thread, on four, and off the pool, where the calling thread
/// takes items beside the workers.
#[test]
fn whole_frames_do_not_depend_on_the_thread_count() {
    check_crossing_frames(rules());
}

#[test]
fn original_crossing_frames_do_not_depend_on_the_thread_count() {
    check_crossing_frames(rules_with_general("[General]\nAStarCorridor=no\n"));
}

fn check_crossing_frames(rules: RuleSet) {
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

#[test]
fn opposing_vehicle_groups_take_separate_gaps_in_one_batch() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    for y in 1..31 {
        if !matches!(y, 11 | 12 | 19 | 20) {
            spawn(&mut sim, &rules, "HUT", (16, y));
        }
    }
    let mut group = Vec::new();
    for (x, goal) in [(6, 24), (26, 8)] {
        for y in 14..18 {
            let id = spawn(&mut sim, &rules, "TANK", (x, y));
            send(&mut sim, &rules, id, (goal, y));
            group.push((id, x, y));
        }
    }
    batch_path_searches(&mut sim.path_batch);
    let ids = group.iter().map(|&(id, _, _)| id).collect::<Vec<_>>();
    register_as(&mut sim, &ids, WaitingRequest::NoQueue);
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    for (id, x, y) in group {
        let steps = sim.path_batch.as_ref().unwrap().ready[&id]
            .answer
            .as_ref()
            .unwrap()
            .found
            .as_ref()
            .unwrap();
        let mut cell = (i32::from(x), i32::from(y));
        for &step in steps {
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[step as usize];
            cell = (cell.0 + dx, cell.1 + dy);
            if cell.0 == 16 {
                break;
            }
        }
        let gap = if x < 16 { 11..=12 } else { 19..=20 };
        assert!(
            cell.0 == 16 && gap.contains(&cell.1),
            "from ({x},{y}) via {cell:?}"
        );
    }
}

/// What drives west beside the tank that retries in
/// [`queues_at_the_opening`].
enum Beside {
    Nothing,
    /// A tank of `house`, ordered to a cell.
    Tank {
        house: &'static str,
        allied: bool,
    },
    /// The player's own tank, ordered to a parked tank.
    TankSentToAnObject,
}

/// Three of the player's tanks head east through the nearest opening in a
/// wall: one in the opening and two behind it. Whether an urgent retry by
/// the tank straight behind the opening queues there.
fn queues_at_the_opening(beside: Beside) -> bool {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    if matches!(beside, Beside::Tank { allied: true, .. }) {
        let mut graph = sim.house_alliances().as_map().clone();
        for (house, ally) in [("AMERICANS", "RUSSIANS"), ("RUSSIANS", "AMERICANS")] {
            graph
                .entry(house.to_string())
                .or_default()
                .insert(ally.to_string());
        }
        sim.install_house_alliances(
            crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(graph),
            &rules,
        );
    }
    for y in 0..32 {
        if !matches!(y, 3 | 18) {
            spawn(&mut sim, &rules, "HUT", (4, y));
        }
    }
    let [_, _, driver] = [
        ((4, 18), (25, 19)),
        ((3, 17), (25, 17)),
        ((3, 18), (25, 18)),
    ]
    .map(|(cell, goal)| {
        let id = spawn(&mut sim, &rules, "TANK", cell);
        send(&mut sim, &rules, id, goal);
        rolling(&mut sim, id, EAST);
        id
    });
    match beside {
        Beside::Nothing => {}
        Beside::Tank { house, .. } => {
            let id = sim
                .spawn_object_at_height("TANK", house, 3, 19, 0, 0, &rules)
                .expect("spawns");
            send(&mut sim, &rules, id, (0, 19));
            rolling(&mut sim, id, WEST);
        }
        Beside::TankSentToAnObject => {
            let parked = spawn(&mut sim, &rules, "TANK", (0, 19));
            let id = spawn(&mut sim, &rules, "TANK", (3, 19));
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::object(parked)));
            rolling(&mut sim, id, WEST);
        }
    }
    batch_path_searches(&mut sim.path_batch);
    register_as(&mut sim, &[driver], URGENT);
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    let steps = sim.path_batch.as_ref().unwrap().ready[&driver]
        .answer
        .as_ref()
        .unwrap()
        .found
        .as_ref()
        .unwrap();
    let mut cell = (3, 18);
    steps.iter().any(|&step| {
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[step as usize];
        cell = (cell.0 + dx, cell.1 + dy);
        cell == (4, 18)
    })
}

/// A driver queues behind its own moving column unless friendly traffic
/// right beside it drives the other way. An allied player's vehicle and
/// one ordered to an object are friendly traffic too; another player's
/// vehicle is not.
#[test]
fn an_urgent_retry_queues_unless_friendly_traffic_beside_it_drives_the_other_way() {
    assert!(queues_at_the_opening(Beside::Nothing));
    let tank = |house, allied| queues_at_the_opening(Beside::Tank { house, allied });
    assert!(!tank("Americans", false));
    assert!(!tank("Russians", true));
    assert!(tank("Russians", false));
    assert!(!queues_at_the_opening(Beside::TankSentToAnObject));
}

#[test]
fn the_outer_row_sees_the_far_gap_and_a_closure_releases_only_the_affected_files() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    for y in 0..32 {
        if !matches!(y, 8 | 9 | 18..=20) {
            spawn(&mut sim, &rules, "HUT", (16, y));
        }
    }
    let mut ids = Vec::new();
    for x in 5..=6 {
        for y in 5..=10 {
            let id = spawn(&mut sim, &rules, "TANK", (x, y));
            send(&mut sim, &rules, id, (x + 20, y));
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .assign_transition(MissionId::from_known(MissionType::Move), 0);
            ids.push(id);
        }
    }
    batch_path_searches(&mut sim.path_batch);
    register_as(&mut sim, &ids, WaitingRequest::NoQueue);
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    let batch = sim.path_batch.as_ref().unwrap();
    assert_eq!(batch.files.len(), ids.len());
    let far: Vec<_> = ids
        .iter()
        .copied()
        .filter(|id| {
            batch.ready[id]
                .answer
                .as_ref()
                .unwrap()
                .files
                .unwrap()
                .crossing
                .1
                >= 18
        })
        .collect();
    assert!(!far.is_empty() && far.len() < ids.len());
    for &id in &ids {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![2; 12]);
    }
    for y in [8, 9] {
        spawn(&mut sim, &rules, "HUT", (16, y));
    }
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    let survivors: Vec<_> = sim
        .path_batch
        .as_ref()
        .unwrap()
        .files
        .keys()
        .copied()
        .collect();
    assert_eq!(survivors, far);
    for id in ids {
        let actor = sim.substrate.entities.get(id).unwrap();
        let remaining = actor.navigation.path_replay().remaining_directions();
        if far.contains(&id) {
            assert_eq!(remaining, &[2; 12]);
        } else {
            assert!(remaining.len() <= 1);
        }
        assert!(actor.navigation.nav_com().is_some());
    }
}

#[test]
fn two_file_order_survives_a_save_and_expires_when_the_gap_closes() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    for y in 0..32 {
        if !(12..=13).contains(&y) {
            spawn(&mut sim, &rules, "HUT", (16, y));
        }
    }
    let mut ids = Vec::new();
    for x in 5..=6 {
        for y in 11..=14 {
            let id = spawn(&mut sim, &rules, "TANK", (x, y));
            send(&mut sim, &rules, id, (x + 18, y));
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .assign_transition(MissionId::from_known(MissionType::Move), 0);
            ids.push(id);
        }
    }
    batch_path_searches(&mut sim.path_batch);
    register_as(&mut sim, &ids, WaitingRequest::NoQueue);
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    let check = |sim: &Simulation| {
        let batch = sim.path_batch.as_ref().unwrap();
        assert_eq!(batch.files.len(), ids.len());
        assert_eq!(batch.arrivals.len(), ids.len());
        let mut order: Vec<_> = (0..ids.len()).collect();
        batch.order_files(&mut order, |i| ids[i]);
        assert_eq!(order, [5, 6, 1, 2, 4, 7, 0, 3]);
        let mut serial = batch.file_turns();
        let mut served = Vec::new();
        for &id in &ids {
            if id != ids[3] {
                served.push(serial.take_slot(batch, id).unwrap());
            }
        }
        assert_eq!(
            served,
            order[..7].iter().map(|&i| ids[i]).collect::<Vec<_>>()
        );
        assert_eq!(serial.remaining(), Some(ids[3]));
        assert!(serial.remaining().is_none());
        let frame = sim.session.binary_frame();
        let actor = sim.substrate.entities.get(ids[0]).unwrap();
        assert!(batch.file_waiting(&sim.substrate.entities, actor, frame));
        assert!(!batch.file_waiting(&sim.substrate.entities, actor, frame.wrapping_add(100)));
        assert!(!batch.file_waiting(
            &sim.substrate.entities,
            sim.substrate.entities.get(ids[1]).unwrap(),
            frame
        ));
    };
    check(&sim);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "files", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    check(&restored);
    spawn(&mut sim, &rules, "HUT", (16, 12));
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    assert!(sim.path_batch.as_ref().unwrap().files.is_empty());
}

#[test]
fn an_idle_vehicle_can_use_the_first_search_pass_after_a_move() {
    use crate::sim::command::Command;
    for corridor in [false, true] {
        let rules = if corridor {
            rules()
        } else {
            rules_with_general("[General]\nAStarCorridor=no\n")
        };
        let (mut sim, _) = arena(&rules);
        let id = spawn(&mut sim, &rules, "TANK", (4, 8));
        batch_path_searches(&mut sim.path_batch);
        let order = Command::Move {
            entity_id: id,
            target_rx: 22,
            target_ry: 8,
        };
        assert!(sim.apply_command("Americans", &order, Some(&rules)));
        let actor = sim.substrate.entities.get(id).unwrap();
        assert_eq!(actor.navigation.nav_com(), Some(NavTargetRef::cell(22, 8)));
        assert_eq!(
            sim.pending_path_search_actor_ids().any(|k| k == id),
            corridor,
            "mission {:?} next {:?} goal {:?}",
            sim.substrate.entities.mission(id).unwrap().current(),
            sim.substrate.entities.mission(id).unwrap().queued(),
            no_queue_destination(actor)
        );
        sim.answer_searches_within(&rules, ROUTES_PER_TURN);
        if corridor {
            assert!(has_answer(&sim, id));
        }
        assert_eq!(
            (
                sim.substrate.entities.get(id).unwrap().position.rx(),
                sim.substrate.entities.get(id).unwrap().position.ry()
            ),
            (4, 8)
        );
    }
}

#[test]
fn returning_to_a_slot_waits_for_a_clear_line_and_survives_a_crossing() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let frame = sim.session.binary_frame();
    let mut add = |y, goal| {
        let id = spawn(&mut sim, &rules, "TANK", (9, y));
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .assign_transition(MissionId::from_known(MissionType::Guard), frame);
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        let arrival = formation_arrival::Arrival::new(actor.owner(), goal, frame, 1000);
        sim.path_batch
            .as_mut()
            .unwrap()
            .arrivals
            .insert(id, arrival);
        id
    };
    let east = add(9, (12, 9));
    let diagonal = add(13, (11, 15));
    let clear = add(17, (11, 17));
    let crossing = add(20, (11, 20));
    spawn(&mut sim, &rules, "TANK", (10, 9));
    spawn(&mut sim, &rules, "TANK", (10, 14));
    send(&mut sim, &rules, crossing, (11, 20));
    sim.substrate
        .entities
        .status_mut_for_test(crossing)
        .unwrap()
        .set_on_bridge_for_test(true);
    sim.apply_formation_requests(&rules);
    let nav = |id| sim.substrate.entities.get(id).unwrap().navigation.nav_com();
    assert_eq!(nav(east), None);
    assert_eq!(nav(diagonal), None);
    assert_eq!(nav(clear), Some(NavTargetRef::cell(11, 17)));
    assert_eq!(nav(crossing), Some(NavTargetRef::cell(11, 20)));
    let slots = &sim.path_batch.as_ref().unwrap().arrivals;
    assert!(
        [east, diagonal, crossing]
            .iter()
            .all(|id| slots.contains_key(id))
    );
}

#[test]
fn an_open_slot_gets_a_normal_move_but_a_new_order_cancels_the_return() {
    use crate::sim::command::Command;
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let frame = sim.session.binary_frame();
    let mut add = |y, expiry| {
        let id = spawn(&mut sim, &rules, "TANK", (9, y));
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .assign_transition(MissionId::from_known(MissionType::Guard), frame);
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        let arrival = formation_arrival::Arrival::new(
            actor.owner(),
            (10, y),
            frame.wrapping_sub(expiry),
            100,
        );
        sim.path_batch
            .as_mut()
            .unwrap()
            .arrivals
            .insert(id, arrival);
        id
    };
    let idle = add(10, 0);
    let blocked = add(11, 0);
    let stopped = add(12, 0);
    let redirected = add(13, 0);
    let expired = add(14, 101);
    spawn(&mut sim, &rules, "TANK", (10, 11));
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop { entity_id: stopped },
        Some(&rules)
    ));
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: redirected,
            target_rx: 12,
            target_ry: 13
        },
        Some(&rules)
    ));
    let before = sim
        .substrate
        .entities
        .get(redirected)
        .unwrap()
        .navigation
        .nav_com();
    sim.apply_formation_requests(&rules);
    let nav = |id| sim.substrate.entities.get(id).unwrap().navigation.nav_com();
    assert_eq!(nav(idle), Some(NavTargetRef::cell(10, 10)));
    assert_eq!(nav(blocked), None);
    assert_eq!(nav(stopped), None);
    assert_eq!(nav(expired), None);
    assert_eq!(nav(redirected), before);
    let arrivals = &sim.path_batch.as_ref().unwrap().arrivals;
    assert!(arrivals.contains_key(&blocked));
    assert!(!arrivals.contains_key(&stopped));
    assert!(!arrivals.contains_key(&redirected));
    assert!(!arrivals.contains_key(&expired));
}

#[test]
fn a_distant_driver_resumes_a_lost_order_but_respects_stop() {
    use crate::sim::command::Command;
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let frame = sim.session.binary_frame();
    let id = spawn(&mut sim, &rules, "TANK", (9, 10));
    sim.substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
        .assign_transition(MissionId::from_known(MissionType::Guard), frame);
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    let slot = formation_arrival::Arrival::new(actor.owner(), (21, 10), frame, 100);
    sim.path_batch.as_mut().unwrap().arrivals.insert(id, slot);
    sim.apply_formation_requests(&rules);
    let actor = sim.substrate.entities.get(id).unwrap();
    assert_eq!(actor.navigation.nav_com(), Some(NavTargetRef::cell(21, 10)));
    let actor = sim.substrate.entities.get(id).unwrap();
    let batch = sim.path_batch.as_ref().unwrap();
    assert!(batch.pending_slot(&sim.substrate.entities, actor, frame));
    assert!(!batch.pending_slot(&sim.substrate.entities, actor, frame.wrapping_add(101)));
    assert!(sim.apply_command("Americans", &Command::Stop { entity_id: id }, Some(&rules)));
    sim.apply_formation_requests(&rules);
    assert!(!sim.path_batch.as_ref().unwrap().arrivals.contains_key(&id));
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().navigation.nav_com(),
        None
    );
}

#[test]
fn an_isolated_driver_can_close_up_without_displacing_a_parked_row() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let frame = sim.session.binary_frame();
    let mut ids = Vec::new();
    for y in [10, 14] {
        let id = spawn(&mut sim, &rules, "TANK", (9, y));
        spawn(&mut sim, &rules, "TANK", (12, y));
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .assign_transition(MissionId::from_known(MissionType::Guard), frame);
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        let slot = formation_arrival::Arrival::new(actor.owner(), (12, y), frame, 100);
        sim.path_batch.as_mut().unwrap().arrivals.insert(id, slot);
        ids.push(id);
    }
    spawn(&mut sim, &rules, "TANK", (10, 14));
    sim.apply_formation_requests(&rules);
    let nav = |i: usize| {
        sim.substrate
            .entities
            .get(ids[i])
            .unwrap()
            .navigation
            .nav_com()
    };
    assert_eq!(nav(0), Some(NavTargetRef::cell(10, 10)));
    assert_eq!(nav(1), None);
    assert!(
        ids.iter()
            .all(|id| sim.path_batch.as_ref().unwrap().arrivals.contains_key(id))
    );
}

#[test]
fn an_open_slot_behind_a_parked_diagonal_can_be_approached_from_the_side() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let frame = sim.session.binary_frame();
    let mut ids = Vec::new();
    for x in [5, 14, 23] {
        let id = spawn(&mut sim, &rules, "TANK", (x, 5));
        spawn(&mut sim, &rules, "TANK", (x + 1, 6));
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .assign_transition(MissionId::from_known(MissionType::Guard), frame);
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        let slot = formation_arrival::Arrival::new(actor.owner(), (x + 4, 9), frame, 100);
        sim.path_batch.as_mut().unwrap().arrivals.insert(id, slot);
        ids.push(id);
    }
    spawn(&mut sim, &rules, "TANK", (15, 5));
    spawn(&mut sim, &rules, "TANK", (27, 9));
    sim.apply_formation_requests(&rules);
    let nav = |i: usize| {
        sim.substrate
            .entities
            .get(ids[i])
            .unwrap()
            .navigation
            .nav_com()
    };
    assert_eq!(nav(0), Some(NavTargetRef::cell(6, 5)));
    assert_eq!(nav(1), Some(NavTargetRef::cell(14, 6)));
    assert_eq!(nav(2), None);
    assert!(
        ids.iter()
            .all(|id| sim.path_batch.as_ref().unwrap().arrivals.contains_key(id))
    );
}

#[test]
fn a_redirect_keeps_its_slot_while_the_previous_track_finishes() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 77, 80);
    let id = spawn(&mut sim, &rules, "TANK", (9, 12));
    let frame = sim.session.binary_frame();
    send(&mut sim, &rules, id, (70, 12));
    sim.substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
        .assign_transition(MissionId::from_known(MissionType::Move), frame);
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    actor
        .navigation
        .path_replay_mut()
        .set_directions_for_test(vec![WEST_STEP]);
    let mut batch = PathBatch::default();
    let actor = sim.substrate.entities.get(id).unwrap();
    batch.prepare_move(
        &sim.substrate.entities,
        actor,
        None,
        sim.map.resolved_terrain.as_ref(),
        frame,
        &sim.interner,
        &rules,
    );
    assert!(batch.pending_slot(&sim.substrate.entities, actor, frame));
    assert!(batch.pending.is_empty());
    assert_eq!(
        actor.navigation.path_replay().first_direction(),
        Some(WEST_STEP)
    );
    batch.cancel_arrival(id);
    assert!(!batch.pending_slot(&sim.substrate.entities, actor, frame));
}

#[test]
fn a_reversing_parking_route_needs_a_closed_ring_and_a_driver_at_the_row() {
    use formation_arrival::parking_detour;
    let mut grid = crate::sim::pathfinding::PathGrid::new(24, 24);
    let goal = (12, 12);
    let here = (7, 12);
    let ring = |(x, y): (u16, u16)| (x, y) == (8, 12) || x.abs_diff(12).max(y.abs_diff(12)) == 2;
    let detour = [7, 1, 2, 2, 2, 3, 3];
    assert!(parking_detour(&grid, here, goal, &detour, ring));
    assert!(!parking_detour(&grid, (6, 12), goal, &detour, ring));
    assert!(!parking_detour(&grid, (9, 12), goal, &detour, ring));
    assert!(!parking_detour(&grid, here, goal, &[2; 5], ring));
    assert!(!parking_detour(&grid, here, goal, &detour, |p| ring(p) && p != (14, 14)));
    grid.set_cell_for_test(13, 12, 0, true, true);
    assert!(!parking_detour(&grid, here, goal, &detour, ring));
}

#[test]
fn the_first_unpaid_direction_stops_at_the_live_terminator() {
    let mut queue = crate::sim::components::FootPathQueue::default();
    assert_eq!(queue.first_direction(), None);
    queue.set_directions_for_test(vec![2, 8, 7, 3]);
    queue.consume(1);
    assert_eq!(queue.first_direction(), Some(8));
    queue.clear_live_head();
    assert_eq!(queue.first_direction(), None);
    queue.consume(1);
    assert_eq!(queue.first_direction(), Some(7));
    queue.exhaust();
    assert_eq!(queue.first_direction(), None);
}

#[test]
fn a_follower_eases_into_a_moving_file_without_borrowing_speed() {
    use vehicle_files::following_budget;
    assert_eq!(following_budget(17, 18, 240, true), 17);
    assert_eq!(following_budget(17, 17, 240, false), 17);
    assert_eq!(following_budget(17, 17, 240, true), 15);
    assert_eq!(following_budget(17, 17, 304, true), 16);
    assert_eq!(following_budget(17, 17, 320, true), 17);
    assert_eq!(following_budget(8, 8, 256, true), 7);
    assert_eq!(following_budget(22, 14, 640, true), 22);
    // A rolling leader gets a gradual approach on both sides of the ramp.
    assert_eq!(following_budget(22, 14, 360, true), 17);
    assert_eq!(following_budget(22, 14, 320, true), 15);
    assert_eq!(following_budget(22, 14, 304, true), 14);
    assert_eq!(following_budget(22, 14, 288, true), 13);
    assert_eq!(following_budget(22, 0, 360, true), 7);
    assert!(following_budget(22, 14, 260, true) < 14);
    // An extreme effect multiplier can saturate the reported lead speed.
    assert_eq!(following_budget(22, i32::MIN, 256, true), 7);
    assert_eq!(
        following_budget(i32::MAX, i32::MAX - 1, 640, true),
        i32::MAX
    );
    for driver in 0..=32 {
        for gap in (0..=768).step_by(16) {
            let cap = following_budget(driver, 10, gap, true);
            assert!((0..=driver).contains(&cap));
            assert!(cap <= following_budget(driver, 10, gap + 16, true));
        }
    }
}

#[test]
fn outer_files_do_not_all_start_on_the_same_tick() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    for y in 0..32 {
        if !(15..=16).contains(&y) {
            spawn(&mut sim, &rules, "HUT", (16, y));
        }
    }
    let mut ids = Vec::new();
    for x in 3..7 {
        for y in 11..21 {
            let id = spawn(&mut sim, &rules, "TANK", (x, y));
            send(&mut sim, &rules, id, (x + 20, y));
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .assign_transition(MissionId::from_known(MissionType::Move), 0);
            ids.push(id);
        }
    }
    batch_path_searches(&mut sim.path_batch);
    register_as(&mut sim, &ids, WaitingRequest::NoQueue);
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    let batch = sim.path_batch.as_ref().unwrap();
    let release = |i: usize| {
        let actor = sim.substrate.entities.get(ids[i]).unwrap();
        (0..=4 * rules.general.blockage_path_delay_ticks as u32)
            .find(|dt| {
                !batch.file_waiting(
                    &sim.substrate.entities,
                    actor,
                    sim.session.binary_frame() + dt,
                )
            })
            .expect("bounded wait")
    };
    let waves = [4, 3, 2, 1, 0].map(release);
    assert_eq!(waves, [5, 6, 7, 8, 9].map(release));
    assert_eq!(waves[0], 0);
    assert!(waves.windows(2).all(|pair| pair[0] < pair[1]), "{waves:?}");
}

#[test]
fn corridor_refines_one_queue_unless_the_last_direction_is_needed() {
    let mut enabled = rules();
    assert!(crate::rules::ruleset::GeneralRules::default().astar_corridor);
    assert!(enabled.general.astar_corridor);
    for value in ["yes", "invalid", ""] {
        let ini = format!("[General]\nAStarCorridor={value}\n");
        assert!(rules_with_general(&ini).general.astar_corridor);
    }
    let original = rules_with_general("[General]\nAStarCorridor=no\n");
    assert!(!original.general.astar_corridor);
    let hash = enabled.simulation_config_hash();
    let answer_length = |rules: &RuleSet, follower: bool| {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 77, 80);
        sim.map.overlay_grid = Some(OverlayGrid::new(80, 80));
        let tank = spawn(&mut sim, rules, "TANK", (6, 12));
        send(&mut sim, rules, tank, (70, 12));
        if follower {
            let other = spawn(&mut sim, rules, "TANK", (5, 12));
            sim.substrate
                .entities
                .get_mut(tank)
                .unwrap()
                .set_unit_follower(Some(other));
        }
        batch_path_searches(&mut sim.path_batch);
        register_as(&mut sim, &[tank], WaitingRequest::NoQueue);
        sim.answer_searches_within(rules, ROUTES_PER_TURN);
        sim.path_batch.as_ref().unwrap().ready[&tank]
            .answer
            .as_ref()
            .expect("a batched route")
            .found
            .as_ref()
            .expect("a clear row")
            .len()
    };
    assert_eq!(
        answer_length(&enabled, false),
        crate::sim::components::FIND_PATH_WINDOW_WORDS
    );
    assert_eq!(answer_length(&enabled, true), 64);
    assert_eq!(answer_length(&original, false), 64);
    // Keep source text identical to exercise the processed compatibility key.
    enabled.general.astar_corridor = false;
    let previous = enabled.simulation_config_hash();
    assert_ne!(previous, hash);
    assert_eq!(answer_length(&enabled, false), 64);
}

/// A saved game keeps the batching and the Foots waiting for the next
/// frame's batch; this frame's answers are not saved.
#[test]
fn registrations_survive_a_save_and_answers_do_not() {
    let rules = rules();
    let (mut sim, [tank, infantry]) = jam(&rules);
    batch_path_searches(&mut sim.path_batch);
    assert!(defer_path_search_in(
        &mut sim.path_batch,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.substrate.entities,
        tank,
        CODE2
    ));
    sim.answer_batched_work(&rules, None);
    assert!(defer_path_search_in(
        &mut sim.path_batch,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.substrate.entities,
        infantry,
        WaitingRequest::NoQueue
    ));
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "path_batch", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("the save loads")
        .sim;
    let batch = restored.path_batch.as_ref().expect("still batching");
    assert_eq!(
        batch.pending().collect::<Vec<_>>(),
        [(infantry, WaitingRequest::NoQueue)]
    );
    assert!(batch.ready.is_empty());
    let serial = crate::sim::snapshot::GameSnapshot::save(&arena(&rules).0, 0, 0, "serial", 0);
    let serial = crate::sim::snapshot::GameSnapshot::load(&serial).expect("the save loads");
    assert!(
        serial.sim.path_batch.is_none(),
        "a serial game stays serial"
    );
}

/// A worker and the ordered visit must agree about the request to
/// enqueue, including after claiming a route in the same visit.
#[test]
fn a_deferral_answer_is_the_request_the_registration_pushes() {
    let rules = rules();
    let (mut sim, [tank, infantry]) = jam(&rules);
    batch_path_searches(&mut sim.path_batch);
    let batch = sim.path_batch.as_mut().unwrap();
    batch.register(None, tank, URGENT);
    batch.register(
        None,
        infantry,
        WaitingRequest::StraightReentry { allow_retry: true },
    );
    batch.align(
        sim.substrate.entities.slot_layout_version(),
        sim.substrate.entities.slot_ids(),
    );
    batch.take([0; LANES], |_| {});
    batch.ready.insert(
        infantry,
        ReadySlot {
            claimed: false,
            request: CODE2,
            answer: None,
        },
    );
    let answer = |sim: &Simulation, id: u64, request| {
        let active_tube = sim.substrate.entities.active_tube(id);
        deferred_path_request(
            sim.path_batch.as_ref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.substrate.entities.get(id).unwrap(),
            active_tube,
            None,
            request,
            false,
        )
    };
    let register = |sim: &mut Simulation, id: u64, request| {
        defer_path_search_in(
            &mut sim.path_batch,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.substrate.entities,
            id,
            request,
        )
    };
    // A worker can install a ready route and encounter a new blockage
    // on its very first step. It cannot consume that same route twice.
    let infantry_active_tube = sim.substrate.entities.active_tube(infantry);
    let next = deferred_path_request(
        sim.path_batch.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.substrate.entities.get(infantry).unwrap(),
        infantry_active_tube,
        sim.substrate.entities.slot_of(infantry),
        CODE2,
        true,
    );
    assert_eq!(next, Some(CODE2));
    assert_eq!(answer(&sim, infantry, CODE2), None);
    assert!(!register(&mut sim, infantry, CODE2));
    assert_eq!(answer(&sim, infantry, CODE2), next);
    for request in [
        WaitingRequest::RetryRecursion,
        WaitingRequest::StraightReentry { allow_retry: true },
    ] {
        assert_eq!(answer(&sim, tank, request), Some(request), "{request:?}");
        assert!(register(&mut sim, tank, request), "{request:?}");
        let pending = sim.path_batch.as_ref().unwrap().pending();
        assert_eq!(pending.last(), Some((tank, request)));
    }
    for (id, request, registered) in [
        (tank, CODE2, URGENT),
        (tank, WaitingRequest::NoQueue, WaitingRequest::NoQueue),
        (infantry, CODE2, CODE2),
        // A left-out recursion stays a recursion when re-registered as NoQueue.
        (
            infantry,
            WaitingRequest::NoQueue,
            WaitingRequest::StraightReentry { allow_retry: true },
        ),
    ] {
        assert_eq!(answer(&sim, id, request), Some(registered), "{request:?}");
        assert_eq!(answer(&sim, id, registered), Some(registered), "again");
        assert!(register(&mut sim, id, request));
        let pending = sim.path_batch.as_ref().unwrap().pending();
        assert_eq!(pending.last(), Some((id, registered)));
    }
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
    let batch = sim.path_batch.as_mut().unwrap();
    assert_eq!(
        batch.pending().collect::<Vec<_>>(),
        [(tank, WaitingRequest::NoQueue)]
    );
    if let Some(request) = saved {
        // The last registration for an actor determines its next search.
        batch.register(sim.substrate.entities.slot_of(tank), tank, request);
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

/// A Drive retry recursion registers in the path batch instead of running
/// synchronous inline A*, then resumes next frame with the retry spent and
/// routes round the enemy.
#[test]
fn a_drive_retry_recursion_batches_and_routes_next_frame() {
    let rules = rules();
    let (mut sim, tank) = refused_first_step(&rules, None);
    let steps = search_steps();
    process_drive(&mut sim, &rules, tank);

    let batch = sim.path_batch.as_ref().unwrap();
    assert_eq!(
        batch.pending().collect::<Vec<_>>(),
        [(tank, WaitingRequest::RetryRecursion)],
        "the recursion waits in the batch"
    );
    assert_eq!(batch.used, [1, 0], "only the first request took an answer");
    assert_eq!(search_steps(), steps, "no inline serial A* in Process");

    sim.answer_batched_work(&rules, None);
    let steps_after = search_steps();
    process_drive(&mut sim, &rules, tank);
    assert_eq!(
        search_steps(),
        steps_after,
        "resumed request takes batched answer without inline A*"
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
        sim.substrate
            .entities
            .body_facing_current(tank, frame)
            .unwrap(),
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
/// cleared the path (0x4B41B3..0x4B41F7), registers as StraightReentry in the
/// path batch and resumes next frame running straight (0x4B3F7D..0x4B3F93).
#[test]
fn a_drive_reentry_batches_and_runs_straight_next_frame() {
    let rules = rules();
    let (mut sim, tank) = refused_turn(&rules, None);
    let steps = search_steps();
    process_drive(&mut sim, &rules, tank);

    let batch = sim.path_batch.as_ref().unwrap();
    assert_eq!(
        batch.pending().collect::<Vec<_>>(),
        [(tank, WaitingRequest::StraightReentry { allow_retry: true })],
        "the re-entry waits in the batch"
    );
    assert_eq!(batch.used, [1, 0], "only the first request took an answer");
    assert_eq!(search_steps(), steps, "no inline serial A* in Process");

    sim.answer_batched_work(&rules, None);
    let steps_after = search_steps();
    process_drive(&mut sim, &rules, tank);
    assert_eq!(
        search_steps(),
        steps_after,
        "resumed re-entry takes batched answer without inline A*"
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
/// registers as RetryRecursion in the path batch and routes round the enemy on
/// the next frame without running inline serial A*.
#[test]
fn a_walk_retry_recursion_batches_and_routes_next_frame() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let infantry = spawn(&mut sim, &rules, "E1", (10, 14));
    send(&mut sim, &rules, infantry, (12, 14));
    batch_path_searches(&mut sim.path_batch);
    process_walk(&mut sim, &rules, infantry);
    assert_eq!(
        sim.path_batch
            .as_ref()
            .unwrap()
            .pending()
            .collect::<Vec<_>>(),
        [(infantry, WaitingRequest::NoQueue)]
    );
    sim.answer_batched_work(&rules, None);
    sim.spawn_object_at_height("STUCK", "Russians", 11, 14, 0, 0, &rules)
        .expect("spawns");
    let steps = search_steps();
    process_walk(&mut sim, &rules, infantry);

    let batch = sim.path_batch.as_ref().unwrap();
    assert_eq!(
        batch.pending().collect::<Vec<_>>(),
        [(infantry, WaitingRequest::RetryRecursion)],
        "the recursion waits in the batch"
    );
    assert_eq!(batch.used, [1, 0], "only the first request took an answer");
    assert_eq!(search_steps(), steps, "no inline serial A* in Process");

    sim.answer_batched_work(&rules, None);
    let steps_after = search_steps();
    process_walk(&mut sim, &rules, infantry);
    assert_eq!(
        search_steps(),
        steps_after,
        "resumed Walk retry takes batched answer without inline A*"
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

#[test]
fn each_queue_keeps_its_own_turn_when_the_others_are_overloaded() {
    let mut queue = PathBatch::default();
    let ids = (1..=15).collect::<Vec<_>>();
    for step in 0..5 {
        for &id in &ids {
            queue.register(
                None,
                id,
                [URGENT, CODE2, WaitingRequest::NoQueue][((id - 1) / 5) as usize],
            );
        }
        queue.align(1, &ids);
        let turn = queue.take([1, 2, 3], |_| {});
        assert_eq!(turn.waiting, 15);
        assert_eq!(turn.repaths, [1, 2]);
        let expected = [(1, 1), (6, 2), (11, 3)]
            .into_iter()
            .flat_map(|(first, n)| (0..n).map(move |offset| first + (step * n + offset) % 5));
        assert!(turn.requests.iter().map(|r| r.order().0).eq(expected));
        for entry in turn.requests {
            assert_eq!(ids[entry.slot() as usize], entry.order().0);
            queue.resolve(entry);
        }
        assert_eq!(queue.detours(), 7);
    }
}

/// One turn of a pass over `pending`, one registration per Foot in
/// ascending id: from `next` on, wrapping round to the lowest ids, the first
/// `limit` it takes, in that order, and the rest it leaves out; `next` then
/// moves to the first one left out, if any.
fn take_turn<'a>(
    pending: &'a [(u64, WaitingRequest)],
    next: &mut u64,
    limit: usize,
    chosen: &mut Vec<(u64, WaitingRequest)>,
) -> impl Iterator<Item = (u64, WaitingRequest)> + 'a {
    // In a jam most registrations wait. Copy only the bounded prefix in
    // service order and leave the rest in the original allocation.
    let split = pending.partition_point(|&(id, _)| id < *next);
    let (low, high) = pending.split_at(split);
    let mut remaining = high.iter().chain(low).copied();
    chosen.extend(remaining.by_ref().take(limit));
    if let Some((id, _)) = remaining.clone().next() {
        *next = id;
    }
    remaining
}

/// Compare selection over ids no store holds, which merge in by id, to the
/// former sorted queue, including replacement, wrap between close ids and
/// arbitrarily sparse IDs.
#[test]
fn dispatch_matches_sorted_turns_carry_and_retries() {
    let mut dispatch = path_schedule::Dispatch::default();
    let mut retries = BTreeMap::new();
    let mut cursors = [65, 4095, u64::MAX];
    let mut seed = 0x39df_152b_0991_u64;
    let mut draw = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for pass in 0..60 {
        let limit = [0, 1, 3, 83, 256, 1500][pass % 6];
        let mut pending = Vec::new();
        for _ in 0..(pass * 43) {
            let id = match draw() % 6 {
                0 => u64::MAX - draw() % 130,
                1 => draw(),
                _ => draw() % 701,
            };
            let request = match draw() % 5 {
                0 => WaitingRequest::NoQueue,
                1 => CODE2,
                2 => URGENT,
                3 => WaitingRequest::RetryRecursion,
                _ => WaitingRequest::StraightReentry {
                    allow_retry: draw() & 1 == 0,
                },
            };
            pending.push((id, request));
        }
        let sorted: BTreeMap<_, _> = pending.iter().copied().collect();
        let mut turn = Vec::new();
        let mut held = BTreeMap::new();
        let mut left = BTreeMap::new();
        let mut next = cursors;
        let mut counts = [0; 3];
        for lane in 0..3 {
            let queue: Vec<_> = sorted
                .iter()
                .filter(|&(_, r)| r.repath_turn().unwrap_or(2) == lane)
                .map(|(&id, &r)| (id, r))
                .collect();
            counts[lane] = queue.len().min(limit);
            for (id, r) in take_turn(&queue, &mut next[lane], limit, &mut turn) {
                if r.is_recursion() {
                    left.insert(id, r);
                }
                held.extend(code2_urgency(&(id, r)));
            }
        }
        let [a, b, mut ordinary] = cursors;
        let mut repath = [a, b];
        let mut pending = pending
            .into_iter()
            .map(path_schedule::Entry::from)
            .collect();
        let actual = dispatch.take(
            &mut pending,
            &mut repath,
            &mut ordinary,
            &mut retries,
            [limit; LANES],
        );
        assert!(pending.is_empty());
        assert_eq!(actual.waiting, sorted.len());
        assert!(
            actual
                .requests
                .iter()
                .map(path_schedule::Entry::order)
                .eq(turn.iter().copied())
        );
        assert_eq!(actual.repaths, [counts[0], counts[1]]);
        assert_eq!([repath[0], repath[1], ordinary], next);
        cursors = next;
        assert_eq!(retries, left);
        for (index, (id, r)) in turn.into_iter().enumerate() {
            if let Some(lane) = r.repath_turn() {
                if index % 4 == 2 {
                    held.extend(code2_urgency(&(id, r)));
                } else {
                    dispatch.release(actual.requests[index].slot(), id, lane);
                }
            }
        }
        assert_eq!(dispatch.len(), held.len());
        assert!(dispatch.iter().eq(held.iter().map(|(&id, &u)| (id, u))));
        for id in sorted.keys() {
            assert_eq!(dispatch.urgency(None, *id), held.get(id).copied());
        }
    }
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
    let pick = |queue: Vec<(u64, WaitingRequest)>, next: &mut u64| {
        let mut chosen = Vec::new();
        let waiting = take_turn(&queue, next, 3, &mut chosen)
            .map(|pair| pair.0)
            .collect::<Vec<_>>();
        let served = chosen.into_iter().map(|pair| pair.0).collect::<Vec<_>>();
        (served, waiting)
    };
    let mut next = 5;
    let turn = pick(pending(&[2, 4, 6]), &mut next);
    assert_eq!(turn, (vec![6, 2, 4], vec![]));
    assert_eq!(next, 5, "a pass under the cap keeps the turn");
    let five = [2, 4, 6, 8, 10];
    let turn = pick(pending(&five), &mut next);
    assert_eq!(turn, (vec![6, 8, 10], vec![2, 4]));
    assert_eq!(next, 2);
    let turn = pick(pending(&five), &mut next);
    assert_eq!(turn, (vec![2, 4, 6], vec![8, 10]));
    assert_eq!(next, 8);
    let turn = pick(pending(&five), &mut next);
    assert_eq!(turn, (vec![8, 10, 2], vec![4, 6]));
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

#[test]
fn the_picture_leaves_turns_routes_and_scans_with_the_live_world() {
    let rules = rules();
    let (mut sim, ids) = eight_ladders(&rules);
    sim.batch_target_scans();
    register_as(&mut sim, &ids, CODE2);
    let order = sim.logic_order().to_vec();
    assert!(!order.is_empty());
    let mut previous = None;
    for _ in 0..2 {
        let copy = sim.presentation_copy(None, previous.take());
        assert!(copy.logic_order().is_empty());
        assert!(copy.path_batch.is_none());
        assert!(copy.scan_batch.is_none());
        assert_eq!(sim.logic_order(), order);
        assert!(sim.pending_path_search_actor_ids().eq(ids.iter().copied()));
        assert!(sim.scan_batch.is_some());
        previous = Some(copy);
    }
}

#[test]
fn waiting_with_a_pass_set_matches_the_direct_map_lookup() {
    let rules = rules();
    let (mut sim, ids) = eight_ladders(&rules);
    let mut batch = sim.path_batch.take().unwrap();
    for &id in &ids {
        batch.register(sim.substrate.entities.slot_of(id), id, CODE2);
    }
    batch.align(
        sim.substrate.entities.slot_layout_version(),
        sim.substrate.entities.slot_ids(),
    );
    batch.take([1; LANES], |_| {});
    batch.congested = true;
    let waiters = [ids[6], ids[7]];
    let mut bits = vec![0u64; sim.substrate.entities.slot_count().div_ceil(64)];
    for &id in &waiters[1..] {
        let index = sim.substrate.entities.slot_of(id).unwrap().index();
        bits[index >> 6] |= 1u64 << (index & 63);
    }
    let coordinated = CoordinatedSlots { bits };
    let direct = batch.coordinated_slots(&sim.substrate.entities);
    for &id in &waiters {
        let slot = sim.substrate.entities.slot_of(id).unwrap();
        for frame in 0..48 {
            let expected = batch.waiting(slot, id, frame);
            assert_eq!(batch.waiting_with(slot, id, frame, &direct), expected);
            if id == waiters[1] {
                assert_eq!(batch.waiting_with(slot, id, frame, &coordinated), None);
            } else {
                assert_eq!(batch.waiting_with(slot, id, frame, &coordinated), expected);
            }
        }
    }
}

#[test]
fn coordinated_slots_map_each_file_member_to_its_current_slot() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n");
    let (mut sim, _) = arena(&rules);
    for y in 0..32 {
        if !matches!(y, 8 | 9 | 18..=20) {
            spawn(&mut sim, &rules, "HUT", (16, y));
        }
    }
    let mut ids = Vec::new();
    for x in 5..=6 {
        for y in 5..=10 {
            let id = spawn(&mut sim, &rules, "TANK", (x, y));
            send(&mut sim, &rules, id, (x + 20, y));
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .assign_transition(MissionId::from_known(MissionType::Move), 0);
            ids.push(id);
        }
    }
    batch_path_searches(&mut sim.path_batch);
    register_as(&mut sim, &ids, WaitingRequest::NoQueue);
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    let batch = sim.path_batch.as_ref().unwrap();
    assert!(!batch.files.is_empty());
    let coordinated = batch.coordinated_slots(&sim.substrate.entities);
    for &id in batch.files.keys() {
        let slot = sim.substrate.entities.slot_of(id).unwrap();
        assert!(coordinated.contains(slot));
    }
    let outsider = spawn(&mut sim, &rules, "TANK", (2, 2));
    assert!(!coordinated.contains(sim.substrate.entities.slot_of(outsider).unwrap()));
}

#[test]
fn waiting_orders_poll_the_road_and_a_reload_rebuilds_the_schedule() {
    let rules = rules();
    let (mut sim, ids) = eight_ladders(&rules);
    let id = ids[7];
    let slot = sim.substrate.entities.slot_of(id).unwrap();
    let mut batch = sim.path_batch.take().unwrap();
    for &id in &ids {
        batch.register(sim.substrate.entities.slot_of(id), id, CODE2);
    }
    let bytes = crate::util::save_codec::serialize(&batch).unwrap();
    let mut loaded: PathBatch = crate::util::save_codec::deserialize(&bytes).unwrap();
    for paths in [&mut batch, &mut loaded] {
        paths.align(
            sim.substrate.entities.slot_layout_version(),
            sim.substrate.entities.slot_ids(),
        );
        paths.take([1; LANES], |_| {});
        assert_eq!(paths.waiting(slot, id, 0), None);
        paths.congested = true;
        let first = sim.substrate.entities.slot_of(ids[0]).unwrap();
        for frame in 0..48 {
            assert_eq!(paths.waiting(first, ids[0], frame), None);
            assert_eq!(
                paths.waiting(slot, id, frame),
                ((frame + id as u32) % 24 != 0).then_some(CODE2)
            );
        }
        assert_eq!(
            search_limit(FRESH, true, paths.congested),
            LEADER_SEARCH_STEPS
        );
    }
    assert_eq!(
        crate::util::save_codec::serialize(&batch).unwrap(),
        crate::util::save_codec::serialize(&loaded).unwrap()
    );
}

/// Registers `request` for each of `ids`.
fn register_as(sim: &mut Simulation, ids: &[u64], request: WaitingRequest) {
    for &id in ids {
        assert!(defer_path_search_in(
            &mut sim.path_batch,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.substrate.entities,
            id,
            request
        ));
    }
}

#[test]
fn every_pass_limits_each_search_by_its_lane() {
    for lane in 0..LANES {
        let normal = search_limit(lane, false, false);
        assert_eq!(normal, [2_048, 4_096, 8_192][lane]);
        let busy = search_limit(lane, false, true);
        assert!(busy < normal && busy.is_multiple_of(128));
        if lane == FRESH {
            assert_eq!(search_limit(lane, true, false), 16_384);
            assert_eq!(search_limit(lane, true, true), 16_384);
        } else {
            assert_eq!(search_limit(lane, true, false), normal);
            assert_eq!(search_limit(lane, true, true), busy);
        }
    }
}

/// A denied request keeps its urgency and its place on the next pass,
/// independent of worker count.
#[test]
fn each_urgency_has_its_own_turn() {
    for (repath, other) in [(URGENT, CODE2), (CODE2, URGENT)] {
        check_repath_turn(repath, other);
    }
}

/// [`each_urgency_has_its_own_turn`] for code-2
/// re-paths `repath`, whose Foots ask `other` when they register again.
fn check_repath_turn(repath: WaitingRequest, other: WaitingRequest) {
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
            // The whole set fits in one turn.
            register_as(&mut sim, &ladders, repath);
            sim.answer_searches_within(&rules, ROUTES_PER_TURN);
            assert_eq!(sim.path_batch.as_ref().unwrap().answered, ladders);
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
                            &sim.search_inputs(&rules, None),
                            id,
                            repath,
                            GroupRoute::default(),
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

            // Only the first three can start. Compare each to an isolated search.
            finish_batched_path_searches(&mut sim.path_batch);
            register_as(&mut sim, &ladders, repath);
            sim.answer_searches_within(&rules, [3, 3, 0]);
            let batch = sim.path_batch.as_ref().unwrap();
            assert_eq!(batch.answered, ladders[..3]);
            for (id, (answer, _)) in ladders.iter().zip(&alone).take(3) {
                assert_eq!(batch.ready[id].answer, *answer, "{id}'s answer");
            }
            for &id in &ladders[3..] {
                assert!(
                    defer_path_search_in(
                        &mut sim.path_batch,
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        &sim.substrate.entities,
                        id,
                        other
                    ),
                    "{id} registers again"
                );
                let pending = sim.path_batch.as_ref().unwrap().pending();
                assert_eq!(pending.last(), Some((id, repath)), "{id} keeps {urgency}");
            }

            // The next pass starts the turn at the first one left out, ahead
            // of a lower id that registers anew.
            finish_batched_path_searches(&mut sim.path_batch);
            register_as(&mut sim, &ladders[..1], repath);
            sim.answer_searches_within(&rules, [1, 1, 0]);
            let batch = sim.path_batch.as_ref().unwrap();
            assert_eq!(batch.answered, [ladders[3]]);
            let waiting: Vec<_> = batch.held().iter().collect();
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

/// Eight tanks with routes across the arena, each answered alone.
fn eight_tanks(rules: &RuleSet) -> (Simulation, Vec<u64>) {
    let (mut sim, _) = arena(rules);
    let tanks = (0..8u16)
        .map(|i| {
            let tank = spawn(&mut sim, rules, "TANK", (1, 3 + 3 * i));
            send(&mut sim, rules, tank, (30, 24 - 3 * i));
            tank
        })
        .collect();
    batch_path_searches(&mut sim.path_batch);
    (sim, tanks)
}

/// Fresh requests start at the first missed turn. An interrupted
/// step keeps its exact retry state while queued.
#[test]
fn the_next_fresh_turn_resumes_an_interrupted_step_before_new_low_ids() {
    let rules = rules();
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .expect("a worker pool");
        pool.install(|| {
            let (mut sim, tanks) = eight_tanks(&rules);
            register_as(&mut sim, &tanks[..2], WaitingRequest::NoQueue);
            register_as(&mut sim, &tanks[2..3], WaitingRequest::RetryRecursion);
            register_as(&mut sim, &tanks[3..], WaitingRequest::NoQueue);
            // Only the two fresh requests fit before the recursion.
            sim.answer_searches_within(&rules, [0, 0, 2]);
            let batch = sim.path_batch.as_ref().unwrap();
            assert_eq!(batch.answered, tanks[..2]);
            assert!(
                tanks[..2].iter().all(|&tank| has_answer(&sim, tank)),
                "the selected requests search"
            );
            assert_eq!(batch.stats.stats().left_out, 6);
            assert_eq!(batch.cursor(), tanks[2], "the first one left out");
            assert_eq!(
                batch.continuation(None, tanks[2], WaitingRequest::NoQueue),
                WaitingRequest::RetryRecursion,
                "a recursion left out stays one"
            );
            let first = batch.answered.clone();

            finish_batched_path_searches(&mut sim.path_batch);
            register_as(&mut sim, &tanks, WaitingRequest::NoQueue);
            sim.answer_searches_within(&rules, [0, 0, 1]);
            let batch = sim.path_batch.as_ref().unwrap();
            assert_eq!(batch.answered, [tanks[2]]);
            assert_eq!(
                batch.ready[&tanks[2]].request,
                WaitingRequest::RetryRecursion,
                "the answer resumes the recursion"
            );
            assert_eq!(batch.cursor(), tanks[3]);
            (first, batch.answered.clone())
        })
    };
    assert_eq!(run(1), run(4));
}

/// A search stopped at its limit answers with the route it returns. One
/// stopped with none ends a re-path with no answer, and only an urgency-2
/// re-path's Foot starts its blockage timer again; a fresh request gets an
/// empty answer, which leaves it to its Foot's own search.
#[test]
fn a_search_stopped_at_its_limit_answers_with_what_it_found() {
    let rules = rules();
    let (mut sim, tanks) = eight_tanks(&rules);
    register_as(&mut sim, &tanks[..1], WaitingRequest::NoQueue);
    sim.answer_searches_within(&rules, ROUTES_PER_TURN);
    let route = sim.path_batch.as_ref().unwrap().ready[&tanks[0]]
        .answer
        .clone()
        .expect("a route to answer with");
    let turn: [(u64, WaitingRequest); 6] = [
        (1, URGENT),
        (2, URGENT),
        (3, CODE2),
        (4, CODE2),
        (5, WaitingRequest::NoQueue),
        (6, WaitingRequest::NoQueue),
    ];
    // Every search stops at its first ask; the even ones found a route.
    let turn = turn.map(path_schedule::Entry::from);
    let answers = execute_searches_in_place(
        &turn,
        |_, _| 1,
        |id, _, keep_searching| {
            let keep_searching = keep_searching.expect("a search with a limit");
            assert!(!keep_searching(1024), "{id} stops at its first ask");
            (id % 2 == 0).then(|| route.clone())
        },
        &mut [],
        |_: &mut ()| {},
    );
    let ends: Vec<&str> = answers
        .turns
        .iter()
        .map(|turn| match turn {
            Turn::Searched(Some(_)) => "route",
            Turn::Searched(None) => "own search",
            Turn::Capped { restart: true } => "restart",
            Turn::Capped { restart: false } => "wait",
        })
        .collect();
    assert_eq!(
        ends,
        ["restart", "route", "wait", "route", "own search", "route"]
    );
    assert_eq!(
        answers.limits,
        LimitCounts {
            capped: 0,
            partial: 3,
            handed_back: 1,
        }
    );
    let work = PathTurn {
        started: Instant::now(),
        selection: path_schedule::Turn {
            requests: turn.to_vec(),
            repaths: [2, 2],
            waiting: turn.len(),
        },
    };
    assert!(answers.restarting(&work).eq([1]));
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
            let pending: Vec<_> = ids
                .into_iter()
                .map(|id| (id, WaitingRequest::NoQueue))
                .collect();
            let mut chosen = Vec::new();
            let _ = take_turn(&pending, &mut next, limit, &mut chosen);
            if chosen.iter().any(|&(id, _)| id == foot) {
                break;
            }
            assert!(
                passes <= top.div_ceil(limit as u64) as usize,
                "from turn {start}: still waiting after {passes} passes"
            );
        }
    }
}

/// A Foot of `type_name` at (10,10) sent to (20,10), beside two huts it can
/// name, set up by `set`, whose no-queue request the pass has answered.
fn answered(
    rules: &RuleSet,
    type_name: &str,
    set: impl FnOnce(&mut GameEntity, [u64; 2]),
) -> (Simulation, u64, [u64; 2]) {
    answered_as(rules, type_name, WaitingRequest::NoQueue, set)
}

/// [`answered`], with `request` registered and answered.
fn answered_as(
    rules: &RuleSet,
    type_name: &str,
    request: WaitingRequest,
    set: impl FnOnce(&mut GameEntity, [u64; 2]),
) -> (Simulation, u64, [u64; 2]) {
    answered_as_store(rules, type_name, request, |entities, foot, huts| {
        set(entities.get_mut(foot).unwrap(), huts)
    })
}

fn answered_as_store(
    rules: &RuleSet,
    type_name: &str,
    request: WaitingRequest,
    set: impl FnOnce(&mut crate::sim::entity_store::EntityStore, u64, [u64; 2]),
) -> (Simulation, u64, [u64; 2]) {
    let (mut sim, _) = arena(rules);
    let huts = [(5, 5), (5, 15)].map(|cell| spawn(&mut sim, rules, "HUT", cell));
    let foot = spawn(&mut sim, rules, type_name, (10, 10));
    send(&mut sim, rules, foot, (20, 10));
    set(&mut sim.substrate.entities, foot, huts);
    batch_path_searches(&mut sim.path_batch);
    register_as(&mut sim, &[foot], request);
    sim.answer_searches_within(rules, ROUTES_PER_TURN);
    assert!(
        sim.path_batch.as_ref().unwrap().ready[&foot]
            .answer
            .is_some(),
        "the pass answers {type_name}"
    );
    (sim, foot, huts)
}

/// Whether `foot`'s own Find_Path takes the answer to its no-queue request
/// once `set` has changed it; taking the answer uses it up.
fn takes_answer(
    sim: &mut Simulation,
    rules: &RuleSet,
    foot: u64,
    set: impl FnOnce(&mut GameEntity),
) -> bool {
    takes_answer_to(sim, rules, foot, WaitingRequest::NoQueue, |goal| goal, set)
}

/// [`takes_answer`] for `request`, whose Find_Path searches toward the goal
/// `goal` makes of the request's destination.
fn takes_answer_to(
    sim: &mut Simulation,
    rules: &RuleSet,
    foot: u64,
    request: WaitingRequest,
    goal: impl FnOnce(DriveCoord) -> DriveCoord,
    set: impl FnOnce(&mut GameEntity),
) -> bool {
    set(sim.substrate.entities.get_mut(foot).unwrap());
    let bounds = sim.playfield_bounds();
    let request = match request {
        WaitingRequest::Code2Ladder { urgency } => {
            code2_ladder_request(bounds, &sim.substrate.entities, foot, urgency)
        }
        _ => no_queue_request(bounds, &sim.substrate.entities, foot),
    }
    .expect("the Foot still has its destination");
    take_batched_search(
        bounds,
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &*sim.team_script_vm,
        &mut sim.path_batch,
        sim.map.resolved_terrain.as_ref(),
        &request,
        goal(request.destination),
        rules,
    )
    .is_some()
}

/// Can_Enter_Cell reads `MissionClass::Get_Mission @ 0x005B3040`, the queued
/// mission of a Foot with no current one: a new queued mission refuses the
/// answer, and the answer serves again once the mission is back.
#[test]
fn a_new_queued_mission_refuses_the_answer() {
    let rules = rules();
    let queue = |entities: &mut crate::sim::entity_store::EntityStore, id: u64, mission| {
        let (foot, mut hot) = entities.hot_slot_mut_for_test(id).unwrap();
        crate::sim::mission::authority::queue_entity_mission_deferred(
            foot,
            hot.mission_mut(),
            MissionId::from_known(mission),
        );
    };
    let (mut sim, infantry, _) =
        answered_as_store(&rules, "E1", WaitingRequest::NoQueue, |entities, id, _| {
            entities
                .mission_mut_for_test(id)
                .unwrap()
                .set_current_for_test(MissionId::NONE, 0);
            queue(entities, id, MissionType::Guard);
        });
    queue(
        &mut sim.substrate.entities,
        infantry,
        MissionType::AreaGuard,
    );
    assert!(!takes_answer(&mut sim, &rules, infantry, |_| {}));
    queue(&mut sim.substrate.entities, infantry, MissionType::Guard);
    assert!(takes_answer(&mut sim, &rules, infantry, |_| {}));
}

/// An AreaGuard escort refuses the cell of what its ArchiveTarget names
/// (Unit `0x0073F84A..0x0073F85F`), so a new one refuses its answer; a Unit
/// on another mission does not read it.
#[test]
fn a_new_archive_target_refuses_only_an_escorts_answer() {
    let rules = rules();
    for (mission, escort) in [(MissionType::AreaGuard, true), (MissionType::Guard, false)] {
        let (mut sim, tank, huts) = answered_as_store(
            &rules,
            "TANK",
            WaitingRequest::NoQueue,
            |entities, id, huts| {
                entities
                    .mission_mut_for_test(id)
                    .unwrap()
                    .set_current_for_test(MissionId::from_known(mission), 0);
                entities
                    .get_mut(id)
                    .unwrap()
                    .set_archive_target(Some(TargetKind::Entity(huts[0])));
            },
        );
        let guard = |hut| {
            move |foot: &mut GameEntity| {
                foot.set_archive_target(Some(TargetKind::Entity(hut)));
            }
        };
        if escort {
            assert!(!takes_answer(&mut sim, &rules, tank, guard(huts[1])));
            assert!(takes_answer(&mut sim, &rules, tank, guard(huts[0])));
        } else {
            assert!(takes_answer(&mut sim, &rules, tank, guard(huts[1])));
        }
    }
}

/// An infantryman's Can_Enter_Cell reads its tether latch (Techno+0x418;
/// Infantry `0x0051C553..0x0051C573` and the land row), so releasing it
/// refuses the answer. Native keeps a bool, so a latch another partner set
/// keeps it.
#[test]
fn a_released_tether_refuses_an_infantrymans_answer() {
    let rules = rules();
    let (mut sim, infantry, huts) = answered(&rules, "E1", |foot, huts| {
        foot.seldom.tether.set_for_test(Some(huts[0]));
    });
    assert!(!takes_answer(&mut sim, &rules, infantry, |foot| {
        foot.seldom.tether.set_for_test(None)
    }));
    assert!(takes_answer(&mut sim, &rules, infantry, |foot| {
        foot.seldom.tether.set_for_test(Some(huts[1]))
    }));
}

/// A Unit's head-on test reads the 8-way direction of its body facing, not
/// the facing: a turn within the direction keeps its answer and one past it
/// refuses it. An infantryman's search at urgency 0 reads neither.
#[test]
fn only_a_new_direction_refuses_a_units_answer() {
    let rules = rules();
    let set_facing = |entities: &mut crate::sim::entity_store::EntityStore, id: u64, to: u16| {
        *entities.body_facing_mut_for_test(id).unwrap() = FacingClass::new(to, 0);
    };
    let (mut sim, tank, _) = answered_as_store(
        &rules,
        "TANK",
        WaitingRequest::NoQueue,
        |entities, id, _| set_facing(entities, id, EAST),
    );
    set_facing(&mut sim.substrate.entities, tank, EAST + 0x1000);
    assert!(!takes_answer(&mut sim, &rules, tank, |_| {}));
    set_facing(&mut sim.substrate.entities, tank, EAST - 0x0800);
    assert!(takes_answer(&mut sim, &rules, tank, |_| {}));
    let (mut sim, infantry, _) =
        answered_as_store(&rules, "E1", WaitingRequest::NoQueue, |entities, id, _| {
            set_facing(entities, id, EAST)
        });
    set_facing(&mut sim.substrate.entities, infantry, WEST);
    assert!(takes_answer(&mut sim, &rules, infantry, |_| {}));
}

/// An infantryman's code-2 re-path at urgency 1 reads the 8-way direction of
/// its body facing for the bridge markers
/// (`PathfinderClass::UpdateBridgePassability @ 0x0042ACF0`), so a new
/// direction refuses its answer and a turn within the direction keeps it.
#[test]
fn a_new_direction_refuses_an_infantrymans_repath() {
    let rules = rules();
    let (mut sim, infantry, _) = answered_as_store(&rules, "E1", CODE2, |entities, id, _| {
        *entities.body_facing_mut_for_test(id).unwrap() = FacingClass::new(EAST, 0);
    });
    let takes = |sim: &mut Simulation, to| {
        *sim.substrate
            .entities
            .body_facing_mut_for_test(infantry)
            .unwrap() = FacingClass::new(to, 0);
        takes_answer_to(sim, &rules, infantry, CODE2, |goal| goal, |_| {})
    };
    assert!(!takes(&mut sim, WEST));
    assert!(takes(&mut sim, EAST + 0x0800));
}

/// The core search reads only its goal's cell, so a goal moved within that
/// cell keeps the answer and one moved to the next cell refuses it.
#[test]
fn a_goal_moved_within_its_cell_keeps_the_answer() {
    let rules = rules();
    let (mut sim, tank, _) = answered(&rules, "TANK", |_, _| {});
    let takes = |sim: &mut Simulation, x: i32| {
        let moved = move |goal: DriveCoord| DriveCoord {
            x: goal.x / 256 * 256 + x,
            ..goal
        };
        takes_answer_to(sim, &rules, tank, WaitingRequest::NoQueue, moved, |_| {})
    };
    assert!(!takes(&mut sim, 256 + 16));
    assert!(takes(&mut sim, 16));
}

/// A Unit's head-on and Grinding tests read its coordinate, so a move within
/// its cell refuses its answer; an infantryman's search reads only its cell.
#[test]
fn a_move_within_the_cell_refuses_only_a_units_answer() {
    let rules = rules();
    for (type_name, unit) in [("TANK", true), ("E1", false)] {
        let (mut sim, foot, _) = answered(&rules, type_name, |_, _| {});
        let moved = |foot: &mut GameEntity| {
            foot.position
                .put_cell_offset(SimFixed::from_num(40), SimFixed::from_num(200));
        };
        assert_eq!(
            takes_answer(&mut sim, &rules, foot, moved),
            !unit,
            "{type_name}"
        );
    }
}

/// A Unit that enters compares each blocker with its NavCom (Unit
/// `0x0073F5EF`), so a new NavCom refuses its answer; a Unit on Guard does
/// not read NavCom.
#[test]
fn a_new_nav_com_refuses_only_an_entering_units_answer() {
    let rules = rules();
    for (mission, enters) in [(MissionType::Enter, true), (MissionType::Guard, false)] {
        let head_for = |hut| {
            move |foot: &mut GameEntity| {
                foot.navigation
                    .set_nav_com_for_test(Some(NavTargetRef::object(hut)));
            }
        };
        let (mut sim, tank, huts) = answered_as_store(
            &rules,
            "TANK",
            WaitingRequest::NoQueue,
            |entities, id, huts| {
                entities
                    .mission_mut_for_test(id)
                    .unwrap()
                    .set_current_for_test(MissionId::from_known(mission), 0);
                head_for(huts[0])(entities.get_mut(id).unwrap());
            },
        );
        assert_eq!(
            takes_answer(&mut sim, &rules, tank, head_for(huts[1])),
            !enters,
            "{mission:?}"
        );
    }
}

/// An Engineer on Guard compares each blocker with its NavCom and Target
/// (Infantry `0x0051C2E1..0x0051C37D`), so a new Target refuses its answer;
/// another infantryman on Guard does not read Target.
#[test]
fn a_new_target_refuses_only_an_engineers_answer() {
    let rules = rules();
    for (type_name, engineer) in [("ENGR", true), ("E1", false)] {
        let (mut sim, infantry, huts) = answered_as_store(
            &rules,
            type_name,
            WaitingRequest::NoQueue,
            |entities, id, huts| {
                entities
                    .mission_mut_for_test(id)
                    .unwrap()
                    .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
                entities
                    .attack_target_mut_for_test(id)
                    .unwrap()
                    .set_for_test(Some(TargetKind::Entity(huts[0])));
            },
        );
        sim.substrate
            .entities
            .attack_target_mut_for_test(infantry)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(huts[1])));
        assert_eq!(
            takes_answer(&mut sim, &rules, infantry, |_| {}),
            !engineer,
            "{type_name}"
        );
    }
}

/// A Unit's Can_Enter_Cell asks whether it is in radio contact with each
/// Building it meets (Unit `0x0073F57C..0x0073F5A2`), so a new contact
/// refuses its answer; an infantryman's search does not read its contacts.
#[test]
fn a_new_radio_contact_refuses_only_a_units_answer() {
    let rules = rules();
    for (type_name, unit) in [("TANK", true), ("E1", false)] {
        let contact =
            |hut| move |foot: &mut GameEntity| foot.seldom.radio_contacts.set_slot(0, hut);
        let (mut sim, foot, huts) =
            answered(&rules, type_name, |foot, huts| contact(huts[0])(foot));
        assert_eq!(
            takes_answer(&mut sim, &rules, foot, contact(huts[1])),
            !unit,
            "{type_name}"
        );
    }
}

/// An infantryman's Can_Enter_Cell reads its SlaveOwner (`TechnoClass+0x2DC`)
/// for the slave's deposit, so a new master refuses its answer; a Unit's
/// search does not read it.
#[test]
fn a_new_master_refuses_only_an_infantrymans_answer() {
    let rules = rules();
    for (type_name, infantry) in [("E1", true), ("TANK", false)] {
        let serve = |hut| {
            move |foot: &mut GameEntity| {
                foot.set_slave_for_test(crate::sim::slave_manager::SlaveLink::for_test(
                    Some(hut),
                    Vec::new(),
                ));
            }
        };
        let (mut sim, foot, huts) = answered(&rules, type_name, |foot, huts| serve(huts[0])(foot));
        assert_eq!(
            takes_answer(&mut sim, &rules, foot, serve(huts[1])),
            !infantry,
            "{type_name}"
        );
    }
}

/// Is_Armed, the weapon damage value and a Unit's weapon against a tree
/// read the gunner slot (`TechnoClass+0x138`) of a type with turrets
/// (`TechnoClass::What_Weapon_Should_I_Use @ 0x006F3330` at `0x006F333B`),
/// so a new slot refuses its answer; a tank without turrets does not read
/// it.
#[test]
fn a_new_gunner_slot_refuses_only_a_turreted_units_answer() {
    let rules = rules();
    for (type_name, turrets) in [("IFV", true), ("TANK", false)] {
        let object = rules.object(type_name).expect("the type");
        let ares = rules.ares();
        let (mut sim, unit, _) = answered(&rules, type_name, |_, _| {});
        let switched = |foot: &mut GameEntity| foot.set_gunner_weapon(1, object, ares);
        assert_eq!(
            takes_answer(&mut sim, &rules, unit, switched),
            !turrets,
            "{type_name}"
        );
    }
}

fn group_order(
    sim: &Simulation,
    id: u64,
    target: (u16, u16),
    group: u32,
) -> crate::sim::command::CommandEnvelope {
    use crate::sim::command::{Command, CommandEnvelope, MoveTogetherRecord};
    let owner = sim.substrate.entities.get(id).unwrap().owner();
    let command = Command::Move {
        entity_id: id,
        target_rx: target.0,
        target_ry: target.1,
    };
    let record = sim.encode_megamission_record(owner, &command).unwrap();
    let together = MoveTogetherRecord::from_move(&record, group).unwrap();
    CommandEnvelope::synchronized(together, sim.session.tick())
}

#[test]
fn move_together_only_paces_the_requested_group_and_survives_a_save() {
    use crate::sim::command::Command;
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n[IFV]\nSpeed=12\n");
    let (mut sim, grid) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let fast = spawn(&mut sim, &rules, "IFV", (4, 7));
    let slow = spawn(&mut sim, &rules, "TANK", (4, 10));
    let independent = spawn(&mut sim, &rules, "IFV", (4, 13));
    for id in [fast, slow, independent] {
        rolling(&mut sim, id, EAST);
    }
    let orders = [
        group_order(&sim, fast, (28, 7), 1),
        group_order(&sim, slow, (28, 10), 1),
        group_order(&sim, independent, (28, 13), 2),
    ];
    sim.advance_tick(&orders, Some(&rules), Some(&grid), None, 67);
    for _ in 0..65 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    }
    let position = |id| sim.substrate.entities.get(id).unwrap().position.rx();
    assert!(position(slow) > 5);
    assert!(position(fast).abs_diff(position(slow)) <= 1);
    assert!(position(independent) > position(fast) + 1);
    let limit = |world: &Simulation, id| group_pace::limit(world.path_batch.as_ref(), id, 100);
    assert!(limit(&sim, fast) < 100);
    assert_eq!(limit(&sim, independent), 100);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "moving", 0);
    let resumed = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    assert_eq!(limit(&resumed, fast), limit(&sim, fast));
    let order = Command::Move {
        entity_id: fast,
        target_rx: 26,
        target_ry: 8,
    };
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    assert_eq!(limit(&sim, fast), 100);
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop { entity_id: slow },
        Some(&rules)
    ));
    assert_eq!(limit(&sim, slow), 100);
}

#[test]
fn move_together_mixed_orders_are_deterministic_and_keep_distinct_destinations() {
    let rules = rules();
    let run = || {
        let (mut sim, grid) = arena(&rules);
        batch_path_searches(&mut sim.path_batch);
        let ids = (0..4)
            .map(|k| {
                spawn(
                    &mut sim,
                    &rules,
                    if k == 3 { "E1" } else { "TANK" },
                    (5, 5 + 2 * k),
                )
            })
            .collect::<Vec<_>>();
        let mut hashes = Vec::new();
        for t in 0..100 {
            let orders = if t == 0 || t == 45 {
                let goal = if t == 0 { (25, 12) } else { (9, 24) };
                ids.iter()
                    .map(|&id| group_order(&sim, id, goal, t + 1))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            sim.advance_tick(&orders, Some(&rules), Some(&grid), None, 67);
            if t == 1 {
                let batch = sim.path_batch.as_ref().unwrap();
                assert_eq!(batch.paced.len(), ids.len());
                let slots: std::collections::BTreeSet<_> = ids
                    .iter()
                    .map(|&id| {
                        let actor = sim.substrate.entities.get(id).unwrap();
                        let Some(NavTargetRef::Cell { rx, ry }) = actor.navigation.nav_com() else {
                            panic!("missing destination")
                        };
                        (rx, ry)
                    })
                    .collect();
                assert!(slots.len() >= 3);
            }
            hashes.push(sim.state_hash());
        }
        hashes
    };
    let pool = |n| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
            .install(&run)
    };
    assert_eq!(pool(1), pool(4));
}

#[test]
fn move_together_spreads_a_mixed_click_without_pacing_the_hover_unit() {
    let rules = rules_with_general(
        "[General]\nAStarCorridor=yes\n[IFV]\nSpeed=12\nLocomotor={4A582742-9839-11D1-B709-00A024DDAFD1}\n",
    );
    let (mut sim, grid) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let a = spawn(&mut sim, &rules, "TANK", (5, 6));
    let hover = spawn(&mut sim, &rules, "IFV", (5, 8));
    let b = spawn(&mut sim, &rules, "TANK", (5, 10));
    let ids = [a, hover, b];
    let orders = ids.map(|id| group_order(&sim, id, (25, 8), 3));
    sim.advance_tick(&orders, Some(&rules), Some(&grid), None, 67);
    let batch = sim.path_batch.as_ref().unwrap();
    assert!(batch.paced.contains_key(&a) && batch.paced.contains_key(&b));
    assert!(!batch.paced.contains_key(&hover));
    let [first, middle, last] = ids.map(|id| {
        let actor = sim.substrate.entities.get(id).unwrap();
        actor.navigation.nav_com().expect("assigned destination")
    });
    assert!(first != middle && middle != last && first != last);
}

#[test]
fn move_together_cannot_recruit_a_vehicle_outside_the_senders_command() {
    use crate::sim::scenario_session::ScenarioGameMode;
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let id = spawn(&mut sim, &rules, "TANK", (5, 6));
    let order = group_order(&sim, id, (26, 6), 7);
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    assert!(!sim.apply_command("Russians", &order.payload, Some(&rules)));
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .nav_com()
            .is_none()
    );
    assert!(sim.path_batch.as_ref().unwrap().paced.is_empty());
}

#[test]
fn move_together_keeps_equal_speeds_free_and_drops_a_stalled_pacesetter() {
    let rules = rules_with_general("[General]\nAStarCorridor=yes\n[IFV]\nSpeed=12\n");
    let (mut sim, grid) = arena(&rules);
    batch_path_searches(&mut sim.path_batch);
    let a = spawn(&mut sim, &rules, "IFV", (4, 6));
    let b = spawn(&mut sim, &rules, "IFV", (4, 9));
    let c = spawn(&mut sim, &rules, "TANK", (4, 12));
    let orders = [
        group_order(&sim, a, (28, 6), 7),
        group_order(&sim, b, (28, 9), 7),
    ];
    sim.advance_tick(&orders, Some(&rules), Some(&grid), None, 67);
    for id in [a, b] {
        assert_eq!(group_pace::limit(sim.path_batch.as_ref(), id, 100), 100);
    }
    let orders = [
        group_order(&sim, a, (28, 6), 8),
        group_order(&sim, b, (28, 9), 8),
        group_order(&sim, c, (28, 12), 8),
    ];
    sim.advance_tick(&orders, Some(&rules), Some(&grid), None, 67);
    let batch = sim.path_batch.as_mut().unwrap();
    // Read one fixed pose for a full blockage interval. No driver moves.
    for frame in [4, 64] {
        batch.pace_orders(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            Some(&grid),
            frame,
            &rules,
        );
        let capped = group_pace::limit(Some(batch), a, 100) < 100;
        assert_eq!(capped, frame == 4);
        assert_eq!(group_pace::limit(Some(batch), c, 100), 100);
    }
}

/// The next number of a fixed xorshift sequence.
fn xorshift(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// Any registration's request.
fn any_request(seed: &mut u64) -> WaitingRequest {
    match xorshift(seed) % 5 {
        0 => WaitingRequest::NoQueue,
        1 => CODE2,
        2 => URGENT,
        3 => WaitingRequest::RetryRecursion,
        _ => WaitingRequest::StraightReentry {
            allow_retry: xorshift(seed) & 1 == 0,
        },
    }
}

/// What one pass makes of its registrations: its turn, each re-path turn's
/// length, how many Foots waited, the recursions it left out and the urgency
/// of each re-path it holds.
#[derive(Debug, PartialEq)]
struct PassOutcome {
    turn: Vec<(u64, WaitingRequest)>,
    repaths: [usize; 2],
    waiting: usize,
    retries: BTreeMap<u64, WaitingRequest>,
    held: BTreeMap<u64, u8>,
}

/// The pass of the former queues, sorted by id, over `pending`: the last
/// registration of each Foot, each lane from its cursor on.
fn sorted_pass(
    pending: &[(u64, WaitingRequest)],
    cursors: &mut [u64; 3],
    limits: [usize; LANES],
) -> PassOutcome {
    let sorted: BTreeMap<_, _> = pending.iter().copied().collect();
    let mut turn = Vec::new();
    let mut retries = BTreeMap::new();
    let mut counts = [0; 3];
    for (lane, &limit) in limits.iter().enumerate() {
        let queue: Vec<_> = sorted
            .iter()
            .filter(|&(_, r)| r.repath_turn().unwrap_or(2) == lane)
            .map(|(&id, &r)| (id, r))
            .collect();
        counts[lane] = queue.len().min(limit);
        retries.extend(
            take_turn(&queue, &mut cursors[lane], limit, &mut turn)
                .filter(|(_, r)| r.is_recursion()),
        );
    }
    PassOutcome {
        turn,
        repaths: [counts[0], counts[1]],
        waiting: sorted.len(),
        retries,
        held: sorted
            .iter()
            .filter_map(|(&id, &r)| code2_urgency(&(id, r)))
            .collect(),
    }
}

fn dispatch_pass(
    dispatch: &mut path_schedule::Dispatch,
    mut pending: Vec<path_schedule::Entry>,
    cursors: &mut [u64; 3],
    limits: [usize; LANES],
) -> PassOutcome {
    let mut retries = BTreeMap::new();
    let [urgent, normal, mut fresh] = *cursors;
    let mut repaths = [urgent, normal];
    let turn = dispatch.take(&mut pending, &mut repaths, &mut fresh, &mut retries, limits);
    assert!(pending.is_empty());
    *cursors = [repaths[0], repaths[1], fresh];
    let held: BTreeMap<_, _> = dispatch.iter().collect();
    assert_eq!(dispatch.len(), held.len());
    PassOutcome {
        turn: turn
            .requests
            .iter()
            .map(path_schedule::Entry::order)
            .collect(),
        repaths: turn.repaths,
        waiting: turn.waiting,
        retries,
        held,
    }
}

/// A unit of `store`'s under `id`.
fn store_unit(store: &mut EntityStore, id: u64) {
    store.insert(GameEntity::test_default(id, "MTNK", "Americans", 1, 1));
}

/// Sorting a pass by slot takes the turns sorting it by id takes: with
/// slots that are right, moved by the store since, wrong or missing; with
/// ids the store has removed, dropped or never held; over sparse and dense
/// ids, with cursors anywhere among them.
#[test]
fn slot_order_takes_the_turns_of_id_order() {
    let mut seed = 0x2f6b_93a1_d7c5_u64;
    let mut store = EntityStore::new();
    store.set_defer_compaction(true);
    let mut newest = 0;
    let mut slotted = path_schedule::Dispatch::default();
    let mut unslotted = path_schedule::Dispatch::default();
    let mut cursors = [[65, 4095, u64::MAX]; 3];
    for pass in 0..48 {
        // Units take sparse ids, as other objects take the ones between,
        // and every third pass a dense run.
        for _ in 0..40 {
            newest += 1 + if pass % 3 == 0 {
                0
            } else {
                xorshift(&mut seed) % 90
            };
            store_unit(&mut store, newest);
        }
        let before = store.slot_ids().to_vec();
        let pick = |seed: &mut u64| before[(xorshift(seed) % before.len() as u64) as usize];
        let mut pending = Vec::new();
        let mut entries = Vec::new();
        let mut hints = Vec::new();
        for _ in 0..pass * 23 {
            let id = match xorshift(&mut seed) % 8 {
                0 => u64::MAX - xorshift(&mut seed) % 50,
                1 => xorshift(&mut seed),
                _ => pick(&mut seed),
            };
            let hint = store.slot_of(id);
            let slot = match xorshift(&mut seed) % 6 {
                0 => path_schedule::NO_SLOT,
                1 => (xorshift(&mut seed) % (before.len() as u64 + 8)) as u32,
                _ => hint.map_or(path_schedule::NO_SLOT, path_schedule::slot_number),
            };
            hints.push(hint);
            let request = any_request(&mut seed);
            entries.push(path_schedule::Entry::at(id, request, slot));
            pending.push((id, request));
        }
        // The store moves under the registrations: it removes objects,
        // stores one below the newest id and now and then compacts.
        for _ in 0..12 {
            store.remove(pick(&mut seed));
        }
        let below = pick(&mut seed) + 1;
        if store.slot_ids().binary_search(&below).is_err() {
            store_unit(&mut store, below);
        }
        if pass % 7 == 6 {
            for &id in before.iter().step_by(3) {
                store.remove(id);
            }
            store.compact_if_needed();
        }
        path_schedule::locate(&mut entries, store.slot_ids());
        let ids = store.slot_ids();
        for entry in &entries {
            let id = entry.order().0;
            let slot = entry.slot();
            match ids.get(slot as usize) {
                Some(&stored) => assert_eq!(stored, id, "{id} located at slot {slot}"),
                None => assert!(
                    slot == path_schedule::NO_SLOT && ids.binary_search(&id).is_err(),
                    "{id} is stored but not located"
                ),
            }
        }
        let limit = [0, 1, 3, 17, 256][pass % 5];
        let limits = [limit; LANES];
        let expected = sorted_pass(&pending, &mut cursors[0], limits);
        let by_slot = dispatch_pass(&mut slotted, entries, &mut cursors[1], limits);
        let by_id = dispatch_pass(
            &mut unslotted,
            pending
                .iter()
                .copied()
                .map(path_schedule::Entry::from)
                .collect(),
            &mut cursors[2],
            limits,
        );
        assert_eq!(by_slot, expected, "pass {pass} sorted by slot");
        assert_eq!(by_id, expected, "pass {pass} sorted by id");
        assert_eq!(cursors[1], cursors[0], "pass {pass}'s cursors by slot");
        assert_eq!(cursors[2], cursors[0], "pass {pass}'s cursors by id");
        // The commit releases the re-paths the pass answered.
        let mut held = expected.held;
        for (index, &(id, request)) in expected.turn.iter().enumerate() {
            if let Some(lane) = request.repath_turn()
                && index % 3 != 1
            {
                let hint = store
                    .slot_of(id)
                    .map_or(path_schedule::NO_SLOT, path_schedule::slot_number);
                slotted.release(hint, id, lane);
                unslotted.release(path_schedule::NO_SLOT, id, lane);
                held.remove(&id);
            }
        }
        let still_held = || held.iter().map(|(&id, &urgency)| (id, urgency));
        assert!(slotted.iter().eq(still_held()), "pass {pass} by slot");
        assert!(unslotted.iter().eq(still_held()), "pass {pass} by id");
        for (&(id, _), hint) in pending.iter().zip(hints) {
            let urgency = held.get(&id).copied();
            assert_eq!(slotted.urgency(hint, id), urgency, "{id} by its old slot");
            assert_eq!(
                slotted.urgency(store.slot_of(id), id),
                urgency,
                "{id} by slot"
            );
            assert_eq!(slotted.urgency(None, id), urgency, "{id} by id");
            assert_eq!(unslotted.urgency(None, id), urgency, "{id} merged by id");
        }
        for absent in [0, newest + 1, u64::MAX] {
            assert_eq!(slotted.urgency(None, absent), held.get(&absent).copied());
        }
    }
}

/// A held re-path's slot finds the urgency its id finds: after the pass
/// releases some, after the store compacts or moves its slots, from a slot
/// that holds another id, and in a clone or a restored save.
#[test]
fn a_held_repath_answers_alike_by_slot_and_by_id() {
    let mut seed = 0x5107_7e57_u64;
    let mut store = EntityStore::new();
    store.set_defer_compaction(true);
    let ids: Vec<u64> = (0..600).map(|k| 3 + 7 * k + k % 5).collect();
    for &id in &ids {
        store_unit(&mut store, id);
    }
    // A re-path for each unit, and one for an id the store never held.
    let pending: Vec<_> = ids
        .iter()
        .map(|&id| {
            let urgent = xorshift(&mut seed) % 3 == 0;
            (id, if urgent { URGENT } else { CODE2 })
        })
        .chain([(u64::MAX - 3, CODE2)])
        .collect();
    let mut held: BTreeMap<_, _> = pending.iter().filter_map(code2_urgency).collect();
    let mut pending: Vec<_> = pending
        .into_iter()
        .map(path_schedule::Entry::from)
        .collect();
    path_schedule::locate(&mut pending, store.slot_ids());
    let mut dispatch = path_schedule::Dispatch::default();
    let turn = dispatch.take(
        &mut pending,
        &mut [0; 2],
        &mut 0,
        &mut BTreeMap::new(),
        [64; LANES],
    );
    for (index, entry) in turn.requests.iter().enumerate() {
        let (id, request) = entry.order();
        if index % 3 != 0 {
            dispatch.release(entry.slot(), id, request.repath_turn().unwrap());
            held.remove(&id);
        }
    }
    assert!(held.len() > 400, "most re-paths stay held");
    let probes: Vec<u64> = ids
        .iter()
        .copied()
        .chain([0, 4, u64::MAX - 3, u64::MAX])
        .collect();
    let agree = |dispatch: &path_schedule::Dispatch, store: &EntityStore, when: &str| {
        let still_held = held.iter().map(|(&id, &urgency)| (id, urgency));
        assert!(dispatch.iter().eq(still_held), "{when}");
        for (&id, &other) in probes.iter().zip(probes.iter().rev()) {
            let urgency = held.get(&id).copied();
            assert_eq!(dispatch.urgency(None, id), urgency, "{id} by id {when}");
            let slot = store.slot_of(id);
            assert_eq!(dispatch.urgency(slot, id), urgency, "{id} by slot {when}");
            let slot = store.slot_of(other);
            assert_eq!(
                dispatch.urgency(slot, id),
                urgency,
                "{id} by {other}'s {when}"
            );
        }
    };
    agree(&dispatch, &store, "after the pass");
    let layout = store.slot_layout_version();
    for &id in ids.iter().step_by(3) {
        store.remove(id);
    }
    store.compact_if_needed();
    assert_ne!(store.slot_layout_version(), layout, "the store compacts");
    agree(&dispatch, &store, "after a compaction");
    store_unit(&mut store, ids[1] + 1);
    agree(&dispatch, &store, "after a store below the newest id");
    agree(&dispatch.clone(), &store, "in a clone");
    let restored: path_schedule::Dispatch =
        serde_json::from_slice(&serde_json::to_vec(&dispatch).unwrap()).unwrap();
    agree(&restored, &store, "after a restore");
}

/// Through the batch: a waiting Foot's slot finds the re-path the pass
/// holds for it, as its id does, after the pass and its commit, in a clone
/// and after a restore.
#[test]
fn a_waiting_foot_finds_its_held_repath_by_slot() {
    let rules = rules();
    let (mut sim, ids) = eight_ladders(&rules);
    register_as(&mut sim, &ids, CODE2);
    let agree = |sim: &Simulation, batch: &PathBatch| {
        for &id in &ids {
            let slot = sim.substrate.entities.slot_of(id);
            assert!(slot.is_some());
            assert_eq!(
                batch.held().urgency(slot, id),
                batch.held().urgency(None, id),
                "{id}"
            );
        }
    };
    let work = sim.prepare_path_turn(&rules, [1; LANES]).unwrap();
    let batch = sim.path_batch.as_ref().unwrap();
    assert!(
        ids.iter()
            .all(|&id| batch.held().urgency(None, id) == Some(1))
    );
    agree(&sim, batch);
    let answers = sim.search_only(&work, &rules);
    sim.commit_path_turn(&rules, work, answers);
    let batch = sim.path_batch.as_ref().unwrap();
    assert_eq!(batch.held().urgency(None, ids[0]), None);
    assert_eq!(batch.held().urgency(None, ids[7]), Some(1));
    agree(&sim, batch);
    agree(&sim, &batch.clone());
    let restored: PathBatch = serde_json::from_slice(&serde_json::to_vec(batch).unwrap()).unwrap();
    agree(&sim, &restored);
}

/// A pass's answers keep apart ids that share their low bits, and none
/// outlives the pass.
#[test]
fn ready_answers_keep_apart_ids_that_share_low_bits() {
    let mut ready = ReadyAnswers::default();
    assert!(ready.get(&7).is_none());
    let unclaimed = |request| ReadySlot {
        claimed: false,
        request,
        answer: None,
    };
    let twin = 7 + (1 << READY_FILTER_BITS);
    ready.insert(7, unclaimed(CODE2));
    assert_eq!(ready[&7].request, CODE2);
    assert!(ready.get(&twin).is_none());
    ready.insert(twin, unclaimed(URGENT));
    assert_eq!(ready[&twin].request, URGENT);
    assert_eq!(ready.len(), 2);
    ready.clear();
    assert!(ready.is_empty());
    assert!(ready.get(&7).is_none() && ready.get(&twin).is_none());
    assert!(ready.filter.iter().all(|&bits| bits == 0));
}

/// Reuse one dispatch across pool sizes, uneven slot ranges and a serial
/// pass with a missing hint. The cursor wraps across the whole lane.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn parallel_slot_enlist_matches_sorted_turns() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut entries = Vec::new();
    for index in (0..5000u32).rev() {
        let id = 10_000 + u64::from(index) * 3;
        let slot = index * 2 + 5;
        let request = if id == 17_500 {
            CODE2
        } else {
            any_request(&mut seed)
        };
        entries.push(path_schedule::Entry::at(id, request, slot));
    }
    // A later order wins even when it changes the lane.
    entries.push(path_schedule::Entry::at(17_500, URGENT, 5_005));

    let mut dispatch = path_schedule::Dispatch::default();
    for threads in [1, 2, 3, 4] {
        let pool = crate::sim::parallel::worker_pool()
            .num_threads(threads)
            .build()
            .expect("a worker pool");
        for (limits, stray) in [
            ([0, 1, 0], false),
            (ROUTES_PER_TURN, false),
            (ROUTES_PER_TURN, true),
            ([usize::MAX; LANES], false),
        ] {
            let mut input = entries.clone();
            if stray {
                input.push(path_schedule::Entry::from((
                    17_500,
                    WaitingRequest::RetryRecursion,
                )));
            }
            let pending: Vec<_> = input.iter().map(path_schedule::Entry::order).collect();
            let mut cursors = [24_980, 17_500, 24_900];
            let mut expected_cursors = cursors;
            let expected = sorted_pass(&pending, &mut expected_cursors, limits);
            let actual = pool.install(|| dispatch_pass(&mut dispatch, input, &mut cursors, limits));
            assert_eq!(
                actual, expected,
                "{threads} workers, {limits:?}, stray={stray}"
            );
            assert_eq!(cursors, expected_cursors);
            assert!(dispatch.iter().eq(expected.held));
            assert_eq!(dispatch.urgency(None, 17_500), (!stray).then_some(2));
        }
    }
}

/// Compare dispatch to a sorted ID map across random slotted,
/// stray, duplicate, wrap-around, recursion, release, and serialization passes.
#[test]
fn dispatch_matches_sorted_map_across_random_passes() {
    let mut store = EntityStore::default();
    store.set_defer_compaction(true);
    let mut next_id = 1u64;
    let mut live_ids = Vec::new();
    for _ in 0..160 {
        let entity =
            crate::sim::game_entity::GameEntity::test_default(next_id, "MTNK", "Allied", 0, 0);
        store.insert(entity);
        live_ids.push(next_id);
        next_id += 3;
    }

    let mut dispatch = path_schedule::Dispatch::default();
    let mut retries = BTreeMap::new();
    let mut repath = [0; 2];
    let mut fresh = 0;
    let mut cursors = [0; 3];

    let mut seed = 0x517C_C1B7_2722_0A95_u64;
    let mut draw = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    for pass in 0..80 {
        let limit = [0, 1, 2, 7, 32, 256][pass % 6];
        // Periodically tombstone and compact the store to exercise slot shifts.
        if pass % 11 == 5 && live_ids.len() > 60 {
            for _ in 0..20 {
                let idx = (draw() as usize) % live_ids.len();
                let dead = live_ids.swap_remove(idx);
                store.remove(dead);
            }
            store.compact_if_needed();
        }
        let mut pending = Vec::new();
        let mut entries = Vec::new();
        let count = 1 + (draw() as usize % 220);
        for _ in 0..count {
            let (id, slot) = match draw() % 5 {
                0 => (900_000 + (draw() % 97), path_schedule::NO_SLOT),
                1 => {
                    let id = live_ids[(draw() as usize) % live_ids.len()];
                    (id, path_schedule::NO_SLOT)
                }
                _ => {
                    let id = live_ids[(draw() as usize) % live_ids.len()];
                    let slot = store
                        .slot_of(id)
                        .map_or(path_schedule::NO_SLOT, path_schedule::slot_number);
                    (id, slot)
                }
            };
            let request = match draw() % 6 {
                0 => WaitingRequest::NoQueue,
                1 => CODE2,
                2 => URGENT,
                3 => WaitingRequest::RetryRecursion,
                4 => WaitingRequest::StraightReentry { allow_retry: false },
                _ => WaitingRequest::StraightReentry { allow_retry: true },
            };
            pending.push((id, request));
            entries.push(path_schedule::Entry::at(id, request, slot));
        }
        if pass % 3 != 0 {
            path_schedule::locate(&mut entries, store.slot_ids());
        }

        let mut expected = sorted_pass(&pending, &mut cursors, [limit; LANES]);
        let selected = dispatch.take(
            &mut entries,
            &mut repath,
            &mut fresh,
            &mut retries,
            [limit; LANES],
        );
        assert_eq!(
            selected
                .requests
                .iter()
                .map(path_schedule::Entry::order)
                .collect::<Vec<_>>(),
            expected.turn,
            "pass {pass}"
        );
        assert_eq!(selected.repaths, expected.repaths, "pass {pass}");
        assert_eq!(selected.waiting, expected.waiting, "pass {pass}");
        assert_eq!([repath[0], repath[1], fresh], cursors, "pass {pass}");
        assert_eq!(retries, expected.retries, "pass {pass}");
        assert_eq!(dispatch.len(), expected.held.len());
        assert!(
            dispatch
                .iter()
                .eq(expected.held.iter().map(|(&id, &u)| (id, u)))
        );

        for (idx, entry) in selected.requests.iter().enumerate() {
            let (id, req) = entry.order();
            if let Some(lane) = req.repath_turn()
                && idx % 2 == 0
            {
                dispatch.release(entry.slot(), id, lane);
                expected.held.remove(&id);
            }
        }
        for &id in &live_ids {
            let urgency = expected.held.get(&id).copied();
            assert_eq!(dispatch.urgency(store.slot_of(id), id), urgency);
            assert_eq!(dispatch.urgency(None, id), urgency);
        }
        assert_eq!(dispatch.len(), expected.held.len());
        assert_eq!(dispatch.iter().collect::<BTreeMap<_, _>>(), expected.held);
        let saved = serde_json::to_vec(&dispatch).unwrap();
        assert_eq!(
            saved,
            serde_json::to_vec(&expected.held).unwrap(),
            "pass {pass}"
        );
        let restored: path_schedule::Dispatch = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.iter().collect::<BTreeMap<_, _>>(), expected.held);
    }
}

/// A Phobos type whose weapon selection reads live world state (`CanTarget`
/// here) must not be served from the batch cache keyed only on geometry.
#[test]
fn phobos_world_sensitive_weapon_selection_bypasses_the_batch() {
    let stock = rules();
    let phobos = rules_with_general("[General]\nPhobos=yes\n[TankGun]\nCanTarget=units\n");
    for (rules, expects_batched_answer) in [(&stock, true), (&phobos, false)] {
        let (mut sim, _) = arena(rules);
        let tank = spawn(&mut sim, rules, "GUNTANK", (10, 10));
        send(&mut sim, rules, tank, (20, 10));
        batch_path_searches(&mut sim.path_batch);
        register_as(&mut sim, &[tank], WaitingRequest::NoQueue);
        sim.answer_searches_within(rules, ROUTES_PER_TURN);
        assert_eq!(has_answer(&sim, tank), expects_batched_answer);
        let request =
            no_queue_request(sim.playfield_bounds(), &sim.substrate.entities, tank).unwrap();
        assert_eq!(
            sim.foot_find_path(&request, rules, None, &mut FrameEffects::default()),
            Ok(crate::sim::movement::FindPathResult::Route),
            "the Foot's own search still routes"
        );
    }
}
