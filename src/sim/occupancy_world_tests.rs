//! Occupancy behaviour that runs through runtime owners: terrain objects and
//! arena matches.

use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::*;

/// Fix Original Gameplay Bugs: a tree marks some of sub-cells 2..4 (`0x1C`; a retail temperate
/// tree's `TemperateOccupationBits=4` is sub-cell 4, `0x10`), so natively
/// an infantryman's Clear (`0x005218C8`) never resets a tree cell's owner
/// and no other House's infantry may enter it again. Under Fix Original
/// Gameplay Bugs the cell's infantry count resets it once the last man
/// left (Phobos's `0x5218C2`); while one is still there, or for an
/// anim's Clear, it stays. Off, the count is kept but never read.
#[test]
fn fix_original_bugs_resets_a_tree_cells_owner_when_its_last_man_leaves() {
    let tree = crate::sim::terrain_object::terrain_raw_occupation_mask(4);
    assert_eq!(tree, 0x10);
    let house = Some(InternedId::from_index(41));
    let key = RawCellKey::Real(5, 6);
    let ground = MovementLayer::Ground;
    for fix in [false, true] {
        let mut grid = RawCellOccupationGrid::new();
        grid.follow_owner_reset_rule(&fix_rules(fix));
        grid.mark_ground(5, 6, tree);
        // Two men, and between them a MakeInfantry anim's Mark and Clear
        // (owner -1), which do not count.
        grid.write_occupant(key, ground, 0x01, house, true);
        grid.write_occupant(key, ground, 0x01, None, true);
        grid.write_occupant(key, ground, 0x01, None, false);
        grid.write_occupant(key, ground, 0x01, house, true);
        assert_eq!(grid.ground_infantry_count(5, 6), Some(2));
        grid.write_occupant(key, ground, 0x01, house, false);
        assert_eq!(
            grid.ground_infantry_owner(5, 6),
            house,
            "fix {fix}: one man left"
        );
        grid.write_occupant(key, ground, 0x01, house, false);
        assert_eq!(grid.ground_bits(5, 6), tree);
        assert_eq!(
            grid.ground_infantry_owner(5, 6),
            if fix { None } else { house },
            "fix {fix}: the last man left"
        );
        // A deck Mark does not count.
        grid.write_occupant(key, MovementLayer::Bridge, 0x04, house, true);
        assert_eq!(grid.ground_infantry_count(5, 6), Some(0));
        // A cell without a tree resets as before either way.
        grid.write_occupant(RawCellKey::Real(9, 9), ground, 0x04, house, true);
        grid.write_occupant(RawCellKey::Real(9, 9), ground, 0x04, house, false);
        assert_eq!(grid.ground_infantry_owner(9, 9), None);
        assert_eq!(grid.entry_count(), 1);
        // The count is neither compared, printed nor saved.
        let mut counted = grid.clone();
        counted.write_occupant(key, ground, 0x01, house, true);
        counted.write_occupant(key, ground, 0x01, house, true);
        let mut fresh = grid.clone();
        fresh.write_occupant(key, ground, 0x01, house, true);
        assert_eq!(counted, fresh);
        assert_eq!(format!("{counted:?}"), format!("{fresh:?}"));
        assert_eq!(
            crate::util::save_codec::serialize(&counted).unwrap(),
            crate::util::save_codec::serialize(&fresh).unwrap()
        );
    }
}

/// After a load: the save holds no count and no switch, so a loaded
/// grid counts none and resets on none until the rules and the infantry
/// on the map rebuild them. A man still in the tree's cell keeps its
/// owner; once he leaves, it is free.
#[test]
fn a_loaded_grid_rebuilds_its_infantry_counts_from_the_marks_held() {
    let tree = crate::sim::terrain_object::terrain_raw_occupation_mask(4);
    let house = Some(InternedId::from_index(41));
    let key = RawCellKey::Real(5, 6);
    let ground = MovementLayer::Ground;
    let mut live = RawCellOccupationGrid::new();
    live.follow_owner_reset_rule(&fix_rules(true));
    live.mark_ground(5, 6, tree);
    live.write_occupant(key, ground, 0x01, house, true);
    live.write_occupant(key, ground, 0x01, house, true);
    live.write_occupant(RawCellKey::Real(7, 7), ground, 0x08, house, true);
    assert!(
        live.infantry_count_mismatches([key, key, RawCellKey::Real(7, 7)])
            .is_empty()
    );
    assert_eq!(
        live.infantry_count_mismatches([key]),
        [((5, 6), 2, 1), ((7, 7), 1, 0)]
    );
    let saved = crate::util::save_codec::serialize(&live).unwrap();
    let mut loaded: RawCellOccupationGrid = crate::util::save_codec::deserialize(&saved).unwrap();
    assert!(!loaded.counts_infantry());
    assert_eq!(loaded.ground_infantry_count(5, 6), Some(0));
    loaded.follow_owner_reset_rule(&fix_rules(true));
    // A Mark the save has no cell for counts nowhere.
    loaded.rebuild_infantry_counts([key, key, RawCellKey::Real(7, 7), RawCellKey::Real(1, 1)]);
    assert_eq!(loaded.entry_count(), 2);
    assert_eq!(loaded.ground_infantry_count(5, 6), Some(2));
    assert_eq!(loaded.ground_infantry_count(7, 7), Some(1));
    loaded.write_occupant(key, ground, 0x01, house, false);
    assert_eq!(
        loaded.ground_infantry_owner(5, 6),
        house,
        "the second man is still there"
    );
    loaded.write_occupant(key, ground, 0x01, house, false);
    assert_eq!(
        loaded.ground_infantry_owner(5, 6),
        None,
        "the last man left"
    );
    // A rebuild starts from zero.
    loaded.rebuild_infantry_counts([]);
    assert_eq!(loaded.ground_infantry_count(7, 7), Some(0));
}

/// The 9.5.4 client's rule for a recording: a soldier's Clear ignores the
/// sub-cells of trees still standing in the cell, on the ground only.
#[test]
fn a_recorded_client_ignores_the_sub_cells_of_standing_trees() {
    use crate::sim::terrain_object::{TerrainObjectState, damage_terrain_object_at_cell};
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[TerrainTypes]\n0=TREE01\n[TREE01]\nStrength=10\nArmor=wood\nImmune=no\n\
         TemperateOccupationBits=4\n[Warheads]\n0=WH\n[WH]\nWood=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    rules.set_recording_for_test(Some(crate::rules::recording_rules::RecordingRules::new(
        crate::rules::cncnet_client::CncnetClient::V9_5_4,
    )));
    let mut sim = crate::sim::world::Simulation::new();
    let mut tree = TerrainObjectState::for_test(90, sim.interner.intern("TREE01"), 5, 6);
    tree.set_health_for_test(10);
    tree.set_max_health_for_test(10);
    tree.set_occupation_bits_for_test(4);
    sim.terrain_objects.insert_constructed(tree, false);
    sim.terrain_objects.add_to_cell(90, (5, 6));
    sim.resolve_type_handles(&rules);

    let house = Some(InternedId::from_index(41));
    let key = RawCellKey::Real(5, 6);
    let ground = MovementLayer::Ground;
    let raw = &mut sim.substrate.raw_cell_occupation;
    raw.mark_ground(5, 6, 0x10);
    raw.write_occupant(key, ground, 0x04, house, true);
    raw.write_occupant(key, ground, 0x08, house, true);
    raw.write_occupant(key, ground, 0x04, house, false);
    assert_eq!(raw.ground_infantry_owner(5, 6), house, "a soldier is left");
    raw.write_occupant(key, ground, 0x08, house, false);
    assert_eq!(raw.ground_bits(5, 6), 0x10);
    assert_eq!(
        raw.ground_infantry_owner(5, 6),
        None,
        "only the tree is left"
    );
    // An anim's Clear is another function, without the hook.
    raw.write_occupant(key, ground, 0x04, house, true);
    raw.write_occupant(key, ground, 0x04, None, false);
    assert_eq!(raw.ground_infantry_owner(5, 6), house);
    // The deck keeps the original's rule.
    raw.write_occupant(key, MovementLayer::Bridge, 0x14, house, true);
    raw.write_occupant(key, MovementLayer::Bridge, 0x04, house, false);
    assert_eq!(
        raw.occupant_at_for_test(key, MovementLayer::Bridge),
        (0x10, house)
    );
    assert_eq!(raw.ground_infantry_owner(5, 6), house);

    // With the tree gone, its sub-cell is a soldier's like any other.
    damage_terrain_object_at_cell(
        &mut sim.terrain_objects,
        &mut sim.substrate.raw_cell_occupation,
        &rules,
        &sim.interner,
        (5, 6),
        10,
        rules.warhead("WH").unwrap(),
        None,
    );
    let raw = &mut sim.substrate.raw_cell_occupation;
    assert_eq!(raw.ground_bits(5, 6), 0);
    raw.write_occupant(key, ground, 0x10, house, true);
    raw.write_occupant(key, ground, 0x04, house, true);
    raw.write_occupant(key, ground, 0x04, house, false);
    assert_eq!(raw.ground_infantry_owner(5, 6), house, "a soldier is left");
}

#[test]
fn target_rows_follow_mixed_houses_transfer_removal_and_restore() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
    ))
    .unwrap();
    let sim = rival_arena_with_size(&rules, 7, 128);
    let terrain = sim.map.resolved_terrain.as_ref();
    let mut actors = EntityStore::new();
    actors.insert(GameEntity::test_default(1, "MTNK", "Americans", 65, 64));
    actors.insert(GameEntity::test_default(2, "MTNK", "Russians", 65, 64));
    let own = actors.get(1).unwrap().owner();
    let other = actors.get(2).unwrap().owner();
    assert_ne!(own, other);
    let mut grid = OccupancyGrid::new();
    let add = |g: &mut OccupancyGrid, x, y, id| {
        g.add(
            x,
            y,
            id,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        )
    };
    for x in 1..=32 {
        for y in 1..=16 {
            add(&mut grid, x, y, 1);
        }
    }
    add(&mut grid, 65, 64, 1);
    let visible = |g: &OccupancyGrid, store: &EntityStore| {
        let mut result = Vec::new();
        g.target_edges(store, own, true, |_| false)
            .unwrap()
            .paired::<true>(7, [64, 68], [61, 71], |x, y, single| {
                result.push((x, y, single));
            });
        result
    };
    grid.prepare_target_grid(&actors, terrain);
    assert!(visible(&grid, &actors).is_empty());
    assert!(
        grid.clone()
            .target_edges(&actors, own, true, |_| false)
            .is_none()
    );
    add(&mut grid, 65, 64, 2);
    assert!(grid.target_edges(&actors, own, true, |_| false).is_none());
    grid.prepare_target_grid(&actors, terrain);
    // Mixed cell (both own + other) is visited with single_non_ally == false.
    assert_eq!(visible(&grid, &actors), [(65, 64, false)]);
    grid.remove(65, 64, 1);
    grid.prepare_target_grid(&actors, terrain);
    // Pure enemy cell is visited with single_non_ally == true.
    assert_eq!(visible(&grid, &actors), [(65, 64, true)]);
    grid.finish_target_grid();
    actors.change_owner(2, own);
    grid.prepare_target_grid(&actors, terrain);
    assert!(visible(&grid, &actors).is_empty());
    grid.remove(65, 64, 2);
    grid.prepare_target_grid(&actors, terrain);
    assert!(visible(&grid, &actors).is_empty());
    // Removing an entity from EntityStore invalidates publication immediately.
    actors.remove(2);
    assert!(grid.target_edges(&actors, own, true, |_| false).is_none());
    grid.prepare_target_grid(&actors, terrain);
    assert!(grid.target_edges(&actors, own, true, |_| false).is_some());
    grid.finish_target_grid();
    assert!(grid.target_edges(&actors, own, true, |_| false).is_none());
}

#[test]
fn target_grid_skips_many_houses_and_allies_and_handles_64_house_overflow() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
    ))
    .unwrap();
    let sim = rival_arena_with_size(&rules, 11, 128);
    let terrain = sim.map.resolved_terrain.as_ref();
    let mut actors = EntityStore::new();
    let mut grid = OccupancyGrid::new();
    let mut houses = Vec::new();
    // 65 distinct houses (> 63 bit budget) across the same row strip!
    for i in 0..65u32 {
        let name = format!("House{i:02}");
        let id = u64::from(i + 1);
        let x = (i + 10) as u16;
        actors.insert(GameEntity::test_default(id, "MTNK", &name, x, 64));
        houses.push(actors.get(id).unwrap().owner());
        grid.add(
            x,
            64,
            id,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
    }
    // Populate >= 512 occupied cells so TargetGrid activates.
    for x in 1..=32 {
        for y in 1..=16 {
            grid.add(
                x,
                y,
                1,
                MovementLayer::Ground,
                None,
                CellListInsertion::PrependNonBuilding,
            );
        }
    }
    grid.prepare_target_grid(&actors, terrain);

    // House 30 (well past the old 2-lane limit) skips its own cell (40, 64)
    // AND its ally house 31 at (41, 64), while still seeing all other houses
    // including overflow houses 63 and 64 (single_non_ally == false for overflow).
    let h30 = houses[30];
    let h31 = houses[31];
    let mut seen = Vec::new();
    grid.target_edges(&actors, h30, false, |h| h == h30 || h == h31)
        .unwrap()
        .paired::<true>(7, [64, 65], [10, 74], |x, y, single| {
            seen.push((x, y, single));
        });
    assert!(!seen.iter().any(|&(x, y, _)| (x, y) == (40, 64)));
    assert!(!seen.iter().any(|&(x, y, _)| (x, y) == (41, 64)));
    // Non-allied houses within 0..63 are visited with single == true.
    assert!(seen.contains(&(42, 64, true)));
    // Overflow houses (63, 64) are never skipped and report single == false.
    assert!(seen.contains(&(73, 64, false)));
    assert!(seen.contains(&(74, 64, false)));
    assert_eq!(seen.len(), 63);

    // Overflow house 64 never falsely skips its own or any other cell.
    let h64 = houses[64];
    let mut seen_overflow = Vec::new();
    grid.target_edges(&actors, h64, true, |_| false)
        .unwrap()
        .paired::<true>(7, [64, 65], [10, 74], |x, y, _| {
            seen_overflow.push((x, y));
        });
    assert_eq!(seen_overflow.len(), 65);
}

/// Rules with Fix Original Gameplay Bugs on or off.
fn fix_rules(fix: bool) -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(if fix {
        "[General]\nFixOriginalBugs=yes\n"
    } else {
        "[General]\nFixOriginalBugs=no\n"
    }))
    .unwrap()
}
