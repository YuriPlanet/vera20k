//! MakeInfantry anims and the cell occupation they mark: when the mark is set and
//! cleared, and the cell it lands on at the map edge or on the dummy cell.

use super::*;

#[test]
fn gsi_04_12_anim_make_infantry_marks_before_first_ai_and_clears_on_natural_end() {
    let rules = runtime_rules(
        "[GENDEATH]\nRate=900\nEnd=1\nLoopCount=1\nMakeInfantry=0\n",
        &[("GENDEATH", 1)],
    );
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("GENDEATH");
    let mut descriptor = runtime_descriptor(type_id, 0);
    descriptor.rx = 3;
    descriptor.ry = 4;
    descriptor.sub_x = SimFixed::from_num(192);
    descriptor.sub_y = SimFixed::from_num(64);
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
    )
    .unwrap();

    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(3, 4),
        0x04,
        "the first AI guard runs after MakeInfantry raw marking"
    );
    assert_eq!(sim.anim(id).unwrap().runtime.current_frame, 0);

    sim.session.set_binary_frame_for_test(1);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0);
    assert!(sim.substrate.pending_delete.contains_object(&id));
}

#[test]
fn gsi_04_12_anim_make_infantry_next_and_early_destroy_leave_destructive_mark_stale() {
    let rules = runtime_rules(
        "[GENDEATH]\nRate=900\nEnd=1\nLoopCount=1\nMakeInfantry=0\nNext=PLAIN\n\n\
         [PLAIN]\nRate=900\nEnd=1\nLoopCount=1\n",
        &[("GENDEATH", 1), ("PLAIN", 1)],
    );
    let mut sim = Simulation::new();
    let gen_type = sim.interner.intern("GENDEATH");
    let plain = sim.interner.intern("PLAIN");
    let mut descriptor = runtime_descriptor(gen_type, 0);
    descriptor.rx = 5;
    descriptor.ry = 6;
    descriptor.sub_x = SimFixed::from_num(64);
    descriptor.sub_y = SimFixed::from_num(192);
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
    )
    .unwrap();

    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(5, 6), 0x08);
    sim.session.set_binary_frame_for_test(1);
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    assert_eq!(sim.anim(id).unwrap().type_id, plain);
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(5, 6),
        0x08,
        "Next takes priority and performs no MakeInfantry clear"
    );
    destroy_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        &rules,
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(5, 6),
        0x08,
        "generic Anim destruction does not repair the raw byte"
    );
}

#[test]
fn gsi_04_12_anim_make_infantry_mark_and_clear_keep_native_bridge_asymmetry() {
    let mut grid = RawCellOccupationGrid::new();

    apply_anim_raw_occupation(
        &mut grid,
        RawCellKey::Real(7, 8),
        0x10,
        416,
        416,
        true,
        AnimOccupationOperation::Mark,
    );
    assert_eq!(grid.ground_bits(7, 8), 0);
    assert_eq!(grid.deck_bits(7, 8), 0x10);
    apply_anim_raw_occupation(
        &mut grid,
        RawCellKey::Real(7, 8),
        0x10,
        416,
        416,
        false,
        AnimOccupationOperation::Clear,
    );
    assert_eq!(grid.deck_bits(7, 8), 0);

    apply_anim_raw_occupation(
        &mut grid,
        RawCellKey::Real(7, 8),
        0x10,
        416,
        416,
        false,
        AnimOccupationOperation::Mark,
    );
    assert_eq!(grid.ground_bits(7, 8), 0x10);
    apply_anim_raw_occupation(
        &mut grid,
        RawCellKey::Real(7, 8),
        0x10,
        416,
        416,
        false,
        AnimOccupationOperation::Clear,
    );
    assert_eq!(
        grid.ground_bits(7, 8),
        0x10,
        "height-only clear targets deck after a nonstructural ground mark"
    );
    assert_eq!(grid.deck_bits(7, 8), 0);
}

#[test]
fn make_infantry_occupation_reads_constructor_side_flags_without_sprite_state() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bridge_constructor.json",
    ))
    .unwrap();
    // Supply original5FC380's completed cell fields at the Anim reader
    // boundary. The constructor's common TMP fixture has physical level6.
    for case in &corpus["cases"].as_array().unwrap()[8..12] {
        let native = case["cells"]
            .as_array()
            .unwrap()
            .iter()
            .find(|cell| cell["flags"].as_u64().unwrap() & 0x100 != 0 && cell["overlay"] == -1)
            .unwrap();
        let x = native["coord"][0].as_u64().unwrap() as u16;
        let y = native["coord"][1].as_u64().unwrap() as u16;
        let mut terrain = crate::map::resolved_terrain::bridge_constructor_terrain();
        let cell = terrain.native_cell_identity((x as i16, y as i16));
        let flags = native["flags"].as_u64().unwrap() as u32;
        terrain.write_native_cell_flags(cell, flags);
        // Native -1 identity with the corpus state byte.
        let mut overlays =
            crate::sim::overlay_grid::OverlayGrid::new(terrain.width(), terrain.height());
        overlays.cell_mut_for_test(x, y).overlay_data = native["state"].as_u64().unwrap() as u8;
        let mut sim = Simulation::new();
        *sim.map.resolved_terrain = Some(terrain);
        *sim.map.overlay_grid = Some(overlays);
        assert!(sim.map.bridge_state.is_none());
        let world = AnimWorldCoord {
            x: i32::from(x) * 256 + 128,
            y: i32::from(y) * 256 + 128,
            z: 1040,
        };
        // Original Infantry5217C0's center (128,128) occupies slot0:
        // walk_head_occupation.json raw[94]/[98], deck8 -> deck9.
        Simulation::apply_make_infantry_raw_occupation(
            &mut sim.substrate,
            &sim.map.resolved_terrain,
            world,
            AnimOccupationOperation::Mark,
        );
        assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(x, y), 0);
        assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(x, y), 0x01);

        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .write_native_cell_flags(cell, flags & !0x100);
        Simulation::apply_make_infantry_raw_occupation(
            &mut sim.substrate,
            &sim.map.resolved_terrain,
            world,
            AnimOccupationOperation::Clear,
        );
        assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(x, y), 0);
        Simulation::apply_make_infantry_raw_occupation(
            &mut sim.substrate,
            &sim.map.resolved_terrain,
            world,
            AnimOccupationOperation::Mark,
        );
        assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(x, y), 0x01);
        assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(x, y), 0);
    }
}

/// Map[coord] (`0x00565730`) truncates toward zero and wraps by row. A
/// MakeInfantry anim less than a cell left of the map edge occupies cell
/// 0 of its row; a cell further left it wraps to slot 511 of the row
/// above, off this map, and past slot 511 it wraps to the next row.
#[test]
fn a_make_infantry_anim_left_of_the_map_edge_occupies_cell_zero() {
    const SIZE: u16 = 8;
    let mut sim = Simulation::new();
    *sim.map.resolved_terrain = Some(
        crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            SIZE,
            SIZE,
            (0..SIZE)
                .flat_map(|y| {
                    (0..SIZE).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y))
                })
                .collect(),
        ),
    );
    // Sub-cell (128, 128) is slot 0.
    let world = AnimWorldCoord {
        x: -128,
        y: 5 * 256 + 128,
        z: 0,
    };
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.map.resolved_terrain,
        world,
        AnimOccupationOperation::Mark,
    );
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(0, 5), 0x01);
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.map.resolved_terrain,
        world,
        AnimOccupationOperation::Clear,
    );
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(0, 5), 0);

    assert_eq!(
        Simulation::map_coord_cell(&sim.map.resolved_terrain, -128 - 256, world.y),
        None
    );
    assert_eq!(
        Simulation::map_coord_cell(&sim.map.resolved_terrain, 512 * 256 + 128, world.y),
        Some((0, 6))
    );
}

/// `AnimClass::MarkCellOccupancy` (`0x00426270`) stores the anim's owner
/// index, -1, beside the bit it sets (`0x004262D0`), and
/// `ClearCellOccupancy` (`0x00426300`) resets it only once `0x1C` is clear.
/// Off the map both write the shared dummy cell's planes.
#[test]
fn a_make_infantry_anim_writes_owner_minus_one_on_a_real_or_dummy_cell() {
    const SIZE: u16 = 8;
    let mut sim = Simulation::new();
    *sim.map.resolved_terrain = Some(
        crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            SIZE,
            SIZE,
            (0..SIZE)
                .flat_map(|y| {
                    (0..SIZE).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y))
                })
                .collect(),
        ),
    );
    let house = InternedId::from_index(41);
    let ground = MovementLayer::Ground;
    // An infantryman in slot 2 leaves its house beside the ground byte;
    // the anim at the centre marks slot 0.
    sim.substrate
        .raw_cell_occupation
        .mark_ground_infantry(3, 3, 1 << 2, house);
    let on_map = AnimWorldCoord {
        x: 3 * 256 + 128,
        y: 3 * 256 + 128,
        z: 0,
    };
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.map.resolved_terrain,
        on_map,
        AnimOccupationOperation::Mark,
    );
    let raw = &sim.substrate.raw_cell_occupation;
    assert_eq!(raw.ground_bits(3, 3), 0x05);
    assert_eq!(raw.occupant_at(RawCellKey::Real(3, 3), ground).1, None);
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.map.resolved_terrain,
        on_map,
        AnimOccupationOperation::Clear,
    );
    let raw = &sim.substrate.raw_cell_occupation;
    assert_eq!(raw.ground_bits(3, 3), 0x04);
    assert_eq!(raw.occupant_at(RawCellKey::Real(3, 3), ground).1, None);

    // A cell left of column 0 wraps to slot 511 of the row above: the
    // shared dummy on this map.
    sim.substrate.raw_cell_occupation.write_occupant(
        RawCellKey::Dummy,
        ground,
        1 << 3,
        Some(house),
        true,
    );
    let off_map = AnimWorldCoord {
        x: -384,
        y: 3 * 256 + 128,
        z: 0,
    };
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.map.resolved_terrain,
        off_map,
        AnimOccupationOperation::Mark,
    );
    let raw = &sim.substrate.raw_cell_occupation;
    assert_eq!(raw.bits_at(RawCellKey::Dummy, ground), 0x09);
    assert_eq!(raw.occupant_at(RawCellKey::Dummy, ground).1, None);
    Simulation::apply_make_infantry_raw_occupation(
        &mut sim.substrate,
        &sim.map.resolved_terrain,
        off_map,
        AnimOccupationOperation::Clear,
    );
    let raw = &sim.substrate.raw_cell_occupation;
    assert_eq!(raw.bits_at(RawCellKey::Dummy, ground), 0x08);
    assert_eq!(raw.occupant_at(RawCellKey::Dummy, ground).1, None);
}

/// `AnimClass`'s MakeInfantry reservation writes a raw infantry sub-cell while
/// no content list holds a member. The frame-end reconcile must leave it alone:
/// an anim records no Infantry owner, which is what tells it apart from a stale
/// infantry plane.
#[test]
fn make_infantry_reservation_survives_the_occupation_reconcile() {
    let rules = runtime_rules(
        "[GENDEATH]\nRate=900\nEnd=1\nLoopCount=1\nMakeInfantry=0\n",
        &[("GENDEATH", 1)],
    );
    let mut sim = Simulation::new();
    let type_id = sim.interner.intern("GENDEATH");
    let mut descriptor = runtime_descriptor(type_id, 0);
    descriptor.rx = 3;
    descriptor.ry = 4;
    descriptor.sub_x = SimFixed::from_num(192);
    descriptor.sub_y = SimFixed::from_num(64);
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        descriptor,
    )
    .unwrap();
    sim.visit_anim(
        id,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(3, 4), 0x04);

    sim.reconcile_cell_occupation();

    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(3, 4),
        0x04,
        "an anim's sub-cell reservation is not an orphan"
    );
}

/// A vehicle plane that no content list explains is what an "air wall" is: the
/// cell refuses vehicles and building placement while nothing stands there.
#[test]
fn an_orphan_vehicle_plane_is_cleared_by_the_reconcile() {
    let mut sim = Simulation::new();
    sim.substrate.raw_cell_occupation.mark_ground(5, 6, 0x20);
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(5, 6), 0x20);

    sim.reconcile_cell_occupation();

    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(5, 6),
        0,
        "a vehicle bit with no occupant is the air wall"
    );
}

/// The reconcile's decision table, including every "must not clear" case the
/// pass could silently regress into (which would make occupied cells passable).
#[test]
fn the_orphan_mask_keeps_every_claimed_occupant_it_cannot_explain() {
    let mask = Simulation::orphan_mask;
    // A member on either layer keeps the whole cell.
    for bits in [0x20, 0x80, 0x04, 0x40, 0xFF] {
        assert_eq!(mask(bits, true, true), 0, "occupied cell kept for {bits:#04X}");
        assert_eq!(mask(bits, false, true), 0, "occupied cell kept for {bits:#04X}");
    }
    // Vehicles and buildings with no member: the air wall.
    assert_eq!(mask(0x20, false, false), 0x20);
    assert_eq!(mask(0x80, false, false), 0x80);
    assert_eq!(mask(0xA0, false, false), 0xA0);
    // A landed aircraft's mark is never touched.
    assert_eq!(mask(0x40, false, false), 0);
    assert_eq!(mask(0x40, true, false), 0);
    assert_eq!(mask(0x60, false, false), 0x20, "vehicle yes, aircraft no");
    // Infantry sub-cells: only with the Infantry that wrote them.
    assert_eq!(mask(0x04, true, false), 0x04);
    assert_eq!(mask(0x1F, true, false), 0x1F);
    assert_eq!(mask(0x04, false, false), 0, "an anim's reservation stays");
    assert_eq!(mask(0x10, false, false), 0);
    // Every bit is either cleared or explicitly excluded (`0x40`).
    for bits in 0..=0xFFu8 {
        assert_eq!(
            mask(bits, true, false) | 0x40,
            bits | 0x40,
            "no bit may survive unreported: {bits:#04X}"
        );
    }
}

/// Clearing an owned infantry plane must go through the Unmark semantics, or
/// the owner stays behind and the cell keeps a second representation in the
/// grid (and in the state hash) for good.
#[test]
fn a_cleared_infantry_plane_leaves_no_owner_behind() {
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.substrate.raw_cell_occupation.write_occupant(
        crate::sim::occupancy::RawCellKey::Real(7, 8),
        crate::sim::movement::locomotor::MovementLayer::Ground,
        0x04,
        Some(owner),
        true,
    );
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(7, 8), 0x04);

    sim.reconcile_cell_occupation();

    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(7, 8), 0);
    assert!(
        !sim.substrate
            .raw_cell_occupation
            .planes()
            .any(|(cell, _)| cell == (7, 8)),
        "an unoccupied cell keeps its single representation: the entry is pruned"
    );
}

/// End to end: the pass runs at the frame's settle point, from `master_frame`,
/// so a plane left behind by any turn is gone by the time the frame ends.
#[test]
fn a_frame_clears_the_orphan_plane_it_was_handed() {
    let rules = runtime_rules("[GENDEATH]\nRate=900\nEnd=1\nLoopCount=1\n", &[]);
    let mut sim = Simulation::new();
    sim.substrate.raw_cell_occupation.mark_ground(5, 6, 0x20);
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(5, 6), 0x20);

    sim.advance_app_frame(
        &[],
        &rules,
        67,
        crate::sim::world::TickLane::Ordinary,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(5, 6),
        0,
        "the frame's settle point runs the pass"
    );
}
