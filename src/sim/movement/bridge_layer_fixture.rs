//! The Foot bridge-layer corpus's scenes (`tools/spatial_oracle/foot_bridge_layer.json`):
//! its candidates, cells, zones and shared-dummy checks, shared by this
//! crate's tests and those of the crates above it. Supplied scalar/zone
//! fixtures are inputs, not map-loader or flood-fill goldens.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::tube_facts::{TubeFact, TubeId};
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::pathfinding::{PathGrid, zone_map::ZoneGrid};
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

pub fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/foot_bridge_layer.json")
}

pub fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: value[0].as_i64().unwrap() as i32,
        y: value[1].as_i64().unwrap() as i32,
        z: value[2].as_i64().unwrap() as i32,
    }
}

fn pair(value: &Value) -> (u16, u16) {
    (
        value[0].as_i64().unwrap() as u16,
        value[1].as_i64().unwrap() as u16,
    )
}

pub fn candidate(
    input: &Value,
    id: u64,
    type_name: &str,
) -> (GameEntity, crate::sim::entity_store::HotRow) {
    let current = coord(&input["current"]);
    let head = coord(&input["stored_head"]);
    let kind = match input["family"].as_str().unwrap() {
        "drive" => LocomotorKind::Drive,
        "ship" => LocomotorKind::Ship,
        "walk" => LocomotorKind::Walk,
        "hover" => LocomotorKind::Hover,
        _ => unreachable!(),
    };
    let mut entity = GameEntity::test_default(id, type_name, "Victim", 0, 0);
    entity.set_category_for_test(if kind == LocomotorKind::Walk {
        EntityCategory::Infantry
    } else {
        EntityCategory::Unit
    });
    entity.mission_leaf =
        crate::sim::mission::MissionLeafState::for_entity_category(entity.category());
    entity
        .position
        .set_rx_for_test((current.x / 256).clamp(0, i32::from(u16::MAX)) as u16);
    entity
        .position
        .set_ry_for_test((current.y / 256).clamp(0, i32::from(u16::MAX)) as u16);
    entity.position.set_sub_x_for_test(SimFixed::from_num(
        current.x - i32::from(entity.position.rx()) * 256,
    ));
    entity.position.set_sub_y_for_test(SimFixed::from_num(
        current.y - i32::from(entity.position.ry()) * 256,
    ));
    entity
        .position
        .set_exact_z_leptons_for_test(Some(current.z));
    let mut hot = crate::sim::entity_store::HotRow::constructed(
        entity.construction_frame_hint(),
        100,
    );
    hot.status_mut_for_test()
        .set_on_bridge_for_test(input["on_bridge"].as_bool().unwrap());
    if input["locomotor_present"].as_bool().unwrap() {
        entity.locomotor = Some(LocomotorState::for_test_kind(kind));
        let track = {
            let mut value = crate::sim::components::TrackProgress::default();
            value.set_turn_index(input["turn_index"].as_i64().unwrap_or(-1) as i32);
            value.set_cursor(input["cursor"].as_i64().unwrap_or(0) as i32);
            value
        };
        match kind {
            LocomotorKind::Drive => {
                assert!(
                    entity
                        .locomotor
                        .as_mut()
                        .unwrap()
                        .install_drive_state_for_test(Some(
                            DriveLocomotionRuntime::default()
                                .with_head_to_for_test(Some(head))
                                .with_track_for_test(track)
                        ))
                )
            }
            LocomotorKind::Ship => {
                assert!(
                    entity
                        .locomotor
                        .as_mut()
                        .unwrap()
                        .install_ship_state_for_test(Some(
                            ShipLocomotionRuntime::default()
                                .with_head_to_for_test(Some(head))
                                .with_track_for_test(track)
                        ))
                )
            }
            LocomotorKind::Hover => entity
                .locomotor
                .as_mut()
                .and_then(|loco| loco.hover_runtime_mut())
                .unwrap()
                .set_head(Some(head)),
            _ => entity.locomotor.as_mut().unwrap().set_step_head(Some(head)),
        }
    }
    // Tube state lives in the store column: callers install it with
    // [`install_tube`] after `insert_with_hot_for_test`.
    if input["nav_com_coord"].is_array() {
        let nav = coord(&input["nav_com_coord"]);
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell {
                rx: (nav.x / 256) as u16,
                ry: (nav.y / 256) as u16,
            }));
    }
    (entity, hot)
}

/// Install the corpus tube row (TubeId(0)) for `id`, if the input has
/// one, through the store column after the candidate was inserted.
pub fn install_tube(
    entities: &mut crate::sim::entity_store::EntityStore,
    input: &Value,
    id: u64,
) {
    if input["tube"].is_array() {
        entities.set_low_bridge_tube_state(
            id,
            Some(LowBridgeTubeMovementState::for_test(
                TubeId(0),
                0,
                DriveCoord { x: 0, y: 0, z: 0 },
            )),
        );
    }
}

pub fn terrain(input: &Value) -> ResolvedTerrainGrid {
    let supplied = input["cells"].as_array().unwrap();
    let width = supplied
        .iter()
        .map(|cell| pair(&cell["xy"]).0 + 1)
        .max()
        .unwrap_or(16)
        .max(16);
    let height = supplied
        .iter()
        .map(|cell| pair(&cell["xy"]).1 + 1)
        .max()
        .unwrap_or(16)
        .max(16);
    let mut cells: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| crate::map::resolved_terrain::test_clear_cell(x, y)))
        .collect();
    for scalar in supplied {
        let (x, y) = pair(&scalar["xy"]);
        let cell = &mut cells[usize::from(y) * usize::from(width) + usize::from(x)];
        cell.level = scalar["level"].as_i64().unwrap() as u8;
        cell.slope_type = scalar["slope"].as_u64().unwrap() as u8;
        cell.bridge_facts.raw_flags = scalar["flags"].as_u64().unwrap() as u32;
    }
    let tubes = input["tube"]
        .as_array()
        .map(|tube| {
            vec![TubeFact::explicit(
                (0, 0),
                pair(&Value::Array(tube.clone())),
                0,
                vec![0],
            )]
        })
        .unwrap_or_default();
    let mut terrain = ResolvedTerrainGrid::from_cells_with_tubes(width, height, cells, tubes);
    terrain.test_set_native_allocated_cells(
        &supplied
            .iter()
            .map(|cell| pair(&cell["xy"]))
            .collect::<Vec<_>>(),
    );
    reset_dummy(&terrain, input);
    terrain
}

pub fn reset_dummy(terrain: &ResolvedTerrainGrid, input: &Value) {
    let dummy = terrain.shared_cell_dummy();
    let raw = &input["dummy"];
    dummy.set_level_slope(
        raw["level"].as_i64().unwrap() as i8,
        raw["slope"].as_u64().unwrap() as u8,
    );
    dummy.write_raw_flags(raw["flags"].as_u64().unwrap() as u32);
    dummy.stamp_coord(
        raw["xy"][0].as_i64().unwrap() as i32,
        raw["xy"][1].as_i64().unwrap() as i32,
    );
}

pub fn zones(terrain: &ResolvedTerrainGrid, row: &Value) -> ZoneGrid {
    let supplied = &row["zones"];
    let size = pair(&supplied["size"]);
    let records: Vec<_> = supplied["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| BridgeEndpointRecord {
            endpoint_a: pair(&record["a"]),
            endpoint_b: pair(&record["b"]),
            active: record["active"].as_bool().unwrap(),
            bridge_kind: BridgeRecordKind::High,
        })
        .collect();
    let mut zones = ZoneGrid::build_with_native_bridge_geometry(
        &PathGrid::from_resolved_terrain(terrain),
        terrain,
        &records,
        terrain.width(),
        terrain.height(),
        Some((i32::from(size.0), i32::from(size.1))),
    );
    let base = zones.base_topology_mut_for_test();
    base.zone_ids_mut_for_test().fill(0);
    for cell in supplied["group_cells"].as_array().unwrap() {
        let (x, y) = pair(&cell["xy"]);
        base.zone_ids_mut_for_test()
            [usize::from(y) * usize::from(terrain.width()) + usize::from(x)] =
            cell["group"].as_u64().unwrap() as crate::sim::pathfinding::zone_map::ZoneId;
    }
    let labels: Vec<_> = supplied["raw_labels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as crate::sim::pathfinding::zone_map::ZoneId)
        .collect();
    for raw in base.raw_zone_ids_by_row_mut_for_test() {
        *raw = labels.clone();
    }
    reset_dummy(terrain, &row["input"]);
    zones
}

pub fn assert_dummy(terrain: &ResolvedTerrainGrid, expected: &Value, context: &str) {
    let dummy = terrain.shared_cell_dummy();
    let snap = dummy.snapshot();
    assert_eq!(
        snap.coord,
        (
            expected["xy"][0].as_i64().unwrap() as i32,
            expected["xy"][1].as_i64().unwrap() as i32
        ),
        "{context}: Dummy coordinate"
    );
    assert_eq!(
        (snap.level, snap.slope_type, dummy.raw_flags()),
        (
            expected["level"].as_i64().unwrap() as i8,
            expected["slope"].as_u64().unwrap() as u8,
            expected["flags"].as_u64().unwrap() as u32
        ),
        "{context}: retained Dummy fields"
    );
}
