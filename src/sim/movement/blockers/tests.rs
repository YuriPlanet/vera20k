use super::*;
use crate::sim::intern::test_interner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{CellListInsertion, OccupancyGrid};

#[test]
fn retained_foot_changes_are_visible_without_rebuilding_or_replaying_positions() {
    let grid = PathGrid::new(5, 5);
    let terrain = ResolvedTerrainGrid::from_cells(
        5,
        5,
        (0..5)
            .flat_map(|y| (0..5).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y)))
            .collect(),
    );
    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(5, 5);
    let mut entities = EntityStore::new();
    let unit = GameEntity::test_default(7, "MTNK", "Americans", 2, 2);
    entities.insert(unit);
    entities
        .status_mut_for_test(7)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    let interner = test_interner();
    let mut cache = MovementPassCache::default();
    overlays.adjust_foot_neighbor_source(Some(&terrain), (2, 2), true);
    assert_eq!(
        cache
            .blocker_plane(
                &mut entities,
        None,
                &grid,
                Some(&terrain),
                &Default::default(),
                Some(&overlays),
                &interner,
                crate::rules::ruleset::RuleSet::empty_for_test()
            )
            .count_at(1, 1),
        1,
        "do not double-count live Foot positions"
    );
    entities.get_mut(7).unwrap().position.set_rx_for_test(4);
    assert_eq!(
        cache
            .blocker_plane(
                &mut entities,
        None,
                &grid,
                Some(&terrain),
                &Default::default(),
                Some(&overlays),
                &interner,
                crate::rules::ruleset::RuleSet::empty_for_test()
            )
            .count_at(1, 1),
        1,
        "physical flight preserves history"
    );
    overlays.adjust_foot_neighbor_source(Some(&terrain), (2, 2), false);
    overlays.adjust_foot_neighbor_source(Some(&terrain), (3, 2), true);
    let current = cache.blocker_plane(
        &mut entities,
        None,
        &grid,
        Some(&terrain),
        &Default::default(),
        Some(&overlays),
        &interner,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    assert_eq!(current.count_at(1, 1), 0);
    assert_eq!(current.count_at(4, 1), 1);
    assert_eq!(cache.blocker_plane_world_rebuilds(), 1);
    // Many writes between searches still respect retained byte wrap.
    for _ in 0..260 {
        overlays.adjust_foot_neighbor_source(Some(&terrain), (3, 2), false);
        overlays.adjust_foot_neighbor_source(Some(&terrain), (2, 2), true);
    }
    let expected = rebuild_counts(
        &entities,
        5,
        5,
        Some(&terrain),
        &Default::default(),
        Some(&overlays),
        &interner,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    assert_eq!(
        cache
            .blocker_plane(
                &mut entities,
        None,
                &grid,
                Some(&terrain),
                &Default::default(),
                Some(&overlays),
                &interner,
                crate::rules::ruleset::RuleSet::empty_for_test()
            )
            .snapshot(),
        expected
    );
    assert_eq!(cache.blocker_plane_world_rebuilds(), 1);
}

/// A marked object that starts dying stays on the occupancy grid. Its
/// writer takes it mutably from the store, which is all the plane needs.
#[test]
fn the_kept_blocker_plane_follows_a_marked_object_that_starts_dying() {
    let grid = PathGrid::new(5, 5);
    let mut entities = EntityStore::new();
    let mut occupancy = OccupancyGrid::new();
    let unit = GameEntity::test_default(7, "MTNK", "Americans", 2, 2);
    entities.insert(unit);
    entities
        .status_mut_for_test(7)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    occupancy.add(
        2,
        2,
        7,
        MovementLayer::Ground,
        None,
        CellListInsertion::PrependNonBuilding,
    );
    let interner = test_interner();
    let mut cache = MovementPassCache::default();

    let before = cache
        .blocker_plane(
            &mut entities,
        None,
            &grid,
            None,
            &Default::default(),
            None,
            &interner,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .snapshot();
    assert_eq!(
        before.count_at(1, 1),
        1,
        "the marked unit is a neighbour source"
    );
    // Nothing touched: kept (and cross-checked in debug builds).
    let again = cache
        .blocker_plane(
            &mut entities,
        None,
            &grid,
            None,
            &Default::default(),
            None,
            &interner,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .snapshot();
    assert_eq!(again, before);

    // Death sequence: the object stays on the grid.
    entities
        .status_mut_for_test(7)
        .unwrap()
        .death_mut_for_test()
        .set_dying_for_test(true);
    let after = cache
        .blocker_plane(
            &mut entities,
        None,
            &grid,
            None,
            &Default::default(),
            None,
            &interner,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .snapshot();
    assert_eq!(
        after.count_at(1, 1),
        0,
        "a dying object is not a neighbour source"
    );
    assert_ne!(after, before);
    assert_eq!(
        cache.blocker_plane_world_rebuilds(),
        1,
        "only the first use read the whole world"
    );
}

/// A grid that retains its wall plane, as every production grid does, is
/// read for that plane only: an ore write moves the grid's general epoch
/// and leaves the fixed plane intact. Wall edits are visible directly.
#[test]
fn ore_writes_do_not_rebuild_the_kept_blocker_plane() {
    let grid = PathGrid::new(5, 5);
    let mut entities = EntityStore::new();
    let interner = test_interner();
    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(5, 5);
    let mut cache = MovementPassCache::default();
    let mut plane = |cache: &mut MovementPassCache,
                     overlays: &crate::sim::overlay_grid::OverlayGrid| {
        cache
            .blocker_plane(
                &mut entities,
        None,
                &grid,
                None,
                &Default::default(),
                Some(overlays),
                &interner,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            )
            .snapshot()
    };
    let before = plane(&mut cache, &overlays);
    let epoch = overlays.mutation_epoch();
    overlays.place_overlay(2, 2, 102, 5);
    assert_ne!(
        overlays.mutation_epoch(),
        epoch,
        "the ore write is a mutation"
    );
    assert_eq!(plane(&mut cache, &overlays), before);
    assert_eq!(cache.blocker_plane_world_rebuilds(), 1);

    overlays.seed_neighbor_counts_for_tests(3);
    assert_eq!(plane(&mut cache, &overlays).count_at(2, 2), 3);
    assert_eq!(cache.blocker_plane_world_rebuilds(), 1);
}

/// Random edits through the store, the plane brought current after each
/// batch and compared with a build of the whole world. Counts wrap, so a
/// source taken out must leave exactly what was there before it went in.
#[test]
fn the_kept_blocker_plane_equals_a_whole_world_build_after_random_edits() {
    use crate::rules::ini_parser::IniFile;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]
0=MTNK
[BuildingTypes]
0=GAPOWR
             [MTNK]
Speed=4
[GAPOWR]
Foundation=2x2
",
    ))
    .expect("rules");
    let grid = PathGrid::new(12, 12);
    let mut entities = EntityStore::new();
    let mut cache = MovementPassCache::default();
    for name in ["Americans", "MTNK", "GAPOWR"] {
        crate::sim::intern::test_intern(name);
    }
    let interner = test_interner();
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    for step in 0..800 {
        let id = 1 + next(10);
        let cell = (next(12) as u16, next(12) as u16);
        match next(6) {
            0 => {
                entities.remove(id);
            }
            1 | 2 => {
                let building = next(3) == 0;
                let kind = if building { "GAPOWR" } else { "MTNK" };
                let mut entity = GameEntity::test_default(id, kind, "Americans", cell.0, cell.1);
                if building {
                    entity.set_category_for_test(crate::map::entities::EntityCategory::Structure);
                }
                entities.insert(entity);
                entities
                    .status_mut_for_test(id)
                    .unwrap()
                    .lifecycle_mut_for_test()
                    .set_cell_marked_for_test(true);
            }
            edit => {
                if let Some((entity, status)) = entities.get_mut_with_status_for_test(id) {
                    match edit {
                        3 => {
                            entity.position.set_rx_for_test(cell.0);
                            entity.position.set_ry_for_test(cell.1);
                        }
                        4 => {
                            let dying = status.is_dying();
                            status.death_mut_for_test().set_dying_for_test(!dying);
                        }
                        _ => {
                            let marked = status.cell_marked();
                            status
                                .lifecycle_mut_for_test()
                                .set_cell_marked_for_test(!marked);
                        }
                    }
                }
            }
        }
        // The reference checks every edit, including reads within one frame.
        let kept = cache
                .blocker_plane(
                    &mut entities,
        Some(step / 8),
                    &grid,
                    None,
                    &Default::default(),
                    None,
                    &interner,
                    &rules,
                )
                .snapshot();
            let built = rebuild_counts(
                &entities,
                12,
                12,
                None,
                &Default::default(),
                None,
                &interner,
                &rules,
            );
            assert_eq!(kept, built, "step {step}");
    }
    assert_eq!(cache.blocker_plane_world_rebuilds(), 1);
}
