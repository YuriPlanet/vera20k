//! Tunnel tubes: deploy neighborhoods, tube-cell lookups, automatic shell
//! tubes built at recalc, explicit tube binding and direction-8 stepping.

use super::*;

#[test]
fn deploy_tube_neighborhood_matches_original_cell_body() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_simple_deploy.json",
    ))
    .unwrap();
    let fixture = &corpus["tube_admission"];
    for row in fixture["rows"].as_array().unwrap() {
        let mask = row["mask"].as_u64().unwrap();
        let mut cells: Vec<_> = (0..16)
            .flat_map(|y| (0..16).map(move |x| make_test_cell(x, y)))
            .collect();
        for (bit, coord) in fixture["mask_cells"].as_array().unwrap().iter().enumerate() {
            if mask & (1 << bit) == 0 {
                continue;
            }
            let x = coord[0].as_u64().unwrap() as usize;
            let y = coord[1].as_u64().unwrap() as usize;
            cells[y * 16 + x].tube_index = Some(TubeId(0));
            cells[y * 16 + x].land_type = LandType::Tunnel.as_index();
        }
        let tube = TubeFact {
            entry: (10, 10),
            exit: (14, 14),
            direction: 0,
            path_steps: Vec::new(),
            source: TubeSource::AutoLowBridge,
        };
        let grid = ResolvedTerrainGrid::from_cells_with_tubes(16, 16, cells, vec![tube]);
        let cells = NativeCellQuery::isolated(&grid);
        assert_eq!(
            cells.is_near_tube_northwest(cells.lookup((10, 10))),
            row["refused"].as_bool().unwrap(),
            "mask {mask}"
        );
    }
}

#[test]
/// `CellClass::IsTubeCell` 0x00484AB0 requires BOTH a tube index inside
/// `[0, g_TubeCount)` and `cell+0xEC` (LandType) == 10, but
/// `CellClass::GetTubeAtCell` 0x00484F20 tests only the index and hands
/// back the record regardless of land type. The asymmetry is deliberate in
/// the binary and load-bearing for tube exits, whose facing is read from
/// the record after the cell has already been left behind. Keep both sides
/// of it.
fn tube_at_cell_ignores_land_type_while_is_tube_cell_requires_it() {
    let mut cells = vec![make_test_cell(0, 0), make_test_cell(1, 0)];
    cells[0].tube_index = Some(TubeId(0));
    cells[0].land_type = LandType::Tunnel.as_index();
    cells[1].tube_index = Some(TubeId(0));
    // Land type deliberately NOT tunnel.
    let tube = TubeFact {
        entry: (0, 0),
        exit: (1, 0),
        direction: 2,
        path_steps: Vec::new(),
        source: TubeSource::AutoLowBridge,
    };
    let grid = ResolvedTerrainGrid::from_cells_with_tubes(2, 1, cells, vec![tube]);

    assert!(grid.cell(0, 0).expect("cell").is_low_bridge_tube_cell());
    assert!(
        !grid.cell(1, 0).expect("cell").is_low_bridge_tube_cell(),
        "0x00484AB0 requires LandType 10"
    );
    assert!(
        grid.tube_at_cell(1, 0).is_some(),
        "0x00484F20 applies no LandType test"
    );
}

#[test]
fn automatic_shell_directions_are_indexed_by_tile_offset_for_every_family() {
    let theater = synthetic_automatic_shell_theater();
    let mut cells = Vec::new();
    for (rx, set_start) in [0i32, 5, 10, 15].into_iter().enumerate() {
        for offset in 0..4i32 {
            let mut cell = make_test_cell((rx * 4 + offset as usize) as u16, 0);
            cell.final_tile_index = set_start + offset;
            cell.land_type = LandType::Tunnel.as_index();
            cells.push(cell);
        }
    }
    let mut tubes = Vec::new();

    build_auto_low_bridge_tubes(&mut cells, 16, 1, Some(&theater), &mut tubes);

    assert_eq!(tubes.len(), 16);
    for (index, tube) in tubes.iter().enumerate() {
        let expected_direction = i32::from(AUTO_TUBE_DIRECTIONS[index % 4]);
        let coord = (index as u16, 0);
        assert_eq!(tube.entry, coord);
        assert_eq!(tube.exit, coord);
        assert_eq!(tube.direction, expected_direction);
        assert!(tube.path_steps.is_empty());
        assert_eq!(tube.source, TubeSource::AutoLowBridge);
        assert_eq!(cells[index].tube_index, Some(TubeId(index as u16)));
    }
}

#[test]
fn binding_explicit_native_tubes_publishes_identity_and_suppresses_rebind() {
    let mut grid =
        ResolvedTerrainGrid::from_cells(2, 1, vec![make_test_cell(0, 0), make_test_cell(1, 0)]);
    let receipt = crate::map::tubes::NativeMapTubeReceipt {
        entries: vec![crate::map::tubes::ConstructedMapTube {
            fact: TubeFact::explicit((1, 0), (0, 0), 6, vec![2, 4]),
            native_init: crate::map::tubes::TubeNativeInit {
                source_entry_ordinal: 0,
                native_unique_id: 1_010_000,
            },
        }],
    };

    assert_eq!(grid.bind_native_map_tubes(receipt).unwrap(), 1);
    assert_eq!(grid.cells[1].tube_index, Some(TubeId(0)));
    assert_eq!(grid.tube_native_id(TubeId(0)), Some(1_010_000));
    assert_eq!(grid.tube_at_cell(1, 0).unwrap().path_steps, vec![2, 4]);
    assert!(matches!(
        grid.bind_native_map_tubes(crate::map::tubes::NativeMapTubeReceipt::default()),
        Err(NativeTubeRegistryBindError::RegistryAlreadyPopulated)
    ));
}

#[test]
fn direction_8_steps_through_cell_tube() {
    let mut cells = vec![
        make_test_cell(0, 0),
        make_test_cell(1, 0),
        make_test_cell(2, 0),
    ];
    cells[1].land_type = LandType::Tunnel.as_index();
    cells[1].tube_index = Some(TubeId(0));
    let tube = TubeFact {
        entry: (1, 0),
        exit: (2, 0),
        direction: 2,
        path_steps: Vec::new(),
        source: TubeSource::AutoLowBridge,
    };
    let grid = ResolvedTerrainGrid::from_cells_with_tubes(3, 1, cells, vec![tube]);

    assert_eq!(grid.step_coord_by_direction((1, 0), 8), Some((2, 0)));
    assert_eq!(grid.walk_directions_from((0, 0), &[2, 8]), Some((2, 0)));
}

#[test]
fn direction_8_without_valid_tube_returns_zero_coord() {
    let grid = ResolvedTerrainGrid::from_cells(1, 1, vec![make_test_cell(0, 0)]);

    assert_eq!(grid.step_coord_by_direction((0, 0), 8), Some((0, 0)));
}

#[test]
fn invalid_non_8_direction_does_not_wrap() {
    let grid = crate::map::resolved_terrain::test_grid(3, 3, make_test_cell);

    assert_eq!(grid.step_coord_by_direction((1, 1), 9), None);
    assert_eq!(grid.step_coord_by_direction((1, 1), 255), None);
}
