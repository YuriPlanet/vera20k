//! Production movement regressions for Object Z write cadence.

use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::util::fixed_math::{SIM_ONE, SimFixed};

#[test]
fn retained_cell_virtuals_read_dummy_without_relooking_up_its_live_coordinate() {
    let mut sim = Simulation::new();
    let mut terrain = terrain();
    let allocated: Vec<_> = (0..8)
        .flat_map(|y| (0..8).map(move |x| (x, y)))
        .filter(|&cell| cell != (0, 0))
        .collect();
    terrain.test_set_native_allocated_cells(&allocated);
    terrain.cell_mut_for_test(3, 3).unwrap().level = 5;
    terrain.test_set_dummy_cell_level_slope(2, 0);
    // The retained target is Dummy, later stamped onto a REAL cell's XY.
    // A lookup at either the command (0,0) or the live (3,3) is incorrect.
    terrain.shared_cell_dummy().stamp_coord(3, 3);
    sim.install_resolved_terrain_for_new_map(terrain);
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let expected = DriveCoord {
        x: 896,
        y: 896,
        z: 208,
    };
    assert_eq!(
        super::navcom::nav_target_coordinate(
            crate::sim::components::NavTargetRef::cell(0, 0),
            None,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            Some(terrain),
            None,
        )
        .unwrap(),
        expected,
    );
    assert_eq!(
        super::ground_pose::target_get_coords(
            crate::sim::combat::TargetKind::Cell(0, 0),
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            Some(&cells)
        ),
        Some(expected),
    );
    assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (3, 3));
    // A fresh Map lookup retains its distinct, stamping behavior.
    assert_eq!(super::navcom::target_cell_coord(0, 0, Some(&cells)).x, 128);
    assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (0, 0));
}

fn terrain() -> ResolvedTerrainGrid {
    ResolvedTerrainGrid::from_cells(
        8,
        8,
        (0..8)
            .flat_map(|y| (0..8).map(move |x| cell(x, y)))
            .collect(),
    )
}

fn mover(sim: &mut Simulation, kind: LocomotorKind) -> GameEntity {
    let mut entity = GameEntity::test_default(1, "MOVER", "Americans", 3, 3);
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_type_ref_for_test(sim.intern("MOVER"));
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    entity.position.set_exact_z_leptons_for_test(Some(731));
    match kind {
        LocomotorKind::Drive => {
            entity.foot_speed.set_speed_fraction(SIM_ONE);
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_drive_state_for_test(Some(
                        DriveLocomotionRuntime::default()
                            .with_target_speed_fraction_for_test(SIM_ONE)
                    ))
            )
        }
        LocomotorKind::Ship => {
            entity.foot_speed.set_speed_fraction(SIM_ONE);
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_ship_state_for_test(Some(
                        ShipLocomotionRuntime::default()
                            .with_target_speed_fraction_for_test(SIM_ONE)
                    ))
            )
        }
        LocomotorKind::Walk => {
            entity.set_category_for_test(EntityCategory::Infantry);
            entity.set_is_voxel_for_test(false);
            entity.set_sub_cell_for_test(Some(0));
            // Walk follows its Foot+5E0 route toward its destination.
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .set_walk_destination(Some(DriveCoord::cell(3, 1, 0)));
            entity.navigation.set_path_replay_for_test(
                crate::sim::components::FootPathQueue::for_test(vec![0, 0], 0, Some((3, 3))),
            );
        }
        _ => unreachable!(),
    }
    entity
}

/// A rules-less Drive/Ship mover pays `budget` leptons a Process: Foot+578
/// scales its type speed (the `Speed=4` fallback, 10 leptons a frame), as the
/// live getter confirms, and the track prefix keeps the class target fraction
/// it is given.
fn set_track_budget(entity: &mut GameEntity, budget: i32) {
    let fraction = (SimFixed::from_num(budget) + SimFixed::lit("0.5")) / SimFixed::from_num(10);
    entity.foot_speed.set_speed_fraction(fraction);
    assert_eq!(
        crate::sim::movement::owner_current_speed(entity, None, 1.0, &Default::default()),
        budget
    );
    let loco = entity.locomotor.as_mut().unwrap();
    let family =
        crate::sim::movement::track_process::TrackFamily::from_kind(loco.active_kind()).unwrap();
    assert!(loco.ensure_installed_track_state());
    assert!(loco.store_track_target_fraction(family, fraction));
}

fn seed_track(entity: &mut GameEntity, kind: LocomotorKind, cursor: i32, head: DriveCoord) {
    let track = crate::sim::components::TrackProgress::for_test(0, cursor, false, 0);
    match kind {
        LocomotorKind::Drive => {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.ensure_installed_track_state());
            assert!(state.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Drive,
                Some(head)
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Drive,
                track
            ));
            assert!(state.store_track_valid(
                crate::sim::movement::track_process::TrackFamily::Drive,
                true
            ));
        }
        LocomotorKind::Ship => {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.ensure_installed_track_state());
            assert!(state.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Ship,
                Some(head)
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Ship,
                track
            ));
            assert!(
                state.store_track_valid(
                    crate::sim::movement::track_process::TrackFamily::Ship,
                    true
                )
            );
        }
        _ => unreachable!(),
    }
}

fn track(entity: &GameEntity) -> crate::sim::components::TrackProgress {
    match entity.locomotor.as_ref().unwrap().active_kind() {
        LocomotorKind::Drive => entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track(),
        LocomotorKind::Ship => entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track(),
        _ => unreachable!(),
    }
}

fn insert(sim: &mut Simulation, entity: GameEntity) {
    // This fixture inserts a live object-list entry, so its lifecycle mark
    // must agree. Forced terminal relinking intentionally respects this flag.
    let id = entity.stable_id();
    sim.substrate.occupancy.add(
        entity.position.rx(),
        entity.position.ry(),
        1,
        MovementLayer::Ground,
        entity.sub_cell(),
        crate::sim::occupancy::CellListInsertion::from_category(entity.category()),
    );
    sim.substrate.entities.insert(entity);
    let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
}

fn tick(sim: &mut Simulation, terrain: &ResolvedTerrainGrid, grid: &PathGrid, frame: u32) {
    tick_with_rules(sim, terrain, grid, frame, None);
}

fn tick_with_rules(
    sim: &mut Simulation,
    terrain: &ResolvedTerrainGrid,
    grid: &PathGrid,
    frame: u32,
    rules: Option<&RuleSet>,
) {
    sim.map.resolved_terrain = Some(terrain.clone());
    install_fixture_path_grid(&mut sim.map.path_grid, Some(grid));
    sim.session.set_tick_for_test(u64::from(frame));
    sim.session.set_binary_frame_for_test(frame);
    sim.process_ground_locomotor_stats_for_test(1, rules, None)
        .expect("fixture reached an unsupported production movement receiver");
}

#[test]
fn moving_ramp_snapshot_continues_residual_bridge_crossing_through_paid_points() {
    use crate::sim::snapshot::GameSnapshot;

    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut terrain = terrain();
        terrain.cell_mut_for_test(3, 3).unwrap().level = 4;
        terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 2;
        terrain.cell_mut_for_test(3, 2).unwrap().slope_type = 2;
        let mut grid = PathGrid::from_resolved_terrain(&terrain);
        grid.set_bridge_cell_decoupled_for_test(3, 2, 0, true, true, 4, true);
        let mut sim = Simulation::with_seed(71);
        assert_eq!(sim.substrate.allocate_stable_id(), 1);
        sim.rebuild_caches_after_load(
            terrain.clone(),
            Default::default(),
            &crate::sim::runtime::SimResources::empty().rules,
        );
        let mut entity = mover(&mut sim, kind);
        entity.position.set_z_for_test(4);
        entity.position.set_sub_y_for_test(SimFixed::from_num(7));
        entity
            .position
            .set_exact_z_leptons_for_test(ground_pose::ground_surface_z_at(
                ground_pose::position_world_xy(&entity.position),
                false,
                Some(&terrain),
                Some(&grid),
            ));
        let prior_paid_z = entity.position.exact_z_leptons();
        set_track_budget(&mut entity, 7);
        seed_track(&mut entity, kind, 11, DriveCoord::cell(3, 2, 731));
        insert(&mut sim, entity);
        sim.substrate
            .entities
            .body_facing_mut_for_test(1)
            .unwrap()
            .snap(0x0000, 0);
        tick(&mut sim, &terrain, &grid, 0);
        sim.session.set_tick_for_test(1);
        sim.session.set_binary_frame_for_test(1);
        let (entity, status) = sim.substrate.entities.get_with_status(1).unwrap();
        assert_eq!(
            (entity.position.rx(), entity.position.ry()),
            (3, 2),
            "{kind:?}"
        );
        assert!(status.on_bridge(), "{kind:?}");
        assert_eq!(entity.position.exact_z_leptons(), prior_paid_z, "{kind:?}");
        assert_ne!(
            entity.position.exact_z_leptons(),
            ground_pose::ground_surface_z_at(
                ground_pose::position_world_xy(&entity.position),
                true,
                Some(&terrain),
                Some(&grid)
            ),
            "snapshot must capture the native residual height lag: {kind:?}"
        );
        assert_eq!(
            (
                track(entity).cursor(),
                track(entity).residual(),
                ground_pose::position_world_xy(&entity.position)[1] / 256
            ),
            (11, 7, 2)
        );

        // Native load resets Scenario RNG. Keep the original at that same
        // canonical point, while retaining the independent process streams.
        sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = GameSnapshot::save(&sim, 0, 0, "moving-ramp-residual", 0);
        let mut restored = GameSnapshot::load(&bytes)
            .expect("moving ramp snapshot")
            .sim;
        // The original and restored controls run as independent test processes.
        restored.main_rng = sim.main_rng.clone();
        restored.mapgen_rng = sim.mapgen_rng.clone();
        restored
            .restore_after_snapshot_load()
            .expect("moving ramp identities and occupation");
        restored.rebuild_caches_after_load(
            terrain.clone(),
            Default::default(),
            &crate::sim::runtime::SimResources::empty().rules,
        );
        assert_eq!(
            restored.state_hash(),
            sim.state_hash(),
            "restored residual state: {kind:?}"
        );
        assert_eq!(
            restored
                .substrate
                .occupancy
                .count_on_layer(3, 2, MovementLayer::Bridge),
            1
        );
        let restored_terrain = restored
            .map
            .resolved_terrain
            .clone()
            .expect("restored terrain cache");

        for frame in 1..=3 {
            tick(&mut sim, &terrain, &grid, frame);
            tick(&mut restored, &restored_terrain, &grid, frame);
            sim.session.set_tick_for_test(u64::from(frame) + 1);
            sim.session.set_binary_frame_for_test(frame + 1);
            restored.session.set_tick_for_test(sim.session.tick());
            restored
                .session
                .set_binary_frame_for_test(sim.session.binary_frame());
            let (original, orig_status) = sim.substrate.entities.get_with_status(1).unwrap();
            let (loaded, loaded_status) = restored.substrate.entities.get_with_status(1).unwrap();
            let pose = |entity: &GameEntity, status: crate::sim::entity_store::HotStatus| {
                (
                    entity.position.rx(),
                    entity.position.ry(),
                    entity.position.sub_x(),
                    entity.position.sub_y(),
                    entity.position.z(),
                    entity.position.exact_z_leptons(),
                    status.on_bridge(),
                    entity.navigation.path_replay().clone(),
                )
            };
            assert_eq!(
                pose(loaded, loaded_status),
                pose(original, orig_status),
                "paid continuation {kind:?}, frame {frame}"
            );
            assert!(loaded_status.on_bridge());
            assert_eq!(track(loaded).cursor(), 11 + frame as i32);
            assert_ne!(
                loaded.position.exact_z_leptons(),
                prior_paid_z,
                "the first actual paid point must replace the saved height lag"
            );
            assert_eq!(
                restored.state_hash(),
                sim.state_hash(),
                "whole-world paid continuation {kind:?}, frame {frame}"
            );
        }
    }
}

#[test]
fn surface_query_uses_live_fixed_slot_alias_and_stamps_nonzero_shared_dummy() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(0, 2).unwrap().level = 3;
    assert_eq!(
        ground_pose::ground_surface_z_at([512 * 256, 256], false, Some(&terrain), None),
        Some(312)
    );
    let dummy = terrain.shared_cell_dummy();
    dummy.set_level_slope(2, 1);
    dummy.stamp_coord(9, 9);
    assert_eq!(
        ground_pose::ground_surface_z_at(
            [500 * 256 + 128, 501 * 256 + 128],
            true,
            Some(&terrain),
            None
        ),
        Some(676)
    );
    assert_eq!(dummy.snapshot().coord, (500, 501));
}

#[test]
fn live_surface_and_coordinate_setter_match_all_native_ramp_vectors() {
    let fixture: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/ramp_height_vectors.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert_eq!(
        cases.len(),
        158,
        "review coverage when the native fixture changes"
    );
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let coord = &case["coord"];
        let xy = [
            coord[0].as_i64().unwrap() as i32,
            coord[1].as_i64().unwrap() as i32,
        ];
        let missing = case["missing"].as_bool().unwrap();
        let level = case["level"].as_i64().unwrap() as i8;
        let slope = case["ramp"].as_u64().unwrap() as u8;
        // All real probes resolve one native 512-wide slot, including the
        // negative-X alias (-1,1) -> (511,0). Missing cases use the live dummy.
        let mut terrain = ResolvedTerrainGrid::from_cells(
            512,
            4,
            if missing {
                Vec::new()
            } else {
                (0..4)
                    .flat_map(|y| (0..512).map(move |x| cell(x, y)))
                    .collect()
            },
        );
        let dummy = terrain.shared_cell_dummy();
        dummy.stamp_coord(9, 9);
        if missing {
            dummy.set_level_slope(level, slope);
        } else {
            let stored = &case["stored_cell"];
            let cell = terrain
                .cell_mut_for_test(
                    stored[0].as_u64().unwrap() as u16,
                    stored[1].as_u64().unwrap() as u16,
                )
                .unwrap();
            cell.level = level as u8;
            cell.slope_type = slope;
        }
        assert_eq!(
            ground_pose::ground_surface_z_at(xy, false, Some(&terrain), None),
            Some(case["native"]["ground_z"].as_i64().unwrap() as i32),
            "{name}"
        );
        let mut position = GameEntity::test_default(1, "MOVER", "Americans", 0, 0).position;
        position.set_sub_x_for_test(SimFixed::from_num(xy[0]));
        position.set_sub_y_for_test(SimFixed::from_num(xy[1]));
        position.set_exact_z_leptons_for_test(Some(coord[2].as_i64().unwrap() as i32));
        let on_bridge = case["on_bridge"].as_bool().unwrap();
        let requested = case["requested_height"].as_i64().unwrap() as i32;
        position.set_height(on_bridge, requested, Some(&terrain), None);
        assert_eq!(
            position.exact_z_leptons(),
            Some(case["native"]["set_height_raw_z"].as_i64().unwrap() as i32),
            "{name}"
        );
        assert_eq!(ground_pose::position_world_xy(&position), xy, "{name}");
        if missing {
            let expected = &case["native"]["dummy_coord"];
            assert_eq!(
                dummy.snapshot().coord,
                (
                    expected[0].as_i64().unwrap() as i32,
                    expected[1].as_i64().unwrap() as i32
                ),
                "{name}"
            );
        }
    }
}

/// SetHeight (`0x005F5FA0`) writes the ground under the Location plus the
/// height, plus the deck OnBridge. The ground comes from resolved terrain,
/// else a PathGrid, else the Dummy cell's flat level 0. An unsupported slope
/// leaves Z alone.
#[test]
fn set_height_samples_terrain_then_path_grid_then_the_dummy_ground() {
    use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
    let mut terrain = terrain();
    terrain.cell_mut_for_test(3, 3).unwrap().level = 2;
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut position = GameEntity::test_default(1, "MOVER", "Americans", 3, 3).position;
    position.set_z_for_test(1);
    position.set_height(true, 10, Some(&terrain), None);
    assert_eq!(
        position.exact_z_leptons(),
        Some(208 + BRIDGE_DECK_HEIGHT_LEPTONS + 10)
    );
    position.set_height(false, 10, None, Some(&grid));
    assert_eq!(position.exact_z_leptons(), Some(208 + 10));
    position.set_height(true, 10, None, None);
    assert_eq!(
        position.exact_z_leptons(),
        Some(BRIDGE_DECK_HEIGHT_LEPTONS + 10)
    );
    terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 21;
    position.set_height(false, 0, Some(&terrain), None);
    assert_eq!(
        position.exact_z_leptons(),
        Some(BRIDGE_DECK_HEIGHT_LEPTONS + 10)
    );
}

/// `FootClass::SetLocation` and the parasite in the Foot: the original leaves
/// it behind, Ares moves it along, and so does a recording of the 9.5.3
/// client; the 9.5.4 client moves it only while it is in limbo.
#[test]
fn a_recorded_client_moves_a_parasite_on_the_map_with_its_victim_or_not() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::recording_rules::RecordingRules;
    let new = Some(CncnetClient::V9_5_4);
    for ares in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares);
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MOVER\n[MOVER]\nStrength=100\nSpeed=4\n",
        ))
        .unwrap();
        for client in [None, Some(CncnetClient::V9_5_3), new] {
            rules.set_recording_for_test(client.map(RecordingRules::new));
            for limbo in [false, true] {
                let mut sim = Simulation::new();
                let owner = sim.intern("Americans");
                for id in [1, 2] {
                    let mut entity = GameEntity::test_default(id, "MOVER", "Americans", 3, 3);
                    entity.set_owner_for_test(owner);
                    sim.substrate.entities.insert(entity);
                }
                let entities = &mut sim.substrate.entities;
                let status = entities.status_mut_for_test(2).unwrap();
                status.lifecycle_mut_for_test().set_in_limbo_for_test(limbo);
                let victim = entities.get_mut(1).unwrap();
                victim.parasite_mut().set_eater_for_test(Some(2));
                let from = super::ground_pose::position_world_coord(&victim.position);
                let to = DriveCoord::cell(6, 3, 0);
                super::ground_pose::foot_set_location(entities, 1, to, &rules, &sim.interner);
                let at = |id| {
                    super::ground_pose::position_world_coord(&entities.get(id).unwrap().position)
                };
                assert_eq!(at(1), to);
                let follows = if client == new { limbo } else { ares };
                assert_eq!(
                    at(2),
                    if follows { to } else { from },
                    "Ares {ares}, {client:?}, limbo {limbo}"
                );
            }
        }
    }
}

fn cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    crate::map::resolved_terrain::ResolvedTerrainCell {
        // Every row the Drive/Ship fixtures use admits, so the native
        // Unit+1AC (the chain query) answers from occupancy alone.
        speed_costs: crate::rules::terrain_rules::SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..Default::default()
        },
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

#[test]
fn destination_cell_height_keeps_receiver_before_structural_lookup() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(0, 0).unwrap().level = 7;
    terrain.test_set_dummy_cell_level_slope(-3, 0);
    let real = terrain.native_cell_identity((0, 0));
    terrain.write_native_cell_flags(real, 0x100);
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 3, 3);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    super::navcom::set_destination_internal_cell(
        &mut entity,
        (u16::MAX, u16::MAX),
        Some(&terrain),
        0,
    );
    // Original486840/47B3A0 returns(-128,-128,-311): native adds0.5 before
    // truncation, including negative heights. Setter4AFD40 then looks up real
    // cell(0,0), because signed division truncates toward zero, and adds416.
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination(),
        Some(crate::sim::components::DriveCoord {
            x: -128,
            y: -128,
            z: 105
        })
    );
    assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (-1, -1));
}

/// GetCoords' XY: a mobile's Location (`0x005F65A0`); a building's Location
/// plus `(dimension - 1) * 128` on each axis (`0x00447AC0`: `SHL 7; SUB
/// 0x80`), from the foundation its type stamped on it. A name the foundation
/// table lacks reads as its default 1x1.
#[test]
fn getcoords_xy_is_the_location_or_a_buildings_foundation_centre() {
    let mut entity = GameEntity::test_default(1, "BLDG", "Enemy", 10, 20);
    entity.position.set_sub_x_for_test(SimFixed::from_num(200));
    entity.position.set_sub_y_for_test(SimFixed::from_num(33));
    let raw = [10 * 256 + 200, 20 * 256 + 33];
    assert_eq!(
        ground_pose::object_center_xy(&entity),
        raw,
        "mobile GetCoords is raw"
    );
    entity.set_category_for_test(crate::map::entities::EntityCategory::Structure);
    for (foundation, expected) in [
        ("1x1", raw),
        ("2x2", [raw[0] + 128, raw[1] + 128]),
        ("4x3", [raw[0] + 384, raw[1] + 256]),
        ("", raw),
        ("not-a-native-foundation", raw),
    ] {
        entity
            .seldom
            .type_facts
            .set_foundation_for_test(foundation.to_string().into());
        assert_eq!(
            ground_pose::object_center_xy(&entity),
            expected,
            "foundation {foundation:?}"
        );
    }
}

/// A Location on the map keeps the cell `0x0041BEA0` reads (each axis divided
/// by 256 toward zero) and the remainder. Off it, the unsigned cell clamps and
/// the sub-cell keeps the rest, so negative and 16-bit-aliased coordinates,
/// which the Walk completion oracle feeds, read back unchanged.
#[test]
fn a_location_keeps_its_cell_and_reads_back_unchanged() {
    use super::ground_pose::position_world_xy;
    let mut position = GameEntity::test_default(1, "ACTOR", "Americans", 0, 0).position;
    let alias = (16 + 65536) * 256 + 192;
    for (world, cell, sub) in [
        (0, 0, 0),
        (255, 0, 255),
        (256, 1, 0),
        (511 * 256 + 255, 511, 255),
        (-1, 0, -1),
        (-256, 0, -256),
        (-32768, 0, -32768),
        (alias, 65535, alias - 65535 * 256),
    ] {
        position.put_world_xy([world, world]);
        assert_eq!([position.rx(), position.ry()], [cell, cell], "{world}");
        assert_eq!(position.sub_x(), SimFixed::from_num(sub), "{world}");
        assert_eq!(position_world_xy(&position), [world, world]);
    }
}
