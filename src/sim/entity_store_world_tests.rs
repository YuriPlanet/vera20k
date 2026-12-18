//! Entity store behaviour that runs through runtime owners: the hidden
//! occupancy grid's wake set and the high-flying check's shared dummy cell.

use crate::map::entities::EntityCategory;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;

fn make_entity(id: u64) -> GameEntity {
    GameEntity::test_default(id, "HTNK", "Americans", 10, 10)
}

#[test]
fn hiding_building_wakes_only_actors_centred_in_the_changed_cells() {
    use crate::rules::object_type::BuildingHiddenOccupancyProfile;
    use crate::sim::occupancy::HiddenOccupationGrid;

    let mut store = EntityStore::new();
    for (id, x, y) in [(1, 10, 10), (2, 9, 9), (3, 7, 9), (4, 9, 10), (5, 6, 9)] {
        let mut unit = make_entity(id);
        unit.position.put_world_xy([x * 256 + 128, y * 256 + 128]);
        store.insert(unit);
        store.set_steady(id);
    }
    // A building's centre can be in a different cell than its origin.
    let mut structure = GameEntity::test_default_of_category(
        6,
        "BASE",
        "Americans",
        8,
        8,
        EntityCategory::Structure,
    );
    structure
        .position
        .put_world_xy([8 * 256 + 128, 8 * 256 + 128]);
    structure
        .seldom
        .type_facts
        .set_foundation_for_test("3x3".into());
    store.insert(structure);
    store.sleep_until(6, 100, 1);
    store.count_mission_ai_visit(6);
    let visits = store.mission_ai_counter(6);
    store.begin_pass();

    let mut grid = HiddenOccupationGrid::new();
    let mut profile = BuildingHiddenOccupancyProfile {
        occupy_height: 3,
        ..BuildingHiddenOccupancyProfile::default()
    };
    profile.add_occupy[0] = Some((-3, -1));
    profile.remove_occupy[1] = Some((-4, -1));
    let foundation = "1x1".into();
    let affected = grid
        .enter_building((10, 10), &foundation, profile, Some((32, 32)), true)
        .unwrap();
    store.wake_hidden_cells(&affected);
    assert!(!store.is_steady(1));
    assert!(!store.is_steady(2));
    assert!(!store.is_steady(3));
    assert!(store.is_steady(4));
    assert!(!store.is_steady(5));
    assert_eq!(store.sleeps_until(6), None);
    assert_eq!(store.mission_ai_counter(6), visits);
    assert!(!store.written_this_pass(4));

    for id in 1..=5 {
        store.set_steady(id);
    }
    let affected = grid
        .exit_building((10, 10), &foundation, profile, Some((32, 32)), true)
        .unwrap();
    store.wake_hidden_cells(&affected);
    assert!(!store.is_steady(1));
    assert!(!store.is_steady(2));
    assert!(!store.is_steady(3));
    assert!(store.is_steady(4));
    assert!(store.is_steady(5), "the removal offset runs only on entry");
}

#[test]
fn checking_extreme_coordinates_leaves_the_shared_cell_untouched() {
    let terrain = crate::map::resolved_terrain::test_grid(
        8,
        8,
        crate::map::resolved_terrain::test_flat_cell,
    );
    terrain.stamp_dummy_cell_requested_coord(-9, -9);
    let mut offmap = GameEntity::test_default(20, "MTNK", "Americans", 0, 0);
    let mut offmap_hot = crate::sim::entity_store::HotRow::default();
    offmap_hot
        .status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    offmap
        .position
        .put_location(crate::sim::components::DriveCoord {
            x: 65536 * 256 + 128,
            y: 128,
            z: 0,
        });
    let (_, stamped) = terrain.shared_cell_dummy().detached_stamps(|| {
        crate::sim::movement::air_movement::is_high_flying(
            &offmap,
            offmap_hot.status(),
            Some(&terrain),
            None,
        )
    });
    assert!(stamped);
    assert_eq!(terrain.dummy_cell_requested_coord(), (-9, -9));
}
