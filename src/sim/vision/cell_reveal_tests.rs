//! Original MapCell/cache controls. Fixture inputs are native supplied storage;
//! expected values are executed bytes, never a second edge-frame algorithm.
use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_clear_cell};
use crate::sim::vision::MapTransition;
use crate::util::save_codec;
use serde_json::{Value, json};

#[test]
fn counter_updates_preserve_ground_bits_independently_of_projected_sight() {
    // Display::MapCell4A9CA0 calls Cell487630/487690 before its edge queries.
    // Positive reveal counters and final releases preserve a prior partial12C.
    let viewer = crate::sim::intern::test_intern("Player");
    let mut results = Vec::new();
    for (final_pass, counter, open) in [
        (false, 7, false),
        (true, 2, false),
        (false, 7, true),
        (true, 2, true),
    ] {
        let mut fog = FogState::new(12, 12);
        let mut vis = OwnerVisibility::new(12, 12);
        let index = vis.index(9, 10).unwrap();
        seed_cell(
            &mut vis,
            VisibilityCell::Real(index),
            &json!({
                "counter": counter, "gap": 0, "alt": 8,
                "flags": 2, "cache": [127, 126],
            }),
        );
        vis.shroud_knowledge[index].set_open_for_test(open);
        fog.by_owner.insert(viewer, vis);
        let notify = fog
            .reveal_map_cell(
                viewer,
                (9, 10),
                final_pass,
                None,
                MapRevealProjection::Transient,
            )
            .unwrap();
        let vis = &fog.by_owner[&viewer];
        results.push((
            vis.shroud_knowledge[index].counter(),
            vis.ground_flags[index],
            vis.shroud_knowledge[index].open(),
        ));
        assert_eq!(vis.map_cell_edge_cache[index].frames, [-2, -2]);
        assert!(!notify.fresh);
    }
    assert_eq!(
        results,
        [(6, 8, false), (0, 8, false), (6, 8, true), (0, 8, true)]
    );
}

pub(crate) fn discovery_corpus() -> Value {
    let rows: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_action_values.json",
    ))
    .unwrap();
    rows.into_iter()
        .find(|row| row["case_kind"] == "trigger_reveal_discovery")
        .unwrap()
}

pub(crate) fn pair(value: &Value) -> (u16, u16) {
    (
        value[0].as_i64().unwrap() as u16,
        value[1].as_i64().unwrap() as u16,
    )
}

/// Build precisely the supplied native allocated slots, including fixed512-row
/// aliases. Slot location and the Cell's stored+24 coordinate are distinct.
/// Fog indexes the latter; NativeCellQuery owns the former and the Dummy.
pub(crate) fn native_map_cell_fixture(
    topology: &Value,
    viewer: InternedId,
) -> (FogState, ResolvedTerrainGrid) {
    let inputs: Vec<Value> = topology["allocated_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|input| {
            if input.is_array() {
                let mut row = topology["cell_constructor_prior"].clone();
                row["cell"] = json!([input[0], input[1]]);
                row["level"] = input[2].clone();
                row
            } else {
                input.clone()
            }
        })
        .collect();
    let slots: Vec<_> = inputs
        .iter()
        .map(|cell| {
            let (x, y) = pair(&cell["cell"]);
            let linear =
                crate::map::cell_index::cell_linear_index(i32::from(x as i16), i32::from(y as i16))
                    .unwrap();
            ((linear % 512) as u16, (linear / 512) as u16)
        })
        .collect();
    let width = slots.iter().map(|p| p.0).max().unwrap() + 1;
    let height = slots.iter().map(|p| p.1).max().unwrap() + 1;
    let mut cells = (0..height)
        .flat_map(|y| (0..width).map(move |x| test_clear_cell(x, y)))
        .collect::<Vec<_>>();
    for (input, &(x, y)) in inputs.iter().zip(&slots) {
        let (rx, ry) = pair(&input["cell"]);
        let mut cell = test_clear_cell(rx, ry);
        cell.level = input["level"].as_i64().unwrap() as u8;
        cell.bridge_facts.raw_flags = input["flags"].as_u64().unwrap() as u32 & !0x63;
        cells[usize::from(y) * usize::from(width) + usize::from(x)] = cell;
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
    terrain.test_set_native_allocated_cells(&slots);
    let dummy = &topology["dummy_prior"];
    terrain.test_set_dummy_cell_level_slope(dummy["level"].as_i64().unwrap() as i8, 0);
    let (x, y) = pair(&dummy["cell"]);
    terrain.stamp_dummy_cell_requested_coord(i32::from(x as i16), i32::from(y as i16));
    let width = inputs
        .iter()
        .map(|cell| pair(&cell["cell"]).0)
        .max()
        .unwrap()
        + 1;
    let height = inputs
        .iter()
        .map(|cell| pair(&cell["cell"]).1)
        .max()
        .unwrap()
        + 1;
    // A physical map can retain a dense projection wider than its final
    // allocated Cell. Keep that stride when seeding native component priors.
    let (width, height) = topology.get("dimensions").map_or((width, height), pair);
    let mut fog = FogState::new(width, height);
    let mut view = OwnerVisibility::new(width, height);
    for input in &inputs {
        let (x, y) = pair(&input["cell"]);
        let key = VisibilityCell::Real(view.index(x, y).unwrap());
        seed_cell(&mut view, key, input);
    }
    seed_cell(&mut view, VisibilityCell::Dummy, dummy);
    // A supplied native state bypasses the writers' lists.
    view.edge_cells = EdgeCells::default();
    fog.by_owner.insert(viewer, view);
    (fog, terrain)
}

fn seed_cell(view: &mut OwnerVisibility, key: VisibilityCell, input: &Value) {
    let (knowledge, ground, cache) = view.map_cell_parts_mut(key);
    let flags = input["flags"].as_u64().unwrap() as u32;
    *ground = input["alt"].as_u64().unwrap() as u8;
    knowledge.set_counter_for_test(input["counter"].as_i64().unwrap() as i32);
    knowledge.set_gap_counter_for_test(input["gap"].as_i64().unwrap() as i32);
    knowledge.set_open_for_test(*ground & 0x18 == 0x18);
    knowledge.set_pending_for_test(flags & 0x20 != 0);
    *cache = MapCellEdgeCache {
        initialized: flags & 2 != 0,
        fog_open: flags & 1 != 0,
        frames: [
            input["cache"][0].as_i64().unwrap() as i8,
            input["cache"][1].as_i64().unwrap() as i8,
        ],
        ..Default::default()
    };
    // This fixture writes native storage directly, outside the cell writers,
    // so it drops what they derive.
    view.edge_inputs_cache.take();
    view.stale_frames = StaleFrames::default();
    if let VisibilityCell::Real(index) = key {
        view.publish_knowledge(index);
    }
}

#[test]
fn native_forced_map_frontier_cache_and_notifications_preserve_counters() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_forced_map.json",
    ))
    .unwrap();
    let viewer = crate::sim::intern::test_intern("Player");
    let (mut fog, terrain) = native_map_cell_fixture(&corpus["topology"], viewer);
    for row in corpus["controls"].as_array().unwrap() {
        let query = NativeCellQuery::canonical(&terrain);
        let notification = fog.reveal_forced_map_cell(viewer, pair(&row["cell"]), Some(&query));
        assert_eq!(
            notification.is_some(),
            row["returned_al"] == 1,
            "{}",
            row["name"]
        );
        let expected = row["notifications"].as_array().unwrap().first();
        assert_eq!(
            notification
                .as_ref()
                .map(|event| json!([event.cell.0, event.cell.1, event.fresh])),
            expected.map(|event| json!([event["cell"][0], event["cell"][1], event["fresh"] == 1])),
            "{}",
            row["name"]
        );
        for cell in row["cells"].as_array().unwrap() {
            assert_native_cell_history(&fog, viewer, cell, &terrain, false);
        }
        //5865F0's later empty-cell discovery stamps the Dummy after this leaf
        //returns its notification. Compare the retained coordinate only in
        //the unchanged case, which executes no notification receiver.
        if notification.is_none() {
            assert_native_cell_history(&fog, viewer, &row["dummy"], &terrain, true);
        }
        assert_eq!(row["rng_before"], row["rng_after"]);
        assert!(row["rng_calls"].as_array().unwrap().is_empty());
        let restored: FogState =
            save_codec::deserialize(&save_codec::serialize(&fog).unwrap()).unwrap();
        for cell in row["cells"].as_array().unwrap() {
            assert_native_cell_history(&restored, viewer, cell, &terrain, false);
        }
    }
}

#[test]
fn bulk_map_store_shares_forced_reveal_admission_without_changing_frame_bytes() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_forced_map.json",
    ))
    .unwrap();
    let viewer = crate::sim::intern::test_intern("Player");
    let (mut fog, terrain) = native_map_cell_fixture(&corpus["topology"], viewer);
    let query = NativeCellQuery::canonical(&terrain);
    fog.reveal_forced_map_cell(viewer, (9, 10), Some(&query));
    let frames = fog.by_owner[&viewer]
        .map_cell_edge_cache_for_test((9, 10))
        .0;
    for cell in corpus["topology"]["allocated_cells"].as_array().unwrap() {
        fog.by_owner
            .get_mut(&viewer)
            .unwrap()
            .store_bulk_map_cell(pair(&cell["cell"]), false);
    }
    //577ED1/577EE0 writes bits18/3, leaving120/121 and pending20.
    let view = &fog.by_owner[&viewer];
    assert_eq!(view.map_cell_edge_cache_for_test((9, 10)), (frames, 3));
    assert!(view.shroud_knowledge[view.index(9, 10).unwrap()].pending());
    let notification = fog
        .reveal_forced_map_cell(viewer, (9, 10), Some(&query))
        .unwrap();
    assert!(!notification.fresh);
    let native_center = corpus["controls"][2]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| pair(&cell["cell"]) == (9, 10))
        .unwrap();
    assert_eq!(
        fog.by_owner[&viewer]
            .map_cell_edge_cache_for_test((9, 10))
            .0,
        [
            native_center["cache"][0].as_i64().unwrap() as i8,
            native_center["cache"][1].as_i64().unwrap() as i8
        ]
    );
    fog.by_owner
        .get_mut(&viewer)
        .unwrap()
        .store_bulk_map_cell((9, 10), true);
    assert_eq!(
        fog.by_owner[&viewer]
            .map_cell_edge_cache_for_test((9, 10))
            .1,
        0
    );
    assert!(
        fog.reveal_forced_map_cell(viewer, (9, 10), Some(&query))
            .unwrap()
            .fresh
    );
}

pub(crate) fn assert_native_cell_history(
    fog: &FogState,
    viewer: InternedId,
    row: &Value,
    terrain: &ResolvedTerrainGrid,
    dummy: bool,
) {
    let view = &fog.by_owner[&viewer];
    let cell = pair(&row["cell"]);
    let key = if dummy {
        VisibilityCell::Dummy
    } else {
        VisibilityCell::Real(view.index(cell.0, cell.1).unwrap())
    };
    let (ground, cache) = view.map_cell_parts(key);
    let state = match key {
        VisibilityCell::Real(index) => view.shroud_knowledge[index],
        VisibilityCell::Dummy => view.dummy_visibility.knowledge,
    };
    assert_eq!(
        state.counter(),
        row["counter"].as_i64().unwrap() as i32,
        "counter at {cell:?}"
    );
    assert_eq!(
        state.gap_counter(),
        row["gap"].as_i64().unwrap() as i32,
        "gap at {cell:?}"
    );
    assert_eq!(
        u64::from(ground & 0x18),
        row["alt"].as_u64().unwrap() & 0x18,
        "ground at {cell:?}"
    );
    assert_eq!(
        state.pending(),
        row["flags"].as_u64().unwrap() & 0x20 != 0,
        "pending at {cell:?}"
    );
    assert_eq!(json!(cache.frames), row["cache"], "edge bytes at {cell:?}");
    let flags = u64::from(cache.initialized) * 2 | u64::from(cache.fog_open);
    assert_eq!(
        flags,
        row["flags"].as_u64().unwrap() & 3,
        "map flags at {cell:?}"
    );
    if dummy {
        let actual = terrain.shared_cell_dummy().snapshot();
        assert_eq!(
            json!([actual.coord.0, actual.coord.1]),
            row["cell"],
            "canonical Dummy ordering"
        );
        assert_eq!(i64::from(actual.level), row["level"].as_i64().unwrap());
    }
}

#[test]
fn native_reshroud_leave_and_signed_clear_gate_preserve_gap_and_edge_bytes() {
    // --reshroud executes487690 and the actual577D26..577D4D mask branch.
    // Expected values are produced by that selected original run, including
    // signed overflow; this test does not carry a second counter algorithm.
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_reshroud.json",
    ))
    .unwrap();
    let viewer = crate::sim::intern::test_intern("Player");
    for row in corpus["scalar_controls"].as_array().unwrap() {
        let topology = json!({
            "allocated_cells": [row["input"]],
            "dummy_prior": corpus["controls"][0]["topology"]["dummy_prior"],
        });
        let (mut fog, terrain) = native_map_cell_fixture(&topology, viewer);
        let cell = pair(&row["input"]["cell"]);
        let view = fog.by_owner.get_mut(&viewer).unwrap();
        let index = view.index(cell.0, cell.1).unwrap();
        view.shroud_knowledge[index].leave();
        assert_native_cell_history(&fog, viewer, &row["after_leave"], &terrain, false);

        // Start from the same supplied native prior and call the production
        // combined receiver. Its negative-counter branch must retain bits18/3.
        let (mut fog, _) = native_map_cell_fixture(&topology, viewer);
        fog.by_owner
            .get_mut(&viewer)
            .unwrap()
            .store_reshrouded_map_cell(cell);
        assert_native_cell_history(&fog, viewer, &row["stored"], &terrain, false);
        let loaded: FogState =
            save_codec::deserialize(&save_codec::serialize(&fog).unwrap()).unwrap();
        assert_native_cell_history(&loaded, viewer, &row["stored"], &terrain, false);
        assert_eq!(row["rng_before"], row["rng_after"], "{}", row["name"]);
        assert!(row["rng_calls"].as_array().unwrap().is_empty());
    }
}

#[test]
fn native_reshroud_allocated_cursor_stops_on_null_and_calls_shared_receiver() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_reshroud.json",
    ))
    .unwrap();
    let viewer = crate::sim::intern::test_intern("Player");
    for name in ["current_house", "null_house", "allocated_hole"] {
        let row = corpus["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap();
        let (mut fog, terrain) = native_map_cell_fixture(&row["topology"], viewer);
        let width = row["size_width"].as_i64().unwrap() as i32;
        let cells: Vec<_> = terrain
            .native_cell_iterator(width)
            .map(|cell| (cell.rx, cell.ry))
            .collect();
        assert_eq!(json!(cells), row["visits"], "{name}");
        assert!(fog.admit_whole_map_reveal(viewer));
        let mut world = crate::sim::world::Simulation::default();
        *world.fog = fog;
        *world.map.resolved_terrain = Some(terrain.clone());
        world.transition_whole_map_with_gap_reentry(
            viewer,
            cells,
            MapTransition::Reshroud,
            false,
            &std::collections::BTreeMap::new(),
            Some(&[]),
            &std::collections::BTreeMap::new(),
            &crate::sim::vision::VisionConfig::default(),
            crate::sim::world::UninitContext::default(),
        );
        let fog = world.fog;
        assert_eq!(
            fog.whole_map_revealed_for_owner(viewer),
            row["houses"]["player"]["revealed"] == 1,
            "{name}"
        );
        for cell in row["cells"].as_array().unwrap() {
            assert_native_cell_history(&fog, viewer, cell, &terrain, false);
        }
        // Null allocated slots do not query or restamp the shared Dummy.
        assert_native_cell_history(&fog, viewer, &row["dummy"], &terrain, true);
        assert_eq!(row["rng_before"], row["rng_after"], "{name}");
        assert!(row["rng_calls"].as_array().unwrap().is_empty());
    }
}

/// `reveal_cell` reads `frames` and `map_cell_edge_frame` reads `fog_open` of
/// cells whose cache is not initialized, so the state hash covers them too.
#[test]
fn uninitialized_edge_cache_fields_move_the_state_hash() {
    use crate::util::state_hasher::StateHasher;
    use std::hash::Hasher;
    let hash = |visibility: &OwnerVisibility| {
        let mut hasher = StateHasher::new();
        visibility.hash_cells(&mut hasher);
        hasher.finish()
    };
    let base = OwnerVisibility::new(4, 4);
    assert!(!base.map_cell_edge_cache[5].initialized);
    let mut open = base.clone();
    open.map_cell_edge_cache[5].fog_open = true;
    let mut framed = base.clone();
    framed.map_cell_edge_cache[5].frames[0] = 3;
    assert_ne!(hash(&open), hash(&base));
    assert_ne!(hash(&framed), hash(&base));
}

#[test]
fn explored_frontier_keeps_pending_conceal_until_the_sweep() {
    // Cell4876F0 -> GAP6FB170 cell write -> RevealCell4AA050 ->
    // MapCell4A9CA0/Cell487630 -> Map578100 pending-cell sweep.
    let viewer = crate::sim::intern::test_intern("Player");
    for frontier in [false, true] {
        let mut fog = FogState::new(12, 12);
        fog.reveal_map_cell(viewer, (9, 10), false, None, MapRevealProjection::Fire);
        let index = fog.by_owner[&viewer].index(9, 10).unwrap();
        fog.by_owner.get_mut(&viewer).unwrap().add_gap_cell(index);
        fog.reveal_cell(viewer, (9, 10), None);
        if !frontier {
            fog.reveal_map_cell(viewer, (9, 10), false, None, MapRevealProjection::Fire);
        }
        let before = &fog.by_owner[&viewer];
        assert_eq!(before.ground_flags[index], if frontier { 8 } else { 24 });
        assert_eq!(before.shroud_knowledge[index].counter(), 1);
        assert_eq!(before.shroud_knowledge[index].gap_counter(), 1);
        assert!(before.shroud_knowledge[index].open());
        assert!(before.shroud_knowledge[index].pending());
        fog.reveal_map_cell(viewer, (9, 10), false, None, MapRevealProjection::Transient);
        let after = &fog.by_owner[&viewer];
        assert_eq!(after.shroud_knowledge[index].counter(), -1);
        assert_eq!(after.ground_flags[index], 24);
        assert_eq!(after.shroud_knowledge[index].pending(), frontier);
        fog.sweep_pending_map_cell(viewer, (9, 10), None);
        let swept = &fog.by_owner[&viewer];
        assert!(!swept.shroud_knowledge[index].pending());
        assert_eq!(swept.shroud_knowledge[index].counter(), -1);
        assert_eq!(swept.ground_flags[index], if frontier { 0 } else { 24 });
    }
}
