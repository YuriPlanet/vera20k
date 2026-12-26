//! Cell reveal behaviour that runs through the world's whole-map
//! transition.

use crate::sim::vision::{
    MapTransition, VisionConfig, assert_native_cell_history, native_map_cell_fixture,
};
use crate::sim::world::{Simulation, UninitContext};
use serde_json::{Value, json};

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
        let mut world = Simulation::default();
        world.fog = fog;
        world.map.resolved_terrain = Some(terrain.clone());
        world.transition_whole_map_with_gap_reentry(
            viewer,
            cells,
            MapTransition::Reshroud,
            false,
            &std::collections::BTreeMap::new(),
            Some(&[]),
            &std::collections::BTreeMap::new(),
            &VisionConfig::default(),
            UninitContext::default(),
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
