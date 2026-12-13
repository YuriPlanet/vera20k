//! Tests for the fog/shroud visibility system.

use super::*;
use crate::map::entities::EntityCategory;
use crate::sim::combat::Health;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern;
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
/// ([`direct_reveal_viewers`]); `computers` stay unseated as humans.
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

// -- Flat grid unit tests --

#[test]
fn owner_visibility_ground_bits_outlive_the_sight_that_set_them() {
    let mut vis = OwnerVisibility::new(2, 2);
    assert_eq!(vis.ground_flags_raw()[3], 0);
    vis.mark_visible(1, 1);
    vis.mark_visible(1, 1);
    assert_eq!(vis.ground_flags_raw()[3], 0x18);

    vis.clear_all_visible();

    assert_eq!(vis.ground_flags_raw()[3], 0x18);
    assert_eq!(vis.ground_flags_raw()[0], 0, "an unseen cell keeps none");
    assert!(!vis.is_visible(1, 1));
    assert!(
        vis.is_revealed(1, 1),
        "clearing sight never clears exploration"
    );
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
    let expected = super::collect_reveal_cells(30, 30, 1, 4 * 104, false, None, (w, h), None);
    assert_ne!(
        expected,
        super::collect_reveal_cells(30, 30, 1, 0, false, None, (w, h), None),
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

// -- Reveal centre height shift --

/// F10: view-cache builds are presentation-only — repeated rebuilds, for the
/// same or different owners, cannot alter the deterministic state hash.
#[test]
fn repeated_fog_view_builds_leave_state_hash_unchanged() {
    use crate::sim::world::Simulation;

    let mut sim = Simulation::with_seed(0xF10);
    let owner = sim.interner.intern("Americans");
    let other = sim.interner.intern("Russians");
    sim.fog.width = 8;
    sim.fog.height = 8;
    sim.fog.by_owner.insert(owner, OwnerVisibility::new(8, 8));
    sim.fog.by_owner.insert(other, OwnerVisibility::new(8, 8));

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
        let mut fog = FogState {
            width: 32,
            height: 32,
            ..Default::default()
        };
        fog.by_owner.insert(owner, OwnerVisibility::new(32, 32));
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
                    apply_gap_generators(&mut fog, &HouseAlliances::default(), &gaps, &interner);
                }
                "unshroud" => reveal_radius(&mut fog, owner, 10, 10, 2),
                "map_reveal_bulk" => fog.reveal_all_for_owner(owner),
                "map_reset_bulk" => fog.reset_explored_for_owner(owner),
                "gap" => {
                    gaps.push((gapper, 10, 10, 3));
                    apply_gap_generators(&mut fog, &HouseAlliances::default(), &gaps, &interner);
                }
                "remove" | "remove_mapclear" => {
                    gaps.pop();
                    let sources: Vec<_> = gaps
                        .iter()
                        .enumerate()
                        .map(|(index, &(owner, rx, ry, radius))| GapGeneratorSource {
                            stable_id: index as u64,
                            owner,
                            rx,
                            ry,
                            radius,
                        })
                        .collect();
                    let map_clear = if op == "remove_mapclear" {
                        std::collections::BTreeSet::from([owner])
                    } else {
                        Default::default()
                    };
                    apply_gap_generator_sources_with_spy_sat(
                        &mut fog,
                        &HouseAlliances::default(),
                        &sources,
                        &interner,
                        &map_clear,
                        &std::collections::BTreeSet::new(),
                    );
                }
                frame if frame.starts_with("frame") => {
                    fog.flush_pending_gap_conceal(frame[5..].parse().unwrap())
                }
                _ => panic!("unknown native operation {op}"),
            }
            let vis = &fog.by_owner[&owner];
            let state = vis.shroud_knowledge[vis.index(10, 10).unwrap()];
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
    mapped.sight_admissions.clear();
    for state in &mut mapped.by_owner.get_mut(&owner).unwrap().shroud_knowledge {
        if state.local_sources() > 0 {
            state.set_local_sources_for_test(0);
            state.set_counter_for_test(0);
            state.set_transient_visible_for_test(true);
        }
    }
    let sight = std::mem::replace(&mut sim.fog, mapped);
    assert_ne!(sim.state_hash(), sight_hash);
    apply_gap_generators(
        &mut sim.fog,
        &sim.house_alliances,
        &[(gapper, 10, 10, 3)],
        &sim.interner,
    );
    assert!(!sim.fog.is_cell_revealed(owner, 10, 10));
    sim.fog = sight;
    apply_gap_generators(
        &mut sim.fog,
        &sim.house_alliances,
        &[(gapper, 10, 10, 3)],
        &sim.interner,
    );
    assert!(sim.fog.is_cell_revealed(owner, 10, 10));
}

#[test]
fn shroud_current_sight_timer_gate_matches_original_signed_frame_cases() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/shroud_current_sight.json",
    ))
    .unwrap();
    let cases = corpus["timer_cases"].as_array().unwrap();
    assert_eq!(cases.len(), 9);
    for case in cases {
        let timer = crate::sim::timer::CdTimer::from_raw(
            case["start"].as_i64().unwrap() as i32,
            case["duration"].as_i64().unwrap() as i32,
        );
        assert_eq!(
            timer.expired(case["frame"].as_i64().unwrap() as i32),
            case["due"].as_bool().unwrap(),
            "{case}"
        );
    }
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

#[test]
fn ares_sight_limits_rings_and_checks_levels_toward_the_viewer() {
    let config = VisionConfig {
        ares: true,
        ..VisionConfig::default()
    };
    let mut cells = Vec::new();
    config.extend_area_cells(&mut cells, (260, 260), u16::MAX, 0, None, (522, 522));
    assert_eq!(cells.len(), 175789);
    assert!(cells.contains(&(4, 260)));
    assert!(!cells.contains(&(3, 260)));
    let (outer, inner) = moving_sight_border(i32::MAX, true);
    ares_border_into((260, 260, 0), outer, inner, &mut cells);
    assert!(cells.contains(&(4, 260)));
    assert!(cells.contains(&(7, 260)));
    assert!(!cells.contains(&(8, 260)));
    assert!(!cells.contains(&(3, 260)));
    assert_eq!(moving_sight_border(i32::MIN, true), (3, -3));
    let mut levels = vec![0; 80 * 80];
    levels[42 * 80 + 71] = 4;
    cells.clear();
    config.extend_area_cells(
        &mut cells,
        (40, 40),
        30,
        0,
        Some(CellLevels::Plane(&levels)),
        (80, 80),
    );
    assert!(!cells.contains(&(70, 40)));
    assert!(cells.contains(&(69, 40)));
    assert!(cells.contains(&(10, 40)));
    let outline = VisionConfig {
        ares: true,
        reveal_by_height: false,
        ..VisionConfig::default()
    }
    .with_outline(true);
    cells.clear();
    outline.extend_area_cells(&mut cells, (40, 40), 30, 0, None, (80, 80));
    assert!(cells.contains(&(70, 40)));
    assert!(cells.contains(&(67, 40)));
    assert!(!cells.contains(&(66, 40)));
    assert!(!cells.contains(&(40, 40)));
    // A height check must consider the centre even on an incremental pass.
    cells.clear();
    config
        .with_outline(true)
        .extend_area_cells(&mut cells, (40, 40), 30, 0, None, (80, 80));
    assert!(cells.contains(&(40, 40)));

    let mut fog = FogState::new(80, 80);
    let owner = intern::test_intern("Americans");
    for ares in [false, true, false] {
        fog.refresh_sight_border(owner, (40, 40, 0), 30, 27, ares, None);
        assert_eq!(fog.last_border_cells().contains(&(70, 40)), ares);
        assert!(!fog.last_border_cells().contains(&(40, 40)));
    }
}

/// A border's bounds from the rings' extents are its cells' bounds, whether
/// or not they wrap round the coordinates, and a reused list holds only the
/// latest border's cells, in spiral order.
#[test]
fn sight_border_bounds_are_the_bounds_of_its_cells() {
    let mut cells = vec![(7, 7); 400];
    let origins = [
        (0, 0),
        (4, 9),
        (40, 3),
        (40, 40),
        (100, 200),
        (32_760, 32_762),
        (32_767, 0),
        (32_768, 65_535),
        (65_535, 65_535),
    ];
    for (x, y) in origins {
        for z in [-2_000, 0, 1_000] {
            for radius in -1..=13 {
                for inner in -1..=9 {
                    let last = radius.clamp(3, 11) as usize;
                    let start = if inner <= 0 {
                        0
                    } else {
                        REVEAL_RING_SIZES[inner.min(8) as usize - 1]
                    };
                    if start > REVEAL_RING_SIZES[last] {
                        // The spiral has no such slice.
                        continue;
                    }
                    let origin = (x, y, z);
                    let bounds = sight_border_into(origin, radius, inner, &mut cells);
                    let center = height_shifted_cell_origin(origin);
                    let center = (center.0 as i16, center.1 as i16);
                    let expected: Vec<(u16, u16)> = REVEAL_SPIRAL[start..REVEAL_RING_SIZES[last]]
                        .iter()
                        .map(|&(dx, dy)| {
                            (
                                center.0.wrapping_add(i16::from(dx)) as u16,
                                center.1.wrapping_add(i16::from(dy)) as u16,
                            )
                        })
                        .collect();
                    assert_eq!(cells, expected, "{origin:?} {radius} {inner}");
                    assert_eq!(
                        bounds,
                        CellBounds::of(&cells),
                        "{origin:?} {radius} {inner}"
                    );
                }
            }
        }
    }
}

/// Consume the executed561910 table, including the radius11 border tail.
/// Ring membership alone cannot establish native order or numeric identity.
#[test]
fn reveal_spiral_and_border_match_original_startup_table() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/procedural_drawing_oracle/shroud_frontier.json",
    ))
    .unwrap();
    let native = &corpus["spiral"];
    assert!(
        corpus["inputs"]["startup"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry.as_str() == Some("00561910"))
    );
    assert_eq!(
        serde_json::json!(super::REVEAL_RING_SIZES),
        native["counts"]
    );
    assert_eq!(super::REVEAL_SPIRAL.len(), 369);
    let pairs: Vec<[i8; 2]> = super::REVEAL_SPIRAL.iter().map(|&(x, y)| [x, y]).collect();
    assert_eq!(serde_json::json!(pairs), native["pairs"]);
    // Zero-height whole-disc output must use this same ordered owner. Offset
    // translation is fixture input construction; expected offsets are native.
    for radius in [3_usize, 9, 11] {
        let actual: Vec<[i32; 2]> = super::sight_border_cells((32, 32, 0), radius as i32, 0)
            .into_iter()
            .map(|(x, y)| [i32::from(x) - 32, i32::from(y) - 32])
            .collect();
        let count = native["counts"][radius].as_u64().unwrap() as usize;
        assert_eq!(
            serde_json::json!(actual),
            serde_json::json!(&native["pairs"].as_array().unwrap()[..count])
        );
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
        let location = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            None,
        );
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
    // Deserialized FogState starts unseeded so all_source_sight_viewers_in falls
    // back safely until begin_sight_frame seeds sight_source_viewers_seen.
    let mut restored = restored;
    let other_viewer = world.interner.intern("Russians");
    assert!(
        !restored.all_source_sight_viewers_in(&[owner]),
        "unseeded deserialized FogState must fall back rather than assume clients cover sight_sources"
    );
    let _ = restored.begin_sight_frame(&world.substrate.entities, world.map.path_grid.as_deref());
    assert!(
        restored.all_source_sight_viewers_in(&[owner]),
        "seeded FogState recognizes owner covers all sight_sources"
    );
    assert!(
        !restored.all_source_sight_viewers_in(&[other_viewer]),
        "seeded FogState detects a viewer missing from clients"
    );
}
