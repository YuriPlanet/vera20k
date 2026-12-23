//! Tests for bridge runtime state construction and state transitions.

use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::map::tube_facts::{TubeFact, TubeId};
use crate::sim::overlay_grid::OverlayCell;

include!("record_native_tests.rs");

#[test]
fn playfield_retail_high_bridge_walks_make_native_records_monotone() {
    assert!(
        HIGH_BRIDGE_WALK_DIRECTION
            .iter()
            .copied()
            .filter(|direction| *direction >= 0)
            .all(|direction| matches!(direction, 2 | 4))
    );
}

/// 5x1 grid: ground at (0,0), bridge at (1,0)-(3,0), ground at (4,0).
fn make_bridge_terrain() -> ResolvedTerrainGrid {
    const BRIDGE_SET_START: u16 = 100;
    const EAST_WALK_SLOT: i32 = 6;
    let mut cells = Vec::new();
    for rx in 0..5u16 {
        let on_bridge = (1..=3).contains(&rx);
        let is_record_tile = rx == 0 || rx == 3;
        cells.push(ResolvedTerrainCell {
            final_tile_index: if is_record_tile {
                i32::from(BRIDGE_SET_START) + EAST_WALK_SLOT
            } else {
                0
            },
            final_sub_tile: if is_record_tile { 4 } else { 0 },
            ground_walk_blocked: on_bridge,
            zone_type: if on_bridge { 6 } else { 0 },
            has_bridge_deck: on_bridge,
            bridge_walkable: on_bridge,
            bridge_transition: rx == 1 || rx == 3,
            bridge_deck_level: if on_bridge { 4 } else { 0 },
            bridge_facts: crate::map::bridge_facts::BridgeCellFacts {
                raw_flags: if on_bridge {
                    crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                } else {
                    0
                },
                ..Default::default()
            },
            ..crate::map::resolved_terrain::test_flat_cell(rx, 0)
        });
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(5, 1, cells);
    terrain.test_set_high_bridge_set_starts(Some(BRIDGE_SET_START), None);
    terrain
}

fn high_record_fixture(
    width: u16,
    height: u16,
    bridge_set_start: Option<u16>,
    wood_bridge_set_start: Option<u16>,
    mut configure: impl FnMut(&mut ResolvedTerrainCell),
) -> ResolvedTerrainGrid {
    let mut template = make_bridge_terrain().cell(4, 0).unwrap().clone();
    template.final_tile_index = 0;
    template.final_sub_tile = 0;
    template.has_bridge_deck = false;
    template.bridge_walkable = false;
    template.bridge_transition = false;
    template.bridge_deck_level = 0;
    template.bridge_facts = Default::default();

    let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
    for ry in 0..height {
        for rx in 0..width {
            let mut cell = template.clone();
            cell.rx = rx;
            cell.ry = ry;
            configure(&mut cell);
            cells.push(cell);
        }
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
    terrain.test_set_high_bridge_set_starts(bridge_set_start, wood_bridge_set_start);
    terrain
}

fn render_overlay(
    overlay: Option<crate::rules::overlay_types::OverlayId>,
    state_byte: u8,
) -> OverlayCell {
    OverlayCell {
        overlay_id: overlay,
        overlay_data: state_byte,
        ..Default::default()
    }
}

#[test]
fn repaired_overlay_renders_even_with_a_destroyed_state_byte() {
    // An ordinary low identity carries its own state; the destroyed body
    // stamp on +11E/+140 does not veto it.
    assert_eq!(
        cell_render_state(
            &render_overlay(Some(0xCD), 0),
            BRIDGE_FLAG_DESTROYED_OR_RAMP
        ),
        Some((DamageState::Healthy { variant: 0 }, Axis::NS))
    );
}

#[test]
fn destroyed_stamp_hides_a_state_byte_identity() {
    // 47E040 clears 0x100 and sets 0x400 with state 0 on every BlowUpBridge slot.
    assert_eq!(
        cell_render_state(
            &render_overlay(Some(0x18), 0),
            BRIDGE_FLAG_DESTROYED_OR_RAMP
        ),
        None
    );
    // State 0 without the destroyed stamp is the healthy NS byte.
    assert_eq!(
        cell_render_state(&render_overlay(Some(0x18), 0), 0),
        Some((DamageState::Healthy { variant: 0 }, Axis::NS))
    );
    assert_eq!(
        cell_render_state(&render_overlay(Some(0x18), 0), BRIDGE_FLAG_STRUCTURAL),
        Some((DamageState::Healthy { variant: 0 }, Axis::NS))
    );
    // The byte range selects the axis.
    assert_eq!(
        cell_render_state(&render_overlay(Some(0x19), 15), BRIDGE_FLAG_STRUCTURAL),
        Some((DamageState::Damaged, Axis::EW))
    );
    // No identity, terminal identities and undecodable bytes draw nothing.
    assert_eq!(
        cell_render_state(&render_overlay(None, 0), BRIDGE_FLAG_STRUCTURAL),
        None
    );
    assert_eq!(cell_render_state(&render_overlay(Some(0xE7), 0), 0), None);
    assert_eq!(cell_render_state(&render_overlay(Some(0x64), 0), 0), None);
    assert_eq!(
        cell_render_state(&render_overlay(Some(0x18), 18), BRIDGE_FLAG_STRUCTURAL),
        None
    );
}

#[test]
fn gsi_04_12_topology_uses_final_subtile_and_requires_active_set_base() {
    let exact = high_record_fixture(4, 1, Some(100), None, |cell| {
        cell.source_sub_tile = 1;
        cell.template_height = 9;
        if cell.rx == 0 || cell.rx == 2 {
            cell.final_tile_index = 106;
            cell.final_sub_tile = 4;
        }
    });
    assert_eq!(
        BridgeRuntimeState::from_resolved_terrain(&exact, true, 300)
            .endpoint_records()
            .len(),
        1
    );

    let wrong_subtile = high_record_fixture(4, 1, Some(100), None, |cell| {
        if cell.rx == 0 || cell.rx == 2 {
            cell.final_tile_index = 106;
            cell.final_sub_tile = if cell.rx == 0 { 3 } else { 4 };
        }
    });
    assert!(
        BridgeRuntimeState::from_resolved_terrain(&wrong_subtile, true, 300)
            .endpoint_records()
            .is_empty()
    );

    let no_base = high_record_fixture(4, 1, None, None, |cell| {
        if cell.rx == 0 || cell.rx == 2 {
            cell.final_tile_index = 106;
            cell.final_sub_tile = 4;
        }
    });
    assert!(
        BridgeRuntimeState::from_resolved_terrain(&no_base, true, 300)
            .endpoint_records()
            .is_empty()
    );
}

#[test]
fn invalidate_bridge_zones_ignores_records_outside_radius() {
    let terrain = make_bridge_terrain();
    let mut state = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 50);
    assert!(!state.invalidate_bridge_zones(&terrain, (2, 4), |_| {}));
    assert!(state.endpoint_records()[0].active);
}

#[test]
fn bridge_runtime_state_snapshot_round_trip() {
    let state = BridgeRuntimeState::from_resolved_terrain(&make_bridge_terrain(), true, 1500);
    let json = serde_json::to_string(&state).expect("serialize");
    let restored: BridgeRuntimeState = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(restored.endpoint_records(), state.endpoint_records());
    assert_eq!(restored.bridge_strength(), state.bridge_strength());
    assert_eq!(restored.is_destroyable(), state.is_destroyable());
    assert_eq!(
        restored.native_zone_source_size(),
        state.native_zone_source_size()
    );
}

#[test]
fn damage_state_from_byte_ew_range() {
    assert_eq!(
        DamageState::from_state_byte(9),
        Some(DamageState::Healthy { variant: 0 })
    );
    assert_eq!(
        DamageState::from_state_byte(14),
        Some(DamageState::Healthy { variant: 5 })
    );
    assert_eq!(
        DamageState::from_state_byte(0xF),
        Some(DamageState::Damaged)
    );
    assert_eq!(
        DamageState::from_state_byte(0x10),
        Some(DamageState::PartialCollapseB)
    );
    assert_eq!(
        DamageState::from_state_byte(0x11),
        Some(DamageState::PartialCollapseA)
    );
}

// Admission and callback order compare original instructions in damage_dispatch_tests.

// Native repair coverage follows the production owners: ordinary_repair_tests
// checks strip overlays, RNG and callback order; ramp_repair_tests checks the
// 573540/570050 recovery controllers and their terrain-restoration callbacks.
// The shared iso_tile_flood tests cover connected tile replacement. Live
// Engineer integration is in world_orders_bridge_repair_tests.
//
// High rim refresh (576770 -> 576200) is covered by rim_tests and published by
// world::bridge_rim_publication. Those comparisons do not establish low-rim
// 571050 -> 570AE0 or every high selector. Tagged event31 delivery through
// the live trigger owner is tested by world::bridge_rim_publication_tests and
// bridge_publication_tests. Keep these bounds with the
// owning mechanisms rather than obsolete ignored tests claiming all repair
// and rim writes are absent.
