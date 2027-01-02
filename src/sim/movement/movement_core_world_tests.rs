//! Tests of `vera20k-sim-movement-core` code that run through runtime owners:
//! a Simulation, the arena fixtures, the track host, navcom, foot speed and
//! the fresh-track heading gate.

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::FootSpeedState;
use crate::sim::components::{DriveCoord, TrackProgress};
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::PathfindingContext;
use crate::sim::movement::drive_locomotion::*;
use crate::sim::movement::drive_track;
use crate::sim::movement::foot_speed::owner_current_speed_from_fraction;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::movement_path::*;
use crate::sim::movement::track_head::*;
use crate::sim::movement::track_host::TrackWorldEvent;
use crate::sim::movement::track_process::{TrackFamily, TrackInvocation};
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::occupancy::{OccupancyGrid, OccupancyGridFixtures};
use crate::sim::pathfinding::{PathGrid, SearchEntryQuery, SearchFootEntry};
use crate::sim::world::Simulation;
use crate::util::fixed_math::{SIM_HALF, SIM_ONE, SimFixed};
use crate::util::native_x87::NativeF64Bits;

const FACE_E: u8 = 0x40;
const FACE_W: u8 = 0xC0;
const DIR_E: u8 = 2;

fn corpus() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/locomotor_head_coordinates.json")
}

fn coord(value: &serde_json::Value) -> DriveCoord {
    DriveCoord {
        x: value[0].as_i64().unwrap() as i32,
        y: value[1].as_i64().unwrap() as i32,
        z: value[2].as_i64().unwrap() as i32,
    }
}

fn drive_is_moving(entity: &GameEntity) -> bool {
    crate::sim::movement::motion_query::is_moving(entity, false) == Some(true)
}

/// GSI-06.12 GAP 3: a Drive's Is_Moving (ILocomotion+0x10, `0x004AFB80`)
/// looks at the Drive locomotor's own destination and head-to coords — not
/// at the owner's order. A non-null destination alone means "moving".
#[test]
fn gsi_06_12_drive_is_moving_reads_its_own_destination() {
    let mut entity = drive_entity_at(3, 3);
    assert!(
        !drive_is_moving(&entity),
        "no destination and no head: not moving"
    );

    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_destination(TrackFamily::Drive, Some(DriveCoord::cell(9, 3, 0)))
    );
    assert!(drive_is_moving(&entity));
}

/// With no destination, a null head-to is not moving and a head-to that
/// already equals the owner's exact lepton X/Y is not moving either. Z is
/// deliberately not part of the comparison.
#[test]
fn gsi_06_12_drive_is_moving_compares_head_to_against_the_owner_position() {
    let mut entity = drive_entity_at(3, 3);
    entity.position.set_sub_x_for_test(SimFixed::from_num(128));
    entity.position.set_sub_y_for_test(SimFixed::from_num(128));

    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(3, 3, 0)))
    );
    assert!(
        !drive_is_moving(&entity),
        "head-to at the owner's own cell centre is not moving"
    );

    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(3, 3, 7)))
    );
    assert!(
        !drive_is_moving(&entity),
        "a Z-only difference does not make it moving"
    );

    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(4, 3, 0)))
    );
    assert!(drive_is_moving(&entity));
}

#[test]
fn gsi_13_06_stock_shp_current_speed_preserves_native_truncation() {
    use crate::util::fixed_math::ra2_speed_to_leptons_per_second;

    let stock_ship_speed = ra2_speed_to_leptons_per_second(8);
    assert_eq!(
        owner_current_speed_from_fraction(stock_ship_speed, SimFixed::lit("0.03")),
        0,
        "DLPH/SQD first acceleration step truncates to zero"
    );
    assert_eq!(
        owner_current_speed_from_fraction(stock_ship_speed, SimFixed::lit("0.06")),
        1
    );
    let stock_dron_speed = ra2_speed_to_leptons_per_second(10);
    assert_eq!(
        owner_current_speed_from_fraction(stock_dron_speed, SimFixed::lit("0.03")),
        0,
        "DRON's raw stage 25 still truncates 0.75 to zero"
    );
    assert_eq!(
        owner_current_speed_from_fraction(stock_dron_speed, SIM_ONE),
        25,
        "Accelerates=false DRON uses its full converted type speed"
    );
}

#[test]
fn gsi_13_06_nonterminal_ship_post_stop_process_preserves_clamped_target() {
    use crate::util::fixed_math::ra2_speed_to_leptons_per_second;

    let speed = ra2_speed_to_leptons_per_second(8);
    let mut owner_speed = FootSpeedState::default();
    owner_speed.set_speed_fraction(SIM_HALF);
    let ship =
        ShipLocomotionRuntime::default().with_target_speed_fraction_for_test(SimFixed::lit("0.3"));

    let mut ship = ship;
    for _ in 0..10 {
        let step = track_speed_prefix(
            &prefix(
                true,
                crate::util::fixed_math::ra2_speed_to_leptons_per_frame(8),
                0,
            ),
            || 256,
            ship.target_speed_fraction_native_for_test(),
            owner_speed.native_applied_fraction(),
        );
        ship.set_target_speed_fraction_native_for_test(step.target);
        if let Some(fraction) = step.set_fraction {
            owner_speed.set_speed_fraction_native_bits(fraction.bits());
        }
        assert_eq!(ship.target_speed_fraction(), SimFixed::lit("0.3"));
        assert!(owner_current_speed_from_fraction(speed, owner_speed.applied_fraction()) > 0);
    }

    assert_eq!(owner_speed.applied_fraction(), SimFixed::lit("0.3"));
    assert_eq!(
        owner_current_speed_from_fraction(speed, owner_speed.applied_fraction()),
        6
    );
}

#[test]
fn fresh_heading_gate_and_facing_setter_match_original_native_rows() {
    use crate::sim::movement::track_fresh::fresh_heading_ready;
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/drive_fresh_turn.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 120);
    let mut sub_byte_refusals = 0;
    for row in rows {
        let input = &row["input"];
        let initial = input["initial"].as_u64().unwrap() as u16;
        let direction = input["direction"].as_u64().unwrap() as u8;
        let call = &row["calls"][0];
        let refused = !fresh_heading_ready(initial, direction);
        assert_eq!(refused, call["boundary"] == "turn_then_return", "{input}");
        if refused && initial >> 8 == u16::from(direction) << 5 {
            sub_byte_refusals += 1;
        }
        let rate = input["rate"].as_i64().unwrap();
        if rate < 0 {
            // A supplied raw negative Facing rate is not produced by SetROT.
            continue;
        }
        let mut facing =
            crate::sim::movement::facing_class::FacingClass::new(initial, (rate >> 8) as u8);
        if refused {
            facing.set(u16::from(direction) << 13, 2);
        }
        for call in row["calls"].as_array().unwrap() {
            assert_eq!(
                u64::from(facing.current(call["frame"].as_u64().unwrap() as u32)),
                call["sampled_after"].as_u64().unwrap(),
                "{input}"
            );
        }
    }
    assert_eq!(sub_byte_refusals, 10);
}

/// The exact-facing precondition: the body facing must equal
/// `direction << 13` with zero tolerance.
#[test]
fn gsi_06_13_body_off_the_head_octant_turns_before_any_selection() {
    use crate::sim::movement::track_fresh::fresh_heading_ready;
    assert!(!fresh_heading_ready(u16::from(FACE_W) << 8, DIR_E));
    assert!(!fresh_heading_ready((u16::from(FACE_E) << 8) + 1, DIR_E));
    assert!(fresh_heading_ready(u16::from(FACE_E) << 8, DIR_E));
}

/// `FootClass::Find_Path` (`0x004D3920`) reaches one core search for every
/// Foot class, a Ship's included (`0x006A1EF3`): `0x004CBBA0`, then
/// `AStar_pathfind_search` (`0x0042C900`), whose only gate before
/// `AStar_main_loop` (`0x00429A90`) is its zone ladder. Nothing refuses a
/// goal by its cell planes, so a Ship whose goal's ground is closed under a
/// walkable deck (a structure under the span) is answered by the cell A*.
/// That starts at the Foot's OnBridge height (`+0x8C`, the cell level off a
/// bridge) and, for a non-aircraft, wants a `0x100` goal at `Level + 4`
/// (`0x00429AF9..0x00429B23`), which a surface mover never reaches.
#[test]
fn a_ship_goal_under_a_deck_is_answered_by_the_cell_astar() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::components::DriveCoord;
    use crate::sim::entity_store::EntityStore;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::pathfinding::test_support::PathSearchFailure;
    use crate::sim::pathfinding::{BlockerNeighborCounts, SearchEntryCandidate, WalkableEntry};

    /// The ground-plane receiver, recording the heights the A* asks
    /// about the goal at.
    struct GoalWitness<'a> {
        ground: WalkableEntry<'a>,
        goal_heights: std::cell::RefCell<Vec<i32>>,
    }
    impl SearchFootEntry for GoalWitness<'_> {
        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            if query.candidate == SearchEntryCandidate::CopiedCoord((2, 0)) {
                self.goal_heights.borrow_mut().push(query.path_height);
            }
            self.ground.classify(query)
        }
    }

    // Level-0 surface; (2, 0) carries a deck at level 4 over a closed
    // ground plane.
    let mut grid = PathGrid::test_all_passable(3, 1);
    grid.set_cell_for_test(2, 0, 0, true, false);
    grid.set_blocked(2, 0, true);
    let mut entities = EntityStore::new();
    let mut ship = GameEntity::test_default(1, "DEST", "Americans", 0, 0);
    ship.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
    let id = entities.insert(ship);
    let goal = DriveCoord::cell(2, 0, 0);
    let request =
        crate::sim::movement::movement_tick::FootPathRequest::track(&entities, id, goal, 0, None)
            .expect("live Ship");
    let witness = GoalWitness {
        ground: WalkableEntry::new(&grid),
        goal_heights: Default::default(),
    };
    let counts = BlockerNeighborCounts::new(3, 1);
    let found = request.search(
        goal,
        &entities,
        PathfindingContext {
            path_grid: Some(&grid),
            zone_grid: None,
            resolved_terrain: None,
            playfield_bounds: None,
            blocker_neighbor_counts: Some(counts.view(None)),
        },
        &witness,
        true,
    );

    assert_eq!(
        found,
        Err(MovePathFailure::Search(
            PathSearchFailure::CellSearchExhausted
        )),
        "the cell A* answers the Ship, not a refusal before it"
    );
    assert_eq!(
        *witness.goal_heights.borrow(),
        vec![0],
        "the A* asks about the goal once, at the Ship's surface height"
    );
}

fn native_track_fixture(kind: LocomotorKind, budget: i32) -> (Simulation, TrackInvocation, i32) {
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
    entity.set_category_for_test(EntityCategory::Unit);
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    let head = DriveCoord::cell(10, 9, 0);
    let track = TrackProgress::for_test(0, 0, false, 0);
    if kind == LocomotorKind::Drive {
        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(
                    DriveLocomotionRuntime::default()
                        .with_head_to_for_test(Some(head))
                        .with_track_for_test(track)
                        .with_track_valid_for_test(true)
                ))
        );
    } else {
        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_ship_state_for_test(Some(
                    ShipLocomotionRuntime::default()
                        .with_head_to_for_test(Some(head))
                        .with_track_for_test(track)
                        .with_track_valid_for_test(true)
                ))
        );
    }
    sim.interner = crate::sim::intern::test_interner();
    sim.substrate.entities.insert(entity);
    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    sim.substrate.occupancy = OccupancyGrid::rebuild(&sim.substrate.entities);
    (
        sim,
        TrackInvocation {
            entity_id: 1,
            family: if kind == LocomotorKind::Drive {
                TrackFamily::Drive
            } else {
                TrackFamily::Ship
            },
            active_gate: false,
            retry: false,
        },
        budget,
    )
}

#[test]
fn fresh_retry_terminal_retains_raw_head_for_both_track_families() {
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let (mut sim, invocation, budget) = native_track_fixture(kind, 0);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        let head = DriveCoord {
            x: 10 * 256 + 85,
            y: 10 * 256 + 153,
            z: 731,
        };
        entity.position.set_sub_x_for_test(SimFixed::from_num(85));
        entity.position.set_sub_y_for_test(SimFixed::from_num(154));
        entity.position.set_exact_z_leptons_for_test(Some(104));
        let track = TrackProgress::for_test(
            0, // The zero-XY sentinel is paid separately after all real points.
            drive_track::raw_track_points(1).len() as i32,
            false,
            8,
        );
        if kind == LocomotorKind::Drive {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Drive,
                Some(head)
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Drive,
                track
            ));
        } else {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Ship,
                Some(head)
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Ship,
                track
            ));
        }
        assert_eq!(sim.run_track_points(invocation, budget, None, None), 1);
        let entity = sim.substrate.entities.get(1).unwrap();
        // The terminal SetHeight(0) grounds the retained head XY. The fixture
        // has no map, so that ground is the Dummy cell's level 0.
        assert_eq!(
            crate::sim::movement::ground_pose::position_world_coord(&entity.position),
            DriveCoord { z: 0, ..head }
        );
        assert_eq!(retained_track(entity, kind).turn_index(), -1);
        assert_eq!(retained_track(entity, kind).cursor(), 0);
        assert_eq!(
            crate::sim::movement::track_head::committed_track_head(entity),
            None
        );
        assert_eq!(
            entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .and_then(|s| s.head_to()),
            None
        );
        assert_eq!(
            entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .and_then(|s| s.head_to()),
            None
        );
    }
}

#[test]
fn gsi_04_05_paid_track_point_clears_current_before_same_cell_coordinate_commit() {
    let (mut sim, invocation, budget) = native_track_fixture(LocomotorKind::Drive, 8);
    sim.substrate.raw_cell_occupation.mark_ground(10, 10, 0x20);
    sim.substrate.raw_cell_occupation.mark_ground(10, 9, 0x20);
    let mut paid_commits = 0;
    sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
        if event == TrackWorldEvent::SetCoords {
            paid_commits += 1;
            let entity = sim.substrate.entities.get(id).unwrap();
            assert_eq!((entity.position.rx(), entity.position.ry()), (10, 10));
            assert_eq!(
                sim.substrate.raw_cell_occupation.ground_bits(10, 10) & 0x20,
                0
            );
            assert_eq!(
                sim.substrate.raw_cell_occupation.ground_bits(10, 9) & 0x20,
                0x20
            );
            assert!(!sim.substrate.entities.foot_occupation_enabled(id));
        }
    });
    assert!(paid_commits >= 1, "observe the actual coordinate receiver");
}

#[test]
fn drive_track_each_call_consumes_fresh_native_frame_budget() {
    let (mut sim, invocation, budget) = native_track_fixture(LocomotorKind::Drive, 11);
    sim.run_track_points(invocation, budget, None, None);
    let first = retained_track(sim.substrate.entities.get(1).unwrap(), LocomotorKind::Drive);
    assert_eq!((first.cursor(), first.residual()), (1, 4));
    sim.run_track_points(invocation, budget, None, None);
    let second = retained_track(sim.substrate.entities.get(1).unwrap(), LocomotorKind::Drive);
    assert_eq!((second.cursor(), second.residual()), (3, 1));
}

#[test]
fn fresh_track_pays_point_zero_and_terminal_through_the_production_host() {
    for (budget, expected_cursor, expected_residual, expected_steps) in
        [(168, 23, 7, 23), (169, 0, 6, 24)]
    {
        let (mut sim, invocation, budget) = native_track_fixture(LocomotorKind::Drive, budget);
        assert_eq!(
            sim.run_track_points(invocation, budget, None, None),
            expected_steps
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        let progress = retained_track(entity, LocomotorKind::Drive);
        assert_eq!(progress.cursor(), expected_cursor);
        assert_eq!(progress.residual(), expected_residual);
        if budget == 168 {
            assert_eq!(
                progress.turn_index(),
                0,
                "exactly seven cannot pay the sentinel"
            );
        } else {
            assert_eq!(progress.turn_index(), -1);
            assert_eq!(
                crate::sim::movement::ground_pose::position_world_xy(&entity.position),
                [10 * 256 + 128, 9 * 256 + 128]
            );
            assert_eq!(budget - progress.residual(), 163);
        }
    }
}

#[test]
fn first_process_publishes_raw_head_and_matching_progress_for_drive_and_ship() {
    let corpus = corpus();
    for (kind, family) in [
        (LocomotorKind::Drive, "drive"),
        (LocomotorKind::Ship, "ship"),
    ] {
        let case = corpus["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| {
                let input = &case["input"];
                input["family"] == family
                    && input["operation"] == "fresh"
                    && input["name"] == "noncentered_retained_z"
                    && input["direction"] == 2
            })
            .unwrap();
        let initial = coord(&case["input"]["current"]);
        let expected = coord(&case["output"]);
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
        entity.locomotor = Some(LocomotorState::for_test_kind(kind));
        entity
            .position
            .set_sub_x_for_test(SimFixed::from_num(initial.x % 256));
        entity
            .position
            .set_sub_y_for_test(SimFixed::from_num(initial.y % 256));
        entity.position.set_z_for_test(1); // Deliberately differs from the retained raw Z.
        entity
            .position
            .set_exact_z_leptons_for_test(Some(initial.z));
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=0\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        let grid = crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let id = entity.stable_id();
        sim.substrate.entities.insert(entity);
        let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        sim.substrate
            .entities
            .body_facing_mut_for_test(1)
            .unwrap()
            .snap(0x4000, 0);
        assert!(sim.set_unit_destination(
            1,
            crate::sim::components::NavTargetRef::cell(11, 8),
            &rules,
            true,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        assert!(committed_track_head(sim.substrate.entities.get(1).unwrap()).is_none());
        sim.substrate.occupancy =
            crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
        sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        let head = match kind {
            LocomotorKind::Drive => entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .unwrap()
                .head_to(),
            LocomotorKind::Ship => entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .unwrap()
                .head_to(),
            _ => unreachable!(),
        };
        assert_eq!(head, Some(expected), "{kind:?}");
        assert_eq!(committed_track_head(entity), Some(expected));
        let progress = match kind {
            LocomotorKind::Drive => {
                let state = entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap();
                state.track()
            }
            LocomotorKind::Ship => {
                let state = entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_ship_runtime())
                    .and_then(|r| r.retained())
                    .unwrap();
                state.track()
            }
            _ => unreachable!(),
        };
        assert_eq!(progress.turn_index(), 18);
        assert_eq!(progress.cursor(), 0);
        assert!(!progress.reversed());
    }
}

#[test]
fn destination_change_preserves_the_committed_head() {
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let head = DriveCoord {
        x: 2389,
        y: 2201,
        z: 731,
    };
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_head_to_for_test(Some(head))
            ))
    );
    crate::sim::movement::navcom::set_destination_internal_cell(
        &mut entity,
        (13, 8),
        None,
        0,
        crate::sim::entity_store::ParasiteFacts::default(),
    );
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to(),
        Some(head)
    );
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination(),
        Some(DriveCoord::cell(13, 8, 0))
    );
    crate::sim::movement::navcom::refresh_drive_destination_coord(
        &mut entity,
        crate::sim::entity_store::HotStatus::default(),
        DriveCoord {
            x: 3109,
            y: 2201,
            z: -347,
        },
        None,
        0,
        crate::sim::entity_store::ParasiteFacts::default(),
    );
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to(),
        Some(head)
    );
}

#[test]
fn production_process_admission_uses_valid_selector_independently_of_head() {
    use crate::sim::components::TrackProgress;
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for valid in [false, true] {
            for selector in [-1, 0] {
                for nonnull_head in [false, true] {
                    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
                    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
                    entity.foot_speed.set_speed_fraction(SimFixed::lit("0.25"));
                    let track = {
                        let mut value = TrackProgress::default();
                        value.set_turn_index(selector);
                        value.set_cursor(0);
                        value
                    };
                    let head_to = nonnull_head.then_some(DriveCoord::cell(8, 7, 0));
                    if kind == LocomotorKind::Drive {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .install_drive_state_for_test(Some(
                                    DriveLocomotionRuntime::default()
                                        .with_track_for_test(track)
                                        .with_head_to_for_test(head_to)
                                        .with_track_valid_for_test(valid)
                                        .with_target_speed_fraction_for_test(SimFixed::lit("0.75"))
                                ))
                        );
                    } else {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .install_ship_state_for_test(Some(
                                    ShipLocomotionRuntime::default()
                                        .with_track_for_test(track)
                                        .with_head_to_for_test(head_to)
                                        .with_track_valid_for_test(valid)
                                        .with_target_speed_fraction_for_test(SimFixed::lit("0.75"))
                                ))
                        );
                    }
                    let mut sim = crate::sim::world::Simulation::new();
                    sim.interner = crate::sim::intern::test_interner();
                    sim.substrate.entities.insert(entity);
                    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
                    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
                    status
                        .lifecycle_mut_for_test()
                        .set_cell_marked_for_test(true);
                    sim.substrate
                        .entities
                        .mover_facts_mut_for_test(1)
                        .unwrap()
                        .set_drive_accelerates_for_test(false);
                    let grid = PathGrid::new(20, 20);
                    // A non-null head away from the owner is Is_Moving, so the
                    // fresh arm's Process_Movement runs and returns at its null
                    // destination (0x4B26D0).
                    let rules = crate::rules::ruleset::RuleSet::from_ini(
                        &crate::rules::ini_parser::IniFile::from_str(
                            "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=0\n",
                        ),
                    )
                    .unwrap();
                    sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
                        .unwrap();
                    let entity = sim.substrate.entities.get(1).unwrap();
                    assert_eq!(
                        entity.foot_speed.applied_fraction(),
                        // Drive4B0828 / Ship69FEF0 clear a fully empty mover
                        // at the common tail even after its active prefix ran.
                        // Head/selector admission remains independent; a
                        // retained head suppresses that later rest write.
                        SimFixed::lit(if !nonnull_head {
                            "0"
                        } else if valid && selector != -1 {
                            "0.75"
                        } else {
                            "0.25"
                        }),
                        "{kind:?} valid={valid} selector={selector} head={nonnull_head}"
                    );
                }
            }
        }
    }
}

fn prefix(accelerates: bool, raw_type_speed: i32, slowdown_distance: i32) -> TrackSpeedPrefix {
    TrackSpeedPrefix {
        accelerates,
        unit_passive: false,
        selector: 0,
        raw_type_speed,
        accel: NativeF64Bits::from_bits(0x3f9e_b851_eb85_1eb8),
        decel: NativeF64Bits::from_bits(0x3f60_624d_d2f1_a9fc),
        slowdown_distance,
        sinking: false,
        crush_slowdown: false,
        crush_slowdown_multiplier: CRUSH_SLOWDOWN_CAP,
        skip_crush_slowdown: false,
    }
}

fn drive_entity_at(rx: u16, ry: u16) -> GameEntity {
    let mut entity = GameEntity::test_default(1, "HARV", "Americans", rx, ry);
    entity.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ),
    );
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .ensure_installed_track_state()
    );
    entity
}

fn retained_track(entity: &GameEntity, kind: LocomotorKind) -> TrackProgress {
    if kind == LocomotorKind::Drive {
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track()
    } else {
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track()
    }
}
