//! Cell geometry behaviour that runs through a scenario Simulation.

use crate::map::map_file::MapHeader;
use crate::sim::cell_rect::*;
use std::collections::BTreeMap;

fn spatial_native_vectors() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/map_queries.json")
}

fn native_pair(value: &serde_json::Value) -> (i32, i32) {
    (
        value[0].as_i64().unwrap() as i32,
        value[1].as_i64().unwrap() as i32,
    )
}

fn map_header_with_rects(size: (i32, i32), local: [i32; 4]) -> MapHeader {
    MapHeader {
        theater: "TEMPERATE".to_string(),
        fill: "Clear".to_string(),
        level: 0,
        width: size.0 as u32,
        height: size.1 as u32,
        local_left: local[0] as u32,
        local_top: local[1] as u32,
        local_width: local[2] as u32,
        local_height: local[3] as u32,
    }
}

/// A save made before extended House ids contains a (cell, u32) map. Its
/// bytes and replay hash survive an extended reservation being set and cleared.
#[test]
fn legacy_reservation_save_and_hash_survive_extended_houses() {
    use crate::util::save_codec::{deserialize, layout, serialize};
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(rename = "CellReservationGrid")]
    struct LegacyGrid {
        masks: BTreeMap<(u16, u16), u32>,
    }
    assert_eq!(
        layout::describe::<CellReservationGrid>().unwrap(),
        layout::describe::<LegacyGrid>().unwrap(),
    );
    let legacy = serialize(&LegacyGrid {
        masks: BTreeMap::from([((10, 20), 1 << 31)]),
    })
    .unwrap();
    let mut sim = crate::sim::world::Simulation::new();
    *sim.base_reservations_mut_for_test() = deserialize(&legacy).unwrap();
    assert!(sim.base_reservations().has_reservation(None, 10, 20, 31));
    let old_hash = sim.state_hash();
    sim.base_reservations_mut_for_test()
        .reserve(None, 10, 20, 119);
    assert_ne!(sim.state_hash(), old_hash);
    let extended = serialize(sim.base_reservations()).unwrap();
    let restored: CellReservationGrid = deserialize(&extended).unwrap();
    assert_eq!(&restored, sim.base_reservations());
    sim.base_reservations_mut_for_test()
        .clear(None, 10, 20, 119);
    assert_eq!(sim.state_hash(), old_hash);
    assert_eq!(serialize(sim.base_reservations()).unwrap(), legacy);
}

#[test]
fn map_localsize_normalization_matches_native_executed_prefix() {
    let vectors = spatial_native_vectors();
    let rows = vectors["normalizations"].as_array().unwrap();
    assert_eq!(rows.len(), 15);
    for row in rows {
        let local = std::array::from_fn(|i| row["local"][i].as_i64().unwrap() as i32);
        let actual = PlayfieldBounds::from_map_header(&map_header_with_rects(
            native_pair(&row["size"]),
            local,
        ));
        let expected: [i32; 4] =
            std::array::from_fn(|i| row["normalized"][i].as_i64().unwrap() as i32);
        assert_eq!(
            [
                actual.off_fc,
                actual.off_100,
                actual.off_104,
                actual.off_108
            ],
            expected,
            "native 567230 through 5672D3, before redraw/Techno effects: {row}"
        );
        // Physical signed INI input through the parser and initial sim seam.
        let size = native_pair(&row["size"]);
        let text = format!(
            "[Map]\nTheater=TEMPERATE\nSize=0,0,{},{}\nLocalSize={},{},{},{}\n\
             [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n",
            size.0, size.1, local[0], local[1], local[2], local[3],
        );
        let parsed = crate::map::map_file::MapFile::from_bytes(text.as_bytes());
        if size == (0, 0) {
            // The native normalization kernel accepts this numeric control;
            // full map admission requires a nonempty fixed-grid footprint.
            assert!(matches!(
                parsed,
                Err(crate::map::map_file::MapError::InvalidDimensions {
                    width: 0,
                    height: 0
                })
            ));
            continue;
        }
        let map = parsed.unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.install_playfield_from_map_header(&map.header);
        assert_eq!(
            sim.playfield_bounds(),
            Some(actual),
            "physical map input: {row}"
        );
    }
}

#[test]
fn map_rect_and_native_start_bounds_derivations_agree_on_map_header() {
    for (width, height) in [(16u32, 16u32), (50, 70), (100, 128), (128, 128)] {
        let text = format!(
            "[Map]\nTheater=TEMPERATE\nSize=0,0,{width},{height}\nLocalSize=2,4,{},{}\n\
             [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n",
            width - 4,
            height - 8,
        );
        let map = crate::map::map_file::MapFile::from_bytes(text.as_bytes()).unwrap();
        let from_header = crate::sim::cell_rect::NativeStartBounds::from_map_header(&map.header)
            .expect("valid map header bounds");
        let extent = (width + height) as u16;
        let from_extents = crate::sim::cell_rect::NativeStartBounds::from_extents(extent, extent);
        let mut sim = crate::sim::world::Simulation::new();
        sim.install_playfield_from_map_header(&map.header);
        sim.session.set_map_width_for_test(extent);
        sim.session.set_map_height_for_test(extent);
        let from_playfield = crate::sim::world::sim_map_services::map_rect(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
        );
        let terrain =
            crate::map::resolved_terrain::ResolvedTerrainGrid::build_generated_materialized_for_test(
                &map,
            );
        let from_session =
            crate::sim::cell_rect::native_start_bounds_from_session(&sim.session, &terrain);

        assert_eq!(from_header, from_extents);
        assert_eq!(from_header, from_session);
        assert_eq!(from_playfield, Some(from_header.as_map_rect()));
        assert_eq!(
            from_header.as_map_rect(),
            [
                1,
                1,
                (width + height - 1) as i32,
                (width + height - 1) as i32
            ]
        );
    }
}
