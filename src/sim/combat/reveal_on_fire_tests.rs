use super::*;
use crate::rules::rule_policy::RulePolicy;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::scenario_session::ScenarioGameMode;

/// A computer Soviet tank at (10, 10) shooting a human American tank at
/// (12, 10), in a multiplayer game.
fn world() -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    sim.fog.set_width_for_test(32);
    sim.fog.set_height_for_test(32);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, human) in [("Americans", true), ("Soviet", false)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, None, human, 0, 10));
    }
    for (id, owner, rx) in [(1, "Soviet", 10), (2, "Americans", 12)] {
        let mut entity = GameEntity::test_default(id, "MTNK", owner, rx, 10);
        entity.set_owner_for_test(sim.interner.intern(owner));
        entity.set_type_ref_for_test(sim.interner.intern("MTNK"));
        sim.substrate.entities.insert(entity);
    }
    (sim, rules)
}

fn revealed(
    interner: &crate::sim::intern::StringInterner,
    fog: &FogState,
    house: &str,
    rx: u16,
    ry: u16,
) -> bool {
    fog.is_cell_revealed(interner.get(house).unwrap(), rx, ry)
}

#[test]
fn a_shot_from_shroud_reveals_the_firer_to_its_human_victim() {
    let (mut sim, rules) = world();
    reveal_on_fire(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
        1,
        TargetKind::Entity(2),
        true,
        FireDisclosurePath::Shot,
    );
    assert!(revealed(&sim.interner, &sim.fog, "Americans", 10, 10));
    assert!(
        revealed(&sim.interner, &sim.fog, "Americans", 10, 13),
        "radius 3"
    );
    assert!(!revealed(&sim.interner, &sim.fog, "Americans", 10, 14));
    assert!(
        !revealed(&sim.interner, &sim.fog, "Soviet", 10, 10),
        "the firer's map is untouched"
    );
}

#[test]
fn no_reveal_for_a_computer_victim_or_cell_target() {
    let (mut sim, rules) = world();
    reveal_on_fire(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
        2,
        TargetKind::Entity(1),
        true,
        FireDisclosurePath::Shot,
    );
    assert!(
        !revealed(&sim.interner, &sim.fog, "Soviet", 12, 10),
        "a computer victim"
    );

    let (mut sim, rules) = world();
    reveal_on_fire(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
        1,
        TargetKind::Cell(12, 10),
        true,
        FireDisclosurePath::Shot,
    );
    assert!(
        !revealed(&sim.interner, &sim.fog, "Americans", 10, 10),
        "a cell target"
    );
}

#[test]
fn a_mapped_but_undiscovered_firer_reveals_its_surroundings_under_local_discovery_policy() {
    let local_discovery = RulePolicy::stock_multiplayer().with_uses_campaign_discovery(true);
    for (mode, policy, reveals) in [
        (
            ScenarioGameMode::Campaign,
            RulePolicy::stock_campaign(),
            true,
        ),
        (
            ScenarioGameMode::Skirmish,
            RulePolicy::stock_multiplayer(),
            false,
        ),
        (ScenarioGameMode::Skirmish, local_discovery, true),
        (ScenarioGameMode::Lan, local_discovery, false),
    ] {
        let (mut sim, rules) = world();
        let viewer = sim.interner.get("Americans").unwrap();
        sim.session.install_admission(mode, None, policy);
        sim.session.set_current_house_for_test(Some(viewer));
        crate::sim::vision::reveal_radius(&mut sim.fog, viewer, 10, 10, 1);
        assert!(!revealed(&sim.interner, &sim.fog, "Americans", 10, 12));
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            1,
            TargetKind::Entity(2),
            true,
            FireDisclosurePath::Shot,
        );
        assert_eq!(
            revealed(&sim.interner, &sim.fog, "Americans", 10, 12),
            reveals,
            "{mode:?}"
        );
    }
}

#[test]
fn spawner_border_survives_disabled_leaf_but_shot_border_does_not() {
    for path in [FireDisclosurePath::Shot, FireDisclosurePath::Spawner] {
        let (mut sim, rules) = world();
        let viewer = sim.interner.get("Americans").unwrap();
        // A visible neighboring cell with an unwritten ground frame;
        // the source itself remains shrouded, admitting the native tail.
        crate::sim::vision::reveal_radius(&mut sim.fog, viewer, 10, 12, 1);
        assert!(!revealed(&sim.interner, &sim.fog, "Americans", 10, 10));
        assert_eq!(
            sim.fog.by_owner()[&viewer]
                .map_cell_edge_cache_for_test((10, 11))
                .0[0],
            -2
        );
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            1,
            TargetKind::Entity(2),
            false,
            path,
        );
        assert!(
            !revealed(&sim.interner, &sim.fog, "Americans", 10, 10),
            "disabled leaf"
        );
        let frame = sim.fog.by_owner()[&viewer]
            .map_cell_edge_cache_for_test((10, 11))
            .0[0];
        assert_eq!(frame != -2, path == FireDisclosurePath::Spawner);
    }
}

#[test]
fn spawner_computer_victim_still_refreshes_the_current_clients_border() {
    let (mut sim, rules) = world();
    let viewer = sim.interner.get("Americans").unwrap();
    let computer = sim.interner.get("Soviet").unwrap();
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_owner_for_test(computer);
    crate::sim::vision::reveal_radius(&mut sim.fog, viewer, 10, 12, 1);
    reveal_on_fire(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
        1,
        TargetKind::Entity(2),
        true,
        FireDisclosurePath::Spawner,
    );
    assert!(
        !revealed(&sim.interner, &sim.fog, "Americans", 10, 10),
        "no human victim leaf"
    );
    assert_ne!(
        sim.fog.by_owner()[&viewer]
            .map_cell_edge_cache_for_test((10, 11))
            .0[0],
        -2
    );
    assert!(
        !sim.fog.by_owner().contains_key(&computer),
        "no computer client projection"
    );
}

#[test]
fn terrain_object_target_keeps_the_spawner_border_without_a_victim_house() {
    let (mut sim, rules) = world();
    let viewer = sim.interner.get("Americans").unwrap();
    let tree = sim.interner.intern("TREE01");
    let ini = crate::rules::ini_parser::IniFile::from_str("[TREE01]\nStrength=100\n");
    let ty = crate::rules::terrain_object_type::TerrainObjectType::from_ini_section(
        "TREE01",
        ini.section("TREE01").unwrap(),
    );
    sim.terrain_objects.objects_mut_for_test().insert(
        3,
        crate::sim::terrain_object::TerrainObjectState::new(3, tree, (12, 10), &ty, false, None),
    );
    crate::sim::vision::reveal_radius(&mut sim.fog, viewer, 10, 12, 1);
    reveal_on_fire(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &rules,
        1,
        TargetKind::Entity(3),
        true,
        FireDisclosurePath::Spawner,
    );
    assert!(!revealed(&sim.interner, &sim.fog, "Americans", 10, 10));
    assert_ne!(
        sim.fog.by_owner()[&viewer]
            .map_cell_edge_cache_for_test((10, 11))
            .0[0],
        -2
    );
}

#[test]
fn mapped_source_and_owned_aircraft_skip_the_complete_spawner_tail() {
    for aircraft in [false, true] {
        let (mut sim, rules) = world();
        let viewer = sim.interner.get("Americans").unwrap();
        let cell = if aircraft { (10, 11) } else { (10, 10) };
        // Seed a single ordinary observation without refreshing its frame.
        sim.fog
            .by_owner_mut_for_test()
            .get_or_insert_with(viewer, || crate::sim::vision::OwnerVisibility::new(32, 32))
            .mark_visible(cell.0, cell.1);
        if aircraft {
            let firer = sim.substrate.entities.get_mut(1).unwrap();
            firer.set_owner_for_test(viewer);
            firer.set_category_for_test(EntityCategory::Aircraft);
        }
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            1,
            TargetKind::Entity(2),
            true,
            FireDisclosurePath::Spawner,
        );
        assert_eq!(
            sim.fog.by_owner()[&viewer]
                .map_cell_edge_cache_for_test(cell)
                .0[0],
            -2
        );
    }
}
