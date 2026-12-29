//! Production navigation reconstruction must respect Mark-owned cell presence.

use super::{gsi_04_10_clear_terrain, make_test_entity};
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::production::{ProductionCategory, enqueue_by_type};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::lifecycle::unmark_entity_remove;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::finalize_frame_overlays_and_navigation;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_navigation_rebuild::rebuild_zone_grid;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::{Simulation, TickLane};

#[test]
fn native_bridge_record_geometry_changes_rebuild_and_restore_navigation() {
    use crate::map::resolved_terrain::zone_class;
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind, BridgeRuntimeState};
    use crate::sim::movement::locomotor::MovementLayer;
    let (rules, _) = rules_and_overlays();
    let mut sim = Simulation::with_seed(0x56c510);
    let mut terrain = gsi_04_10_clear_terrain(16, 16);
    for y in 0..16 {
        let cell = terrain.cell_mut_for_test(8, y).unwrap();
        cell.zone_type = zone_class::OUTSIDE;
        cell.ground_walk_blocked = true;
        cell.base_ground_walk_blocked = true;
    }
    let reachable = |sim: &Simulation| {
        sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Normal,
            (5, 5),
            MovementLayer::Ground,
            (12, 5),
            MovementLayer::Ground,
        )
    };
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain.clone(),
    );
    sim.map.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
        &terrain,
        true,
        300,
        (8, 8),
    ));
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    assert!(
        !reachable(&sim),
        "the outside-class strip separates two ground regions"
    );
    let path = path_grid_snapshot(&sim.map.path_grid).unwrap();
    let record = BridgeEndpointRecord {
        endpoint_a: (5, 5),
        endpoint_b: (26, 0),
        active: true,
        bridge_kind: BridgeRecordKind::Low,
    };
    // Side17 maps this out-of-rectangle endpoint to (9,1), across the strip.
    sim.map
        .bridge_state
        .as_mut()
        .unwrap()
        .test_set_endpoint_records(vec![record]);
    rebuild_zone_grid(
        sim.playfield_bounds(),
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &path,
    );
    assert!(
        reachable(&sim),
        "a record-only change must join the regions"
    );
    assert!(
        path.diff_cells(&path_grid_snapshot(&sim.map.path_grid).unwrap())
            .unwrap()
            .is_empty()
    );

    let hash_before = sim.state_hash();
    let mut replacement =
        BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 300, (8, 10));
    replacement.test_set_endpoint_records(vec![record]);
    sim.map.bridge_state = Some(replacement);
    assert_ne!(hash_before, sim.state_hash());
    rebuild_zone_grid(
        sim.playfield_bounds(),
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &path,
    );
    // Side19 maps the identical endpoint to (7,1), on the source side.
    assert!(
        !reachable(&sim),
        "geometry-only change must remove the connection"
    );

    let bytes = GameSnapshot::save(&sim, 0, 0, "native-bridge-records.map", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(
        restored
            .map
            .bridge_state
            .as_ref()
            .unwrap()
            .native_zone_source_size(),
        Some((8, 10))
    );
    assert_eq!(
        restored
            .map
            .bridge_state
            .as_ref()
            .unwrap()
            .endpoint_records(),
        &[record]
    );
    install_resolved_terrain_for_new_map(
        &mut restored.terrain_objects,
        &mut restored.houses,
        &mut restored.movement_pass_cache,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        &mut restored.map.real_cell_bridge_flags_0x1180,
        &mut restored.map.dynamic_terrain_cells,
        &mut restored.map.ice_cracks,
        terrain.clone(),
    );
    assert!(rebuild_dynamic_navigation(
        restored.playfield_bounds(),
        &restored.substrate.entities,
        &restored.interner,
        &mut restored.map.zone_grid,
        &mut restored.map.path_grid,
        &mut restored.map.structure_navigation_cells,
        restored.map.resolved_terrain.as_ref(),
        restored.map.bridge_state.as_ref(),
        restored.map.overlay_grid.as_ref(),
        &rules
    ));
    assert!(
        !reachable(&restored),
        "restore must retain the native source geometry"
    );

    let mut replacement =
        BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 300, (8, 8));
    replacement.test_set_endpoint_records(vec![record]);
    restored.map.bridge_state = Some(replacement);
    rebuild_zone_grid(
        restored.playfield_bounds(),
        &mut restored.map.zone_grid,
        &mut restored.map.path_grid,
        restored.map.resolved_terrain.as_ref(),
        restored.map.bridge_state.as_ref(),
        restored.map.overlay_grid.as_ref(),
        &path,
    );
    assert!(reachable(&restored));
    let mut inactive = record;
    inactive.active = false;
    restored
        .map
        .bridge_state
        .as_mut()
        .unwrap()
        .test_set_endpoint_records(vec![inactive]);
    rebuild_zone_grid(
        restored.playfield_bounds(),
        &mut restored.map.zone_grid,
        &mut restored.map.path_grid,
        restored.map.resolved_terrain.as_ref(),
        restored.map.bridge_state.as_ref(),
        restored.map.overlay_grid.as_ref(),
        &path,
    );
    assert!(
        !reachable(&restored),
        "activity-only change must remove the connection"
    );
}

fn rules_and_overlays() -> (RuleSet, OverlayTypeRegistry) {
    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=YARD\n1=HELD\n2=UPGRADE\n\
         [YARD]\nStrength=500\nBib=yes\nFactory=BuildingType\nOwner=Americans\nUpgrades=1\n\
         [HELD]\nStrength=300\nCost=100\nTechLevel=1\nOwner=Americans\n\
         [UPGRADE]\nStrength=100\nPowersUpBuilding=YARD\n\
         [OverlayTypes]\n0=ROAD\n[ROAD]\nLand=Road\n\
         [Road]\nFoot=37%\nTrack=100%\n",
    );
    (
        RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str(
                "[YARD]\nFoundation=2x2\n[HELD]\nFoundation=3x3\n[UPGRADE]\nFoundation=4x4\n",
            ),
        )
        .unwrap(),
        OverlayTypeRegistry::from_ini(&ini, None),
    )
}

#[test]
fn recalc_keeps_marked_structure_over_partial_terrain_occupation_and_bridge_deck() {
    use crate::sim::movement::locomotor::MovementLayer;
    let (rules, _) = rules_and_overlays();
    let mut sim = Simulation::with_seed(47);
    let mut terrain = gsi_04_10_clear_terrain(16, 16);
    let tree_cell = terrain.cell_mut_for_test(6, 6).unwrap();
    tree_cell.terrain_object_occupation = Some(1);
    tree_cell.terrain_object_blocks = true;
    let ground = crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain);
    assert!(
        ground.is_walkable_for_infantry(6, 6),
        "partial tree leaves infantry room"
    );
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain,
    );
    let mut structure =
        crate::sim::game_entity::GameEntity::test_default(47, "YARD", "Americans", 6, 6);
    structure.set_category_for_test(EntityCategory::Structure);
    structure.set_type_ref_for_test(sim.interner.intern("YARD"));
    sim.substrate.entities.insert(structure);
    let status = sim.substrate.entities.status_mut_for_test(47).unwrap();
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    status.death_mut_for_test().set_dying_for_test(true); // Dying still owns its marked footprint.
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    assert!(!sim.path_grid().unwrap().is_walkable_for_infantry(6, 6));
    assert!(
        sim.path_grid().unwrap().is_walkable(7, 6),
        "bib remains open"
    );
    let before = path_grid_snapshot(&sim.map.path_grid).unwrap();
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    let cell = terrain.cell_mut_for_test(6, 6).unwrap();
    cell.level = 4;
    cell.slope_type = 1;
    cell.bridge_deck_level = 8;
    cell.has_bridge_deck = true;
    cell.bridge_walkable = true;
    cell.bridge_transition = true;
    cell.bridge_facts.raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    crate::sim::world::navigation::NavigationCaches {
        zones: &mut sim.map.zone_grid,
        path: &mut sim.map.path_grid,
        overlays: sim.map.overlay_grid.as_ref(),
        playfield_bounds: sim.playfield_bounds,
    }
    .publish_recalculated_cell(
        terrain,
        &sim.substrate.entities,
        &sim.interner,
        &rules,
        (6, 6),
    )
    .unwrap();
    let after = sim.path_grid().unwrap();
    assert!(!after.is_walkable(6, 6));
    assert!(!after.is_walkable_for_infantry(6, 6));
    assert!(after.is_walkable_on_layer(6, 6, MovementLayer::Bridge));
    assert_eq!(after.cell(6, 6).unwrap().ground_level, 4);
    assert_eq!(after.cell(6, 6).unwrap().slope_type, 1);
    assert_eq!(after.cell(6, 6).unwrap().bridge_deck_level, 8);
    assert_eq!(after.cell(7, 6), before.cell(7, 6));
    assert_eq!(before.cell(6, 6).unwrap().ground_level, 0);
}

fn assert_only_marked_foundation(sim: &Simulation) {
    let path = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for ry in 0..3 {
        for rx in 0..3 {
            assert!(
                path.is_walkable(rx, ry),
                "held factory coordinate has no footprint"
            );
        }
    }
    assert!(!path.is_walkable(6, 6), "marked parent remains a blocker");
    assert!(!path.is_walkable(6, 7));
    assert!(
        path.is_walkable(7, 6),
        "the parent's HasBib relaxation is preserved"
    );
    assert!(path.is_walkable(7, 7));
    for (rx, ry) in [(8, 6), (9, 6), (6, 8), (6, 9), (9, 9)] {
        assert!(
            path.is_walkable(rx, ry),
            "unmarked upgrade adds no foundation at {rx},{ry}"
        );
    }
}

fn assert_retained_roles(sim: &Simulation, parent_id: u64, upgrade_id: u64, held_id: u64) {
    assert!(
        sim.substrate
            .entities
            .status(parent_id)
            .unwrap()
            .cell_marked()
    );
    let parent = sim.substrate.entities.get(parent_id).unwrap();
    assert_eq!(parent.building_upgrades().count(), 1);
    assert_eq!(
        parent.building_upgrades().types()[0],
        sim.interner.get("UPGRADE")
    );
    // UnInit consumes the temporary immediately; the frame's deferred drain
    // then removes its physical entry. Neither phase owns a footprint.
    if let Some((upgrade, upgrade_status)) = sim.substrate.entities.get_with_status(upgrade_id) {
        assert!(!upgrade_status.is_object_alive());
        assert!(upgrade_status.in_limbo() && !upgrade_status.cell_marked());
        assert!(!sim.in_logic_vector(upgrade.stable_id()));
    }
    let (held, held_status) = sim.substrate.entities.get_with_status(held_id).unwrap();
    assert!(held_status.in_limbo() && !held_status.cell_marked());
    assert_eq!(
        sim.production
            .factories()
            .view(held.owner(), ProductionCategory::Building)
            .unwrap()
            .object
            .as_ref()
            .unwrap()
            .entity_id,
        Some(held_id)
    );
}

#[test]
fn held_factory_and_consumed_upgrade_stay_off_navigation_through_frame_and_restore() {
    let (rules, overlays) = rules_and_overlays();
    let mut sim = Simulation::with_seed(0x4D41_524B);
    sim.session.set_map_width_for_test(16);
    sim.session.set_map_height_for_test(16);
    sim.session.game_options_mut_for_test().crates = false;
    sim.ore_growth_config.set_grows_for_test(false);
    sim.ore_growth_config.set_spreads_for_test(false);
    let terrain = gsi_04_10_clear_terrain(16, 16);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain.clone(),
    );
    let overlay_grid = OverlayGrid::from_overlay_entries(&[], 16, 16);
    sim.map.overlay_grid = Some(overlay_grid);
    intern_rule_type_ids(&mut sim.interner, &rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    let mut yard = make_test_entity("YARD", EntityCategory::Structure);
    yard.cell_x = 6;
    yard.cell_y = 6;
    yard.structure_columns.upgrade_count = 1;
    yard.structure_columns.upgrade_tokens = [Some("UPGRADE".to_owned()), None, None];
    assert_eq!(sim.spawn_from_map(&[yard], Some(&rules)), 2);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let parent_id = sim
        .substrate
        .entities
        .values()
        .find(|entity| sim.interner.resolve(entity.type_ref()) == "YARD")
        .unwrap()
        .stable_id();
    let (upgrade, upgrade_status) = sim
        .substrate
        .entities
        .values_with_status()
        .find(|(entity, _)| sim.interner.resolve(entity.type_ref()) == "UPGRADE")
        .unwrap();
    assert!(!upgrade_status.is_object_alive());
    assert!(upgrade_status.in_limbo() && !upgrade_status.cell_marked());
    let upgrade_id = upgrade.stable_id();
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "HELD",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let held_id = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Building)
        .unwrap()
        .object
        .as_ref()
        .unwrap()
        .entity_id
        .unwrap();
    let (held, held_status) = sim.substrate.entities.get_with_status(held_id).unwrap();
    assert!(held_status.in_limbo() && !held_status.cell_marked());
    assert_eq!((held.position.rx(), held.position.ry()), (0, 0));

    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    assert_only_marked_foundation(&sim);
    assert_retained_roles(&sim, parent_id, upgrade_id, held_id);
    // A real dirty-overlay frame publishes its Recalc cell through the
    // navigation owner, independent of the held building's location.
    sim.map
        .overlay_grid
        .as_mut()
        .unwrap()
        .place_overlay(12, 12, 0, 0);
    let output = sim
        .advance_app_frame(
            &[],
            &rules,
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    assert_eq!(output.overlay_updates.len(), 1);
    assert_eq!(
        (output.overlay_updates[0].rx, output.overlay_updates[0].ry),
        (12, 12)
    );
    assert_only_marked_foundation(&sim);
    assert_retained_roles(&sim, parent_id, upgrade_id, held_id);

    assert!(
        sim.substrate.entities.get(upgrade_id).is_none(),
        "the committed frame drains the consumed upgrade"
    );

    let bytes = GameSnapshot::save(&sim, 0, 0, "marked-navigation.map", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    rebuild_caches_after_load(
        &mut restored.interner,
        &restored.terrain_objects,
        &mut restored.map.resolved_terrain,
        &restored.map.shared_cell_dummy,
        &mut restored.bridge_explosions,
        &mut restored.metallic_debris,
        &mut restored.terrain_speed_config,
        terrain,
        Default::default(),
        &rules,
    );
    restored
        .restore_map_authority_after_snapshot_load(&rules, &overlays, None)
        .unwrap();
    assert!(restored.substrate.entities.status(held_id).unwrap().in_limbo());
    assert_only_marked_foundation(&restored);
    assert_retained_roles(&restored, parent_id, upgrade_id, held_id);

    // Death is distinct from cell unlinking. Static navigation keeps a marked
    // footprint until the real lifecycle owner removes it.
    restored
        .substrate
        .entities
        .status_mut_for_test(parent_id)
        .unwrap()
        .death_mut_for_test()
        .set_dying_for_test(true);
    assert!(rebuild_dynamic_navigation(
        restored.playfield_bounds(),
        &restored.substrate.entities,
        &restored.interner,
        &mut restored.map.zone_grid,
        &mut restored.map.path_grid,
        &mut restored.map.structure_navigation_cells,
        restored.map.resolved_terrain.as_ref(),
        restored.map.bridge_state.as_ref(),
        restored.map.overlay_grid.as_ref(),
        &rules
    ));
    assert_only_marked_foundation(&restored);
    restored.uninit_with_rules(parent_id, &rules);
    assert!(
        !restored
            .substrate
            .entities
            .status(parent_id)
            .unwrap()
            .cell_marked()
    );
    assert!(rebuild_dynamic_navigation(
        restored.playfield_bounds(),
        &restored.substrate.entities,
        &restored.interner,
        &mut restored.map.zone_grid,
        &mut restored.map.path_grid,
        &mut restored.map.structure_navigation_cells,
        restored.map.resolved_terrain.as_ref(),
        restored.map.bridge_state.as_ref(),
        restored.map.overlay_grid.as_ref(),
        &rules
    ));
    assert!(
        path_grid_snapshot(&restored.map.path_grid)
            .unwrap()
            .is_walkable(6, 6)
    );
}

fn normal_zone_storage(sim: &Simulation) -> *const crate::sim::pathfinding::zone_map::ZoneId {
    use crate::rules::locomotor_type::MovementZone;
    sim.map
        .zone_grid
        .as_ref()
        .unwrap()
        .map_for(MovementZone::Normal)
        .unwrap()
        .zone_ids_slice()
        .as_ptr()
}

#[test]
fn structure_changes_publish_footprint_cells_without_rebuilding_zones() {
    let (rules, overlays) = rules_and_overlays();
    let mut sim = Simulation::with_seed(0x442048);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        gsi_04_10_clear_terrain(16, 16),
    );
    sim.map.overlay_grid = Some(OverlayGrid::new(16, 16));
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    let open = path_grid_snapshot(&sim.map.path_grid).unwrap();
    let zones_before = normal_zone_storage(&sim);

    let mut structure =
        crate::sim::game_entity::GameEntity::test_default(9, "YARD", "Americans", 6, 6);
    structure.set_category_for_test(EntityCategory::Structure);
    structure.set_type_ref_for_test(sim.interner.intern("YARD"));
    sim.substrate.entities.insert(structure);
    sim.substrate
        .entities
        .status_mut_for_test(9)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    assert!(
        finalize_frame_overlays_and_navigation(
            sim.playfield_bounds(),
            &sim.substrate.entities,
            &sim.interner,
            &mut sim.frame_overlay_removals,
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &mut sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,
            sim.map.bridge_state.as_ref(),
            &mut sim.map.overlay_grid,
            &rules,
            Some(&overlays),
            false,
            false,
            true
        )
        .is_empty()
    );
    let placed = path_grid_snapshot(&sim.map.path_grid).unwrap();
    assert_only_marked_foundation(&sim);
    assert_eq!(
        normal_zone_storage(&sim),
        zones_before,
        "structures do not change the terrain-class zone map"
    );
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    assert_eq!(
        *path_grid_snapshot(&sim.map.path_grid).unwrap(),
        *placed,
        "the footprint publication equals a full rebuild"
    );

    sim.substrate
        .entities
        .status_mut_for_test(9)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(false);
    let zones_before = normal_zone_storage(&sim);
    finalize_frame_overlays_and_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.frame_overlay_removals,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        &rules,
        Some(&overlays),
        false,
        false,
        true,
    );
    assert_eq!(*path_grid_snapshot(&sim.map.path_grid).unwrap(), *open);
    assert_eq!(normal_zone_storage(&sim), zones_before);
}

#[test]
fn building_mark_skips_missing_cells_and_blocks_real_foundation_aliases() {
    let (rules, _) = rules_and_overlays();
    let mut terrain = gsi_04_10_clear_terrain(512, 4);
    // The first foundation row visits (511,1), the missing (0,2), then (1,2).
    let real_cells = [(511, 1), (1, 2), (511, 2)];
    terrain.test_set_native_allocated_cells(&real_cells);
    let mut sim = Simulation::with_seed(0x47d2b0);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        terrain,
    );
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    let zones_before = normal_zone_storage(&sim);

    let mut building = crate::sim::game_entity::GameEntity::test_default_of_category(
        9,
        "HELD",
        "Americans",
        511,
        1,
        EntityCategory::Structure,
    );
    building.set_type_ref_for_test(sim.interner.intern("HELD"));
    building
        .seldom
        .type_facts
        .set_foundation_for_test(rules.object("HELD").unwrap().foundation.clone().into());
    sim.substrate.entities.insert(building);
    assert!(sim.mark_entity_put(9, super::UninitContext::new(&rules)));

    for (x, y) in real_cells {
        assert!(!sim.path_grid().unwrap().is_walkable(x, y), "{x},{y}");
    }
    assert_eq!(
        *sim.map.structure_navigation_cells.cells(),
        std::collections::BTreeSet::from(real_cells)
    );
    assert_eq!(normal_zone_storage(&sim), zones_before);
}

#[test]
fn structure_mark_publishes_presence_and_preserves_other_marked_blockers() {
    let (rules, _overlays) = rules_and_overlays();
    let mut context = super::UninitContext::new(&rules);
    let mut sim = Simulation::with_seed(0x43f180);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        gsi_04_10_clear_terrain(16, 16),
    );
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules
    ));
    let empty = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for id in [9, 10] {
        let mut structure = crate::sim::game_entity::GameEntity::test_default_of_category(
            id,
            "YARD",
            "Americans",
            6,
            6,
            EntityCategory::Structure,
        );
        structure.set_type_ref_for_test(sim.interner.intern("YARD"));
        structure
            .seldom
            .type_facts
            .set_foundation_for_test(rules.object("YARD").unwrap().foundation.clone().into());
        sim.substrate.entities.insert(structure);
        assert!(sim.mark_entity_put(id, context.reborrow()));
        assert_only_marked_foundation(&sim);
    }
    let placed = path_grid_snapshot(&sim.map.path_grid).unwrap();
    sim.substrate
        .entities
        .status_mut_for_test(10)
        .unwrap()
        .death_mut_for_test()
        .set_dying_for_test(true);
    assert!(unmark_entity_remove(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        9,
        context.reborrow()
    ));
    assert_only_marked_foundation(&sim);
    assert!(unmark_entity_remove(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        10,
        context.reborrow()
    ));
    assert_eq!(*path_grid_snapshot(&sim.map.path_grid).unwrap(), *empty);
    assert!(
        !placed.is_walkable(6, 6),
        "previous borrowed view stays immutable"
    );
    assert!(!unmark_entity_remove(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        10,
        context
    ));
    assert_eq!(*path_grid_snapshot(&sim.map.path_grid).unwrap(), *empty);
    assert_eq!(
        *sim.map.structure_navigation_cells.cells(),
        super::navigation::structure_movement_cells(
            &sim.substrate.entities,
            &sim.interner,
            &rules,
            sim.map.resolved_terrain.as_ref().unwrap()
        )
        .collect::<std::collections::BTreeSet<_>>(),
        "the published structure-cell cache follows the same Mark authority"
    );
}

/// Callback-free native Recalc receipts can project the path side by side;
/// zone history, structural bridge count/bitmap, partial terrain masks and
/// the caller's old Arc must match the ordered scalar publication.
#[test]
fn spatial_regional_recalc_batch_matches_ordered_path_and_zone_history() {
    use crate::sim::world::navigation::NavigationCaches;
    use crate::sim::pathfinding::PathGrid;
    use std::collections::BTreeSet;
    use std::sync::Arc;
    let (rules, _) = rules_and_overlays();
    let mut sim = Simulation::with_seed(47);
    let clear = gsi_04_10_clear_terrain(32, 32);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        clear,
    );
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &rules,
    ));
    let old = sim.map.path_grid.as_ref().unwrap().clone();
    let mut terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
    let mut coords = Vec::new();
    let mut blocked = BTreeSet::new();
    for y in 5..=8 {
        for x in 5..=18 {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            cell.level = 3;
            cell.slope_type = 1;
            if x % 2 == 0 { cell.zone_type=crate::map::resolved_terrain::zone_class::CRUSHABLE; }
            if x % 3 == 0 {
                cell.has_bridge_deck = true;
                cell.bridge_walkable = true;
                cell.bridge_deck_level = 7;
                cell.bridge_facts.raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            }
            if x % 4 == 0 {
                cell.terrain_object_occupation = Some(1);
                cell.terrain_object_blocks = true;
            }
            if x % 5 == 0 { blocked.insert((x, y)); }
            coords.push((x, y));
        }
    }
    // Repeated receipts must be no-ops after their first publication.
    coords.push(coords[0]);
    let original_zones = sim.map.zone_grid.clone();
    let mut scalar_zones = original_zones.clone();
    let mut scalar_path = Some(old.clone());
    {
        let mut caches = NavigationCaches { zones: &mut scalar_zones, path: &mut scalar_path,
            overlays: None, playfield_bounds: sim.playfield_bounds() };
        for &coord in &coords {
            caches.publish_recalculated_cell_with_presence(&terrain, coord, blocked.contains(&coord)).unwrap();
        }
    }
    let zone_hash = |zones: &Option<crate::sim::pathfinding::zone_map::ZoneGrid>| {
        use std::hash::Hasher;
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        zones.as_ref().unwrap().fold_navigation_history(&mut hash);
        hash.finish()
    };
    assert_ne!(&**scalar_path.as_ref().unwrap(), &*old);
    for parallel in [false, true] {
        let mut zones = original_zones.clone();
        let mut path = Some(old.clone());
        let report = NavigationCaches { zones: &mut zones, path: &mut path,
            overlays: None, playfield_bounds: sim.playfield_bounds() }
            .publish_regional_recalc_batch(&terrain, &coords, &blocked, (8, parallel)).unwrap();
        assert_eq!(report.candidates, coords.len());
        assert!(report.regions >= 2);
        if !parallel { assert_eq!(report.threads, 1); }
        assert_eq!(path, scalar_path);
        assert_eq!(zone_hash(&zones), zone_hash(&scalar_zones));
        let first = path.as_ref().unwrap().clone();
        let mut caches = NavigationCaches { zones: &mut zones, path: &mut path,
            overlays: None, playfield_bounds: sim.playfield_bounds() };
        assert!(caches.publish_regional_recalc_batch(&terrain, &coords, &blocked, (8, parallel)).is_some());
        assert!(Arc::ptr_eq(caches.path.as_ref().unwrap(), &first));
        // Missing receiver rejects the whole batch without touching caches.
        let mut invalid = coords.clone();
        invalid.push((u16::MAX, 0));
        assert!(caches.publish_regional_recalc_batch(&terrain, &invalid, &blocked, (8, parallel)).is_none());
        assert!(Arc::ptr_eq(caches.path.as_ref().unwrap(), &first));
        assert_eq!(zone_hash(&zones), zone_hash(&scalar_zones));
    }
    // The physical storage path is distinct from detached projection + scalar commit.
    for parallel in [false, true] {
        let mut zones = original_zones.clone();
        let mut path = Some(old.clone());
        assert!(Arc::make_mut(path.as_mut().unwrap()).enable_regional_storage(8));
        assert!(zones.as_mut().unwrap().enable_regional_storage(8));
        let snapshot = path.as_ref().unwrap().clone();
        let zone_snapshot = zones.clone();
        let mut schedule = crate::sim::entity_store::RegionalCohortSchedule::default();
        schedule.observe(0, [((0,0),(1,0)), ((1,0),(2,0))]);
        let mut caches = NavigationCaches { zones: &mut zones, path: &mut path,
            overlays: None, playfield_bounds: sim.playfield_bounds() };
        let report = caches.publish_regional_recalc_with_cohorts(
            &terrain, &coords, &blocked, (8, parallel), &schedule).unwrap();
        let rows = report.path.expect("actual regional path");
        let retained = report.zone.expect("actual regional zone attributes");
        assert!(rows.cells.writes > 0 && rows.cells.regions >= 2);
        assert!(rows.cells.coalesced_jobs > 0);
        assert!(rows.terrain_bits.writes > 0 && rows.walk_without.writes > 0);
        assert!(retained.classes.writes > 0);
        assert!(retained.levels.writes > 0 && retained.levels.regions >= 2);
        assert!(retained.levels.coalesced_jobs > 0);
        if !parallel { assert_eq!(rows.cells.threads, 1); }
        assert_eq!(&*caches.path, &scalar_path);
        assert_eq!(zone_hash(&*caches.zones), zone_hash(&scalar_zones));
        assert_eq!(caches.zones.as_ref().unwrap().map_revision(),
            scalar_zones.as_ref().unwrap().map_revision());
        assert_eq!(crate::util::save_codec::serialize(&*caches.zones).unwrap(),
            crate::util::save_codec::serialize(&scalar_zones).unwrap());
        assert_eq!(&*snapshot, &*old);
        assert_eq!(zone_hash(&zone_snapshot), zone_hash(&original_zones));
        // Low-level recipients reject conflicting answers even when both
        // point at the same real coordinate and a prior valid row precedes them.
        let coord=coords[0];
        let other=coords[1];
        let prior_terrain=sim.map.resolved_terrain.as_ref().unwrap();
        let valid=PathGrid::project_resolved_cell(terrain.cell(other.0,other.1).unwrap(),
            None::<&OverlayGrid>,blocked.contains(&other));
        let first_projection=PathGrid::project_resolved_cell(terrain.cell(coord.0,coord.1).unwrap(),
            None::<&OverlayGrid>,blocked.contains(&coord));
        let conflict=PathGrid::project_resolved_cell(prior_terrain.cell(coord.0,coord.1).unwrap(),None::<&OverlayGrid>,false);
        let mut refused_path=(**caches.path.as_ref().unwrap()).clone();
        assert!(refused_path.publish_regional_projections(&[valid,first_projection,conflict],
            parallel,&schedule).is_none());
        assert_eq!(&refused_path,&**caches.path.as_ref().unwrap());
        use crate::sim::pathfinding::zone_map::ZoneGrid;
        let valid=ZoneGrid::project_base_attributes(&terrain,other).unwrap();
        let first_attr=ZoneGrid::project_base_attributes(&terrain,coord).unwrap();
        let conflict=ZoneGrid::project_base_attributes(prior_terrain,coord).unwrap();
        let mut refused_zone=caches.zones.as_ref().unwrap().clone();
        let prior_revision=refused_zone.map_revision();
        assert!(refused_zone.publish_regional_attributes(&[valid,first_attr,conflict],
            parallel,&schedule).is_none());
        assert_eq!(refused_zone.map_revision(),prior_revision);
        // Even identical duplicate coordinates are refused before any write.
        assert!(!refused_zone.regional_attributes_valid(&[first_attr,first_attr]));
        assert!(refused_zone.publish_regional_attributes(&[first_attr,first_attr],
            parallel,&schedule).is_none());
        assert_eq!(refused_zone.map_revision(),prior_revision);
        assert_eq!(zone_hash(&Some(refused_zone)),zone_hash(&scalar_zones));
        let first = caches.path.as_ref().unwrap().clone();
        let repeated = caches.publish_regional_recalc_with_cohorts(
            &terrain, &coords, &blocked, (8, parallel), &schedule).unwrap();
        assert_eq!(repeated.path.unwrap().cells.writes, 0);
        assert_eq!(repeated.zone.unwrap().changed_cells, 0);
        assert!(Arc::ptr_eq(caches.path.as_ref().unwrap(), &first));
        let mut invalid = coords.clone();
        invalid.push((u16::MAX, 0));
        assert!(caches.publish_regional_recalc_with_cohorts(
            &terrain, &invalid, &blocked, (8, parallel), &schedule).is_none());
        assert!(Arc::ptr_eq(caches.path.as_ref().unwrap(), &first));
        assert_eq!(zone_hash(&*caches.zones), zone_hash(&scalar_zones));
    }
    assert_eq!(old.cell(6, 5).unwrap().ground_level, 0);
    assert!(scalar_path.as_ref().unwrap().cell(6, 5).unwrap().bridge_structural);
    // Check the non-regional map-construction projection against the same
    // changed scalar cells, including the structure-presence override.
    let mut rebuilt = PathGrid::from_resolved_terrain(&terrain);
    for &(x, y) in &blocked { rebuilt.block_structure_cell(x, y); }
    for &(x, y) in &coords {
        assert_eq!(scalar_path.as_ref().unwrap().cell(x, y), rebuilt.cell(x, y));
    }

    // Also run the actual world's Recalc publication entry (which obtains
    // marked structure presence itself and normalizes real Cell receivers).
    let mut worlds = [sim.clone(), sim.clone(), sim];
    for (index, world) in worlds.iter_mut().enumerate() {
        if index > 0 {
            assert!(world.substrate.entities.enable_regional_storage(8, index == 2));
            assert!(Arc::make_mut(world.map.path_grid.as_mut().unwrap()).enable_regional_storage(8));
            assert!(world.map.zone_grid.as_mut().unwrap().enable_regional_storage(8));
        }
        world.map.resolved_terrain = Some(terrain.clone());
        world.publish_recalculated_cells(&rules, &coords);
    }
    let expected = worlds[0].map.path_grid.as_ref().unwrap();
    assert_eq!(expected.cell(6, 5).unwrap().ground_level, 3);
    for peer in &worlds[1..] {
        assert_eq!(peer.map.path_grid.as_ref().unwrap(), expected);
        assert_eq!(zone_hash(&peer.map.zone_grid), zone_hash(&worlds[0].map.zone_grid));
        assert!(peer.regional_navigation_summary().iter().all(Option::is_some));
        assert!(peer.map.zone_grid.as_ref().unwrap().saved_hierarchy().iter()
            .all(|graph| graph.regional_zone_rows() == Some((16, 1024))));
    }
    // A rebuild does not silently return a regional world to dense storage.
    for world in &mut worlds { assert!(world.rebuild_dynamic_navigation(&rules)); }
    for peer in &worlds[1..] {
        assert_eq!(peer.map.path_grid, worlds[0].map.path_grid);
        assert_eq!(zone_hash(&peer.map.zone_grid), zone_hash(&worlds[0].map.zone_grid));
        assert!(peer.regional_navigation_summary().iter().all(Option::is_some));
        assert!(peer.map.zone_grid.as_ref().unwrap().saved_hierarchy().iter()
            .all(|graph| graph.regional_zone_rows() == Some((16, 1024))));
    }
}

#[test]
fn spatial_scope_bridge_endpoint_records_are_observed_not_execution_grants() {
    use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind, BridgeRuntimeState};
    let mut sim = Simulation::new();
    let terrain = gsi_04_10_clear_terrain(32, 32);
    let mut bridges = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 300);
    let a = (5, 5);
    let b = (14, 5);
    let c = (22, 5);
    let record = |endpoint_a, endpoint_b, active| BridgeEndpointRecord {
        endpoint_a, endpoint_b, active, bridge_kind: BridgeRecordKind::High,
    };
    let records = vec![record(a, b, true), record(b, c, false)];
    bridges.test_set_endpoint_records(records.clone());
    sim.map.resolved_terrain = Some(terrain);
    sim.map.bridge_state = Some(bridges);
    let before = sim.regional_dependency_snapshot(8);
    assert_eq!((before.bridge_active_records, before.bridge_inactive_records, before.bridge_endpoint_links), (1, 1, 2));
    assert!(before.observed_cohorts().iter().any(|group| group == &vec![(0, 0), (1, 0), (2, 0)]));
    // Remove a retained record (not simply mark it inactive: repair may use
    // inactive records). The observed graph separates; frame admission does not.
    sim.map.bridge_state.as_mut().unwrap().test_set_endpoint_records(vec![records[0]]);
    let after = sim.regional_dependency_snapshot(8);
    assert_eq!(after.bridge_endpoint_links, 1);
    assert!(!after.edges.contains(&((1, 0), (2, 0))));
    assert!(!before.full_frame_eligibility().independent_frame_eligible);
    assert!(!after.full_frame_eligibility().independent_frame_eligible);
}


#[test]
fn spatial_rect_overlay_frame_tail_matches_ordered_replay() {
    use super::sim_navigation_rebuild::try_regional_overlay_replay;
    use crate::sim::overlay_grid::recalc_overlay_passability;
    let (_, registry) = rules_and_overlays();
    let terrain = gsi_04_10_clear_terrain(24, 24);
    let coords = [(1,1),(2,2),(9,1),(10,2),(17,1),(18,2),(1,9),(9,9)];
    let mut overlay = OverlayGrid::new(24,24);
    for &(x,y) in &coords { overlay.place_overlay(x,y,0,1); }
    let mut expected_terrain = terrain.clone();
    let mut expected_overlay = overlay.clone();
    let expected: Vec<_> = coords.iter().map(|&(x,y)|
        recalc_overlay_passability(&mut expected_overlay, &mut expected_terrain, &registry, x,y)
    ).collect();
    assert!(expected.iter().any(|&changed| changed), "fixture must change real terrain");
    for parallel in [false,true] {
        let mut world = Simulation::new();
        assert!(world.substrate.entities.enable_regional_storage(8, parallel));
        world.substrate.entities.observe_regional_cohorts(0,[((0,0),(1,0))]);
        let mut actual = terrain.clone();
        let mut grid = overlay.clone();
        assert!(actual.enable_regional_storage(8));
        assert!(grid.enable_regional_storage(8));
        let before = actual.cells_writes();
        let mut duplicate = coords.to_vec();
        duplicate.push(coords[0]);
        assert!(try_regional_overlay_replay(&world.substrate.entities,&grid,&mut actual,&registry,&duplicate).is_none());
        let mut invalid = coords.to_vec();
        invalid.push((u16::MAX,0));
        assert!(try_regional_overlay_replay(&world.substrate.entities,&grid,&mut actual,&registry,&invalid).is_none());
        assert_eq!(actual.cells_writes(), before);
        assert_eq!(actual.cells(), terrain.cells());

        let got = try_regional_overlay_replay(&world.substrate.entities,&grid,&mut actual,&registry,&coords)
            .expect("native physical tile path must be selected");
        assert_eq!(got, expected);
        assert!(actual.cells_writes() > before);
        assert_eq!(actual.cells(), expected_terrain.cells());
        assert_eq!(grid.cells(), expected_overlay.cells());
        assert_eq!(actual.mutation_epoch(), expected_terrain.mutation_epoch());
        for &(x,y) in &coords { assert_eq!(actual.hot_cell_at(x,y), expected_terrain.hot_cell_at(x,y)); }
        let after = actual.cells_writes();
        assert_eq!(try_regional_overlay_replay(&world.substrate.entities,&grid,&mut actual,&registry,&coords).unwrap(), vec![false; coords.len()]);
        assert_eq!(actual.cells_writes(), after);
    }
}
