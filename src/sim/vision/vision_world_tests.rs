//! Fog/shroud visibility tests that run the world's sight owners.

use crate::map::entities::EntityCategory;
use crate::map::houses::HouseAllianceMap;
use crate::sim::combat::Health;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern;
use crate::sim::intern::InternedId;
use crate::sim::pathfinding::PathGrid;
use crate::sim::vision::*;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::prepare_fog_view_for;
use crate::sim::world::refresh_sight_sources;
use crate::sim::world::release_object_sight_with_context;
use crate::sim::world::sight_height_grid;
use crate::sim::world::update_object_sight_in_view;
use crate::util::save_codec;

/// Persistent production Simulation for source/frame regression fixtures.
/// Only fixture input construction lives here; all admission, Cell writes,
/// frame projection and synchronous discovery run through their real owners.
///
/// A store swap moves no sight by itself: a fixture that drops or adds an
/// object runs that object's sight event ([`fixture_frame_with_sight`]).
fn fixture_frame(
    world: &mut crate::sim::world::Simulation,
    fog: &mut FogState,
    entities: &EntityStore,
    path_grid: Option<&PathGrid>,
    alliances: &HouseAllianceMap,
    config: &VisionConfig,
    height_grid: Option<&[u8]>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    interner: &intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) {
    fixture_frame_with_sight(
        world,
        fog,
        entities,
        path_grid,
        alliances,
        config,
        height_grid,
        terrain,
        interner,
        rules,
        &[],
    );
}

/// The sight event of an object a fixture's store swap drops or adds.
#[derive(Clone, Copy)]
enum FixtureSight {
    /// Its Limbo's ReReveal (`0x006F6B16`) takes its sight off the maps.
    Limbo(u64),
    /// Its Unlimbo's UpdateReveal (`0x006F6D27`) opens its sight.
    Unlimbo(u64),
}

/// [`fixture_frame`] that first runs `sight`, in order, through the sight
/// owner, after the swap installs the store.
fn fixture_frame_with_sight(
    world: &mut crate::sim::world::Simulation,
    fog: &mut FogState,
    entities: &EntityStore,
    path_grid: Option<&PathGrid>,
    alliances: &HouseAllianceMap,
    config: &VisionConfig,
    height_grid: Option<&[u8]>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    interner: &intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    sight: &[FixtureSight],
) {
    assert!(
        height_grid.is_none(),
        "fixture heights belong in its PathGrid"
    );
    world.fog = std::mem::take(fog);
    world.substrate.entities = entities.clone();
    world.interner = interner.clone();
    *world.house_alliances_mut_for_test() = alliances.clone();
    world.map.resolved_terrain = terrain.cloned();
    world.map.path_grid = path_grid.cloned().map(std::sync::Arc::new);
    seat_fixture_clients(world, alliances, &[]);
    let mut context = crate::sim::world::UninitContext::new(
        rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
    );
    for &event in sight {
        match event {
            FixtureSight::Limbo(id) => release_object_sight_with_context(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &world.substrate.occupancy,
                &mut world.substrate.entities,
                &mut world.substrate.discovery_follow_ups,
                &world.interner,
                &world.session,
                &mut world.fog,
                &world.house_alliances,
                &mut world.houses,
                &world.reveal_viewers,
                &world.map.path_grid,
                world.map.resolved_terrain.as_ref(),
                &mut world.dirty_cells,
                &mut world.power_states,
                &world.trigger_runtime,
                id,
                context.reborrow(),
            ),
            FixtureSight::Unlimbo(id) => {
                let heights = sight_height_grid(
                    &world.fog,
                    &world.map.path_grid,
                    world.map.resolved_terrain.as_ref(),
                    config,
                );
                update_object_sight_in_view(
                    world.object_placement_scope_depth(),
                    &world.substrate.occupancy,
                    &mut world.substrate.entities,
                    &mut world.substrate.discovery_follow_ups,
                    &world.interner,
                    &world.session,
                    &mut world.fog,
                    &world.house_alliances,
                    &mut world.houses,
                    &world.reveal_viewers,
                    world.map.resolved_terrain.as_ref(),
                    &mut world.dirty_cells,
                    &mut world.power_states,
                    &world.trigger_runtime,
                    id,
                    0,
                    None,
                    config,
                    Some(&heights),
                    context.reborrow(),
                );
            }
        }
    }
    refresh_sight_sources(
        world.object_placement_scope_depth(),
        &world.substrate.occupancy,
        &mut world.substrate.entities,
        &mut world.substrate.discovery_follow_ups,
        &world.interner,
        &world.session,
        &mut world.fog,
        &world.house_alliances,
        &mut world.houses,
        &mut world.reveal_viewers,
        &world.map.path_grid,
        world.map.resolved_terrain.as_ref(),
        &mut world.dirty_cells,
        &mut world.power_states,
        &world.trigger_runtime,
        config,
        rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
    );
    *fog = std::mem::take(&mut world.fog);
}

/// Seat every house the fixture names, by its objects or its alliances, as a
/// human player's house, so each has the client map
/// (`Simulation::fog_viewers`) these fixtures read. A computer house has none
/// (`direct_reveal_viewers`); `computers` stay unseated as humans.
fn seat_fixture_clients(
    world: &mut crate::sim::world::Simulation,
    alliances: &HouseAllianceMap,
    computers: &[InternedId],
) {
    let mut houses: Vec<InternedId> = world
        .substrate
        .entities
        .values()
        .map(|entity| entity.owner())
        .collect();
    for (house, allies) in alliances {
        for name in std::iter::once(house).chain(allies) {
            houses.push(world.interner.intern(name));
        }
    }
    for house in houses {
        if world.houses.get(&house).is_none() {
            let human = !computers.contains(&house);
            world
                .houses
                .register(crate::sim::house_state::HouseState::new(
                    house, 0, None, human, 0, 10,
                ));
        }
    }
}

fn fixture_visibility(
    entities: &EntityStore,
    grid: Option<&PathGrid>,
    alliances: &HouseAllianceMap,
    config: &VisionConfig,
    interner: &intern::StringInterner,
) -> FogState {
    fixture_visibility_with_rules(entities, grid, alliances, config, interner, None)
}

fn fixture_visibility_with_rules(
    entities: &EntityStore,
    grid: Option<&PathGrid>,
    alliances: &HouseAllianceMap,
    config: &VisionConfig,
    interner: &intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> FogState {
    let mut world = crate::sim::world::Simulation::default();
    let mut fog = FogState::default();
    fixture_frame(
        &mut world, &mut fog, entities, grid, alliances, config, None, None, interner, rules,
    );
    fog
}

fn spawn_with_vision(store: &mut EntityStore, id: u64, owner: &str, rx: u16, ry: u16, range: u16) {
    let entity = GameEntity::new_at_frame_zero_for_test(
        id,
        rx,
        ry,
        0,
        0,
        intern::test_intern(owner),
        Health::new(100),
        intern::test_intern("E1"),
        EntityCategory::Infantry,
        0,
        range,
        false,
    );
    let id = store.insert_pair(entity);
    store
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
}

fn ti() -> intern::StringInterner {
    intern::test_interner()
}

/// Helper: default VisionConfig for tests.
fn default_config() -> VisionConfig {
    VisionConfig::default()
}

// -- In-place recompute tests --

#[test]
fn test_in_place_preserves_revealed() {
    let mut sight_world = crate::sim::world::Simulation::default();
    let mut store = EntityStore::new();
    spawn_with_vision(&mut store, 1, "Americans", 5, 5, 2);
    let grid = PathGrid::new(16, 16);
    let cfg = default_config();
    let alliances = HouseAllianceMap::default();

    // First compute: reveals cells around (5,5).
    let mut fog = FogState::default();
    fixture_frame(
        &mut sight_world,
        &mut fog,
        &store,
        Some(&grid),
        &alliances,
        &cfg,
        None,
        None,
        &ti(),
        None,
    );
    assert!(fog.is_cell_revealed(intern::test_intern("Americans"), 5, 5));
    assert!(fog.is_cell_visible(intern::test_intern("Americans"), 5, 5));

    // Move unit: remove old, spawn at (10, 10).
    store.remove(1);
    spawn_with_vision(&mut store, 2, "Americans", 10, 10, 2);

    // Second compute in-place: (5,5) should still be revealed but not visible.
    fixture_frame_with_sight(
        &mut sight_world,
        &mut fog,
        &store,
        Some(&grid),
        &alliances,
        &cfg,
        None,
        None,
        &ti(),
        None,
        &[FixtureSight::Limbo(1), FixtureSight::Unlimbo(2)],
    );
    assert!(fog.is_cell_revealed(intern::test_intern("Americans"), 5, 5));
    assert!(!fog.is_cell_visible(intern::test_intern("Americans"), 5, 5));
    assert!(fog.is_cell_visible(intern::test_intern("Americans"), 10, 10));
}

/// A ground viewer sees from its Location Z (`0x0070AF9D`), not its stored
/// level: raised four levels over level-0 ground, its disc lifts like a
/// level-4 viewer's.
#[test]
fn a_ground_viewer_sees_from_its_location_z() {
    let (w, h) = (64u16, 64u16);
    let mut store = EntityStore::new();
    spawn_with_vision(&mut store, 1, "Americans", 30, 30, 1);
    store
        .get_mut(1)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(4 * 104));
    let fog = fixture_visibility(
        &store,
        Some(&PathGrid::new(w, h)),
        &Default::default(),
        &default_config(),
        &ti(),
    );
    let owner = intern::test_intern("Americans");
    let expected =
        crate::sim::vision::collect_reveal_cells(30, 30, 1, 4 * 104, false, None, (w, h), None);
    assert_ne!(
        expected,
        crate::sim::vision::collect_reveal_cells(30, 30, 1, 0, false, None, (w, h), None),
        "precondition: the lift moves the disc"
    );
    for ry in 0..h {
        for rx in 0..w {
            assert_eq!(
                fog.is_cell_visible(owner, rx, ry),
                expected.contains(&(rx, ry)),
                "({rx}, {ry})"
            );
        }
    }
}

#[test]
fn infantry_on_high_ground_retains_only_the_rounded_sight_disc() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nLeptonsPerSightIncrease=2000\nVeteranSight=2\n",
    ))
    .unwrap();
    let config = VisionConfig::new(&rules, None, false, []);
    let owner = intern::test_intern("Americans");
    let grid = PathGrid::new(128, 128);
    let mut store = EntityStore::new();
    spawn_with_vision(&mut store, 1, "Americans", 80, 80, 5);
    for (z, expected_radius, count) in [
        (0, 5, 89),
        (38 * 104, 5, 89),
        (4000, 5, 89),
        (39 * 104, 5, 89),
        (6000, 6, 121),
    ] {
        store
            .get_mut(1)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(z));
        let actor = store.get(1).unwrap();
        let radius = |veteran, override_range| {
            entity_sight_geometry(actor, false, owner, &config, None, veteran, override_range)
                .radius
        };
        assert_eq!(radius(false, None), expected_radius, "height {z}");
        assert_eq!(radius(true, None), expected_radius * 2);
        assert_eq!(radius(true, Some(4)), 4);
        let fog = fixture_visibility_with_rules(
            &store,
            Some(&grid),
            &Default::default(),
            &config,
            &ti(),
            Some(&rules),
        );
        let sight = fog.sight_admission(1, owner).unwrap();
        assert_eq!(sight.radius, expected_radius);
        assert_eq!(sight.cells.len(), count, "height {z}");
        assert!(
            sight
                .cells
                .iter()
                .all(|&(x, y)| fog.is_cell_visible(owner, x, y))
        );
    }
}

// -- Reveal centre height shift --

/// F10: view-cache builds are presentation-only — repeated rebuilds, for the
/// same or different owners, cannot alter the deterministic state hash.
#[test]
fn repeated_fog_view_builds_leave_state_hash_unchanged() {
    use crate::sim::world::Simulation;

    let mut sim = Simulation::with_seed(0xF10);
    let owner = sim.interner.intern("Americans");
    let other = sim.interner.intern("Russians");
    sim.fog.set_width_for_test(8);
    sim.fog.set_height_for_test(8);
    sim.fog
        .by_owner_mut_for_test()
        .insert(owner, OwnerVisibility::new(8, 8));
    sim.fog
        .by_owner_mut_for_test()
        .insert(other, OwnerVisibility::new(8, 8));

    let before = sim.state_hash();
    for _ in 0..5 {
        assert!(prepare_fog_view_for(
            &sim.interner,
            &mut sim.fog,
            "Americans"
        ));
        assert!(prepare_fog_view_for(
            &sim.interner,
            &mut sim.fog,
            "Russians"
        ));
    }
    assert_eq!(
        sim.state_hash(),
        before,
        "fog view preparation is invisible to the deterministic hash"
    );
}

/// Original MapCell + hostile Gap cell blocks + real early-Logic 120-frame sweep.
/// Compare the selected knowledge consumer, not the legacy projected raw counters.
#[test]
fn shroud_current_sight_matches_original_native_sequences() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/shroud_current_sight.json",
    ))
    .unwrap();
    assert_eq!(corpus["cases"].as_array().unwrap().len(), 23);
    let owner = intern::test_intern("Americans");
    let gapper = intern::test_intern("Soviet");
    let interner = ti();
    for case in corpus["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let mut sight_world = crate::sim::world::Simulation::default();
        sight_world.interner = interner.clone();
        let mut fog = FogState::new(32, 32);
        fog.by_owner_mut_for_test()
            .insert(owner, OwnerVisibility::new(32, 32));
        let mut store = EntityStore::new();
        let mut count = 0u64;
        let mut gaps = Vec::new();
        for observation in case["observations"].as_array().unwrap() {
            let op = observation["op"].as_str().unwrap();
            match op {
                "constructed" => {}
                "reveal" | "leave" => {
                    // These corpus operations are actual native UpdateReveal/
                    // ReReveal events, not a Logic-frame source reconciliation.
                    // Keep one production Simulation/cache for the entire case,
                    // including leave followed by reuse of the same source ID.
                    if op == "reveal" {
                        count += 1;
                        spawn_with_vision(&mut store, count, "Americans", 10, 10, 2);
                    }
                    sight_world.fog = std::mem::take(&mut fog);
                    sight_world.substrate.entities = store.clone();
                    seat_fixture_clients(&mut sight_world, &HouseAllianceMap::new(), &[]);
                    let context = crate::sim::world::UninitContext::default();
                    if op == "reveal" {
                        update_object_sight_in_view(
                            sight_world.object_placement_scope_depth(),
                            &sight_world.substrate.occupancy,
                            &mut sight_world.substrate.entities,
                            &mut sight_world.substrate.discovery_follow_ups,
                            &sight_world.interner,
                            &sight_world.session,
                            &mut sight_world.fog,
                            &sight_world.house_alliances,
                            &mut sight_world.houses,
                            &sight_world.reveal_viewers,
                            sight_world.map.resolved_terrain.as_ref(),
                            &mut sight_world.dirty_cells,
                            &mut sight_world.power_states,
                            &sight_world.trigger_runtime,
                            count,
                            0,
                            None,
                            &default_config(),
                            None,
                            context,
                        );
                    } else {
                        release_object_sight_with_context(
                            sight_world.playfield_bounds(),
                            sight_world.playfield_size_height(),
                            sight_world.object_placement_scope_depth(),
                            &sight_world.substrate.occupancy,
                            &mut sight_world.substrate.entities,
                            &mut sight_world.substrate.discovery_follow_ups,
                            &sight_world.interner,
                            &sight_world.session,
                            &mut sight_world.fog,
                            &sight_world.house_alliances,
                            &mut sight_world.houses,
                            &sight_world.reveal_viewers,
                            &sight_world.map.path_grid,
                            sight_world.map.resolved_terrain.as_ref(),
                            &mut sight_world.dirty_cells,
                            &mut sight_world.power_states,
                            &sight_world.trigger_runtime,
                            count,
                            context,
                        );
                        store.remove(count);
                        count -= 1;
                    }
                    fog = std::mem::take(&mut sight_world.fog);
                }
                "unshroud" => reveal_radius(&mut fog, owner, 10, 10, 2),
                "map_reveal_bulk" => fog.reveal_all_for_owner(owner),
                "map_reset_bulk" => fog.reset_explored_for_owner(owner),
                "gap" => {
                    let source = GapGeneratorSource {
                        stable_id: gaps.len() as u64,
                        owner: gapper,
                        rx: 10,
                        ry: 10,
                        radius: 3,
                    };
                    gaps.push(source);
                    publish_gap_generator_event(
                        &mut fog,
                        &HouseAlliances::default(),
                        owner,
                        source,
                        true,
                        false,
                        &interner,
                        &Default::default(),
                    );
                }
                "remove" | "remove_mapclear" => {
                    if let Some(source) = gaps.pop() {
                        let map_clear = if op == "remove_mapclear" {
                            std::collections::BTreeSet::from([owner])
                        } else {
                            Default::default()
                        };
                        publish_gap_generator_event(
                            &mut fog,
                            &HouseAlliances::default(),
                            owner,
                            source,
                            false,
                            false,
                            &interner,
                            &map_clear,
                        );
                    }
                }
                frame if frame.starts_with("frame") => {
                    fog.flush_pending_gap_conceal(frame[5..].parse().unwrap())
                }
                _ => panic!("unknown native operation {op}"),
            }
            let vis = &fog.by_owner()[&owner];
            let state = vis.shroud_knowledge_at_for_test(10, 10).unwrap();
            assert_eq!(
                state.counter(),
                observation["counter"].as_i64().unwrap() as i32,
                "{name}/{op}/counter"
            );
            assert_eq!(
                state.gap_counter(),
                observation["gap"].as_i64().unwrap() as i32,
                "{name}/{op}/gap"
            );
            assert_eq!(
                state.pending(),
                observation["flags"].as_u64().unwrap() & 0x20 != 0,
                "{name}/{op}/pending"
            );
            let shrouded =
                !fog.is_cell_revealed(owner, 10, 10) || fog.is_cell_gap_covered(owner, 10, 10);
            assert_eq!(
                shrouded,
                observation["shrouded"].as_u64().unwrap() != 0,
                "{name}/{op}"
            );
        }
    }
}

#[test]
fn shroud_current_sight_provenance_changes_future_conceal_and_hash() {
    let owner = intern::test_intern("Americans");
    let gapper = intern::test_intern("Soviet");
    let mut store = EntityStore::new();
    spawn_with_vision(&mut store, 1, "Americans", 10, 10, 3);
    let mut sim = crate::sim::world::Simulation::with_seed(142);
    sim.interner = ti();
    sim.fog = fixture_visibility(
        &store,
        Some(&PathGrid::new(32, 32)),
        &Default::default(),
        &default_config(),
        &sim.interner,
    );
    let sight_hash = sim.state_hash();
    let mut mapped = sim.fog.clone();
    // Keep the public observation identical, but replace the source's selected
    // state with a past mapping receipt.
    mapped.clear_sight_admissions_for_test();
    for state in mapped
        .by_owner_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .shroud_knowledge_mut_for_test()
    {
        if state.local_sources() > 0 {
            state.set_local_sources_for_test(0);
            state.set_counter_for_test(0);
            state.set_transient_visible_for_test(true);
        }
    }
    let sight = std::mem::replace(&mut sim.fog, mapped);
    assert_ne!(sim.state_hash(), sight_hash);
    let gap = GapGeneratorSource {
        stable_id: 0,
        owner: gapper,
        rx: 10,
        ry: 10,
        radius: 3,
    };
    publish_gap_generator_event(
        &mut sim.fog,
        &sim.house_alliances,
        owner,
        gap,
        true,
        false,
        &sim.interner,
        &Default::default(),
    );
    assert!(!sim.fog.is_cell_revealed(owner, 10, 10));
    sim.fog = sight;
    publish_gap_generator_event(
        &mut sim.fog,
        &sim.house_alliances,
        owner,
        gap,
        true,
        false,
        &sim.interner,
        &Default::default(),
    );
    assert!(sim.fog.is_cell_revealed(owner, 10, 10));
}

#[test]
fn ares_sight_and_cached_coverage_share_the_extended_footprint() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    let mut store = EntityStore::new();
    spawn_with_vision(&mut store, 1, "Americans", 40, 40, 30);
    let owner = intern::test_intern("Americans");
    let grid = PathGrid::new(80, 80);
    for ares in [false, true] {
        let mut rules =
            RuleSet::from_ini(&IniFile::from_str("[General]\nRevealByHeight=yes\n")).unwrap();
        rules.set_ares_for_test(ares);
        let config = VisionConfig::new(&rules, None, false, []);
        let fog = fixture_visibility_with_rules(
            &store,
            Some(&grid),
            &Default::default(),
            &config,
            &ti(),
            Some(&rules),
        );
        let admission = fog.sight_admission(1, owner).unwrap();
        assert_eq!(admission.radius, 30);
        assert_eq!(admission.cells.len(), if ares { 2521 } else { 309 });
        assert_eq!(fog.is_cell_visible(owner, 70, 40), ares);
        assert!(!fog.is_cell_visible(owner, 71, 40));
        assert!(!fog.is_cell_visible(owner, 65, 65));
        assert!(fog.is_cell_visible(owner, 50, 40));
        assert!(
            admission
                .cells
                .iter()
                .all(|&(x, y)| fog.is_cell_visible(owner, x, y))
        );
        let restored: FogState =
            save_codec::deserialize(&save_codec::serialize(&fog).unwrap()).unwrap();
        assert_eq!(restored.sight_admission(1, owner), Some(admission));
    }
}

/// Selected original70AF50/70B1D0 cache-control values. The production source
/// events run on an explicitly supplied numeric source; this does not model
/// the native nested callback, Anytown startup, or its map-wide Cell effects.
#[test]
fn source_release_and_zero_sight_gate_preserve_original_cached_metadata() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/procedural_drawing_oracle/shroud_frontier.json",
    ))
    .unwrap();
    let native = &corpus["controls"]["cached_release"];
    assert_eq!(native["startup"]["b0cd48"], "60493474535ec23f");
    let input = &native["release_calls"]["005678E0"]["coords"];
    let coord = crate::sim::components::DriveCoord {
        x: input[0].as_i64().unwrap() as i32,
        y: input[1].as_i64().unwrap() as i32,
        z: input[2].as_i64().unwrap() as i32,
    };
    let mut world = crate::sim::world::Simulation::default();
    world.interner = ti();
    world.fog = FogState::new(128, 128);
    let owner = world.interner.intern("Americans");
    let amcv = rules.object("AMCV").unwrap();
    let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
        1,
        0,
        0,
        0,
        0,
        owner,
        Health::new(amcv.strength),
        world.interner.intern("AMCV"),
        EntityCategory::Unit,
        0,
        0,
        false,
    );
    entity.position.put_location(coord);
    entity.seldom.sight.stamp_type_sight(amcv.sight);
    let id = world.substrate.entities.insert_pair((entity, hot));
    world
        .substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    seat_fixture_clients(&mut world, &HouseAllianceMap::new(), &[]);
    let config = default_config();
    let mut context = crate::sim::world::UninitContext::default();
    update_object_sight_in_view(
        world.object_placement_scope_depth(),
        &world.substrate.occupancy,
        &mut world.substrate.entities,
        &mut world.substrate.discovery_follow_ups,
        &world.interner,
        &world.session,
        &mut world.fog,
        &world.house_alliances,
        &mut world.houses,
        &world.reveal_viewers,
        world.map.resolved_terrain.as_ref(),
        &mut world.dirty_cells,
        &mut world.power_states,
        &world.trigger_runtime,
        1,
        0,
        None,
        &config,
        None,
        context.reborrow(),
    );
    let assert_cache = |world: &crate::sim::world::Simulation, expected: &serde_json::Value| {
        let source = world
            .fog
            .source_sight(1, owner)
            .expect("native source cache is retained per viewer");
        assert_eq!(
            u64::from(source.latched),
            expected["latch"].as_u64().unwrap()
        );
        assert_eq!(
            i64::from(source.radius),
            expected["radius"].as_i64().unwrap()
        );
        assert_eq!(
            source.origin,
            (
                crate::util::lepton::lepton_to_cell(expected["xyz"][0].as_i64().unwrap() as i32)
                    as u16,
                crate::util::lepton::lepton_to_cell(expected["xyz"][1].as_i64().unwrap() as i32)
                    as u16,
                expected["xyz"][2].as_i64().unwrap() as i32,
            ),
        );
        assert_eq!(
            world.fog.sight_is_latched(1, owner),
            expected["latch"].as_u64().unwrap() != 0,
            "the accepted viewer contribution has its own active bit"
        );
        let (entity, status) = world.entities().get_with_status(1).unwrap();
        let location =
            crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), None);
        assert_eq!(
            serde_json::json!([location.x, location.y, location.z]),
            expected["xyz"]
        );
    };
    assert_cache(&world, &native["nested"][0]["before"]);
    let cache_hash = |fog: &FogState| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        fog.hash_sight_admissions(&mut hasher);
        std::hash::Hasher::finish(&hasher)
    };
    let mut cleared_client = world.fog.clone();
    assert!(cleared_client.clear_source_sight_latch(1, owner).is_some());
    assert_ne!(
        cache_hash(&world.fog),
        cache_hash(&cleared_client),
        "the client native latch participates in the deterministic fog hash"
    );
    release_object_sight_with_context(
        world.playfield_bounds(),
        world.playfield_size_height(),
        world.object_placement_scope_depth(),
        &world.substrate.occupancy,
        &mut world.substrate.entities,
        &mut world.substrate.discovery_follow_ups,
        &world.interner,
        &world.session,
        &mut world.fog,
        &world.house_alliances,
        &mut world.houses,
        &world.reveal_viewers,
        &world.map.path_grid,
        world.map.resolved_terrain.as_ref(),
        &mut world.dirty_cells,
        &mut world.power_states,
        &world.trigger_runtime,
        1,
        context.reborrow(),
    );
    assert_cache(&world, &native["nested"][0]["after"]);
    assert!(
        world
            .fog
            .sight_admission(1, owner)
            .unwrap()
            .cells
            .is_empty()
    );
    assert_eq!(
        world.fog.source_sight_viewers(1).collect::<Vec<_>>(),
        vec![owner]
    );
    world
        .substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .sight
        .stamp_type_sight(0);
    update_object_sight_in_view(
        world.object_placement_scope_depth(),
        &world.substrate.occupancy,
        &mut world.substrate.entities,
        &mut world.substrate.discovery_follow_ups,
        &world.interner,
        &world.session,
        &mut world.fog,
        &world.house_alliances,
        &mut world.houses,
        &world.reveal_viewers,
        world.map.resolved_terrain.as_ref(),
        &mut world.dirty_cells,
        &mut world.power_states,
        &world.trigger_runtime,
        1,
        0,
        None,
        &config,
        None,
        context,
    );
    assert_cache(&world, &native["after_sight0_gate"]);
    let restored: FogState =
        save_codec::deserialize(&save_codec::serialize(&world.fog).unwrap()).unwrap();
    assert_eq!(
        restored.source_sight(1, owner),
        world.fog.source_sight(1, owner),
        "native client cache metadata survives the snapshot round trip"
    );
    assert_eq!(cache_hash(&restored), cache_hash(&world.fog));
    let mut restored = restored;
    // Each retained source already knows its viewers before the first tick.
    assert_eq!(
        restored.source_sight_viewers(1).collect::<Vec<_>>(),
        vec![owner]
    );
    let _ = restored.begin_sight_frame(&world.substrate.entities, world.map.path_grid.as_deref());
    assert_eq!(
        restored.source_sight_viewers(1).collect::<Vec<_>>(),
        vec![owner]
    );
}
