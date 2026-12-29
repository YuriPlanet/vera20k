//! Overlay land writers at load: bridge overlays, zone-type priority, terrain
//! occupation, tiberium slope branches and TMP ramp conversion.

use super::*;

#[test]
fn gsi_04_04_overlay_zone_type_priority_matches_recalc_zone_type_on_load() {
    let ini = IniFile::from_str(
        "\
[OverlayTypes]
0=SANDBAG
1=HARDWALL
2=ROCKOVL
3=RUBBLE
[Clear]
Wheel=100%
[Rock]
Wheel=0%
[SANDBAG]
Crushable=yes
Wall=yes
Land=Clear
[HARDWALL]
Wall=yes
Land=Clear
[ROCKOVL]
Land=Rock
[RUBBLE]
IsRubble=yes
",
    );
    let reg = OverlayTypeRegistry::from_ini(&ini, None);
    let map = make_map(
        vec![
            MapCell {
                legacy_ice_byte: 0,
                rx: 0,
                ry: 0,
                tile_index: 0,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 1,
                ry: 0,
                tile_index: 0,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 2,
                ry: 0,
                tile_index: 0,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 3,
                ry: 0,
                tile_index: 0,
                sub_tile: 0,
                z: 0,
            },
        ],
        vec![
            OverlayEntry {
                rx: 0,
                ry: 0,
                overlay_id: 0,
                frame: 0,
            },
            OverlayEntry {
                rx: 1,
                ry: 0,
                overlay_id: 1,
                frame: 0,
            },
            OverlayEntry {
                rx: 2,
                ry: 0,
                overlay_id: 2,
                frame: 0,
            },
            OverlayEntry {
                rx: 3,
                ry: 0,
                overlay_id: 3,
                frame: 0,
            },
        ],
        (0..4)
            .map(|rx| TerrainObject {
                rx,
                ry: 0,
                name: "DEFAULT_OCCUPATION".to_string(),
            })
            .collect(),
    );

    let grid = ResolvedTerrainGrid::build(&map, None, None, None, Some(&reg), false, 0);

    assert_eq!(grid.cell(0, 0).unwrap().zone_type, zone_class::CRUSHABLE);
    assert!(!grid.cell(0, 0).unwrap().overlay_blocks);
    assert_eq!(grid.cell(1, 0).unwrap().zone_type, zone_class::WALL);
    assert!(grid.cell(1, 0).unwrap().overlay_blocks);
    assert_eq!(grid.cell(2, 0).unwrap().zone_type, zone_class::IMPASSABLE);
    assert!(grid.cell(2, 0).unwrap().overlay_blocks);
    assert_eq!(grid.cell(3, 0).unwrap().zone_type, zone_class::GROUND);
    assert!(!grid.cell(3, 0).unwrap().overlay_blocks);
}

#[test]
fn gsi_04_04_outside_precedes_overlay_land_and_terrain_occupation() {
    let playfield = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
    let outside = !playfield.contains_height_aware_packed(0, 0, 0, 0);
    assert!(outside);
    assert_eq!(
        recalc_zone_type(
            outside,
            Some(zone_class::CRUSHABLE),
            LandType::Water.as_index(),
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            Some(7),
        ),
        zone_class::OUTSIDE
    );
}

#[test]
fn low_bridge_overlay_land_replaces_the_tiles_ground_block_at_load() {
    // Low bridges (LOBRDG01..28 wood, LOBRDB01..28 concrete) are overlays
    // laid straight onto the water tiles they span, with `Land=Road` and
    // `NoUseTileLandType=yes`. `CellClass__RecalcAttributes` @ 0x0047D2B0
    // takes its early branch for exactly that pair and returns before the
    // tile's own subtile land type is read, so nothing of the water
    // survives — LandType is the only land attribute gamemd stores.
    let ini = IniFile::from_str(
        "[OverlayTypes]
0=LOBRDB10
1=WATERKEEP
[Road]
Foot=100%
Track=100%
Wheel=100%
[Water]
Float=100%
[LOBRDB10]
Land=Road
NoUseTileLandType=yes
[WATERKEEP]
Land=Water
NoUseTileLandType=yes
",
    );
    let registry = OverlayTypeRegistry::from_ini(&ini, None);

    // The blocked-ness of the replacement row travels with the land.
    assert!(!registry.flags(0).expect("bridge flags").land_ground_blocked);
    assert!(registry.flags(1).expect("water flags").land_ground_blocked);

    // Start from a water tile: Water land, blocked to ground.
    let mut metadata = TileMetadata {
        has_tmp_metadata: true,
        land_type: LandType::Water.as_index(),
        ground_blocked: true,
        ..TileMetadata::default()
    };
    let canonical_ramp = canonical_ramp_from_slope_type(metadata.slope_type);
    let base_ground_walk_blocked = canonical_ramp.is_none() && metadata.ground_blocked;
    assert!(base_ground_walk_blocked);

    let overlay = OverlayEntry {
        rx: 0,
        ry: 0,
        overlay_id: 0,
        frame: 1,
    };
    let effects = classify_overlay_effects(Some(&vec![&overlay]), Some(&registry), 0, 0);
    let land = effects.effective_land.expect("bridge retains Land=Road");
    assert_eq!(land, LandType::Road);
    assert!(!effects.effective_land_ground_blocked);

    apply_canonical_land_to_metadata(
        &mut metadata,
        land,
        effects.effective_land_speed_costs,
        effects.effective_land_ground_blocked,
    );

    assert_eq!(metadata.land_type, LandType::Road.as_index());
    // The regression: `ground_blocked` was the one land-derived field the
    // override skipped, so the deck stayed impassable while every other
    // attribute said Road.
    assert!(!metadata.ground_blocked);
    let ground_walk_blocked =
        (canonical_ramp.is_none() && metadata.ground_blocked) || effects.overlay_blocks;
    assert!(!ground_walk_blocked);
    // The pristine snapshot is untouched, so overlay removal still restores water.
    assert!(base_ground_walk_blocked);

    let theater = synthetic_automatic_shell_theater();
    let mut cell = make_test_cell(0, 0);
    cell.final_tile_index = 0;
    cell.land_type = metadata.land_type;
    let mut cells = vec![cell];
    let mut tubes = Vec::new();
    build_auto_low_bridge_tubes(&mut cells, 1, 1, Some(&theater), &mut tubes);
    assert!(
        tubes.is_empty() && cells[0].tube_index.is_none(),
        "the low Road early branch cannot reach automatic-shell construction"
    );
}

#[test]
fn gsi_04_04_load_tiberium_slope_branches_retain_only_early_copied_land() {
    // Each Land row these overlays copy is authored and passable, with its own
    // Wheel; an unauthored one is the zero row, whose Wheel 0 would make the
    // overlay's reduced zone impassable.
    let ini = IniFile::from_str(
        "\
[OverlayTypes]
0=ORE
1=STOCKORE
2=WALLORE
3=RAILORE
[Tiberium]
Wheel=80%
[Wall]
Wheel=60%
[Railroad]
Wheel=40%
[ORE]
Tiberium=yes
NoUseTileLandType=no
[STOCKORE]
Tiberium=yes
[WALLORE]
Tiberium=yes
Land=Wall
NoUseTileLandType=no
[RAILORE]
Tiberium=yes
Land=Railroad
NoUseTileLandType=no
",
    );
    let registry = OverlayTypeRegistry::from_ini(&ini, None);

    for (overlay_id, land, early_branch) in [
        (0, LandType::Tiberium, false),
        (1, LandType::Tiberium, true),
        (2, LandType::Wall, true),
        (3, LandType::Railroad, true),
    ] {
        let flags = registry.flags(overlay_id).expect("overlay flags");
        assert_eq!(uses_early_recalc_land_branch(flags), early_branch);
        for slope in [0, 1, 4, 5] {
            let overlay = OverlayEntry {
                rx: 0,
                ry: 0,
                overlay_id,
                frame: 7,
            };
            let entries = vec![&overlay];
            let effects = classify_overlay_effects(Some(&entries), Some(&registry), 0, slope);
            let clears = clears_tiberium_on_slope(flags, slope);
            assert_eq!(clears, slope != 0 && (early_branch || slope >= 5));
            let retains_current_land = !clears || early_branch;
            assert_eq!(
                effects.effective_land,
                retains_current_land.then_some(land),
                "overlay={overlay_id} slope={slope}"
            );
            assert_eq!(effects.claims_cell_attributes, early_branch);

            let mut current = TileMetadata {
                tileset_index: Some(0),
                ..TileMetadata::default()
            };
            if let Some(effective_land) = effects.effective_land {
                apply_canonical_land_to_metadata(
                    &mut current,
                    effective_land,
                    effects.effective_land_speed_costs,
                    effects.effective_land_ground_blocked,
                );
            }
            let expected_land = if retains_current_land {
                land
            } else {
                LandType::Clear
            };
            assert_eq!(current.land_type, expected_land.as_index());
            assert_eq!(
                current.speed_costs,
                if retains_current_land {
                    flags.land_speed_costs.unwrap_or_default()
                } else {
                    SpeedCostProfile::default()
                }
            );
            assert_eq!(
                recalc_zone_type(
                    false,
                    effects.overlay_zone_type,
                    current.land_type,
                    current.speed_costs.wheel,
                    None,
                ),
                zone_class::GROUND
            );
            if clears {
                assert_eq!(effects.overlay_zone_type, None);
                assert!(!effects.overlay_blocks);
            }
        }
    }
}

#[test]
fn a_tmp_ramp_byte_past_the_slope_tables_is_flat_ground() {
    let tile = |ramp_type| TmpTile {
        height: 0,
        terrain_type: 14,
        ramp_type,
        radar_left: [0, 0, 0],
        radar_right: [0, 0, 0],
        pixels: Vec::new(),
        depth: Vec::new(),
        pixel_width: 60,
        pixel_height: 30,
        relative_extra_y: 0,
        offset_x: 0,
        offset_y: 0,
        has_damaged_data: false,
    };
    let mut last_slope = TileMetadata::default();
    merge_tmp_metadata(&mut last_slope, &tile(20));
    assert_eq!(last_slope.slope_type, 20);
    assert!(last_slope.has_ramp);
    for ramp_type in [21, 255] {
        let mut metadata = TileMetadata::default();
        merge_tmp_metadata(&mut metadata, &tile(ramp_type));
        assert_eq!(metadata.slope_type, 0, "ramp byte {ramp_type}");
        assert!(!metadata.has_ramp);
        // Every ground-height read takes the stored slope.
        assert!(crate::util::lepton::ground_height_leptons(0, metadata.slope_type, 0, 0).is_ok());
    }
}

#[test]
fn gsi_04_04_rules_backed_land_type_uses_canonical_tmp_conversion() {
    let terrain_rules =
        TerrainRules::from_ini(&IniFile::from_str("[Rough]\nBuildable=yes\nTrack=75%\n"));
    let mut metadata = TileMetadata {
        tileset_index: Some(2),
        ..TileMetadata::default()
    };
    let tile = TmpTile {
        height: 0,
        terrain_type: 14,
        ramp_type: 0,
        radar_left: [0, 0, 0],
        radar_right: [0, 0, 0],
        pixels: Vec::new(),
        depth: Vec::new(),
        pixel_width: 60,
        pixel_height: 30,
        relative_extra_y: 0,
        offset_x: 0,
        offset_y: 0,
        has_damaged_data: false,
    };
    merge_tmp_metadata(&mut metadata, &tile);
    apply_land_type_semantics(&mut metadata, Some(&terrain_rules));

    assert_eq!(metadata.land_type, LandType::Rough.as_index());
    assert_eq!(
        metadata.speed_costs.track,
        Some(crate::util::native_x87::NativeF32Bits::from_bits(
            0x3f40_0000
        ))
    );
    assert!(!metadata.ground_blocked);
    assert!(!metadata.build_blocked);
}

#[test]
fn test_canonical_ramp_is_ground_passable_but_stays_non_buildable() {
    let map = make_map(
        vec![MapCell {
            legacy_ice_byte: 0,
            rx: 0,
            ry: 0,
            tile_index: 0,
            sub_tile: 0,
            z: 0,
        }],
        Vec::new(),
        Vec::new(),
    );
    let terrain_rules = TerrainRules::from_ini(&IniFile::from_str("[Rock]\nBuildable=no\n"));
    let mut metadata = TileMetadata {
        has_tmp_metadata: true,
        raw_land_type: 15,
        land_type: crate::rules::terrain_rules::tmp_terrain_to_land_type(15).as_index(),
        slope_type: 2,
        has_ramp: true,
        ..TileMetadata::default()
    };
    apply_land_type_semantics(&mut metadata, Some(&terrain_rules));

    assert!(metadata.ground_blocked && metadata.build_blocked);
    let canonical_ramp = canonical_ramp_from_slope_type(metadata.slope_type);
    let base_ground_walk_blocked = canonical_ramp.is_none() && metadata.ground_blocked;
    assert!(!base_ground_walk_blocked);
    let grid = ResolvedTerrainGrid::from_cells(
        1,
        1,
        vec![ResolvedTerrainCell {
            land_type: metadata.land_type,
            slope_type: metadata.slope_type,
            speed_costs: metadata.speed_costs,
            has_ramp: true,
            canonical_ramp,
            base_build_blocked: true,
            ..crate::map::resolved_terrain::test_flat_cell(0, 0)
        }],
    );
    let cell = grid.cell(0, 0).expect("resolved ramp cell");
    assert_eq!(cell.canonical_ramp, Some(RampDirection::North));
    assert!(!cell.ground_walk_blocked);
    assert_eq!(map.header.width, 4);
}

/// A high bridge over a dip gets one deck level from the map, and keeps it
/// when it is stamped or flagged again. On original ground it never has one:
/// each cell's own ground plus four levels is its deck.
#[test]
fn original_ground_gives_a_high_bridge_no_deck_of_its_own() {
    use crate::map::bridge_facts::{BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL};

    const BRIDGE: u8 = 24;
    let list: String = (0..=BRIDGE).map(|id| format!("{id}=O{id}\n")).collect();
    let reg =
        OverlayTypeRegistry::from_ini(&IniFile::from_str(&format!("[OverlayTypes]\n{list}")), None);
    let cells = (0..9)
        .flat_map(|ry| (0..9).map(move |rx| (rx, ry)))
        .map(|(rx, ry)| MapCell {
            legacy_ice_byte: 0,
            rx,
            ry,
            tile_index: 0,
            sub_tile: 0,
            z: if (rx, ry) == (4, 4) || (rx, ry) == (4, 5) {
                1
            } else {
                3
            },
        })
        .collect();
    let bridge = (3..6)
        .flat_map(|x| [(x, 4), (4, x)])
        .map(|(rx, ry)| OverlayEntry {
            rx,
            ry,
            overlay_id: BRIDGE.into(),
            frame: 0,
        })
        .collect();
    let map = make_map(cells, bridge, Vec::new());
    for original in [false, true] {
        let mut rules = TerrainRules::default();
        rules.set_original_ground_for_test(original);
        let mut grid =
            ResolvedTerrainGrid::build(&map, None, None, Some(&rules), Some(&reg), false, 0);
        let decks = |grid: &ResolvedTerrainGrid| {
            grid.cells()
                .iter()
                .filter(|cell| cell.bridge_facts.fixed_deck_level.is_some())
                .count()
        };
        assert_eq!(decks(&grid) == 0, original);
        let anchor = grid.native_cell_identity((4, 4));
        assert_eq!(
            grid.corrected_high_bridge_deck_at(anchor).is_none(),
            original
        );
        let run = [(4, 4)].map(|at| (at, (BridgeStampFamily::Nesw, 0)));
        assert_eq!(
            grid.recover_authored_high_bridge_decks(run, |_| true)
                .is_empty(),
            original
        );

        // A later bridge constructor and a later flag write.
        let stamp = BridgeFlagStamp::new((7, 2), 6, true);
        grid.apply_runtime_bridge_mark_stamp(stamp, BridgeStampFamily::Nesw);
        let built = grid.native_cell_identity((7, 2));
        assert_eq!(
            grid.corrected_high_bridge_deck_at(built).is_none(),
            original
        );
        let authored = grid.native_cell_identity((1, 7));
        grid.apply_authored_bridge_flag_slot(
            authored,
            BridgeFlagStamp::new((1, 7), 6, true),
            BridgeStampFamily::Nesw,
            crate::map::bridge_facts::BridgeStampSlot::Anchor,
            Some((1, 7)),
        );
        let level = grid.cell(1, 7).unwrap().bridge_facts.fixed_deck_level;
        assert_eq!(level, (!original).then_some(7));
        let flagged = grid.native_cell_identity((7, 7));
        grid.write_native_cell_flags(flagged, BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_STRUCTURAL);
        let level = grid.cell(7, 7).unwrap().bridge_facts.fixed_deck_level;
        assert_eq!(level, (!original).then_some(7));
    }
}
