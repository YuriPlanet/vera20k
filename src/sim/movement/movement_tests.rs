//! Movement integration tests — verifies ground movement, repath behavior, blocked handling,
//! stuck recovery, and infantry sub-cell mechanics using minimal simulation setups.

use super::*;
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseAllianceMap;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::TerrainSpeedConfig;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use crate::util::fixed_math::{SIM_ONE, SimFixed};

// --- Movement tick tests ---

#[test]
fn test_drive_arrival_clears_navcom_same_tick() {
    let mut entities = EntityStore::new();

    let mut e = GameEntity::test_default(1, "HTNK", "Americans", 0, 0);
    e.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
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
    entities.insert(e);
    entities
        .status_mut_for_test(1)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    entities
        .mover_facts_mut_for_test(1)
        .unwrap()
        .set_drive_accelerates_for_test(false);

    // A track that ends at the owner destination stops immediately: the owner
    // destination pair clears on the SAME movement tick, not a deferred pass.
    let mut interner = test_interner();
    let mut occupancy = crate::sim::occupancy::OccupancyGrid::new();
    let mut raw_cell_occupation = crate::sim::occupancy::RawCellOccupationGrid::new();
    let mut rng = SimRng::new(0);
    let mut sound_events = Vec::new();
    let _ = tick_movement_with_grids(
        &mut entities,
        None,
        None,
        &HouseAllianceMap::new(),
        &mut occupancy,
        &mut raw_cell_occupation,
        &mut rng,
        0,
        0,
        None,
        None,
        None,
        &TerrainSpeedConfig::default(),
        &mut interner,
        None,
        &mut sound_events,
    );
    let entity = entities.get(1).expect("entity exists");
    assert!(crate::sim::movement::motion_query::is_moving(&entity, false) != Some(true));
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
    sim.map.resolved_terrain = Some(terrain.clone());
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
    sim.map.resolved_terrain = Some(terrain.clone());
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
fn entry_active_tube_excludes_drive_slope_process_for_the_whole_turn() {
    let terrain =
        crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(1, 1, vec![slope_cell(0, 9)]);
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "DRIVE", "Americans", 0, 0);
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_type_ref_for_test(sim.intern("DRIVE"));
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    sim.substrate.entities.insert(entity);
    sim.substrate.entities.set_low_bridge_tube_state(
        1,
        Some(
            crate::sim::movement::tube_movement::LowBridgeTubeMovementState::for_test(
                crate::map::tube_facts::TubeId(0),
                0,
                DriveCoord::cell(0, 0, 0),
            ),
        ),
    );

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
    sim.map.bridge_state = Some(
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
                sim.scenario_rng = SimRng::new(0);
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
        if crate::sim::movement::motion_query::is_moving(&entity, false) != Some(true) {
            break;
        }
    }
    assert!(
        snapshotted,
        "the walker never arrived in a new cell; trace={trace:?}"
    );
    assert_eq!(previous_cell, (4, 1), "trace={trace:#?}");
    assert_ne!(
        crate::sim::movement::motion_query::is_moving(sim.substrate.entities.get(walker).unwrap(), false),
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

// --- 24-step path segmentation tests ---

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

// ============================================================================
// Bridge on_bridge timing integration tests (Plan: 2026-05-11 G2 fix).
// Pin: predicate fires at Ramp→Body exactly, clears at Ramp→Ground exactly,
// no anticipatory on_bridge pre-claim.
// ============================================================================

use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::map_size_diamond;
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

    let (entity, hot) = gsi_06_13_fixture_mover(
        (10, 10),
        0x40,
        vec![(10, 10), (11, 10), (10, 11)],
        vec![2, 5],
    );
    let mut sim = crate::sim::world::Simulation::new();
    sim.interner = test_interner();
    sim.substrate.entities.insert_with_hot_for_test(entity, hot);
    // The fresh arm reads the map cells.
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_flat_ground_grid(20));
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
    let (entity, hot) =
        gsi_06_13_fixture_mover((10, 10), 0, vec![(10, 10), (11, 11), (12, 12)], vec![3, 3]);
    let mut sim = crate::sim::world::Simulation::new();
    sim.interner = test_interner();
    sim.substrate.entities.insert_with_hot_for_test(entity, hot);
    // The fresh arm reads the map cells.
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_flat_ground_grid(20));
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
        sim.substrate.entities.body_facing(1).unwrap().destination(),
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
) -> (GameEntity, crate::sim::entity_store::HotRow) {
    let mut e = GameEntity::test_default(1, "HTNK", "Americans", start.0, start.1);
    e.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let mut hot = crate::sim::entity_store::HotRow::default();
    hot.body_facing_mut().snap(u16::from(facing) << 8, 0);
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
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
    super::navcom::set_destination_internal_cell(
        &mut e,
        goal,
        None,
        0,
        crate::sim::entity_store::ParasiteFacts::default(),
    );
    (e, hot)
}

// Clock regression for the still-existing deferred crossing corridor. This
// exercises its actual Process caller, not native crossing geometry parity.
