//! Grid allocation and cell lookup: the Size-diamond capacity edge, reloads
//! that replace a larger grid, the detached Dummy cell word, IsoMap misses,
//! bridge publication identity and lookups past 512 cells.

use super::*;

/// A run nested in another starts from the shared word, not the enclosing
/// copy, and a stamp that changed the copy counts even when a later one
/// restored it.
#[test]
fn a_nested_detached_run_starts_from_the_shared_word() {
    let dummy = SharedCellDummy::fresh();
    dummy.stamp_coord(-7, 11);
    let ((nested, after), changed) = dummy.detached_stamps(|| {
        dummy.stamp_coord(40, -2);
        let nested = dummy.detached(|| dummy.snapshot().coord);
        let after = dummy.snapshot().coord;
        dummy.stamp_coord(-7, 11);
        (nested, after)
    });
    assert_eq!(nested, (-7, 11), "a nested run starts from the shared word");
    assert_eq!(after, (40, -2), "the enclosing copy resumes after it");
    assert!(
        changed,
        "a stamp changed the copy before another restored it"
    );
    let ((), restamped) = dummy.detached_stamps(|| dummy.stamp_coord(-7, 11));
    assert!(
        !restamped,
        "restamping the word the copy holds changes nothing"
    );
    let ((), changed, touched) = dummy.detached_touches(|| dummy.stamp_coord(-7, 11));
    assert!(!changed && touched, "but it writes the word");
    let (_, changed, touched) = dummy.detached_touches(|| dummy.snapshot().coord);
    assert!(!changed && !touched, "a read writes nothing");
}

#[test]
fn gsi_04_01_isomap_misses_stamp_raw_coord_without_payload_leak() {
    let mut map = make_map(
        vec![
            MapCell {
                legacy_ice_byte: 0,
                rx: 2,
                ry: 1,
                tile_index: 41,
                sub_tile: 4,
                z: 5,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 3,
                ry: 1,
                tile_index: 99,
                sub_tile: 9,
                z: 10,
            },
        ],
        Vec::new(),
        Vec::new(),
    );
    map.header.width = 2;
    map.header.height = 1;
    map.iso_map_pack_lookups = vec![
        crate::map::map_file::IsoMapPackLookup {
            raw_x: -1,
            raw_y: 0,
            canonical: None,
        },
        crate::map::map_file::IsoMapPackLookup {
            raw_x: -510,
            raw_y: 2,
            canonical: Some((2, 1)),
        },
        crate::map::map_file::IsoMapPackLookup {
            raw_x: -509,
            raw_y: 2,
            canonical: Some((3, 1)),
        },
    ];

    let dummy = SharedCellDummy::fresh();
    dummy.stamp_coord(90, 91);
    dummy.set_level_slope(-7, 11);
    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let mut forbidden_main = || panic!("materialization must not draw Main");
    let mut selector = cache.begin_load(&mut forbidden_main);
    let mut fill = |_low, _high| 0;

    let cells = materialize_map_load_cells(&map, None, &mut selector, &mut fill, &dummy);

    let real = cells
        .iter()
        .find(|cell| (cell.rx, cell.ry) == (2, 1))
        .expect("aliased lookup resolves to an allocated real cell");
    assert_eq!((real.tile_index, real.sub_tile, real.z), (41, 4, 5));
    assert!(
        cells.iter().all(|cell| cell.tile_index != 99),
        "null-slot payload must not leak into a real CellClass"
    );
    assert_eq!(
        dummy.snapshot(),
        SharedCellDummySnapshot {
            coord: (-509, 2),
            level: -7,
            slope_type: 11,
            bridge_flags_0x1180: 0,
        },
        "the last miss stamps its raw request and preserves non-coordinate bytes"
    );
}

#[test]
fn gsi_04_01_valid_isomap_lookup_does_not_stamp_dummy() {
    let mut map = make_map(
        vec![MapCell {
            legacy_ice_byte: 0,
            rx: 2,
            ry: 1,
            tile_index: 41,
            sub_tile: 4,
            z: 5,
        }],
        Vec::new(),
        Vec::new(),
    );
    map.header.width = 2;
    map.header.height = 1;
    map.iso_map_pack_lookups = vec![crate::map::map_file::IsoMapPackLookup {
        raw_x: -510,
        raw_y: 2,
        canonical: Some((2, 1)),
    }];

    let dummy = SharedCellDummy::fresh();
    dummy.stamp_coord(-7, 11);
    dummy.set_level_slope(-3, 9);
    dummy.set_bridge_flags_0x1180(BRIDGE_FLAG_ANCHOR_SELF);
    let expected_dummy = dummy.snapshot();
    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let mut forbidden_main = || panic!("materialization must not draw Main");
    let mut selector = cache.begin_load(&mut forbidden_main);
    let mut fill = |_low, _high| 0;

    let cells = materialize_map_load_cells(&map, None, &mut selector, &mut fill, &dummy);

    assert_eq!(dummy.snapshot(), expected_dummy);
    assert_eq!(
        cells
            .iter()
            .find(|cell| (cell.rx, cell.ry) == (2, 1))
            .map(|cell| (cell.tile_index, cell.sub_tile, cell.z)),
        Some((41, 4, 5))
    );
}

#[test]
fn gsi_04_01_runtime_setter_uses_native_real_or_dummy_order() {
    let mut grid = crate::map::resolved_terrain::test_grid(3, 3, make_test_cell);
    grid.test_set_native_allocated_cells(&[(1, 1)]);
    let dummy = grid.shared_cell_dummy();
    let stamp = BridgeFlagStamp::new((1, 1), 0, true);

    let _ = grid.apply_runtime_bridge_flag_stamp(stamp);

    assert_eq!(
        grid.cell(1, 1).unwrap().bridge_facts.raw_flags & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
        MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
        "the allocated anchor mutates the real CellClass"
    );
    assert_eq!(
        dummy.snapshot(),
        SharedCellDummySnapshot {
            coord: (1, 2),
            level: 0,
            slope_type: 0,
            bridge_flags_0x1180: BRIDGE_FLAG_STRUCTURAL,
        },
        "the missing opposite is the last native lookup/writer"
    );
    assert_eq!(
        grid.cellclass_bridge_flags_0x1180(9, 7),
        BRIDGE_FLAG_STRUCTURAL,
        "later candidate-filter lookups observe the live dummy flags"
    );
    assert_eq!(dummy.snapshot().coord, (9, 7));

    let _ = grid.apply_runtime_bridge_flag_stamp(BridgeFlagStamp {
        set: false,
        ..stamp
    });
    assert_eq!(dummy.bridge_flags_0x1180(), 0);
    assert_eq!(
        grid.cell(1, 1).unwrap().bridge_facts.raw_flags & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
        0
    );

    let _ = grid.apply_runtime_bridge_flag_stamp(stamp);
    assert_eq!(dummy.bridge_flags_0x1180(), BRIDGE_FLAG_STRUCTURAL);
}

#[test]
fn bridge_publication_retains_allocation_identity_across_other_lookups() {
    let mut terrain = crate::map::resolved_terrain::test_grid(3, 3, make_test_cell);
    terrain.test_set_native_allocated_cells(&[(1, 1)]);
    let real = terrain.native_cell_identity((-511, 2));
    assert_eq!(real, NativeCellIdentity::Real(4));
    let dummy = terrain.native_cell_identity((-1, -1));
    terrain.write_native_cell_flags(real, 0xa401_1380);
    terrain.write_native_cell_flags(dummy, 0xb502_0380);
    terrain.write_native_cell_anchor(real, Some(dummy));
    terrain.write_native_cell_anchor(dummy, Some(real));
    terrain.shared_cell_dummy().write_overlay_state(17);
    assert_eq!(terrain.native_cell_identity((8, 9)), dummy);
    assert_eq!(terrain.native_cell_coord(real), (1, 1));
    assert_eq!(terrain.native_cell_coord(dummy), (8, 9));
    assert_eq!(terrain.native_cell_flags(real), 0xa401_1380);
    assert_eq!(terrain.native_cell_flags(dummy), 0xb502_0380);
    assert_eq!(terrain.shared_cell_dummy().overlay_identity_state().1, 17);
    assert_eq!(terrain.native_cell_anchor(real), Some(dummy));
    assert_eq!(terrain.native_cell_anchor(dummy), Some(real));
    assert_eq!(
        terrain.shared_cell_dummy().snapshot().coord,
        (8, 9),
        "retained reads do not repeat lookup"
    );
}

#[test]
fn bridge_publication_overlapping_mark_preserves_literal_anchor_pointer() {
    let mut terrain = crate::map::resolved_terrain::test_grid(7, 7, make_test_cell);
    let first = terrain.native_cell_identity((3, 3));
    let second = terrain.native_cell_identity((4, 3));
    terrain.apply_runtime_bridge_mark_stamp(
        BridgeFlagStamp::new((3, 3), 6, true),
        BridgeStampFamily::Nesw,
    );
    assert_eq!(terrain.native_cell_anchor(second), Some(first));
    terrain.apply_runtime_bridge_mark_stamp(
        BridgeFlagStamp::new((4, 3), 6, true),
        BridgeStampFamily::Nesw,
    );
    assert_eq!(
        terrain
            .cell(4, 3)
            .unwrap()
            .bridge_facts
            .anchor
            .unwrap()
            .anchor,
        (4, 3)
    );
    assert_eq!(
        terrain.native_cell_anchor(second),
        Some(first),
        "native anchor slot preserves +2C despite its derived self relation"
    );
    terrain.apply_runtime_bridge_mark_stamp(
        BridgeFlagStamp::new((4, 3), 6, false),
        BridgeStampFamily::Nesw,
    );
    assert_eq!(terrain.native_cell_anchor(second), Some(first));
    assert_eq!(
        terrain.native_cell_anchor(first),
        None,
        "F1 clears its literal pointer"
    );
    let retained = DynamicTerrainCellState::capture(terrain.cell(4, 3).unwrap());
    let bytes = save_codec::serialize(&retained).unwrap();
    let restored: DynamicTerrainCellState = save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored, retained);
}

#[test]
fn bridge_publication_dummy_masked_writers_and_resize_preserve_native_residue() {
    let dummy = SharedCellDummy::fresh();
    dummy.write_raw_flags(0xff81_ffff);
    dummy.set_bridge_flags_0x1180(0);
    assert_eq!(
        dummy.raw_flags(),
        0xff81_ffff & !MODELED_CELLCLASS_BRIDGE_FLAG_MASK
    );
    dummy.test_set_retained_bridge_flags(0);
    assert_eq!(
        dummy.raw_flags(),
        0xff81_ffff & !RETAINED_CELLCLASS_BRIDGE_FLAG_MASK
    );
    dummy.write_native_anchor(Some(NativeCellIdentity::Real(13)));
    dummy.write_overlay_identity_state(24, 15);
    dummy.stamp_coord(9, -4);
    let prepared = SharedCellDummy::fresh();
    prepared.adopt_prepared_load_state(&dummy);
    assert_eq!(prepared.raw_flags(), dummy.raw_flags());
    assert_eq!(prepared.native_anchor(), dummy.native_anchor());
    assert_eq!(prepared.overlay_identity_state(), (24, 15));
    dummy.reconstruct_for_map_resize();
    assert_eq!(
        dummy.raw_flags(),
        0xff80_0000,
        "original47BCE1 constructor AND"
    );
    assert_eq!(dummy.native_anchor(), None);
    assert_eq!(dummy.overlay_identity_state(), (-1, 0));
    assert_eq!(dummy.snapshot().coord, (0, 0));
}

#[test]
fn direct_picture_fill_matches_authored_cells_and_draws() {
    let mut map = make_map(
        vec![MapCell {
            legacy_ice_byte: 2,
            rx: 5,
            ry: 1,
            tile_index: 42,
            sub_tile: 2,
            z: 6,
        }],
        Vec::new(),
        Vec::new(),
    );
    map.header.width = 5;
    let build = |picture: bool| {
        let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
        let mut draws = Vec::new();
        let mut main = || 0;
        let mut selector = cache.begin_load(&mut main);
        let grid = ResolvedTerrainGrid::build_pending_authored(
            picture,
            &map,
            None,
            None,
            None,
            None,
            false,
            0,
            &mut |lo, hi| {
                draws.push((lo, hi));
                lo
            },
            &mut selector,
            SharedCellDummy::fresh(),
        )
        .into_pending_grid();
        (grid, draws)
    };
    let (live, expected) = build(false);
    let (mut picture, actual) = build(true);
    assert_eq!(actual, expected);
    assert!(!live.is_picture());
    assert!(picture.is_picture());
    assert_eq!(live.level_span(), picture.level_span());
    assert!(live.heights().eq(picture.heights()));
    let flags = live.capture_real_cell_bridge_flags_0x1180();
    assert_eq!(flags, picture.capture_real_cell_bridge_flags_0x1180());
    picture.freeze_map_picture();
    assert!(picture.is_picture());
    assert!(live.iter().eq(picture.iter()));
}
