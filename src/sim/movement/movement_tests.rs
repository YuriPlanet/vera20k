//! Movement integration tests — verifies ground movement, repath behavior, blocked handling,
//! stuck recovery, and infantry sub-cell mechanics using minimal simulation setups.

use super::track_head::committed_track_head;

use super::*;
use crate::map::entities::EntityCategory;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO, SimFixed};

// --- Facing calculation tests ---
// Computed deltas use the high byte of the active-retail 65,534-scale word.

/// A Drive route through a tube: the track to the entrance ends, and the
/// same Process's Process_Track(1) takes the tube word
/// ([`crate::sim::movement::tube_movement::track_tube_head`],
/// `0x004B1297..0x004B148E`). TubeMovement then carries the unit to the exit
/// (`0x007359F0`), its destination: the
/// exit's NavCom test scatters it off that Cell (`0x00736005..0x00736028`).
#[test]
fn ordinary_drive_retires_selector_before_entering_an_explicit_tube() {
    use crate::map::tube_facts::{TubeFact, TubeId};
    use crate::rules::terrain_rules::LandType;
    use crate::sim::pathfinding::zone_map::ZoneGrid;

    let mut cells: Vec<_> = (0..7).map(|x| drivable_slope_cell(x, 0, 0)).collect();
    cells[1].land_type = LandType::Tunnel.as_index();
    cells[1].tube_index = Some(TubeId(0));
    // Direction-8 Unit admission at 73F218 reads the exit mouth's own tube.
    cells[5].land_type = LandType::Tunnel.as_index();
    cells[5].tube_index = Some(TubeId(1));
    // The exit opens east onto (6, 0). The westward side faces into the tunnel.
    for cell in &mut cells[2..4] {
        cell.ground_walk_blocked = true;
        cell.base_ground_walk_blocked = true;
    }
    let terrain = ResolvedTerrainGrid::from_cells_with_tubes(
        7,
        1,
        cells,
        vec![
            TubeFact::explicit((1, 0), (5, 0), 2, vec![2; 4]),
            TubeFact::explicit((5, 0), (1, 0), 6, vec![6; 4]),
        ],
    );
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let zones =
        ZoneGrid::build_with_native_bridge_geometry(&grid, &terrain, &[], 7, 1, Some((7, 1)));
    let mut sim = Simulation::with_seed(71);
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 0, 0);
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_type_ref_for_test(sim.intern("MTNK"));
    entity.set_category_for_test(EntityCategory::Unit);
    entity.body_facing.snap(0x4000, 0);
    entity.locomotor = Some(make_drive_loco_for_test());
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(Default::default()))
    );
    entity.mover_facts.set_drive_accelerates_for_test(false);
    sim.substrate.entities.insert(entity);
    assert!(matches!(
        sim.reveal(1),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    {
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        super::navcom::set_destination_internal_cell(entity, (5, 0), Some(&terrain), 0);
        crate::sim::movement::DestinationTiming::new(0, 60).accept(entity);
    }
    // Unit741970 accepts without a route; the first Process requests it.
    let accepted = sim.substrate.entities.get(1).unwrap();
    assert!(
        accepted
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty()
    );
    assert!(committed_track_head(accepted).is_none());
    *sim.map.resolved_terrain = Some(terrain.clone());
    *sim.map.zone_grid = Some(zones.clone().into());
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let rules = drive_type_rules();
    sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
        .expect("Process commits the ordinary segment before the tube entrance");
    let accepted = sim.substrate.entities.get(1).unwrap();
    // Find_Path installed (0,0)->(1,0)->tube->(5,0); the fresh head
    // acceptance popped the east word and re-referenced at the head cell.
    assert_eq!(accepted.navigation.path_replay().directions(), [2, 8]);
    assert_eq!(
        accepted.navigation.path_replay().remaining_directions(),
        [8]
    );
    assert_eq!(
        accepted.navigation.path_replay().reference_cell(),
        Some((1, 0))
    );
    assert_eq!(movement_goal_cell(accepted), Some((5, 0)));
    assert!(committed_track_head(accepted).is_some());
    assert!(
        accepted
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track()
            .turn_index()
            >= 0
    );

    let mut entry_frame = None;
    for frame in 1..160 {
        sim.session.set_binary_frame_for_test(frame);
        sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        if let Some(tube) = entity.low_bridge_tube_state {
            // Terminal4B22AF->4B1F5C writes residual and returns AL=0 at
            // 4B25F9; the outer Process continues into Process_Movement
            // (0x4B0647) and Process_Track(1) (0x4B0AAA), whose direction-8
            // admission 4B12xx enters the tube in the SAME Process.
            assert!(
                committed_track_head(entity).is_none(),
                "ordinary curve retires before tube ownership"
            );
            assert_eq!(
                entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap()
                    .track()
                    .turn_index(),
                -1
            );
            assert_eq!((entity.position.rx(), entity.position.ry()), (1, 0));
            assert_eq!(tube.cursor(), 0);
            assert_eq!(entity.navigation.path_replay().cursor(), 2);
            assert_eq!(
                entity.navigation.path_replay().reference_cell(),
                Some((1, 0))
            );
            assert_eq!(
                entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap()
                    .head_to(),
                Some(DriveCoord {
                    x: 1408,
                    y: 128,
                    z: 0
                })
            );
            assert!(
                entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap()
                    .track_valid()
            );
            assert!(
                entity
                    .navigation
                    .path_replay()
                    .remaining_directions()
                    .is_empty()
            );
            assert!(!entity.lifecycle.cell_marked());
            assert!(!sim.substrate.occupancy.contains_entity(1, 0, 1));
            entry_frame = Some(frame);
            break;
        }
        assert!(
            committed_track_head(entity).is_some(),
            "the curve cannot retire without the same Process entering the tube"
        );
        assert!(
            entity.position.rx() <= 1,
            "tube steps cannot become ordinary ground curves"
        );
    }
    let Some(entry_frame) = entry_frame else {
        let entity = sim.substrate.entities.get(1).unwrap();
        panic!(
            "ordinary move did not hand movement to the tube: position={:?}, track={:?}, runtime={:?}",
            entity.position,
            entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .map(|d| d.track()),
            entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .cloned()
        );
    };

    for frame in entry_frame + 1..entry_frame + 400 {
        sim.session.set_binary_frame_for_test(frame);
        sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        if sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .low_bridge_tube_state
            .is_none()
        {
            break;
        }
    }
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(
        entity.low_bridge_tube_state.is_none(),
        "the unit left the tube"
    );
    assert_eq!(
        crate::sim::movement::ground_pose::position_world_coord(&entity.position),
        DriveCoord::cell(5, 0, 0)
    );
    assert!(entity.lifecycle.cell_marked());
    assert!(sim.substrate.occupancy.contains_entity(5, 0, 1));
    assert_eq!(entity.foot_speed.applied_fraction(), SIM_ONE);
    let nav_com = entity.navigation.nav_com();
    assert!(
        matches!(nav_com, Some(NavTargetRef::Cell { .. }))
            && nav_com != Some(NavTargetRef::Cell { rx: 5, ry: 0 }),
        "the Scatter gave it a nearby cell: {nav_com:?}"
    );

    // The exit leaves HeadTo at the exit centre with its valid byte set and
    // no track selected; the next Processes drive on from there. This
    // fixture's playfield reaches past its one-row map, so the Scatter's
    // cell may lie off the grid: a fresh SetDestination (the setter the
    // Scatter calls) sends the unit out through its east-facing opening. Unit
    // Can_Enter_Cell (73F24B..73F2ED) refuses the westward cell inside.
    assert!(sim.set_unit_destination(
        1,
        NavTargetRef::cell(6, 0),
        &rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    let exit_frame = sim.session.binary_frame();
    let arrived = (exit_frame + 1..exit_frame + 300).any(|frame| {
        sim.session.set_binary_frame_for_test(frame);
        sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        (entity.position.rx(), entity.position.ry()) == (6, 0)
    });
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(
        arrived,
        "the unit drove off the exit to (6, 0): position={:?}, nav={:?}, path={:?}, head={:?}",
        entity.position,
        entity.navigation.nav_com(),
        entity.navigation.path_replay().remaining_directions(),
        committed_track_head(entity)
    );
}

// --- Movement tick tests ---

#[test]
fn test_drive_arrival_clears_navcom_same_tick() {
    let mut entities = EntityStore::new();

    let mut e = GameEntity::test_default(1, "HTNK", "Americans", 0, 0);
    e.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    e.mover_facts.set_drive_accelerates_for_test(false);
    // One live speed lepton plus residual7 pays the terminal point: the
    // rules-less type speed (10 leptons a frame) at Foot+578 0.15.
    let one_lepton = SimFixed::lit("0.15");
    e.foot_speed.set_speed_fraction(one_lepton);
    assert_eq!(
        crate::sim::movement::owner_current_speed(&e, None, 1.0, &Default::default()),
        1
    );
    e.navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(0, 0)));
    assert!(
        e.locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_destination_for_test(Some(crate::sim::components::DriveCoord::cell(
                        0, 0, 0
                    )))
                    .with_head_to_for_test(Some(crate::sim::components::DriveCoord::cell(0, 0, 0)))
                    .with_track_valid_for_test(true)
                    .with_target_speed_fraction_for_test(one_lepton)
                    .with_track_for_test({
                        let mut value = crate::sim::components::TrackProgress::default();
                        value.set_turn_index(0);
                        value.set_cursor(drive_track::raw_track_points(1).len() as i32);
                        value.set_residual(7);
                        value
                    })
            ))
    );
    e.lifecycle.set_in_limbo_for_test(false);
    entities.insert(e);

    // A track that ends at the owner destination stops immediately: the owner
    // destination pair clears on the SAME movement tick, not a deferred pass.
    tick_movement(&mut entities, &mut test_interner());
    let entity = entities.get(1).expect("entity exists");
    assert!(crate::sim::movement::motion_query::is_moving(&entity) != Some(true));
    assert_eq!(entity.navigation.nav_com(), None);
    assert!(!entity.navigation.pending_destination_setter());
    let drive = entity
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .expect("drive state");
    assert_eq!(drive.head_to(), None);
    assert!(!drive.track_valid());
    assert_eq!(drive.track().turn_index(), -1);
    assert_eq!(drive.track().cursor(), 0);
    assert_eq!(drive.destination(), None);
}

/// The fixture Drive types: a Unit's Process reads its type. Match the
/// explicitly tracked locomotor and terrain supplied by these controls.
fn drive_type_rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=HTNK\n1=MTNK\n2=DRIVE\n[HTNK]\nSpeed=6\nSpeedType=Track\n[MTNK]\nSpeed=6\nSpeedType=Track\n[DRIVE]\nSpeed=6\nSpeedType=Track\n",
    ))
    .unwrap()
}

fn gsi_04_05_tick_production_movement(
    sim: &mut Simulation,
    path_grid: Option<&PathGrid>,
    native_frame: u32,
) {
    sim.session.set_tick_for_test(u64::from(native_frame));
    sim.session.set_binary_frame_for_test(native_frame);
    sim.process_ground_locomotor_for_test(1, Some(&drive_type_rules()), path_grid, None)
        .unwrap();
}

#[test]
fn walk_path_timer_waits_without_double_aging_or_losing_owner_state() {
    use crate::sim::components::FootPathRuntime;
    use crate::sim::timer::CdTimer;

    let grid = PathGrid::test_all_passable(30, 30);
    // The Infantry setter's accepted tail at a supplied frame and delay: the
    // path word cleared, then Walk Move_To with the cell's coordinate.
    let order = |sim: &mut Simulation, cell: (u16, u16), timing: DestinationTiming| {
        let entities = &mut sim.substrate.entities;
        entities
            .get_mut(1)
            .unwrap()
            .navigation
            .path_replay_mut()
            .clear_live_head();
        assert!(prepare_walk_destination(
            entities,
            1,
            (
                NavTargetRef::cell(cell.0, cell.1),
                target_cell_coord(cell.0, cell.1, None),
            ),
            None,
            timing,
        ));
    };
    for (timer, frame) in [
        (CdTimer::started(100, 9), 108),
        (CdTimer::from_raw(-1, -7), 100),
        (CdTimer::started(i32::MAX - 2, 9), i32::MIN as u32 + 2),
    ] {
        let mut sim = Simulation::with_seed(41);
        let mut actor = GameEntity::test_default(1, "E1", "Americans", 10, 10);
        actor.set_owner_for_test(sim.intern("Americans"));
        actor.set_type_ref_for_test(sim.intern("E1"));
        actor.set_category_for_test(EntityCategory::Infantry);
        actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        sim.substrate.entities.insert(actor);
        assert!(matches!(
            sim.reveal(1),
            crate::sim::world::RevealOutcome::Revealed { .. }
        ));
        order(&mut sim, (20, 10), DestinationTiming::new(100, 60));
        let mut retained = FootPathRuntime::at_frame(0);
        retained.set_movement_timer_for_test(timer);
        retained.set_blocked_timer_for_test(CdTimer::started(100, 60));
        retained.set_path_blocked_for_test(true);
        retained.set_retries_left_for_test(u32::MAX);
        let actor = sim.substrate.entities.get_mut(1).unwrap();
        actor.navigation.set_path_runtime_for_test(retained);
        let position = actor.position;
        let rng = sim.scenario_rng.logical_state();
        // A hut Scatter Process and an ordinary Process can share a frame.
        // Native75AF3C..55 tests a nonzero signed remainder, not a decrement.
        for _ in 0..2 {
            gsi_04_05_tick_production_movement(&mut sim, Some(&grid), frame);
            let actor = sim.substrate.entities.get(1).unwrap();
            assert_eq!(actor.navigation.path_runtime().clone(), retained);
            assert_eq!(
                serde_json::to_value(actor.position).unwrap(),
                serde_json::to_value(position).unwrap()
            );
            assert!(
                actor
                    .navigation
                    .path_replay()
                    .remaining_directions()
                    .is_empty()
            );
            assert!(actor.locomotor.as_ref().unwrap().step_head().is_none());
            assert_eq!(sim.scenario_rng.logical_state(), rng);
        }

        // Native null setter writes persistent timers; the next accepted order
        // must not recreate or truncate the dword count.
        sim.session.set_binary_frame_for_test(200);
        assert!(
            sim.set_infantry_null_destination(1, crate::rules::ruleset::RuleSet::empty_for_test())
        );
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            actor.navigation.path_runtime().movement_timer(),
            CdTimer::started(200, 0)
        );
        assert_eq!(
            actor.navigation.path_runtime().blocked_timer(),
            CdTimer::started(200, 60)
        );
        assert!(!actor.navigation.path_runtime().path_blocked());
        assert_eq!(actor.navigation.path_runtime().retries_left(), u32::MAX);
        order(&mut sim, (21, 10), DestinationTiming::new(201, 22));
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            actor.navigation.path_runtime().movement_timer(),
            CdTimer::started(201, 0)
        );
        assert_eq!(
            actor.navigation.path_runtime().blocked_timer(),
            CdTimer::started(201, 22)
        );
        assert_eq!(actor.navigation.path_runtime().retries_left(), u32::MAX);
        assert_eq!(
            actor.locomotor.as_ref().unwrap().walk_destination_cell(),
            Some((21, 10))
        );
    }
}

fn drive_ship_slope_process_tick(
    sim: &mut Simulation,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    native_frame: u32,
) {
    *sim.map.resolved_terrain = Some(terrain.clone());
    crate::sim::arena_fixture::supply_native_map(sim);
    gsi_04_05_tick_production_movement(sim, None, native_frame);
}

fn slope_cell(rx: u16, slope_type: u8) -> crate::map::resolved_terrain::ResolvedTerrainCell {
    slope_cell_at(rx, 0, slope_type)
}

fn slope_cell_at(
    rx: u16,
    ry: u16,
    slope_type: u8,
) -> crate::map::resolved_terrain::ResolvedTerrainCell {
    crate::map::resolved_terrain::ResolvedTerrainCell {
        slope_type,
        ..drive_speed_test_cell(rx, ry, Default::default())
    }
}

/// A slope cell with a clear Track row, for a Drive that moves across it.
fn drivable_slope_cell(
    rx: u16,
    ry: u16,
    slope_type: u8,
) -> crate::map::resolved_terrain::ResolvedTerrainCell {
    let clear = crate::rules::terrain_rules::SpeedCostProfile {
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        ..Default::default()
    };
    crate::map::resolved_terrain::ResolvedTerrainCell {
        slope_type,
        base_speed_costs: clear,
        ..drive_speed_test_cell(rx, ry, clear)
    }
}

#[test]
fn drive_ship_slope_process_samples_stationary_retargets_and_keeps_rng() {
    let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        2,
        1,
        vec![slope_cell(0, 5), slope_cell(1, 11)],
    );
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut sim = Simulation::with_seed(0x510fe);
        let mut entity = GameEntity::test_default(1, "SLOPE", "Americans", 0, 0);
        entity.set_owner_for_test(sim.intern("Americans"));
        entity.set_type_ref_for_test(sim.intern("SLOPE"));
        entity.locomotor = Some(LocomotorState::for_test_kind_at_frame(kind, 2));
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .active_slope_transition_mut()
            .unwrap()
            .snap(2, 2);
        sim.substrate.entities.insert(entity);
        let rng_before = sim.scenario_rng.logical_state();

        drive_ship_slope_process_tick(&mut sim, &terrain, 10);
        let first = crate::sim::movement::slope_transition::state_for_entity(
            sim.substrate.entities.get(1).unwrap(),
        )
        .unwrap()
        .hash_fields();
        assert_eq!(first, (2, 5, 10, 3));
        drive_ship_slope_process_tick(&mut sim, &terrain, 11);
        assert_eq!(
            crate::sim::movement::slope_transition::state_for_entity(
                sim.substrate.entities.get(1).unwrap()
            )
            .unwrap()
            .hash_fields(),
            first,
            "equal stationary Process is a complete no-write"
        );

        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .position
            .set_rx_for_test(1);
        drive_ship_slope_process_tick(&mut sim, &terrain, 12);
        assert_eq!(
            crate::sim::movement::slope_transition::state_for_entity(
                sim.substrate.entities.get(1).unwrap()
            )
            .unwrap()
            .hash_fields(),
            (5, 11, 12, 3),
            "mid-transition retarget starts from the prior target slope"
        );
        assert_eq!(sim.scenario_rng.logical_state(), rng_before);
    }
}

#[test]
fn drive_slope_tracks_the_surface_on_and_below_a_high_bridge() {
    use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
    use crate::sim::movement::slope_transition::{SlopeRenderPhase, state_for_entity};

    let mut terrain =
        crate::map::resolved_terrain::test_grid(3, 3, |rx, ry| drivable_slope_cell(rx, ry, 9));
    terrain.apply_runtime_bridge_mark_stamp(
        BridgeFlagStamp::new((1, 1), 0, true),
        BridgeStampFamily::Nesw,
    );
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "DRIVE", "Americans", 1, 1);
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_type_ref_for_test(sim.intern("DRIVE"));
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    sim.substrate.entities.insert(entity);

    let slope = |sim: &Simulation, frame| {
        state_for_entity(sim.substrate.entities.get(1).unwrap())
            .unwrap()
            .render_phase(frame)
    };
    drive_ship_slope_process_tick(&mut sim, &terrain, 10);
    assert_eq!(
        slope(&sim, 13),
        SlopeRenderPhase::Stable(9),
        "ground under the deck"
    );

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_on_bridge(true);
    drive_ship_slope_process_tick(&mut sim, &terrain, 14);
    assert_eq!(
        slope(&sim, 14),
        SlopeRenderPhase::Stable(0),
        "the elevated deck"
    );

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_on_bridge(false);
    drive_ship_slope_process_tick(&mut sim, &terrain, 15);
    assert_eq!(
        slope(&sim, 15),
        SlopeRenderPhase::Transition {
            from_slope: 0,
            to_slope: 9,
            phase_num: 0,
            phase_den: 3,
        }
    );
}

#[test]
fn drive_slope_boundary_is_detected_on_process_after_forced_track_crossing() {
    let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        1,
        2,
        vec![drivable_slope_cell(0, 0, 4), drivable_slope_cell(0, 1, 10)],
    );
    let mut sim = Simulation::with_seed(4);
    let mut entity = GameEntity::test_default(1, "DRIVE", "Americans", 0, 0);
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_type_ref_for_test(sim.intern("DRIVE"));
    entity.locomotor = Some(LocomotorState::for_test_kind_at_frame(
        LocomotorKind::Drive,
        0,
    ));
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(Default::default()))
    );
    sim.substrate.entities.insert(entity);
    assert!(matches!(
        sim.reveal(1),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .active_slope_transition_mut()
        .unwrap()
        .snap(4, 0);
    let rules = forced_drive_rules("DRIVE", 5);
    *sim.map.resolved_terrain = Some(terrain.clone());
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    assert!(force_track(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        1,
        0x47,
        DriveCoord { x: 0, y: 256, z: 0 },
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .foot_speed
        .set_speed_fraction(SIM_ONE);

    let crossing_frame = (40..120)
        .find(|frame| {
            sim.session.set_binary_frame_for_test(*frame);
            sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
                .unwrap();
            sim.substrate.entities.get(1).unwrap().position.ry() == 1
        })
        .expect("forced track crosses into the adjacent cell");
    assert_eq!(
        crate::sim::movement::slope_transition::state_for_entity(
            sim.substrate.entities.get(1).unwrap()
        )
        .unwrap()
        .hash_fields(),
        (4, 4, 0, 0),
        "the crossing frame samples before the forced track advances"
    );
    sim.session.set_binary_frame_for_test(crossing_frame + 1);
    sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
        .unwrap();
    assert_eq!(
        crate::sim::movement::slope_transition::state_for_entity(
            sim.substrate.entities.get(1).unwrap()
        )
        .unwrap()
        .hash_fields(),
        (4, 10, (crossing_frame + 1) as i32, 3)
    );
}

#[test]
fn drive_ship_slope_process_uses_foot_class_boundary_not_object_speed_or_art() {
    let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        1,
        1,
        vec![slope_cell(0, 12)],
    );
    for (category, kind, expected) in [
        (EntityCategory::Unit, LocomotorKind::Drive, 12),
        (EntityCategory::Unit, LocomotorKind::Ship, 12),
        (EntityCategory::Infantry, LocomotorKind::Drive, 12),
        (EntityCategory::Aircraft, LocomotorKind::Ship, 12),
        (EntityCategory::Structure, LocomotorKind::Drive, 0),
    ] {
        let mut sim = Simulation::new();
        let mut entity = GameEntity::test_default(1, "MODDED", "Americans", 0, 0);
        entity.set_owner_for_test(sim.intern("Americans"));
        entity.set_type_ref_for_test(sim.intern("MODDED"));
        entity.set_category_for_test(category);
        entity.locomotor = Some(LocomotorState::for_test_kind(kind));
        sim.substrate.entities.insert(entity);

        drive_ship_slope_process_tick(&mut sim, &terrain, 7);
        let state = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .active_slope_transition()
            .unwrap();
        assert_eq!(state.hash_fields().1, expected, "{category:?} {kind:?}");
    }
}

#[test]
fn entry_active_tube_excludes_drive_slope_process_for_the_whole_turn() {
    let terrain =
        crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(1, 1, vec![slope_cell(0, 9)]);
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "DRIVE", "Americans", 0, 0);
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_type_ref_for_test(sim.intern("DRIVE"));
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    entity.low_bridge_tube_state = Some(
        crate::sim::movement::tube_movement::LowBridgeTubeMovementState::for_test(
            crate::map::tube_facts::TubeId(0),
            0,
            DriveCoord::cell(0, 0, 0),
        ),
    );
    sim.substrate.entities.insert(entity);

    drive_ship_slope_process_tick(&mut sim, &terrain, 30);
    assert_eq!(
        crate::sim::movement::slope_transition::state_for_entity(
            sim.substrate.entities.get(1).unwrap()
        )
        .unwrap()
        .hash_fields(),
        (0, 0, 0, 0)
    );
}

#[test]
fn walk_arrival_keeps_list_order_and_snapshot_continuation() {
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::rules::terrain_rules::SpeedCostProfile;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::snapshot::GameSnapshot;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [E1]\nStrength=100\nSpeed=4\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nSpeedType=Foot\n",
    ))
    .unwrap();
    let terrain = ResolvedTerrainGrid::from_cells(
        6,
        3,
        (0..3)
            .flat_map(|ry| {
                (0..6).map(move |rx| {
                    let costs = SpeedCostProfile {
                        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
                        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
                        ..Default::default()
                    };
                    let mut cell = drive_speed_test_cell(rx, ry, costs);
                    cell.base_speed_costs = costs;
                    cell
                })
            })
            .collect(),
    );
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut sim = Simulation::with_seed(0xc311_a771);
    sim.install_resolved_terrain_for_new_map(terrain.clone());
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    // Full publication reads Map Size from the bridge-runtime map owner, even
    // for an empty bridge set. Preserve this non-square fixture's 6x3 geometry.
    *sim.map.bridge_state = Some(
        crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain_with_map_size(
            &terrain,
            true,
            rules.bridge_rules.strength,
            map_size_diamond(sim.playfield_bounds(), sim.playfield_size_height()).unwrap(),
        ),
    );
    // Publish after supplying map geometry, matching the native load phase.
    assert!(sim.rebuild_dynamic_navigation(&rules));
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let walker = sim
        .spawn_object_at_height("E1", "Americans", 1, 1, 0, 0, &rules)
        .unwrap();
    assert_eq!(
        walker, 1,
        "the production movement fixture visits this object"
    );
    let resident = sim
        .spawn_object_at_height("E1", "Americans", 2, 1, 0, 0, &rules)
        .unwrap();
    assert_eq!(
        sim.substrate
            .entities
            .get(walker)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .active_kind(),
        LocomotorKind::Walk,
    );
    assert_eq!(
        sim.assign_infantry_destination(
            walker,
            NavTargetRef::cell(4, 1),
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        Ok(true)
    );
    let walk_tick = |sim: &mut Simulation, frame: u32| {
        sim.session.set_tick_for_test(u64::from(frame));
        sim.session.set_binary_frame_for_test(frame);
        sim.process_ground_locomotor_for_test(walker, Some(&rules), Some(&grid), None)
            .unwrap();
    };
    let initial_cell = (1, 1);
    let mut previous_cell = initial_cell;
    // Native Infantry admission shares the resident's cell on a free
    // sub-cell; each accepted arrival prepends the walker to its new cell.
    let mut snapshotted = false;
    let mut restored: Option<Simulation> = None;
    let mut trace = Vec::new();
    for frame in 0..400 {
        let before_generation = sim.substrate.occupancy.generation();
        let before_route = sim
            .substrate
            .entities
            .get(walker)
            .unwrap()
            .navigation
            .path_replay()
            .clone();
        walk_tick(&mut sim, frame);
        if let Some(loaded) = restored.as_mut() {
            walk_tick(loaded, frame);
            assert_eq!(
                loaded.state_hash(),
                sim.state_hash(),
                "restored frame {frame}"
            );
            assert_eq!(
                loaded.scenario_rng.logical_state(),
                sim.scenario_rng.logical_state()
            );
        }
        let entity = sim.substrate.entities.get(walker).unwrap();
        let cell = (entity.position.rx(), entity.position.ry());
        assert!(sim.substrate.occupancy.contains_entity(2, 1, resident));
        if cell != previous_cell {
            assert!(!sim.substrate.occupancy.contains_entity(
                previous_cell.0,
                previous_cell.1,
                walker
            ));
            let occupants = sim.substrate.occupancy.get(cell.0, cell.1).unwrap();
            let own_entry = occupants
                .iter_layer(MovementLayer::Ground)
                .find(|entry| entry.entity_id == walker)
                .unwrap();
            assert_eq!(own_entry.sub_cell, entity.sub_cell());
            assert_eq!(
                occupants.first_on_layer(MovementLayer::Ground),
                Some(walker)
            );
            if !snapshotted {
                snapshotted = true;
                let bytes = GameSnapshot::save(&sim, 0, 0, "arrival", 0);
                let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
                assert_eq!(
                    loaded
                        .map
                        .bridge_state
                        .as_ref()
                        .unwrap()
                        .native_zone_source_size(),
                    sim.map
                        .bridge_state
                        .as_ref()
                        .unwrap()
                        .native_zone_source_size(),
                );
                retain_process_state_for_load(
                    &mut loaded.substrate.raw_cell_occupation,
                    &mut loaded.session,
                    &mut loaded.main_rng,
                    &mut loaded.mapgen_rng,
                    &mut loaded.map.resolved_terrain,
                    &mut loaded.map.shared_cell_dummy,
                    crate::sim::world::SnapshotProcessState::Live(&sim),
                );
                loaded.restore_after_snapshot_load().unwrap();
                loaded.resolve_type_handles(&rules);
                assert!(
                    loaded
                        .map
                        .zone_grid
                        .as_ref()
                        .unwrap()
                        .is_native_load_pending()
                );
                loaded.rebuild_caches_after_load(
                    terrain.clone(),
                    sim.terrain_speed_config().clone(),
                    &rules,
                );
                assert!(loaded.rebuild_dynamic_navigation(&rules));
                assert!(
                    !loaded
                        .map
                        .zone_grid
                        .as_ref()
                        .unwrap()
                        .is_native_load_pending()
                );
                let loaded_entries: Vec<_> = loaded
                    .substrate
                    .occupancy
                    .get(cell.0, cell.1)
                    .unwrap()
                    .iter_layer(MovementLayer::Ground)
                    .map(|entry| (entry.entity_id, entry.sub_cell))
                    .collect();
                let entries: Vec<_> = occupants
                    .iter_layer(MovementLayer::Ground)
                    .map(|entry| (entry.entity_id, entry.sub_cell))
                    .collect();
                assert_eq!(
                    loaded_entries, entries,
                    "serialized entry order rebuilds the live list"
                );
                // Full Scenario deserialization intentionally applies Seed(0)
                // (see GameSnapshot::load_unchecked). Compare reconstructed
                // movement with the retained state under that same reload
                // rule, rather than asserting uninterrupted RNG continuity.
                assert_eq!(
                    loaded.scenario_rng.logical_state(),
                    SimRng::new(0).logical_state()
                );
                *sim.scenario_rng = SimRng::new(0);
                assert_eq!(loaded.state_hash(), sim.state_hash());
                assert!(loaded.substrate.occupancy.contains_entity(2, 1, resident));
                restored = Some(loaded);
            }
            previous_cell = cell;
        } else if sim.substrate.occupancy.generation() != before_generation {
            // Walk's completed-head corridor 75BD70 performs Mark REMOVE/PUT
            // even when the polar step already entered this cell.
            assert_eq!(sim.substrate.occupancy.generation(), before_generation + 2);
            // 75BD89 consumes the completed head's Foot+5E0 word, if any.
            assert!(
                before_route.remaining_directions().is_empty()
                    || entity.navigation.path_replay().cursor() > before_route.cursor()
            );
        }
        trace.push((
            frame,
            cell,
            crate::sim::movement::ground_pose::position_world_xy(&entity.position),
            entity.sub_cell(),
            sim.scenario_rng.state(),
            entity.locomotor.as_ref().and_then(|l| l.step_head()),
            entity.navigation.path_replay().clone(),
        ));
        if crate::sim::movement::motion_query::is_moving(&entity) != Some(true) {
            break;
        }
    }
    assert!(
        snapshotted,
        "the walker never arrived in a new cell; trace={trace:?}"
    );
    assert_eq!(previous_cell, (4, 1), "trace={trace:#?}");
    assert_ne!(
        crate::sim::movement::motion_query::is_moving(sim.substrate.entities.get(walker).unwrap()),
        Some(true)
    );
    println!("cell-arrival Infantry frames: {trace:?}");
}

fn forced_drive_rules(name: &str, speed: u32) -> crate::rules::ruleset::RuleSet {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0={name}\n[{name}]\nStrength=100\nSpeed={speed}\nAccelerates=no\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nSpeedType=Track\n"
    ))).unwrap()
}

#[test]
fn forced_track_object_turn_relinks_each_committed_cell() {
    let rules = forced_drive_rules("CMIN", 5);
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let mut entity = GameEntity::test_default(1, "CMIN", "Americans", 13, 11);
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_type_ref_for_test(sim.intern("CMIN"));
    entity.set_category_for_test(EntityCategory::Unit);
    entity.locomotor = Some(make_drive_loco_for_test());
    entity.mover_facts.set_drive_accelerates_for_test(false);
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default().with_track_for_test({
                    let mut value = crate::sim::components::TrackProgress::default();
                    value.set_residual(5);
                    value
                })
            ))
    );
    sim.substrate.entities.insert(entity);
    assert!(matches!(
        sim.reveal_entity_with_rules(1, &rules),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .cached_spatial_threat()
            .is_some()
    );
    let head = DriveCoord {
        x: 13 * 256,
        y: 12 * 256,
        z: 0,
    };
    // Unlimbo runs Foot idle's speed(0) receiver. This force-track fixture's
    // paid speed is prior state at Force_Track, after ordinary placement.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .foot_speed
        .set_speed_fraction(SimFixed::lit("0.25"));
    assert!(force_track(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        1,
        0x47,
        head,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(entity.foot_speed.applied_fraction(), SimFixed::lit("0.25"));
    let drive = entity
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .unwrap();
    assert_eq!(drive.destination(), Some(head));
    assert_eq!(drive.head_to(), Some(head));
    assert_eq!(drive.track().turn_index(), 0x47);
    assert_eq!(drive.track().cursor(), 0);
    assert_eq!(drive.track().residual(), 5);
    assert!(drive.track_valid());
    assert!(sim.substrate.occupancy.contains_entity(13, 11, 1));
    assert!(!sim.substrate.occupancy.contains_entity(13, 12, 1));
    let mut previous_cell = (13, 11);
    let mut crossed = false;
    for frame in 0..128 {
        sim.session.set_binary_frame_for_test(frame);
        sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
            .unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        // Only the track end's same-Process continuation requests a route:
        // mid-track the Foot+5E0 queue stays empty.
        assert!(
            committed_track_head(entity).is_none()
                || entity
                    .navigation
                    .path_replay()
                    .remaining_directions()
                    .is_empty()
        );
        let current_cell = (entity.position.rx(), entity.position.ry());
        assert!(
            sim.substrate
                .occupancy
                .contains_entity(current_cell.0, current_cell.1, 1)
        );
        if current_cell != previous_cell {
            assert!(
                !sim.substrate
                    .occupancy
                    .contains_entity(previous_cell.0, previous_cell.1, 1)
            );
            crossed = true;
        }
        previous_cell = current_cell;
        if committed_track_head(entity).is_none() {
            break;
        }
    }
    assert!(crossed);
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(committed_track_head(entity).is_none());
    assert_eq!((entity.position.rx(), entity.position.ry()), (13, 12));
    assert_eq!(
        (entity.position.sub_x(), entity.position.sub_y()),
        (SIM_ZERO, SIM_ZERO)
    );
    let drive = entity
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .unwrap();
    // The terminal keeps +34 (no NavCom skips the arrival arm, 0x4B2121), so
    // the same Process continues into Process_Movement;
    // `forced_track_end_requests_its_own_cell_in_the_same_process` covers
    // that continuation.
    assert_eq!(drive.head_to(), None);
    assert!(!drive.track_valid());
    assert_eq!(drive.track().turn_index(), -1);
    assert_eq!(drive.track().cursor(), 0);
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(13, 12)
            & crate::sim::occupancy::VEHICLE_OCCUPATION_BIT,
        crate::sim::occupancy::VEHICLE_OCCUPATION_BIT
    );
}

// --- 24-step path segmentation tests ---

type RouteAndGoal = (Vec<(u16, u16)>, Option<(u16, u16)>);

/// A Drive order on clear ground and its first Process: the order installs
/// no route (Unit741970); the Process's Find_Path installs the segment.
/// Returns the route that Find_Path installed from `start` and the goal.
fn drive_first_process_route(start: (u16, u16), goal: (u16, u16)) -> RouteAndGoal {
    let mut sim = Simulation::with_seed(7);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let grid = PathGrid::from_resolved_terrain(sim.map.resolved_terrain.as_ref().unwrap());
    let mut e = GameEntity::test_default(1, "HTNK", "Americans", start.0, start.1);
    e.set_owner_for_test(sim.intern("Americans"));
    e.set_type_ref_for_test(sim.intern("HTNK"));
    e.set_category_for_test(EntityCategory::Unit);
    e.locomotor = Some(make_drive_loco_for_test());
    assert!(
        e.locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(Default::default()))
    );
    sim.substrate.entities.insert(e);
    assert!(matches!(
        sim.reveal(1),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    let rules = drive_type_rules();
    assert!(sim.set_unit_destination(
        1,
        NavTargetRef::cell(goal.0, goal.1),
        &rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    let accepted = sim.substrate.entities.get(1).unwrap();
    assert!(
        accepted
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty(),
        "the order installs no route"
    );
    sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
        .unwrap();
    let entity = sim.substrate.entities.get(1).unwrap();
    (
        entity.navigation.path_replay().installed_cells(start),
        movement_goal_cell(entity),
    )
}

#[test]
fn test_short_path_no_truncation() {
    // A 5-step path (well under 24) should be delivered intact.
    let (route, final_goal) = drive_first_process_route((0, 0), (5, 0));
    assert_eq!(route.len(), 6, "5-step path = 6 entries (start + 5 moves)");
    assert_eq!(final_goal, Some((5, 0)));
}

#[test]
fn test_long_path_truncated_to_24_steps() {
    // A path longer than 24 steps should be truncated to 25 entries.
    let (route, final_goal) = drive_first_process_route((0, 0), (40, 0));
    // Path truncated: 24 steps + start = 25 entries.
    assert_eq!(
        route.len(),
        25,
        "Long path should be truncated to 25 entries"
    );
    assert_eq!(route[0], (0, 0), "Path starts at origin");
    assert_eq!(route[24], (24, 0), "Path ends at 24th step");
    assert_eq!(final_goal, Some((40, 0)), "Final goal preserved");
}

#[test]
fn test_blocked_repath_preserves_locomotor_destination_beyond_segment_end() {
    // The locomotor retains the destination beyond the installed path segment.
    let (route, final_goal) = drive_first_process_route((0, 2), (40, 2));
    assert_eq!(final_goal, Some((40, 2)));
    // The segment path ends at (24, 2), but final_goal is (40, 2).
    assert_eq!(route.last(), Some(&(24, 2)));
}

/// Build a minimal Drive LocomotorState for Drive movement tests;
/// `test_default` leaves locomotor=None.
fn make_drive_loco_for_test() -> crate::sim::movement::locomotor::LocomotorState {
    crate::sim::movement::locomotor::LocomotorState::for_test_kind(
        crate::rules::locomotor_type::LocomotorKind::Drive,
    )
}

fn drive_speed_test_cell(
    rx: u16,
    ry: u16,
    speed_costs: crate::rules::terrain_rules::SpeedCostProfile,
) -> crate::map::resolved_terrain::ResolvedTerrainCell {
    crate::map::resolved_terrain::ResolvedTerrainCell {
        speed_costs,
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

/// A cell holding a terrain object whose INI occupation bits are `bits`.
/// Resolved terrain folds the object into `ground_walk_blocked`;
/// `base_ground_walk_blocked` is the same cell without it.
fn tree_speed_test_cell(
    rx: u16,
    ry: u16,
    bits: u8,
) -> crate::map::resolved_terrain::ResolvedTerrainCell {
    crate::map::resolved_terrain::ResolvedTerrainCell {
        terrain_object_occupation: Some(i32::from(bits)),
        terrain_object_blocks: bits != 0,
        ground_walk_blocked: bits != 0,
        base_ground_walk_blocked: false,
        ..drive_speed_test_cell(rx, ry, Default::default())
    }
}

/// A 3x1 corridor whose only middle cell is a terrain object with a single
/// occupation bit — the shape of 56 of the 60 stock temperate terrain types.
fn tree_corridor() -> (crate::map::resolved_terrain::ResolvedTerrainGrid, PathGrid) {
    let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        3,
        1,
        vec![
            drive_speed_test_cell(0, 0, Default::default()),
            tree_speed_test_cell(1, 0, 4),
            drive_speed_test_cell(2, 0, Default::default()),
        ],
    );
    let grid = PathGrid::from_resolved_terrain(&terrain);
    (terrain, grid)
}

/// A Walk infantry (E1, Foot) scene on `terrain` (clear 64x64 when `None`)
/// with the native map inputs a production Walk Process reads.
fn walk_scene(
    seed: u64,
    terrain: Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> (Simulation, crate::rules::ruleset::RuleSet) {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\n\
         [E1]\nStrength=100\nSpeed=4\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(seed);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 0,
        ));
    if let Some(terrain) = terrain {
        sim.install_resolved_terrain_for_new_map(terrain);
    }
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    (sim, rules)
}

fn walk_move(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    to: (u16, u16),
) {
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &crate::sim::command::Command::Move {
                entity_id: id,
                target_rx: to.0,
                target_ry: to.1,
            },
            rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ))
        .is_ok()
    );
}

fn walk_frame(sim: &mut Simulation, rules: &crate::rules::ruleset::RuleSet) {
    let grid = path_grid_snapshot(&sim.map.path_grid);
    sim.advance_tick(&[], Some(rules), grid.as_deref(), None, 67);
}

/// A 3x1 corridor of clear cells whose middle cell is `middle`.
fn walk_corridor(
    middle: crate::map::resolved_terrain::ResolvedTerrainCell,
) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
    let clear_costs = crate::rules::terrain_rules::SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        ..Default::default()
    };
    let clear = |cell: crate::map::resolved_terrain::ResolvedTerrainCell| {
        crate::map::resolved_terrain::ResolvedTerrainCell {
            speed_costs: clear_costs,
            base_speed_costs: clear_costs,
            ..cell
        }
    };
    crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        3,
        1,
        vec![
            clear(crate::map::resolved_terrain::test_flat_cell(0, 0)),
            clear(middle),
            clear(crate::map::resolved_terrain::test_flat_cell(2, 0)),
        ],
    )
}

/// Order one infantryman from (0,0) to (2,0) on a 3x1 corridor whose middle
/// cell is `middle`, through the production Move command and frame. Returns
/// the distinct cells he stood in, in order.
fn walk_infantry_corridor(
    middle: crate::map::resolved_terrain::ResolvedTerrainCell,
) -> Vec<(u16, u16)> {
    let (mut sim, rules) = walk_scene(0x75bd25, Some(walk_corridor(middle)));
    let id = sim
        .spawn_object("E1", "Americans", 0, 0, 0, &rules)
        .unwrap();
    walk_move(&mut sim, &rules, id, (2, 0));
    let mut visited = vec![(0, 0)];
    for _ in 0..400 {
        walk_frame(&mut sim, &rules);
        let e = sim.substrate.entities.get(id).unwrap();
        let cell = (e.position.rx(), e.position.ry());
        if visited.last() != Some(&cell) {
            visited.push(cell);
        }
        if e.navigation.nav_com().is_none()
            && crate::sim::movement::motion_query::is_moving(&e) != Some(true)
        {
            break;
        }
    }
    visited
}

#[test]
fn infantry_walks_a_plain_corridor_end_to_end() {
    let visited = walk_infantry_corridor(crate::map::resolved_terrain::test_flat_cell(1, 0));
    assert_eq!(
        visited.last().copied(),
        Some((2, 0)),
        "control walker must cross a corridor with no terrain object: {visited:?}",
    );
}

/// The stats panel's object rows come from the real pass: a walker's path
/// search and steps land in their own slots, and the slots still add up.
#[test]
fn a_profiled_walk_fills_the_object_pass_slots() {
    use crate::sim::frame_profile::phase;
    let middle = crate::map::resolved_terrain::test_flat_cell(1, 0);
    let (mut sim, rules) = walk_scene(0x75bd25, Some(walk_corridor(middle)));
    let id = sim
        .spawn_object("E1", "Americans", 0, 0, 0, &rules)
        .unwrap();
    sim.set_frame_profiling(true);
    walk_move(&mut sim, &rules, id, (2, 0));
    for _ in 0..30 {
        walk_frame(&mut sim, &rules);
    }
    let report = sim.frame_profile().report().unwrap();
    for slot in [phase::PATHFINDING, phase::MOVEMENT, phase::UNIT_AI] {
        assert!(report.phases_ms[slot] > 0.0, "slot {slot} stayed empty");
    }
    assert!((report.phases_ms.iter().sum::<f64>() - report.mean_frame_ms).abs() < 1e-6);
}

/// The search and the runtime step-in have to be ONE predicate, the way the
/// original reaches its cell gate through a single per-class slot.
///
/// A* plans an infantryman straight through a partially-occupied tree cell. If
/// the runtime crossing asked the whole-cell question, the walker would reach
/// the tree, refuse to enter and repath onto the identical route until the
/// stuck counter aborts the order. Every temperate retail map carries hundreds
/// of such cells, so this would fire on ordinary infantry movement.
#[test]
fn infantry_traverses_a_partially_occupied_tree_cell_at_runtime() {
    let (_terrain, grid) = tree_corridor();
    // Precondition: this corridor is exactly the split the test is about.
    assert!(
        !grid.is_walkable(1, 0),
        "the tree closes the cell to the whole-cell view",
    );
    assert!(
        grid.is_walkable_for_infantry(1, 0),
        "one occupation bit leaves sub-cells free for infantry",
    );
    let visited = walk_infantry_corridor(tree_speed_test_cell(1, 0, 4));
    assert!(
        visited.contains(&(1, 0)),
        "the walker never entered the tree cell: {visited:?}",
    );
    assert_eq!(
        visited.last().copied(),
        Some((2, 0)),
        "the walker must come out the far side of the tree cell: {visited:?}",
    );
}

/// The companion half: threading the category must not relax the gate for
/// everyone. A tracked vehicle handed the same corridor as an explicit path —
/// its own search refuses to plan one — must still be stopped by the tree.
#[test]
fn gsi_04_10_crusher_and_omnicrusher_never_enter_or_crush_a_terrain_object_cell() {
    let (_terrain, grid) = tree_corridor();

    for movement_zone in [MovementZone::Crusher, MovementZone::CrusherAll] {
        let mut entities = EntityStore::new();
        let mut tank = GameEntity::test_default(1, "HTNK", "Americans", 0, 0);
        tank.set_category_for_test(EntityCategory::Unit);
        tank.lifecycle.set_in_limbo_for_test(false);
        tank.lifecycle.set_cell_marked_for_test(true);
        let mut locomotor = make_drive_loco_for_test();
        locomotor.set_movement_zone_for_test(movement_zone);
        tank.locomotor = Some(locomotor);
        assert!(
            tank.locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(Default::default()))
        );
        entities.insert(tank);

        let mut occupancy = OccupancyGrid::new();
        let mut rng = SimRng::new(0);
        let mut interner = test_interner();
        for tick in 0..120u64 {
            let _ = tick_movement_with_grid(
                &mut entities,
                Some(&grid),
                &Default::default(),
                &mut occupancy,
                &mut rng,
                tick,
                &mut interner,
            );
            let p = &entities.get(1).expect("tank exists").position;
            assert_ne!(
                (p.rx(), p.ry()),
                (1, 0),
                "{movement_zone:?} must never enter a Terrain-object cell",
            );
        }
    }
}

// ============================================================================
// Bridge on_bridge timing integration tests (Plan: 2026-05-11 G2 fix).
// Pin: predicate fires at Ramp→Body exactly, clears at Ramp→Ground exactly,
// no anticipatory on_bridge pre-claim.
// ============================================================================

use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::tick_movement_with_grid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::map_size_diamond;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::retain_process_state_for_load;

// --- Sharp-turn substitute: path-node accounting ---

/// The null-curve substitute consumes exactly ONE path node — the same single
/// node any straight step consumes — never two.
///
/// gamemd substitutes the straight `path[0]_dir * 9` entry, whose flags carry no
/// "turns" bit, and then converges with the ordinary path into the one-node
/// queue shift that every non-turning step takes. The substitute is not special
/// in its node accounting. Consuming a second node left the vehicle one waypoint
/// further off-route on every sharp turn, and it was the producer of the
/// non-adjacent step that the since-removed tube abort used to cancel move
/// orders over.
///
/// Retail: null-curve test and `path[0]_dir * 9` substitution immediately before
/// the queue-width test; one-node shift on the clear-flag branch.
///
/// Parity status: UNCHECKED. The node count is derived from the native contract,
/// not from a gamemd-derived executable check.
#[test]
fn sharp_turn_preserves_path_node_count() {
    // Precondition: E -> SW is a three-octant kink with no precomputed curve. If
    // this ever yields a curve, the test has stopped exercising the substitute.
    assert_eq!(
        super::drive_track::TURN_TRACKS[2 * 8 + 5].normal_track,
        0,
        "E->SW must be a null table entry for this test to exercise the substitute"
    );

    let entity = gsi_06_13_fixture_mover(
        (10, 10),
        0x40,
        vec![(10, 10), (11, 10), (10, 11)],
        vec![2, 5],
    );
    let mut sim = crate::sim::world::Simulation::new();
    *sim.interner = test_interner();
    sim.substrate.entities.insert(entity);
    // The fresh arm reads the map cells.
    *sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_flat_ground_grid(20));
    let grid = PathGrid::new(20, 20);
    sim.process_ground_locomotor_for_test(1, Some(&drive_type_rules()), Some(&grid), None)
        .unwrap();
    let entity = sim.substrate.entities.get(1).unwrap();
    let drive_locomotion = &entity
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .cloned();

    assert!(
        drive_locomotion.as_ref().unwrap().head_to().is_some(),
        "the null-curve substitute should have started a straight drive track"
    );
    assert_eq!(
        entity.navigation.path_replay().cursor(),
        1,
        "the substitute must consume exactly one path node, not two"
    );
    let drive = drive_locomotion.as_ref().expect("substitute curve");
    assert_eq!(
        drive_track::turn_track_at(drive.track().turn_index() as usize)
            .unwrap()
            .normal_track,
        1,
        "the straight cardinal curve"
    );
    assert_eq!(
        drive.head_to().map(|head| (head.x, head.y)),
        Some((11 * 256 + 128, 10 * 256 + 128)),
        "the substitute heads for the real path node one cell east, \
         never a cell synthesized from the hull facing"
    );
}

/// The exact-facing precondition: a hull that is not on the head path node's
/// octant selects nothing, consumes nothing, and is commanded to turn.
#[test]
fn off_octant_hull_turns_before_any_curve_is_selected() {
    let entity =
        gsi_06_13_fixture_mover((10, 10), 0, vec![(10, 10), (11, 11), (12, 12)], vec![3, 3]);
    let mut sim = crate::sim::world::Simulation::new();
    *sim.interner = test_interner();
    sim.substrate.entities.insert(entity);
    // The fresh arm reads the map cells.
    *sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_flat_ground_grid(20));
    let grid = PathGrid::new(20, 20);
    sim.process_ground_locomotor_for_test(1, Some(&drive_type_rules()), Some(&grid), None)
        .unwrap();
    let entity = sim.substrate.entities.get(1).unwrap();
    let drive_locomotion = &entity
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .cloned();
    assert_eq!(entity.navigation.path_replay().cursor(), 0);

    assert!(
        drive_locomotion.as_ref().unwrap().head_to().is_none(),
        "no curve while the hull is off-octant"
    );
    assert_eq!(
        entity.body_facing.destination(),
        0x6000,
        "the commanded turn lands on the head node's exact octant (SE)"
    );
}

// ---------------------------------------------------------------------------
// GSI-06.13 — drive-track curve selection basis, end to end
// ---------------------------------------------------------------------------

/// Build the fixture mover: a Drive vehicle with an explicit path and the
/// matching direction replay, so the curve selection runs on the fixture's
/// route instead of whatever A* would produce for the same endpoints.
fn gsi_06_13_fixture_mover(
    start: (u16, u16),
    facing: u8,
    path: Vec<(u16, u16)>,
    directions: Vec<u8>,
) -> GameEntity {
    let mut e = GameEntity::test_default(1, "HTNK", "Americans", start.0, start.1);
    e.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    e.body_facing.snap(u16::from(facing) << 8, 0);
    e.lifecycle.set_in_limbo_for_test(false);
    e.lifecycle.set_cell_marked_for_test(true);
    let goal = *path.last().expect("non-empty path");
    e.navigation
        .set_path_replay_for_test(crate::sim::components::FootPathQueue::for_test(
            directions,
            0,
            Some((start.0 as i16, start.1 as i16)),
        ));
    e.foot_speed.set_speed_fraction(SIM_ONE);
    assert!(
        e.locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_target_speed_fraction_for_test(SIM_ONE)
            ))
    );
    // A seeded path is only Foot+5E0. Native terminal +504 checks NavCom
    // independently; install the real destination before executing it.
    super::navcom::set_destination_internal_cell(&mut e, goal, None, 0);
    e
}

// ---------------------------------------------------------------------------
// Drive-track cell crossings are coordinate-derived, not path-derived
// ---------------------------------------------------------------------------

// Reproduces the eight-GI ordinary-move report through the production Move
// command and frame. Native scatter gate vectors are retained in
// tools/infantry_scatter_oracle.json.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn group_gis_do_not_jump_or_lose_their_goal() {
    let mut reached = 0;
    for seed in 0..8 {
        let (mut sim, rules) = walk_scene(seed, None);
        let ids: Vec<u64> = (1..=8u16)
            .map(|n| {
                sim.spawn_object("E1", "Americans", 10 + n % 3, 10 + n / 3, 0, &rules)
                    .unwrap()
            })
            .collect();
        for &id in &ids {
            walk_move(&mut sim, &rules, id, (3, 3));
        }
        for tick in 0..1000 {
            let previous: Vec<_> = ids
                .iter()
                .map(|&id| sim.substrate.entities.get(id).unwrap().position)
                .collect();
            walk_frame(&mut sim, &rules);
            for (n, &id) in ids.iter().enumerate() {
                let e = sim.substrate.entities.get(id).unwrap();
                let p = &e.position;
                let old = &previous[n];
                let dx = (i32::from(p.rx()) - i32::from(old.rx())) * 256
                    + (p.sub_x() - old.sub_x()).to_num::<i32>();
                let dy = (i32::from(p.ry()) - i32::from(old.ry())) * 256
                    + (p.sub_y() - old.sub_y()).to_num::<i32>();
                assert!(
                    dx * dx + dy * dy <= 32 * 32,
                    "unexpected jump seed={seed} tick={tick} GI={id} delta=({dx},{dy})"
                );
                if crate::sim::movement::motion_query::is_moving(&e) == Some(true)
                    && e.locomotor.as_ref().unwrap().walk_destination_cell() != Some((3, 3))
                {
                    let dx = i32::from(p.rx()) - 3;
                    let dy = i32::from(p.ry()) - 3;
                    assert!(
                        dx * dx + dy * dy <= 9,
                        "only a GI that reached the destination may be scattered: seed={seed} tick={tick} id={id}"
                    );
                }
            }
            if ids.iter().all(|&id| {
                let e = sim.substrate.entities.get(id).unwrap();
                crate::sim::movement::motion_query::is_moving(&e) != Some(true)
                    && e.navigation.nav_com().is_none()
            }) {
                break;
            }
        }
        for &id in &ids {
            let e = sim.substrate.entities.get(id).unwrap();
            let dx = i32::from(e.position.rx()) - 3;
            let dy = i32::from(e.position.ry()) - 3;
            if dx * dx + dy * dy <= 9 {
                reached += 1;
            }
        }
    }
    assert_eq!(
        reached, 64,
        "the entire group must reach the destination area"
    );
}

// Clock regression for the still-existing deferred crossing corridor. This
// exercises its actual Process caller, not native crossing geometry parity.
