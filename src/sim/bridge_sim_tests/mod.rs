// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Simulation-coupled bridge-gap restamp integration tests owned by
//! `vera20k-sim` so `vera20k-sim-bridge` stays cleanly below `Simulation`.

use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::sim::bridge_state::*;
use crate::sim::overlay_grid::OverlayCell;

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

include!("gap_restamp_tests.rs");
