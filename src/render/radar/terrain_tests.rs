use super::*;

#[test]
fn fill_terrain_colors_preserves_two_halves_and_clipped_edges() {
    let mut raw = vec![[0; 3]; 5];
    fill_raw_cell(&mut raw, (5, 1), (-1, 0), [1, 2, 3], [11, 12, 13]);
    fill_raw_cell(&mut raw, (5, 1), (1, 0), [21, 22, 23], [31, 32, 33]);
    fill_raw_cell(&mut raw, (5, 1), (4, 0), [41, 42, 43], [51, 52, 53]);
    assert_eq!(
        raw,
        vec![
            [11, 12, 13],
            [21, 22, 23],
            [31, 32, 33],
            [0, 0, 0],
            [41, 42, 43],
        ]
    );
}

#[test]
fn width_constrained_surface_matches_native_weighted_sampler_every_pixel() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 173, 113).unwrap();
    assert_eq!(geometry.generated_size(), (140, 91));
    assert_surface_matches_native((173, 113), geometry.generated_size());
}

#[test]
fn height_constrained_surface_matches_native_weighted_sampler_every_pixel() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 137, 149).unwrap();
    assert_eq!(geometry.generated_size(), (99, 108));
    assert_surface_matches_native((137, 149), geometry.generated_size());
}

#[test]
fn overlay_color_replaces_both_halves_before_weighted_generation() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 2, 1).unwrap();
    let surface = NativeRadarTerrainSurface::new(
        geometry,
        vec![NativeRadarCellColors {
            cell: (0, 0),
            left: [10, 20, 30],
            right: [40, 50, 60],
        }],
        BTreeMap::from([((0, 0), [77, 88, 99])]),
        1.0,
        Default::default(),
    );
    assert_eq!(surface.raw_rgb, vec![[77, 88, 99], [77, 88, 99]]);
    assert!(
        surface
            .generated_rgb565()
            .iter()
            .all(|&pixel| pixel == RGB565.pack_rgb8([77, 88, 99]))
    );
}

/// Full original6547C0 stores, rather than a maintained second sampler.
fn assert_surface_matches_native(raw_size: (i32, i32), generated_size: (i32, i32)) {
    let packet = native_packet();
    let row = packet["radar"]["weighted_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["raw_size"] == serde_json::json!(raw_size))
        .unwrap();
    assert_eq!(row["input"]["pattern"], "terrain_tests_coordinate_v1");
    assert_eq!(
        row["output"]["generated_size"],
        serde_json::json!(generated_size)
    );
    let actual = RadarSampler::new(raw_size, generated_size).generate(&fixture(raw_size));
    assert_eq!(packed_hash(&actual), row["output"]["rgb565_sha256"]);
}

fn native_packet() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/ore_render.json")
}

fn packed_hash(pixels: &[u16]) -> String {
    crate::util::sha256::sha256_hex(
        &pixels
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect::<Vec<_>>(),
    )
}

fn fixture(size: (i32, i32)) -> Vec<[u8; 3]> {
    (0..size.1)
        .flat_map(|y| {
            (0..size.0).map(move |x| {
                [
                    x.wrapping_mul(17).wrapping_add(y.wrapping_mul(3)) as u8,
                    x.wrapping_mul(5).wrapping_add(y.wrapping_mul(29)) as u8,
                    x.wrapping_mul(41).wrapping_add(y.wrapping_mul(7)) as u8,
                ]
            })
        })
        .collect()
}

/// The surface's cell table answers as RenderCellPixel's inverse
/// (`0x00655CB8..0x00655D03`) at its corners; a pixel off the surface, such as
/// an edge building's brush, is inverted directly.
#[test]
fn visibility_cells_answer_as_the_native_inverse_on_and_off_the_surface() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(3, 40, 137, 149).unwrap();
    let surface = NativeRadarTerrainSurface::new(
        geometry,
        Vec::new(),
        BTreeMap::new(),
        1.0,
        Default::default(),
    );
    let (width, height) = geometry.generated_size();
    for pixel in [
        (0, 0),
        (width - 1, 0),
        (0, height - 1),
        (width - 1, height - 1),
        (-2, 5),
        (width, height - 1),
        (4, height),
    ] {
        assert_eq!(
            surface.visibility_cell(pixel),
            geometry.surface_pixel_to_visibility_cell(pixel),
            "{pixel:?}"
        );
    }
}

/// `ProcessDirtyCells` stores a changed left-edge cell's right colour in raw
/// pixel 1, its neighbour's left half, and leaves pixel 0 as the full fill
/// wrote it (`0x006553A9..0x006553CD`).
#[test]
fn a_changed_left_edge_cell_writes_its_right_colour_one_pixel_on() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 4, 2).unwrap();
    let cells = [(0, 1), (1, 0)].map(|cell| NativeRadarCellColors {
        cell,
        left: [cell.0 as u8, 10, 0],
        right: [cell.0 as u8, 20, 0],
    });
    let (edge, neighbour) = (cells[0], cells[1]);
    assert_eq!(geometry.cell_to_raw_pixel(edge.cell), (-1, 1));
    assert_eq!(geometry.cell_to_raw_pixel(neighbour.cell), (1, 1));
    let mut surface = NativeRadarTerrainSurface::new(
        geometry,
        cells.to_vec(),
        BTreeMap::new(),
        1.0,
        Default::default(),
    );
    assert_eq!(&surface.raw_rgb()[4..6], &[edge.right, neighbour.left]);
    let changed = NativeRadarCellColors {
        right: [99, 99, 99],
        ..edge
    };
    assert!(surface.set_cell_states([NativeRadarCellUpdate {
        base: changed,
        override_color: None,
    }]));
    assert_eq!(&surface.raw_rgb()[4..6], &[edge.right, [99, 99, 99]]);
}

/// `RenderCellPixel @ 0x00655C50` raises a pixel's Cell centre to the ground
/// (`0x00655D06..0x00655D38`) before `IsShrouded @ 0x00586360` and
/// `IsFogged @ 0x005864A0` read it: half the level up the lattice, and for an
/// odd level the next Cell too; a Cell raised off the map or never allocated
/// reads the fallback Cell.
#[test]
fn shroud_cells_follow_the_raised_lattice() {
    let mut grid = crate::map::resolved_terrain::test_grid(8, 8, |rx, ry| {
        crate::map::resolved_terrain::test_flat_cell(rx, ry)
    });
    for (cell, level) in [((5, 5), 2), ((6, 6), 3), ((0, 0), 2)] {
        grid.cell_mut_for_test(cell.0, cell.1).unwrap().level = level;
    }
    let pack = |(rx, ry): (u32, u32)| rx | ry << 16;
    let lattice = RadarShroudLattice::new(&grid);
    assert_eq!(
        lattice.texels(&[
            pack((5, 5)),
            pack((6, 6)),
            pack((2, 3)),
            pack((0, 0)),
            pack((20, 20))
        ]),
        vec![
            [pack((4, 4)), NO_CELL],
            [pack((4, 4)), pack((5, 5))],
            [pack((2, 3)), NO_CELL],
            [DUMMY_CELL, NO_CELL],
            [DUMMY_CELL, NO_CELL],
        ]
    );
}
