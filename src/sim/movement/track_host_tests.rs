use super::*;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::occupancy::OccupancyGridFixtures;

use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use crate::util::fixed_math::SimFixed;

fn fixture(family: TrackFamily, budget: i32) -> (Simulation, TrackInvocation, i32) {
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
    entity.set_category_for_test(EntityCategory::Unit);
    entity.locomotor = Some(super::super::locomotor::LocomotorState::for_test_kind(
        if family == TrackFamily::Drive {
            crate::rules::locomotor_type::LocomotorKind::Drive
        } else {
            crate::rules::locomotor_type::LocomotorKind::Ship
        },
    ));
    let head = DriveCoord {
        x: 10 * 256 + 128,
        y: 9 * 256 + 128,
        z: 0,
    };
    let track = TrackProgress::for_test(0, 0, false, 0);
    match family {
        TrackFamily::Drive => {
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
            )
        }
        TrackFamily::Ship => {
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
            )
        }
    }
    sim.interner = crate::sim::intern::test_interner();
    sim.substrate.entities.insert(entity);
    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
    (
        sim,
        TrackInvocation {
            entity_id: 1,
            family,
            active_gate: false,
            retry: false,
        },
        budget,
    )
}

fn valid(entity: &GameEntity, family: TrackFamily) -> bool {
    match family {
        TrackFamily::Drive => entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track_valid(),
        TrackFamily::Ship => entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track_valid(),
    }
}

#[test]
fn terminal_saved_reached_clears_callback_navcom_and_only_live_queue_head() {
    use crate::sim::components::{FootPathQueue, NavTargetRef};
    let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 8);
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(10, 9)));
    let drive = entity.locomotor.as_mut().unwrap();
    assert!(drive.store_track_destination(
        crate::sim::movement::track_process::TrackFamily::Drive,
        drive.track_head(crate::sim::movement::track_process::TrackFamily::Drive)
    ));
    {
        let mut progress = drive
            .track_progress(crate::sim::movement::track_process::TrackFamily::Drive)
            .unwrap();
        progress.set_cursor(super::super::drive_track::raw_track_points(1).len() as i32);
        assert!(drive.store_track_progress(
            crate::sim::movement::track_process::TrackFamily::Drive,
            progress
        ));
    };
    sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
        if event == TrackWorldEvent::PerCell {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            assert_eq!(entity.navigation.nav_com(), Some(NavTargetRef::cell(10, 9)));
            assert!(
                entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap()
                    .destination()
                    .is_none()
            );
            entity
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(25, 25)));
            entity
                .navigation
                .set_path_replay_for_test(FootPathQueue::for_test(vec![1, 2, 3], 1, Some((7, 8))));
        }
    });
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(entity.navigation.nav_com().is_none());
    assert_eq!(
        entity.navigation.path_replay().directions(),
        vec![1, 255, 3]
    );
    assert_eq!(entity.navigation.path_replay().cursor(), 1);
    assert_eq!(
        entity.navigation.path_replay().reference_cell(),
        Some((7, 8))
    );
}

/// Drive 0x004B2121..0x004B21A6 / Ship 0x006A1764..0x006A17E9: the NavCom
/// cell, then the height against the destination's Z, which is 0 when the
/// destination is empty.
#[test]
fn arrival_measures_an_empty_destination_from_height_zero() {
    use crate::sim::components::NavTargetRef;
    let rules = RuleSet::empty_for_test();
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, _, _) = fixture(family, 0);
        // The terminal has retired the head by the time it asks.
        set_head(sim.substrate.entities.get_mut(1).unwrap(), family, None);
        let mut reached = |z, destination, nav| {
            let entity = sim.substrate.entities.get_mut(1).unwrap();
            entity.position.set_exact_z_leptons_for_test(Some(z));
            entity.navigation.set_nav_com_for_test(nav);
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .store_track_destination(family, destination)
            );
            track_reached_destination(
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                &sim.house_alliances,
                sim.session.binary_frame(),
                1,
                family,
                rules,
            )
            .unwrap()
        };
        let here = Some(NavTargetRef::cell(10, 10));
        for (z, arrives) in [
            (0, true),
            (207, true),
            (-207, true),
            (208, false),
            (-208, false),
            (312, false),
        ] {
            assert_eq!(reached(z, None, here), arrives, "{family:?} z={z}");
        }
        // A destination on the same high ground still counts.
        assert!(reached(312, Some(DriveCoord::cell(10, 10, 312)), here));
        assert!(!reached(0, None, Some(NavTargetRef::cell(10, 9))));
        assert!(!reached(0, None, None));
    }
}

/// A vehicle whose locomotor is stopped on its way into the ordered cell
/// still finishes that step. It has then arrived: the order ends, and the
/// vehicle takes up its idle mission, which for a miner on ore is Harvest.
#[test]
fn a_vehicle_stopped_on_its_last_step_finishes_its_order_there() {
    use crate::sim::components::NavTargetRef;
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n1=SHIP\n2=MINER\n\
         [TANK]\nStrength=300\nSpeed=6\nROT=5\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [SHIP]\nStrength=300\nSpeed=6\nROT=5\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={2BEA74E1-7CCA-11D3-BE14-00104B62A16C}\n\
         [MINER]\nStrength=300\nSpeed=6\nROT=5\nSpeedType=Track\nMovementZone=Normal\n\
         Harvester=yes\nResourceGatherer=yes\nStorage=20\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let goal = (12, 10);
    for (name, family, idle) in [
        ("TANK", TrackFamily::Drive, MissionType::Guard),
        ("SHIP", TrackFamily::Ship, MissionType::Guard),
        ("MINER", TrackFamily::Drive, MissionType::Harvest),
    ] {
        for stopped in [false, true] {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1097);
            let id = sim
                .spawn_object(name, "Americans", 10, 10, 0, &rules)
                .unwrap();
            sim.map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(goal.0, goal.1)
                .unwrap()
                .land_type = crate::rules::terrain_rules::LandType::Tiberium.as_index();
            let grid = sim.map.path_grid.clone();
            let tick = |sim: &mut Simulation| {
                sim.advance_tick(&[], Some(&rules), grid.as_deref(), None, 67);
            };
            assert!(sim.set_unit_destination(
                id,
                NavTargetRef::cell(goal.0, goal.1),
                &rules,
                true,
                &mut FrameEffects::default(),
            ));
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
            let last_step = (0..200).any(|_| {
                tick(&mut sim);
                cell(head(sim.substrate.entities.get(id).unwrap(), family)) == goal
            });
            assert!(last_step, "{name} never began its last step");
            if stopped {
                sim.foot_stop_driver(id, &rules).unwrap();
            }
            for _ in 0..60 {
                if cell(head(sim.substrate.entities.get(id).unwrap(), family)) != goal {
                    break;
                }
                tick(&mut sim);
            }
            let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
            let state = (
                cell(position_world_coord(&entity.position)),
                entity.navigation.nav_com(),
                hot.mission().effective().known(),
            );
            assert_eq!(state, (goal, None, Some(idle)), "{name} stopped={stopped}");
        }
    }
}

#[test]
fn accepted_chain_preserves_call_budget_and_reloads_callback_queue_once() {
    use super::super::drive_track;
    use crate::sim::components::FootPathQueue;
    for (family, retire_in_callback) in [
        (TrackFamily::Drive, false),
        (TrackFamily::Ship, false),
        (TrackFamily::Drive, true),
        (TrackFamily::Ship, true),
    ] {
        let (mut sim, invocation, budget) = fixture(family, 22);
        // The shared predicate observes the destination surface before its
        // object-list and raw-occupation tail. Supply passable land/water.
        let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            32,
            32,
            (0..32)
                .flat_map(|y| {
                    (0..32).map(move |x| {
                        let mut cell =
                            crate::map::resolved_terrain::ResolvedTerrainCell::clear_for_test(x, y);
                        cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
                        cell.speed_costs.float = Some(crate::util::native_x87::NativeF32Bits::ONE);
                        if family == TrackFamily::Ship {
                            cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
                            cell.ground_walk_blocked = true;
                            cell.land_type =
                                crate::rules::terrain_rules::LandType::Water.as_index();
                        }
                        cell
                    })
                })
                .collect(),
        );
        sim.map.path_grid = Some(std::sync::Arc::new(
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain),
        ));
        sim.map.resolved_terrain = Some(terrain);
        // Supplied Passive=true exercises the admitted native arm; this is
        // not an assertion that stock MTNK can accept an in-call chain.
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nPassive=yes\n",
        ))
        .unwrap();
        sim.interner = crate::sim::intern::test_interner();
        let selected = drive_track::select_drive_track(32, 64, false).unwrap();
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        if family == TrackFamily::Ship {
            let loco = entity.locomotor.as_mut().unwrap();
            loco.set_movement_zone_for_test(crate::rules::locomotor_type::MovementZone::Water);
            loco.set_speed_type_for_test(crate::rules::locomotor_type::SpeedType::Float);
        }
        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_progress(family, TrackProgress::for_test(1, 37, false, 0))
        );
        entity
            .navigation
            .set_path_replay_for_test(FootPathQueue::for_test(vec![2, 3], 0, Some((10, 10))));
        let saved_fraction = entity.foot_speed.applied_fraction();
        let mut callbacks = 0;
        sim.run_track_points_observed(
            invocation,
            budget,
            Some(&rules),
            None,
            &mut |sim, id, event| {
                if event == TrackWorldEvent::PerCell {
                    callbacks += 1;
                    let (entity, status) = sim
                        .substrate
                        .entities
                        .get_mut_with_status_for_test(id)
                        .unwrap();
                    let loco = entity.locomotor.as_mut().unwrap();
                    let mut state = loco.track_progress(family).unwrap();
                    assert_eq!(state.turn_index(), selected.turn_track_index as i32);
                    assert_eq!(state.cursor(), i32::from(selected.entry_index) - 1);
                    state.set_cursor(state.cursor() + 1);
                    assert!(loco.store_track_progress(family, state));
                    assert_eq!(head(entity, family), DriveCoord { x: 0, y: 0, z: 0 });
                    assert!(valid(entity, family));
                    set_head(entity, family, Some(DriveCoord::cell(1, 1, 0)));
                    entity
                        .navigation
                        .set_path_replay_for_test(FootPathQueue::for_test(
                            vec![7, 3, 4],
                            0,
                            Some((6, 7)),
                        ));
                    entity
                        .foot_speed
                        .set_speed_fraction(SimFixed::from_num(0.25));
                    if retire_in_callback {
                        status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
                    }
                }
            },
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(callbacks, 1);
        if retire_in_callback {
            // Drive4B1D06 / Ship6A1349 clear +63 before the limbo return.
            // That return preserves the callback's head/queue/speed writes;
            // it never reaches accepted candidate publication or restoration.
            assert!(!valid(entity, family));
            assert_eq!(head(entity, family), DriveCoord::cell(1, 1, 0));
            assert_eq!(entity.navigation.path_replay().cursor(), 0);
            assert_eq!(
                entity.navigation.path_replay().remaining_directions(),
                &[7, 3, 4]
            );
            assert_eq!(
                entity.foot_speed.applied_fraction(),
                SimFixed::from_num(0.25)
            );
            continue;
        }
        assert_eq!(head(entity, family), DriveCoord::cell(11, 9, 0));
        assert!(valid(entity, family));
        assert!(progress(entity, family).unwrap().cursor() > i32::from(selected.entry_index));
        assert_eq!(progress(entity, family).unwrap().residual(), 1);
        assert_eq!(entity.navigation.path_replay().cursor(), 1);
        assert_eq!(
            entity.navigation.path_replay().remaining_directions(),
            &[3, 4]
        );
        assert_eq!(entity.foot_speed.applied_fraction(), saved_fraction);
    }
}

#[test]
fn apply_one_marks_handoff_and_full_head_without_foot_enable() {
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, _, _) = fixture(family, 0);
        sim.substrate
            .entities
            .set_foot_occupation_enabled_for_test(1, false);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_progress(family, TrackProgress::for_test(1, 0, false, 0))
        );
        crate::sim::world::Simulation::track_apply_occupation(
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            1,
            family,
            true,
            crate::rules::ruleset::RuleSet::empty_for_test().ares_form(),
        );
        // Drive/Ship Apply1 invokes raw marks directly regardless of +6B6.
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(10, 9) & 0x20,
            0x20
        );
        let query = super::super::at_coord::AtCoordQuery::from_state(
            if family == TrackFamily::Drive {
                crate::rules::locomotor_type::LocomotorKind::Drive
            } else {
                crate::rules::locomotor_type::LocomotorKind::Ship
            },
            position_world_coord(&sim.substrate.entities.get(1).unwrap().position),
            Some(head(sim.substrate.entities.get(1).unwrap(), family)),
            crate::sim::components::TrackProgress::for_test(1, 0, false, 0),
        )
        .unwrap();
        let handoff = query.cells().0.unwrap();
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_bits(handoff.0 as u16, handoff.1 as u16)
                & 0x20,
            0x20
        );
        assert!(!sim.substrate.entities.foot_occupation_enabled(1));
    }
}

fn factory_per_cell_fixture(
    tethered: bool,
    producer_on_bridge: bool,
    unit_reader_lines: &str,
) -> (Simulation, RuleSet) {
    per_cell_partner_fixture(
        tethered,
        producer_on_bridge,
        unit_reader_lines,
        "GAWEAP",
        "WeaponsFactory=yes",
    )
}

/// Unit 1 (MTNK) in radio contact with Building 2 (`partner`, read with
/// `partner_lines`) on its Cell (10, 10), and tethered to it when `tethered`.
fn per_cell_partner_fixture(
    tethered: bool,
    producer_on_bridge: bool,
    unit_reader_lines: &str,
    partner: &str,
    partner_lines: &str,
) -> (Simulation, RuleSet) {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
    use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse, transmit};

    let (mut sim, _, _) = fixture(TrackFamily::Drive, 0);
    sim.session.set_binary_frame_for_test(57);
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n{unit_reader_lines}\n\
         [BuildingTypes]\n0={partner}\n[{partner}]\n{partner_lines}\n",
    )))
    .unwrap();
    let type_ref = sim.intern("MTNK");
    let owner = sim.intern("Americans");
    let guard = MissionTestFixture {
        current: MissionId::from_known(MissionType::Guard),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 4,
        mission_start_frame: 3,
        ai_counter: 11,
        dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
    };
    sim.substrate.entities.change_owner(1, owner);
    let (unit, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(1).unwrap();
    unit.set_type_ref_for_test(type_ref);
    hot.mission_mut().apply_test_fixture(guard);
    assert!(unit.locomotor.as_mut().unwrap().store_track_head(
        crate::sim::movement::track_process::TrackFamily::Drive,
        None
    ));
    assert!(unit.locomotor.as_mut().unwrap().store_track_valid(
        crate::sim::movement::track_process::TrackFamily::Drive,
        false
    ));
    sim.houses
        .insert_for_test(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let mut producer = GameEntity::test_default_of_category(
        2,
        partner,
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    producer.set_type_ref_for_test(sim.intern(partner));
    producer.set_owner_for_test(owner);
    producer
        .seldom
        .type_facts
        .set_foundation_for_test("1x1".into());
    let producer_id = producer.stable_id();
    sim.substrate.entities.insert(producer);
    sim.substrate
        .entities
        .mission_mut_for_test(producer_id)
        .unwrap()
        .apply_test_fixture(guard);
    let status = sim
        .substrate
        .entities
        .status_mut_for_test(producer_id)
        .unwrap();
    status.set_on_bridge_for_test(producer_on_bridge);
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::Hello,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        RadioResponse::Roger
    );
    if tethered {
        assert_eq!(
            transmit(
                &mut sim,
                1,
                2,
                RadioMessage::Tether,
                RadioPayload::default(),
                &rules,
                &mut crate::sim::world::FrameEffects::default()
            ),
            RadioResponse::Roger
        );
    }
    crate::sim::radio::take_transmit_log();
    // No native Map Size is installed: these are gate/ordering regressions,
    // so null Scatter runs its existing missing-map boundary. The composed
    // native factory control separately supplies the whole Scatter/search.
    (sim, rules)
}

/// 73A9CA..73A9D9: a Unit holding a SlaveManager (+2D8) starts its hunt
/// (6B0CC0) at the factory clearance, where another Unit takes its archive
/// as its destination.
#[test]
fn per_cell_factory_clearance_starts_a_slave_miners_hunt() {
    use crate::sim::combat::TargetKind;
    use crate::sim::slave_manager::{ManagerState, SlaveManager};

    let (mut sim, rules) = factory_per_cell_fixture(true, false, "");
    let slave_type = sim.intern("SLAV");
    let unit = sim.substrate.entities.get_mut(1).unwrap();
    unit.set_archive_target(Some(TargetKind::Cell(12, 10)));
    sim.substrate
        .install_slave_manager_record(1, SlaveManager::new(slave_type, [None; 0], 0, 0, 0));
    sim.per_cell_process(
        1,
        super::super::PerCellReason::Arrival,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        crate::sim::radio::take_transmit_log()
            .first()
            .map(|send| send.msg),
        Some(8)
    );
    let unit = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        sim.substrate.slave_managers.get(1).unwrap().state(),
        ManagerState::Scanning
    );
    assert_eq!(unit.navigation.nav_com(), None, "no archive destination");
}

/// A unit on Enter outside its war factory: the 9.5.3 client frees the factory
/// at once, the 9.5.4 one unless the unit has another stop. Without a
/// recording, still above the factory or bound for it, the two stay tied.
#[test]
fn a_recorded_unit_on_enter_frees_its_war_factory() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::components::NavTargetRef;
    use crate::sim::game_entity::NameNote;
    use crate::sim::mission::{MissionId, MissionType};

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Case {
        Outside,
        MoreStops,
        Above,
        Bound,
    }
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        for case in [Case::Outside, Case::MoreStops, Case::Above, Case::Bound] {
            let (mut sim, mut rules) = factory_per_cell_fixture(true, false, "");
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let enter = MissionId::from_known(MissionType::Enter);
            sim.substrate
                .entities
                .mission_mut_for_test(1)
                .unwrap()
                .set_current_for_test(enter, 0);
            if case != Case::Above {
                sim.substrate.occupancy.remove(10, 10, 2);
            }
            let unit = sim.substrate.entities.get_mut(1).unwrap();
            if case == Case::MoreStops {
                let stop = NavTargetRef::Object { id: 2 };
                unit.navigation
                    .queue_nav_list(stop, false, NameNote::fixture());
            }
            let bound = NavTargetRef::Object { id: 2 };
            unit.navigation
                .set_nav_com_for_test((case == Case::Bound).then_some(bound));
            sim.per_cell_process(
                1,
                super::super::PerCellReason::Arrival,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
            let freed = match case {
                Case::Outside => client.is_some(),
                Case::MoreStops => client == Some(V9_5_3),
                Case::Above | Case::Bound => false,
            };
            let sent: Vec<_> = crate::sim::radio::take_transmit_log()
                .iter()
                .map(|send| send.msg)
                .collect();
            assert_eq!(sent.contains(&8), freed, "{client:?} {case:?}");
            let unit = sim.substrate.entities.get(1).unwrap();
            assert_eq!(unit.seldom.tether.partner().is_none(), freed);
        }
    }
}

/// Original Drive4B1F97..RET4 joins PerCell739EC0, radio21, StopMoving4DF0D0
/// and Foot vt5044DB9B0. The selected armed Enter tail queues Guard after
/// DOCK_NOW queues Sleep. This comparison includes the actual intermediate
/// PerCell result; preserving Sleep would regress the native arrival path.
#[test]
fn native_depot_arrival_uses_the_original_terminal_handoff() {
    use crate::map::resolved_terrain::test_flat_ground_grid;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::estimated_health::EstimatedHealth;
    use crate::sim::mission::MissionDispatchTimer;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::pathfinding::PathGrid;
    use crate::sim::rng::SimRng;
    use crate::sim::stage::StageClass;
    use crate::sim::timer::CdTimer;
    use serde_json::{Value, json};
    use std::sync::Arc;

    fn integer(value: &Value) -> i32 {
        value.as_i64().unwrap() as i32
    }

    fn ini_text(sections: &Value) -> String {
        let mut text = String::new();
        for (section, keys) in sections.as_object().unwrap() {
            text.push_str(&format!("[{section}]\n"));
            for (key, value) in keys.as_object().unwrap() {
                text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
            }
        }
        text
    }

    fn observed(sim: &Simulation, tank: u64, depot: u64, other: Option<u64>) -> Value {
        let (unit, unit_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
        let unit_status = unit_hot.status();
        let (building, building_hot) = sim.substrate.entities.get_with_hot(depot).unwrap();
        let house = &sim.houses[&unit.owner()];
        let name = |id: Option<u64>| match id {
            None => Value::Null,
            Some(id) if id == tank => json!("miner"),
            Some(id) if id == depot => json!("refinery"),
            Some(id) if Some(id) == other => json!("other"),
            Some(id) => panic!("unrepresented arrival object {id}"),
        };
        let nav = |target: Option<NavTargetRef>| match target {
            None => Value::Null,
            Some(NavTargetRef::Cell { rx, ry }) => json!([rx, ry]),
            Some(NavTargetRef::Object { id }) => name(Some(id)),
        };
        let target = |target: Option<TargetKind>| match target {
            None => Value::Null,
            Some(TargetKind::Cell(rx, ry)) => json!([rx, ry]),
            Some(TargetKind::Entity(id)) => name(Some(id)),
        };
        let at = super::super::ground_pose::object_get_coords(
            unit,
            unit_status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        let destination = unit
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination();
        let stage = building
            .mission_leaf
            .as_building()
            .unwrap()
            .repair_progress();
        let raw_stage = serde_json::to_value(stage).unwrap();
        let rng = sim.scenario_rng.logical_view();
        json!({
            "frame": sim.session.binary_frame(),
            "unit_coordinate": [at.x,at.y,at.z],
            "health": unit_hot.health().current(),
            "estimate": sim.substrate.entities.estimated_health(unit.stable_id()).unwrap().get(),
            "balance": house.economy().credits(),
            "spent": house.economy().spent_credits(),
            "unit_mission": unit_hot.mission().current().raw(),
            "unit_queued": unit_hot.mission().queued().raw(),
            "unit_nav": nav(unit.navigation.nav_com()),
            "unit_nav_aux": nav(unit.navigation.nav_com_aux()),
            "unit_archive": target(unit.archive_target()),
            "pending_entry": name(unit.pending_entry()),
            "unit_contacts": (0..unit.seldom.radio_contacts.capacity()).map(|n| name(unit.seldom.radio_contacts.slot(n))).collect::<Vec<_>>(),
            "building_contacts": (0..building.seldom.radio_contacts.capacity()).map(|n| name(building.seldom.radio_contacts.slot(n))).collect::<Vec<_>>(),
            "unit_tether": u8::from(unit.seldom.tether.partner().is_some()),
            "building_tether": u8::from(building.seldom.tether.partner().is_some()),
            "building_mission": building_hot.mission().current().raw(),
            "building_queued": building_hot.mission().queued().raw(),
            "status": building_hot.mission().handler_state(),
            "dispatch_words": [building_hot.mission().dispatch_timer().start_frame(),building_hot.mission().dispatch_timer().delay()],
            "stage": [json!(stage.value()),raw_stage["changed"].clone(),json!(stage.timer().start_frame()),json!(stage.timer().duration()),json!(stage.rate()),raw_stage["increment"].clone()],
            "repairing": building.building_ready_latch(),
            "locomotor_powered": u8::from(unit.locomotor.as_ref().unwrap().is_powered()),
            "locomotor_destination": destination.map_or_else(|| json!([0,0,0]), |at| json!([at.x,at.y,at.z])),
            "scenario_rng": {"disabled":rng.disabled,"index_a":rng.index_a,"index_b":rng.index_b,"state":rng.words}
        })
    }

    fn compare(
        sim: &Simulation,
        tank: u64,
        depot: u64,
        other: Option<u64>,
        native: &Value,
        context: &str,
    ) {
        for (field, actual) in observed(sim, tank, depot, other).as_object().unwrap() {
            assert_eq!(actual, &native[field], "{context}: {field}");
        }
    }

    let golden =
        crate::test_fixture::json("tools/spatial_oracle/building_repair.depot_service.json");
    let arrival = &golden["arrival_terminal"];
    let controls = arrival["controls"].as_array().unwrap();
    assert_eq!(controls.len(), 7);
    for row in controls {
        let input = &row["input"];
        let before = &row["before"];
        let context = input["name"].as_str().unwrap();
        let mut stack = None;
        for (base, extra) in golden["inputs"]["layers"]
            .as_array()
            .unwrap()
            .iter()
            .zip(arrival["native_inputs"]["layers"].as_array().unwrap())
        {
            if base["absent"] == true {
                continue;
            }
            assert_eq!(base["file"], extra["file"]);
            let mut sections = base["selected"].clone();
            for line in extra["source_lines"].as_array().unwrap() {
                let section = line["section"].as_str().unwrap();
                let key = line["key"].as_str().unwrap();
                if sections[section].is_null() {
                    sections[section] = json!({});
                }
                sections[section][key] = line["value"].clone();
            }
            let text = format!(
                "[VehicleTypes]\n0=HTNK\n1=MTNK\n[BuildingTypes]\n0=NADEPT\n1=GADEPT\n{}",
                ini_text(&sections)
            );
            // This bounded native arrival control supplies admitted actors
            // on clear ground, but its selected-key packet omits LandType.
            // Supply that synthetic construction prior in the first layer;
            // the extracted retail keys and later passes keep precedence.
            let ini = if base["file"] == "RULESMD.INI" {
                crate::sim::arena_fixture::clear_ground_ini(&text)
            } else {
                IniFile::from_str(&text)
            };
            match base["file"].as_str().unwrap() {
                "RULESMD.INI" => stack = Some(RulesLayerStack::new(ini)),
                name => stack.as_mut().unwrap().push(
                    match name {
                        "LANGRULE.INI" => RulesLayerKind::LangRule,
                        "MPBattleMD.ini" => RulesLayerKind::GameMode,
                        "XMP03T4.MAP" => RulesLayerKind::Scenario,
                        other => panic!("unrepresented arrival layer {other}"),
                    },
                    ini,
                ),
            }
        }
        let unit_name = row["unit"].as_str().unwrap();
        let building_name = row["building"].as_str().unwrap();
        let service = input["unit_repair"].as_bool().unwrap_or(true);
        let mut stack = stack.unwrap();
        stack.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(&format!(
                "[{unit_name}]\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
                 [{building_name}]\nUnitRepair={}\n",
                if service { "yes" } else { "no" }
            )),
        );
        let art = IniFile::from_str(&ini_text(&golden["inputs"]["art"]["selected"]));
        let mut rules =
            RuleSet::from_processed_rules(&stack.process_with_fixed_art(&art).unwrap()).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        let mut sim = Simulation::new();
        sim.session
            .set_binary_frame_for_test(integer(&before["frame"]) as u32);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        // Same declared clear-map membership as the native joined fixture.
        let bounds = crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
            16, -16, -16, 64, 64,
        );
        sim.set_playfield_bounds_for_test(Some(bounds));
        sim.set_playfield_size_height_for_test(Some(16));
        sim.session.set_map_width_for_test(16);
        sim.session.set_map_height_for_test(16);
        let terrain = test_flat_ground_grid(32);
        sim.map.path_grid = Some(Arc::new(PathGrid::from_resolved_terrain(&terrain)));
        sim.install_resolved_terrain_for_new_map(terrain);
        let owner = sim.intern("Russians");
        sim.houses
            .insert_for_test(crate::sim::house_state::HouseState::new(
                owner, 1, None, true, 0, 0,
            ));
        let depot = sim
            .spawn_object(building_name, "Russians", 6, 9, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object(unit_name, "Russians", 10, 10, 0, &rules)
            .unwrap();
        let object = rules.object(unit_name).unwrap();
        assert_eq!(
            object.primary(),
            arrival["native_inputs"]["after"]["types"][unit_name]["primary_name"].as_str(),
            "{context}: production Primary reader"
        );
        let native_getter = arrival["native_inputs"]["original_getters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|getter| getter["type"] == unit_name)
            .unwrap();
        assert_eq!(
            crate::sim::combat::combat_weapon::is_armed(
                sim.substrate.entities.get(tank).unwrap(),
                object,
                &sim.substrate.entities,
                &rules,
                &sim.interner,
            ),
            native_getter["is_armed_eax"] != 0,
            "{context}: canonical IsArmed"
        );
        let other = (row["supplied_before"]["target"] == "other").then(|| {
            sim.spawn_object(building_name, "Russians", 20, 20, 0, &rules)
                .unwrap()
        });
        for (id, peer, mission, queued, contacts, tether) in [
            (
                tank,
                depot,
                "unit_mission",
                "unit_queued",
                "unit_contacts",
                "unit_tether",
            ),
            (
                depot,
                tank,
                "building_mission",
                "building_queued",
                "building_contacts",
                "building_tether",
            ),
        ] {
            let (entity, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(id).unwrap();
            hot.mission_mut().apply_test_fixture(MissionTestFixture {
                current: MissionId::from_raw(integer(&before[mission])),
                suspended: MissionId::NONE,
                queued: MissionId::from_raw(integer(&before[queued])),
                movement_bypass_latch: 0,
                handler_state: if id == depot {
                    integer(&before["status"]) as u32
                } else {
                    0
                },
                mission_start_frame: integer(&before["frame"]) as u32,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::from_raw(-1, 0),
            });
            entity.seldom.radio_contacts.clear_all();
            entity
                .seldom
                .radio_contacts
                .set_capacity(before[contacts].as_array().unwrap().len());
            if before[contacts][0].is_string() {
                entity.seldom.radio_contacts.insert(peer);
            }
            entity
                .seldom
                .tether
                .set_for_test((integer(&before[tether]) != 0).then_some(peer));
        }
        let at = &before["unit_coordinate"];
        let coordinate = DriveCoord {
            x: integer(&at[0]),
            y: integer(&at[1]),
            z: integer(&at[2]),
        };
        sim.substrate
            .entities
            .health_mut_for_test(tank)
            .unwrap()
            .set_for_test(integer(&before["health"]));
        let (unit, attack_target) = sim
            .substrate
            .entities
            .get_mut_with_attack_target(tank)
            .unwrap();
        unit.position.set_rx_for_test((coordinate.x / 256) as u16);
        unit.position.set_ry_for_test((coordinate.y / 256) as u16);
        unit.position
            .set_sub_x_for_test(SimFixed::from_num(coordinate.x % 256));
        unit.position
            .set_sub_y_for_test(SimFixed::from_num(coordinate.y % 256));
        unit.position
            .set_exact_z_leptons_for_test(Some(coordinate.z));
        let unit_id = unit.stable_id();
        unit.navigation.set_nav_com_for_test(
            before["unit_nav"]
                .is_string()
                .then_some(NavTargetRef::Object { id: depot }),
        );
        unit.navigation.set_nav_com_aux_for_test(None);
        attack_target.set_for_test(other.map(TargetKind::Entity));
        let destination = &before["locomotor_destination"];
        let destination = DriveCoord {
            x: integer(&destination[0]),
            y: integer(&destination[1]),
            z: integer(&destination[2]),
        };
        let terminal = input["entry"] == "terminal_drive";
        assert!(
            unit.locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(
                    DriveLocomotionRuntime::default()
                        .with_destination_for_test(
                            (destination != DriveCoord { x: 0, y: 0, z: 0 }).then_some(destination)
                        )
                        .with_head_to_for_test(terminal.then_some(coordinate))
                        .with_track_for_test(TrackProgress::for_test(
                            integer(&row["supplied_before"]["track_selector"]),
                            integer(&row["supplied_before"]["track_cursor"]),
                            false,
                            0
                        ))
                        .with_track_valid_for_test(terminal)
                ))
        );
        if integer(&before["locomotor_powered"]) == 0 {
            unit.locomotor.as_mut().unwrap().power_off();
        }
        *sim.substrate
            .entities
            .estimated_health_mut_for_test(unit_id)
            .unwrap() = EstimatedHealth::from_raw(integer(&before["estimate"]));
        let building = sim.substrate.entities.get_mut(depot).unwrap();
        building
            .mission_leaf
            .set_building_ready_latch(integer(&before["repairing"]) as u8);
        let stage = &before["stage"];
        building
            .mission_leaf
            .install_building_repair_progress_fixture(StageClass::from_native_fixture(
                integer(&stage[0]),
                integer(&stage[1]) as u8,
                CdTimer::from_raw(integer(&stage[2]), integer(&stage[3])),
                integer(&stage[4]),
                integer(&stage[5]),
            ));
        let house = sim.houses.get_mut(&owner).unwrap();
        house
            .economy_mut()
            .set_credits_for_test(integer(&before["balance"]));
        house
            .economy_mut()
            .set_spent_for_test(integer(&before["spent"]));
        sim.substrate.occupancy =
            crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
        sim.scenario_rng = SimRng::new(input["seed"].as_u64().unwrap_or(1));
        assert!(
            track_survives(&sim.substrate.entities, tank),
            "{context}: admitted live Unit"
        );
        let (building, building_status) = sim.substrate.entities.get_with_status(depot).unwrap();
        let center = super::super::ground_pose::object_get_coords(
            building,
            building_status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        assert_eq!(
            json!([center.x, center.y, center.z]),
            row["center_coordinate"],
            "{context}: original Building GetCoords"
        );
        if service {
            // The negative control clears UnitRepair after choosing the stock
            // placement point. Its saved dock_coordinate is that supplied
            // placement, not a getter observation of the altered type.
            let dock = super::super::navcom::building_dock_coordinate(
                &sim.substrate.entities,
                depot,
                Some(tank),
                sim.map.resolved_terrain.as_ref(),
                &rules,
                &sim.interner,
            )
            .unwrap();
            assert_eq!(
                json!([dock.x, dock.y, dock.z]),
                row["dock_coordinate"],
                "{context}: original stock Building GetDockCoord"
            );
        }
        compare(&sim, tank, depot, other, before, context);

        if input["entry"] == "unit_idle" {
            // Both original second-argument controls have ctor TubeIndex=-1.
            // This owner has no retained tube continuation to resume.
            sim.unit_enter_idle_mode(
                tank,
                &rules,
                false,
                &mut crate::sim::world::FrameEffects::default(),
            );
        } else if input["entry"] == "navigation_gate" {
            let returns = sim.track_navigation_gate(
                tank,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            );
            assert_eq!(
                u8::from(returns),
                row["returned_al"].as_u64().unwrap() as u8,
                "{context}: Foot gate AL"
            );
        } else {
            assert!(terminal, "{context}: declared terminal admission");
            let sample = &arrival["native_inputs"]["terminal_sample"];
            assert_eq!(
                sample["original_sample"]["budget"], row["entry_registers"]["local_budget"],
                "{context}: native terminal entry follows original point payment"
            );
            let mut per_cell_calls = 0;
            let pass = sim
                .try_run_track_points_observed(
                    TrackInvocation {
                        entity_id: tank,
                        family: TrackFamily::Drive,
                        active_gate: false,
                        retry: false,
                    },
                    // Rust starts before point payment; the original joined
                    // terminal body starts after it. OriginalCursor executes
                    // this supplied budget and records the paid entry budget.
                    integer(&sample["supplied_budget"]),
                    &rules,
                    None,
                    &mut |world, _, event| {
                        if event == TrackWorldEvent::PerCell {
                            per_cell_calls += 1;
                            let native = row["interior_snapshots"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .find(|snapshot| snapshot["marker"] == "after_per_cell")
                                .unwrap();
                            compare(world, tank, depot, other, &native["state"], context);
                        }
                    },
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            assert_eq!(per_cell_calls, 1, "{context}: original terminal PerCell");
            assert_eq!(
                u8::from(pass.aborted),
                row["returned_al"].as_u64().unwrap() as u8,
                "{context}: terminal AL"
            );
        }
        compare(&sim, tank, depot, other, &row["after"], context);
        assert_eq!(
            sim.substrate.entities.attack_target_of(tank),
            (row["supplied_after"]["target"] == "other")
                .then(|| TargetKind::Entity(other.unwrap())),
            "{context}: retained target"
        );
    }
}

fn idle_base_fixture(category: EntityCategory) -> Simulation {
    let mut sim = Simulation::with_seed(0x6B3);
    let type_id = match category {
        EntityCategory::Unit => "MTNK",
        EntityCategory::Infantry => "E1",
        EntityCategory::Aircraft => "ORCA",
        _ => panic!("the idle base fixture supplies only Foot categories"),
    };
    let mut actor = GameEntity::test_default_of_category(1, type_id, "Americans", 10, 10, category);
    sim.interner = crate::sim::intern::test_interner();
    // Original fixture end=none, +687=0 and no planning/Archive work. No
    // active controller or class tail is supplied by this comparison.
    actor.locomotor = None;
    sim.substrate.entities.insert(actor);
    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(false);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 2);
    sim
}

/// The inherited byte is saved by VERA snapshot286 and contributes to the
/// canonical world hash for Unit, Infantry and Aircraft. This is a Rust
/// persistence/hash regression, not original gamemd save-file equivalence.
#[test]
fn inherited_foot_idle_latch_roundtrips_and_hashes_for_every_foot_category() {
    use crate::sim::snapshot::GameSnapshot;
    for category in [
        EntityCategory::Unit,
        EntityCategory::Infantry,
        EntityCategory::Aircraft,
    ] {
        let mut sim = idle_base_fixture(category);
        // The production deserializer resets Scenario RNG; isolate this byte
        // by normalizing that independent load behavior before whole hashes.
        sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let clear_hash = sim.state_hash();
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .mission_leaf
                .foot_idle_entry_latch(),
            0
        );
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .mission_leaf
            .set_foot_idle_entry_latch(1);
        let entered_hash = sim.state_hash();
        assert_ne!(
            entered_hash, clear_hash,
            "inherited6B3 category {category:?}"
        );
        let bytes = GameSnapshot::save(&sim, 0, 0, "foot-idle-entry-latch", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        let actor = restored.substrate.entities.get(1).unwrap();
        assert_eq!(actor.category(), category);
        assert_eq!(actor.mission_leaf.foot_idle_entry_latch(), 1);
        assert_eq!(restored.state_hash(), entered_hash);
        let rng = rng_state(
            &restored.scenario_rng,
            &restored.main_rng,
            &restored.mapgen_rng,
        );
        assert!(!restored.foot_enter_idle_base(
            1,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert_eq!(
            rng_state(
                &restored.scenario_rng,
                &restored.main_rng,
                &restored.mapgen_rng
            ),
            rng
        );
        assert_eq!(restored.state_hash(), entered_hash);
        restored
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .mission_leaf
            .set_foot_idle_entry_latch(0);
        assert_eq!(
            restored.state_hash(),
            clear_hash,
            "only inherited6B3 changed"
        );
    }
}

fn drive_crush_fixture(
    input: &serde_json::Value,
) -> (Simulation, TrackInvocation, RuleSet, OverlayTypeRegistry) {
    drive_crush_fixture_with(input, "", "")
}

fn drive_crush_fixture_with(
    input: &serde_json::Value,
    general_extra: &str,
    type_extra: &str,
) -> (Simulation, TrackInvocation, RuleSet, OverlayTypeRegistry) {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::util::fixed_math::SIM_ONE;
    use crate::util::native_x87::NativeF32Bits;

    let (mut sim, invocation, _) = fixture(TrackFamily::Drive, 8);
    let yes = |key: &str| {
        if input[key].as_bool().unwrap() {
            "yes"
        } else {
            "no"
        }
    };
    let zone = match input["zone"].as_i64().unwrap() {
        0 => "Normal",
        11 => "WaterBeach",
        12 => "CrusherAll",
        zone => panic!("unexpected native zone {zone}"),
    };
    let ini = IniFile::from_str(&format!(
        "[General]\n{general_extra}\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n\
         Crusher={}\nMovementZone={zone}\nAccelerates={}\nTiltsWhenCrushes={}\n\
         {type_extra}\
         [OverlayTypes]\n0=FENCE\n[FENCE]\nWall={}\nCrushable={}\nStrength=100\n",
        yes("crusher"),
        yes("accelerates"),
        yes("tilts"),
        yes("wall"),
        yes("crushable"),
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let registry = OverlayTypeRegistry::from_ini(&ini, None);
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        33,
    ));
    let mut overlays = OverlayGrid::new(33, 33);
    if input["overlay"].as_bool().unwrap() {
        for y in 0..33 {
            for x in 0..33 {
                overlays.place_overlay(x, y, 0, 0);
            }
        }
    }
    sim.map.overlay_grid = Some(overlays);
    sim.substrate
        .entities
        .mover_facts_mut_for_test(1)
        .unwrap()
        .set_drive_accelerates_for_test(input["accelerates"].as_bool().unwrap());
    *sim.substrate.entities.health_mut_for_test(1).unwrap() =
        crate::sim::combat::Health::new(300);
    let actor = sim.substrate.entities.get_mut(1).unwrap();
    actor.foot_speed.set_speed_fraction(SIM_ONE);
    actor
        .foot_speed
        .set_crush_slowdown_for_test(input["initial_flag"].as_bool().unwrap());
    let mut rocking = crate::sim::rocking::RockingState::default();
    rocking.set_angles_native_for_test([0.0, f32::from_bits(0x3e99_999a)]);
    rocking.set_vel_forwards_native(NativeF32Bits::from_bits(0x3d23_d70a));
    assert!(sim.substrate.entities.set_rocking_for_test(1, Some(rocking)));
    let loco = sim
        .substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap();
    loco.store_drive_straight(input["straight"].as_bool().unwrap());
    loco.store_track_target_fraction(TrackFamily::Drive, SIM_ONE);
    loco.store_track_destination(TrackFamily::Drive, Some(DriveCoord::cell(20, 10, 0)));
    loco.store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(10, 7, 0)));
    (sim, invocation, rules, registry)
}

fn assert_crush_history_state(
    entities: &crate::sim::entity_store::EntityStore,
    id: u64,
    expected: &serde_json::Value,
) {
    let actor = entities.get(id).unwrap();
    let word =
        |field: &serde_json::Value| u32::from_str_radix(field.as_str().unwrap(), 16).unwrap();
    let fraction = |key: &str| {
        f64::from_bits(u64::from_str_radix(expected[key].as_str().unwrap(), 16).unwrap())
    };
    assert_eq!(
        actor.foot_speed.crush_slowdown(),
        expected["crush_flag"] == 1
    );
    assert_eq!(
        entities.rocking(id).unwrap().native_bits(),
        [
            word(&expected["rocking_bits"][0]),
            word(&expected["rocking_bits"][1]),
            word(&expected["rocking_bits"][2]),
            word(&expected["rocking_bits"][3]),
        ]
    );
    // The existing speed owner uses I16F16 instead of native binary64.
    assert!(
        (actor.foot_speed.applied_fraction().to_num::<f64>() - fraction("applied_bits")).abs()
            < 0.0001
    );
    assert!(
        (actor
            .locomotor
            .as_ref()
            .unwrap()
            .track_target_fraction(TrackFamily::Drive)
            .unwrap()
            .to_num::<f64>()
            - fraction("target_bits"))
        .abs()
            < 0.0001
    );
}

/// Original component histories plus production paid-point/Mark and full Unit
/// PerCell integration. Inputs supply admission, budget and uniform overlays;
/// this does not certify whole native path admission or rendering.
#[test]
fn crusher_all_paid_crossing_caps_the_next_track_speed_prefix() {
    use crate::sim::occupancy::CellListInsertion;
    use crate::util::fixed_math::SIM_ONE;

    let rows =
        crate::test_fixture::json("tools/spatial_oracle/unit_per_cell_overlay.drive_crush.json");
    let mut checked = 0;
    for row in rows.as_array().unwrap() {
        let input = &row["input"];
        // Drive Process is scheduled only in active gameplay. The additional
        // native GameActive=false control documents the query's loader gate.
        if !input["game_active"].as_bool().unwrap() {
            continue;
        }
        let (mut sim, invocation, rules, registry) = drive_crush_fixture(input);
        let occupant = input["occupant"].as_str().unwrap();
        let mut marked = false;
        let moved = sim.run_track_points_observed(
            invocation,
            8,
            Some(&rules),
            Some(&registry),
            &mut |sim, id, event| {
                if event != TrackWorldEvent::MarkPut {
                    return;
                }
                marked = true;
                let actor = sim.substrate.entities.get(id).unwrap();
                assert_eq!(
                    actor.foot_speed.crush_slowdown(),
                    input["initial_flag"].as_bool().unwrap()
                );
                let at = (actor.position.rx(), actor.position.ry());
                // These three controls supply the same post-Mark selected
                // lists as the native boundary, without changing the query.
                if occupant != "self" {
                    sim.substrate.occupancy.remove(at.0, at.1, id);
                    match occupant {
                        "none" => {}
                        "deck" => sim.substrate.occupancy.add(
                            at.0,
                            at.1,
                            id,
                            MovementLayer::Bridge,
                            None,
                            CellListInsertion::PrependNonBuilding,
                        ),
                        "infantry" => {
                            sim.substrate
                                .entities
                                .insert(GameEntity::test_default_of_category(
                                    2,
                                    "E1",
                                    "Americans",
                                    at.0,
                                    at.1,
                                    EntityCategory::Infantry,
                                ));
                            sim.substrate.occupancy.add(
                                at.0,
                                at.1,
                                2,
                                MovementLayer::Ground,
                                None,
                                CellListInsertion::PrependNonBuilding,
                            );
                        }
                        other => panic!("unexpected occupant {other}"),
                    }
                }
            },
        );
        assert_eq!(moved, 1, "{input}");
        assert!(marked);
        assert_crush_history_state(&sim.substrate.entities, 1, &row["pre_entry"]);
        let advance_speed = |sim: &mut Simulation| {
            let mover_facts = sim.substrate.entities.mover_facts(1).unwrap_or_default();
            let (entity, status) = sim.substrate.entities.get_mut_with_status_for_test(1).unwrap();
            super::super::track_speed::advance(
                entity,
                status.on_bridge(),
                mover_facts,
                rules.object("MTNK"),
                &rules,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.path_grid.as_deref(),
            );
        };
        advance_speed(&mut sim);
        assert_crush_history_state(&sim.substrate.entities, 1, &row["speed"]);
        assert!(!sim.substrate.entities.update_rocking(
            1,
            rules.object("MTNK").unwrap(),
            SIM_ONE,
            0,
        ));
        assert_crush_history_state(&sim.substrate.entities, 1, &row["rocking"]);
        let at = {
            let actor = sim.substrate.entities.get(1).unwrap();
            (actor.position.rx(), actor.position.ry())
        };
        sim.per_cell_process(
            1,
            super::super::PerCellReason::TurnComplete,
            &rules,
            Some(&registry),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        assert_crush_history_state(&sim.substrate.entities, 1, &row["per_cell"]);
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(at.0, at.1)
                .overlay_id
                .is_none(),
            !input["overlay"].as_bool().unwrap()
                || (input["crusher"].as_bool().unwrap() && input["wall"].as_bool().unwrap())
        );
        advance_speed(&mut sim);
        assert_crush_history_state(&sim.substrate.entities, 1, &row["retained_speed"]);
        let (entity, hot) = sim.substrate.entities.hot_slot_mut_for_test(1).unwrap();
        let health = hot.health();
        let on_bridge = hot.status().on_bridge();
        super::super::track_speed::publish_fresh_track_target(
            entity,
            health,
            on_bridge,
            300,
            &rules,
            sim.map.resolved_terrain.as_ref().unwrap(),
            sim.map.path_grid.as_deref(),
            &crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
            (20, 10),
            false,
            crate::rules::phobos_damaged_speed::DEFAULT_DAMAGED_SPEED,
        );
        advance_speed(&mut sim);
        assert_crush_history_state(&sim.substrate.entities, 1, &row["refreshed_speed"]);
        checked += 1;
    }
    assert_eq!(checked, 13);
}

#[test]
fn crush_slowdown_is_foot_owned_saved_and_hashed() {
    use crate::sim::snapshot::GameSnapshot;
    let mut sim = Simulation::new();
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    sim.interner = crate::sim::intern::test_interner();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(1, "BFRT", "Americans", 10, 10));
    let clear = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .foot_speed
        .set_crush_slowdown_for_test(true);
    assert_ne!(sim.state_hash(), clear);
    let actor = sim.substrate.entities.get_mut(1).unwrap();
    actor.locomotor = Some(super::super::locomotor::LocomotorState::for_test_kind(
        crate::rules::locomotor_type::LocomotorKind::Ship,
    ));
    assert!(
        actor.foot_speed.crush_slowdown(),
        "a locomotor replacement does not own Foot+6B5"
    );
    let hash = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "crush-slowdown", 0);
    let restored = GameSnapshot::load(&bytes).unwrap().sim;
    assert_eq!(restored.state_hash(), hash);
    assert!(
        restored
            .substrate
            .entities
            .get(1)
            .unwrap()
            .foot_speed
            .crush_slowdown()
    );
}

#[test]
fn retail_battle_fortress_preserves_nonaccelerating_speed_during_crush() {
    use crate::util::fixed_math::SIM_ONE;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let object = rules.object("BFRT").unwrap();
    assert_eq!(
        object.movement_zone,
        crate::rules::locomotor_type::MovementZone::CrusherAll
    );
    assert!(object.crusher);
    assert!(!object.accelerates);
    let rows =
        crate::test_fixture::json("tools/spatial_oracle/unit_per_cell_overlay.drive_crush.json");
    let (mut sim, invocation, _, registry) = drive_crush_fixture(&rows[0]["input"]);
    let type_ref = sim.intern("BFRT");
    let actor = sim.substrate.entities.get_mut(1).unwrap();
    actor.set_type_ref_for_test(type_ref);
    *sim.substrate.entities.health_mut_for_test(1).unwrap() =
        crate::sim::combat::Health::new(object.strength);
    sim.substrate
        .entities
        .mover_facts_mut_for_test(1)
        .unwrap()
        .set_drive_accelerates_for_test(object.accelerates);
    // The paid fixture supplies only track admission/budget. Type gates and
    // speed parameters below are read through the stock production reader.
    assert_eq!(
        sim.run_track_points(invocation, 8, Some(&rules), Some(&registry)),
        1
    );
    let mover_facts = sim.substrate.entities.mover_facts(1).unwrap_or_default();
    let (actor, status) = sim.substrate.entities.get_mut_with_status_for_test(1).unwrap();
    assert!(actor.foot_speed.crush_slowdown());
    assert_eq!(
        actor.foot_speed.applied_fraction(),
        SIM_ONE,
        "the current call paid its budget before crossing"
    );
    super::super::track_speed::advance(
        actor,
        status.on_bridge(),
        mover_facts,
        Some(object),
        &rules,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.path_grid.as_deref(),
    );
    assert_eq!(actor.foot_speed.applied_fraction(), SIM_ONE);
}

#[test]
fn phobos_overlay_key_false_suppresses_the_whole_wall_tilt() {
    let rows =
        crate::test_fixture::json("tools/spatial_oracle/unit_per_cell_overlay.drive_crush.json");
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "empty_ground")
        .unwrap();
    let (mut sim, invocation, rules, registry) = drive_crush_fixture_with(
        &row["input"],
        "Phobos=yes\n",
        "TiltsWhenCrushes.Overlays=no\n",
    );
    assert!(rules.phobos());
    assert_eq!(
        rules
            .object("MTNK")
            .unwrap()
            .phobos_tilts_when_crushes_overlays,
        Some(false)
    );
    let moved = sim.run_track_points_observed(
        invocation,
        8,
        Some(&rules),
        Some(&registry),
        &mut |sim, id, event| {
            if event == TrackWorldEvent::MarkPut {
                let actor = sim.substrate.entities.get(id).unwrap();
                let at = (actor.position.rx(), actor.position.ry());
                sim.substrate.occupancy.remove(at.0, at.1, id);
            }
        },
    );
    assert_eq!(moved, 1);
    assert_eq!(
        sim.substrate.entities.rocking(1).unwrap().native_bits()[3],
        0x3d23_d70a,
        "the overlay key false keeps the pre-crush rate"
    );
}

#[test]
fn phobos_vehicle_key_false_suppresses_the_unit_crush_tilt() {
    let rows =
        crate::test_fixture::json("tools/spatial_oracle/unit_per_cell_overlay.drive_crush.json");
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "nonwall_overlay")
        .unwrap();
    let (mut sim, invocation, rules, registry) = drive_crush_fixture_with(
        &row["input"],
        "Phobos=yes\n",
        "TiltsWhenCrushes.Vehicles=no\n",
    );
    assert_eq!(
        rules
            .object("MTNK")
            .unwrap()
            .phobos_tilts_when_crushes_vehicles,
        Some(false)
    );
    let moved = sim.run_track_points_observed(
        invocation,
        8,
        Some(&rules),
        Some(&registry),
        &mut |_, _, _| {},
    );
    assert_eq!(moved, 1);
    assert_eq!(
        sim.substrate.entities.rocking(1).unwrap().native_bits()[3],
        0x3d23_d70a,
        "the vehicle key false keeps the pre-crush rate"
    );
}
