//! Test-only flat arena: a clear 32x32 map with its playfield, zones and path
//! grid, for fixtures that order units around through `advance_tick`, and
//! the native map inputs a component fixture's Foot Process reads.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::path_grid_snapshot;
use std::sync::Arc;

/// Explicit rules prior for a synthetic clear-ground component scene.
/// Native LandType defaults are not buildable; an arena intended to host
/// ordinary buildings must supply the retail Clear `Buildable=yes` input.
/// Merge the scene last so its deliberate overrides still take precedence.
pub fn clear_ground_ini(source: &str) -> crate::rules::ini_parser::IniFile {
    let mut ini = crate::rules::ini_parser::IniFile::from_str("[Clear]\nBuildable=yes\n");
    ini.merge(&crate::rules::ini_parser::IniFile::from_str(source));
    ini
}

/// The arena's playfield, wide enough to hold every arena cell (and the shared
/// dummy just past its edge).
pub(crate) const OPEN_PLAYFIELD: crate::sim::cell_rect::PlayfieldBounds =
    crate::sim::cell_rect::PlayfieldBounds {
        base: 20,
        off_fc: -128,
        off_100: -128,
        off_104: 256,
        off_108: 256,
    };

/// The arena's ground with two rival houses, not allied: `Russians`, a Normal
/// computer house of the skirmish IQ (`[IQ] MaxIQLevels`), and `Americans`, a
/// human house.
pub fn rival_arena(rules: &RuleSet, seed: u64) -> Simulation {
    rival_arena_with_size(rules, seed, 32)
}

/// The same two-house arena with enough room for a mechanism's footprint.
pub fn rival_arena_with_size(rules: &RuleSet, seed: u64, size: u16) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    flat_ground_with_size(&mut sim, rules, size);
    for (name, human) in [("Russians", false), ("Americans", true)] {
        let id = sim.interner.intern(name);
        let mut house = crate::sim::house_state::HouseState::new(id, 0, None, human, 0, 10);
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Normal);
        house.set_current_iq_for_test(if human {
            0
        } else {
            rules.general.max_iq_levels
        });
        sim.houses.register(house);
    }
    sim
}

/// [`rival_arena`] with the whole map already in sight for both houses.
///
/// The steps that pick a target read the sight plane, not only the explored
/// one: an engineer may only be sent at a building it can see, and a garrison
/// only at a building whose guards are known. A fixture that starts under full
/// shroud therefore makes every one of them refuse, which reads as a broken
/// step rather than as a fixture that never looked. Use this constructor when
/// the test is about *which* target is chosen; keep [`rival_arena`] when the
/// test is about what happens under fog.
pub fn rival_arena_known(rules: &RuleSet, seed: u64) -> Simulation {
    rival_arena_known_with_size(rules, seed, 32)
}

/// [`rival_arena_known`] with a caller-chosen size.
pub fn rival_arena_known_with_size(rules: &RuleSet, seed: u64, size: u16) -> Simulation {
    let mut sim = rival_arena_with_size(rules, seed, size);
    for name in ["Russians", "Americans"] {
        let owner = sim.interner.intern(name);
        for y in 0..size {
            for x in 0..size {
                sim.fog.mark_visible_for_owner(owner, x, y);
            }
        }
    }
    sim
}

/// The player has discovered `id` (Techno `+0x41B`), as a campaign object in
/// explored ground is from its first AI tick (`update_techno_discovery_from_shroud`).
/// The arena runs the campaign without a current player, so nothing is
/// discovered there, and a human player's unit acquires only what the player
/// owns or has discovered (Evaluate_Candidate `0x006F81BE..0x006F81F4`).
pub fn discover(sim: &mut Simulation, id: u64) {
    sim.substrate
        .entities
        .get_mut(id)
        .expect("discovered object")
        .seldom
        .discovery
        .set_discovered_by_current_house_for_test(true);
}

/// The player owns `id` (Techno `+0x41A`), as every object of the campaign
/// player's house does (InitManagers `0x006F3F40`): a human player's healer
/// or repairer takes its own side's units only with it, for the reason
/// [`discover`] gives.
pub fn own(sim: &mut Simulation, id: u64) {
    sim.substrate
        .entities
        .get_mut(id)
        .expect("owned object")
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(true);
}

/// The rival-house arena with flat Water cells and the production rules'
/// land semantics. Ships enter through ordinary Unlimbo; no movement tuning
/// or missing-terrain placement bypass is needed.
pub fn rival_water_arena(rules: &RuleSet, seed: u64, size: u16) -> Simulation {
    let mut sim = rival_arena_with_size(rules, seed, size);
    flood(
        &mut sim,
        rules,
        size,
        (0..size).flat_map(|y| (0..size).map(move |x| (x, y))),
    );
    sim
}

/// Replace the arena's ground with clear ground whose `cells` are Water,
/// with the production rules' land semantics, and rebuild navigation.
pub fn flood(
    sim: &mut Simulation,
    rules: &RuleSet,
    size: u16,
    cells: impl IntoIterator<Item = (u16, u16)>,
) {
    use crate::rules::terrain_rules::LandType;

    let water = rules
        .terrain_rules
        .semantics_for_land_type(LandType::Water.as_index())
        .expect("Water land semantics");
    let mut terrain = clear_ground(size);
    for (x, y) in cells {
        let cell = terrain.cell_mut_for_test(x, y).unwrap();
        cell.land_type = LandType::Water.as_index();
        cell.speed_costs = water.speed_costs;
        cell.ground_walk_blocked = water.ground_blocked;
        cell.base_ground_walk_blocked = water.ground_blocked;
        cell.base_build_blocked = !water.buildable;
        cell.base_land_type = cell.land_type;
        cell.base_speed_costs = cell.speed_costs;
        cell.zone_type = crate::map::resolved_terrain::recalc_zone_type(
            false,
            None,
            cell.land_type,
            cell.speed_costs.wheel,
            None,
        );
    }
    sim.install_resolved_terrain_for_new_map(terrain);
    assert!(sim.rebuild_dynamic_navigation(rules));
}

/// Install the arena on `sim`, with commands executing on the next tick, and
/// return its path grid.
pub fn flat_arena(sim: &mut Simulation, rules: &RuleSet) -> PathGrid {
    sim.set_input_delay_ticks(0);
    flat_ground(sim, rules)
}

/// Install the arena's ground, playfield and navigation on `sim` and return
/// its path grid.
pub fn flat_ground(sim: &mut Simulation, rules: &RuleSet) -> PathGrid {
    flat_ground_with_size(sim, rules, 32)
}

fn flat_ground_with_size(sim: &mut Simulation, rules: &RuleSet, size: u16) -> PathGrid {
    sim.session.set_map_width_for_test(size);
    sim.session.set_map_height_for_test(size);
    sim.install_resolved_terrain_for_new_map(clear_ground(size));
    sim.set_playfield_bounds_for_test(Some(OPEN_PLAYFIELD));
    sim.set_playfield_size_height_for_test(Some(20));
    install_empty_arena_navigation(
        &sim.substrate,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.bridge_state,
        rules,
        size,
    );
    assert!(sim.rebuild_dynamic_navigation(rules));
    path_grid_snapshot(&sim.map.path_grid)
        .map(|grid| (*grid).clone())
        .expect("navigation grid")
}

/// Before an empty arena's first navigation rebuild, install the zones and
/// path grid that rebuild makes, and the Dummy cell state it leaves: every
/// empty arena of one size gets the same ones, so they are built once per
/// test process for each size and starting Dummy state. The rebuild keeps an
/// installed copy because its path grid and movement classes still match. An
/// arena that already holds objects, bridges or navigation builds its own.
fn install_empty_arena_navigation(
    substrate: &ObjectSubstrate,
    zone_grid: &mut Option<ZoneGrid>,
    path_grid: &mut Option<Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    bridge_state: &Option<BridgeRuntimeState>,
    rules: &RuleSet,
    size: u16,
) {
    if !(substrate.entities.is_empty()
        && bridge_state.is_none()
        && zone_grid.is_none()
        && path_grid.is_none())
    {
        return;
    }
    let dummy = resolved_terrain
        .as_ref()
        .expect("arena terrain")
        .shared_cell_dummy();
    let (zones, path, built) =
        crate::test_fixture::once_per_process(("empty arena", size, dummy.state_words()), || {
            let mut probe = Simulation::with_seed(0);
            probe.install_resolved_terrain_for_new_map(clear_ground(size));
            probe.set_playfield_bounds_for_test(Some(OPEN_PLAYFIELD));
            let probe_dummy = probe.map.resolved_terrain.as_ref()?.shared_cell_dummy();
            probe_dummy.adopt_prepared_load_state(&dummy);
            assert!(probe.rebuild_dynamic_navigation(rules));
            Some((
                probe.map.zone_grid.into_inner()?,
                probe.map.path_grid.into_inner()?,
                probe_dummy.fork_query_identity(),
            ))
        })
        .expect("arena navigation");
    dummy.adopt_prepared_load_state(&built);
    *zone_grid = Some(zones);
    *path_grid = Some(path);
}

/// A `size` x `size` grid of clear ground cells.
fn clear_ground(size: u16) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
    let clear = crate::rules::terrain_rules::SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float: None,
        amphibious: Some(crate::rules::terrain_rules::test_speed_percent(80)),
        float_beach: None,
        hover: Some(crate::util::native_x87::NativeF32Bits::from_bits(
            0x3f00_0000,
        )),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    let cell = |x, y| {
        let mut cell = crate::map::resolved_terrain::test_flat_cell(x, y);
        cell.speed_costs = clear;
        cell.base_speed_costs = clear;
        cell
    };
    crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        size,
        size,
        (0..size)
            .flat_map(|y| (0..size).map(move |x| cell(x, y)))
            .collect(),
    )
}

/// Supply whatever native map input a component fixture lacks for a Foot
/// Process that searches: map cells (clear 64x64 ground), zones and Map Size
/// for those cells, generous LocalSize bounds, and the path grid. Inputs the
/// fixture already installed are kept, including a zone grid built before a
/// later terrain change; rebuild zones after editing cells.
pub fn supply_native_map(sim: &mut Simulation) {
    use crate::sim::pathfinding::zone_map::ZoneGrid;

    let supplies_ground = sim.map.resolved_terrain.is_none();
    if supplies_ground {
        // A newly supplied map also owns its saved real CellClass values.
        // Keep already installed terrain and deliberate native priors intact.
        sim.install_resolved_terrain_for_new_map(clear_ground(64));
    }
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    let (width, height) = (terrain.width(), terrain.height());
    let grid = PathGrid::from_resolved_terrain(terrain);
    let size = (i32::from(width), i32::from(height));
    if sim.map.zone_grid.is_none() {
        // Every supplied clear ground has the same zones; a fixture builds
        // them once per test process and installs a copy.
        static CLEAR_GROUND_ZONES: std::sync::OnceLock<ZoneGrid> = std::sync::OnceLock::new();
        *sim.map.zone_grid = Some(
            if supplies_ground {
                CLEAR_GROUND_ZONES
                    .get_or_init(|| native_zones(&grid, terrain))
                    .clone()
            } else {
                native_zones(&grid, terrain)
            }
            .into(),
        );
    }
    if sim.playfield_bounds().is_none() {
        let span = size.0.max(size.1);
        sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            base: size.0,
            off_fc: -span,
            off_100: -span,
            off_104: span * 2,
            off_108: span * 2,
        }));
    }
    sim.playfield_size_height_mut_for_test()
        .get_or_insert(size.1);
    install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
}

/// [`supply_native_map`] for a fixture whose installed terrain is a function
/// of `terrain_key` alone: the zones, and the Dummy cell state their build
/// leaves, are built once per test process for each key and starting Dummy
/// state.
pub fn supply_native_map_keyed<K: Ord + Send + 'static>(sim: &mut Simulation, terrain_key: K) {
    if sim.map.zone_grid.is_none()
        && let Some(terrain) = sim.map.resolved_terrain.as_ref()
    {
        let dummy = terrain.shared_cell_dummy();
        let (zones, built) =
            crate::test_fixture::once_per_process((terrain_key, dummy.state_words()), || {
                let zones = native_zones(&PathGrid::from_resolved_terrain(terrain), terrain);
                Some((zones, dummy.fork_query_identity()))
            })
            .expect("keyed fixture zones");
        dummy.adopt_prepared_load_state(&built);
        *sim.map.zone_grid = Some(zones.into());
    }
    supply_native_map(sim);
}

/// The zones [`supply_native_map`] builds for `terrain`, whose path grid is
/// `grid`.
fn native_zones(
    grid: &PathGrid,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
) -> crate::sim::pathfinding::zone_map::ZoneGrid {
    let (width, height) = (terrain.width(), terrain.height());
    crate::sim::pathfinding::zone_map::ZoneGrid::build_with_native_bridge_geometry(
        grid,
        terrain,
        &[],
        width,
        height,
        Some((i32::from(width), i32::from(height))),
    )
}

#[cfg(any(test, feature = "test-support"))]
pub mod mastermind;

/// Explicit House50D9C0/50D9D0 drawing-consumer prior. Use the existing
/// private grant owner; this does not establish a captured-building lifecycle.
pub fn install_status_self_heal(
    house: &mut crate::sim::house_state::HouseState,
    infantry: i32,
    units: i32,
) {
    house.grant_self_heal(infantry, units);
}

/// Explicit drawing-consumer prior, using the existing private cargo setter.
/// It establishes no harvesting, movement, deposit or full native lifecycle.
pub fn install_status_miner_cargo(
    entity: &mut crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    ore: usize,
    gems: usize,
) {
    use crate::rules::tiberium_type::TiberiumTypeId;
    use crate::sim::miner::{CargoBale, Miner, MinerConfig, ResourceType, miner_kind_for_object};
    let kind = miner_kind_for_object(object).expect("native prior is a miner");
    let mut miner = Miner::new(kind, &MinerConfig::default(), object.storage.max(0) as u16);
    let bale = |id, resource| {
        CargoBale::of_type(TiberiumTypeId(id), resource, rules)
            .expect("rules list the first two Tiberium types")
    };
    miner.set_cargo_for_test(
        std::iter::repeat_with(|| bale(0, ResourceType::Ore))
            .take(ore)
            .chain(std::iter::repeat_with(|| bale(1, ResourceType::Gem)).take(gems))
            .collect(),
    );
    entity.install_miner(Box::new(miner));
}

/// Explicit Foot+694 prior for an object-action consumer comparison. Actual
/// attachment, detachment and parasite AI remain with the parasite owner.
pub fn install_action_infestation(entity: &mut crate::sim::game_entity::GameEntity, owner: u64) {
    entity.parasite.set_eater_for_test(Some(owner));
}

/// Explicit retained-count prior for a drawing comparison. Capture and release
/// gameplay remains covered by the production Mastermind fixture.
pub fn install_status_capture_count(
    entity: &mut crate::sim::game_entity::GameEntity,
    capacity: i32,
    infinite: bool,
    count: u32,
) {
    let victims: Vec<_> = (0..count).map(|index| u64::from(index) + 10_000).collect();
    entity.install_capture_manager(Box::new(
        crate::sim::capture_manager::CaptureManagerState::with_victims_for_test(
            capacity, infinite, &victims,
        ),
    ));
}

/// One physical retail scene shared by the flight/rearm and presentation tests.
/// The default scene loads Death.mmx and admits a real GAAIRC,
/// two stock ORCAs and an enemy Rhino through the production placement/spawn
/// owners. Callers issue their own commands and advance the bound runtime.
pub struct RetailHarrierDockScene {
    pub runtime: crate::sim::runtime::SimRuntime,
    pub player: crate::sim::intern::InternedId,
    pub airfield: u64,
    pub harriers: [u64; 2],
    pub target: u64,
}

pub fn retail_harrier_dock_scene(
    retail: &std::path::Path,
) -> Result<RetailHarrierDockScene, String> {
    retail_harrier_dock_scene_on_map(retail, "Death.mmx")
}

/// The same admitted scene on an explicitly selected physical retail map.
pub fn retail_harrier_dock_scene_on_map(
    retail: &std::path::Path,
    map: &str,
) -> Result<RetailHarrierDockScene, String> {
    use crate::sim::house_state::HouseState;
    use crate::sim::runtime::SimRuntime;
    let mut scenario = crate::headless_scenario::load(retail, map, 0x5EED_0001)?;
    let SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let rules = &resources.rules;
    // The normal Battle loader already registers Player. Reuse that house
    // rather than replacing its bootstrap state; both scene houses are human,
    // so no house AI moves the Rhino.
    let mut owners = Vec::new();
    for (index, name) in ["Player", "Enemy"].into_iter().enumerate() {
        let id = sim.interner.intern(name);
        let house = sim.houses.get_or_register_for_test(id, || {
            let mut house = HouseState::new(id, index as i32, None, true, 0, 10);
            // An extra house in an admitted scenario needs its native name
            // for snapshot restore. Existing bootstrap names stay intact.
            house.initialize_scenario_name(name);
            house
        });
        assert!(house.is_human(), "retail dock scene's {name} is human");
        house.set_multiplay_passive_for_test(true);
        owners.push(id);
    }
    let mut cells: Vec<(u16, u16)> = sim
        .map
        .resolved_terrain
        .iter()
        .flat_map(|terrain| terrain.iter().map(|cell| (cell.rx, cell.ry)))
        .collect();
    let (sum_x, sum_y) = cells.iter().fold((0_i64, 0_i64), |(x, y), &(rx, ry)| {
        (x + i64::from(rx), y + i64::from(ry))
    });
    let centre = (sum_x / cells.len() as i64, sum_y / cells.len() as i64);
    let reach = |(rx, ry): (u16, u16)| {
        (i64::from(rx) - centre.0).pow(2) + (i64::from(ry) - centre.1).pow(2)
    };
    cells.sort_by_key(|&cell| (reach(cell), cell));
    // Each object takes the cell nearest the map centre at least `cells_out`
    // cells out that admits it; the airfield a site its owner could build on
    // (`BuildingTypeClass::CanPlaceAt @ 0x00464AC0`).
    let airfield_type = rules.object("GAAIRC").expect("GAAIRC");
    let mut spawn = |name: &str, owner: usize, cells_out: i64| {
        let house = sim.interner.resolve(owners[owner]).to_owned();
        for &(rx, ry) in cells
            .iter()
            .filter(|&&cell| reach(cell) >= cells_out * cells_out)
        {
            let site = (rx as i16, ry as i16);
            if name == "GAAIRC"
                && !crate::sim::build_site::can_place_building_at(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    rules,
                    None,
                    airfield_type,
                    site,
                    Some(owners[owner]),
                    None,
                    None,
                )
            {
                continue;
            }
            if let Some(id) = sim.spawn_object(name, &house, rx, ry, 0, rules) {
                return id;
            }
        }
        panic!("no room for {name}")
    };
    let airfield = spawn("GAAIRC", 0, 0);
    let harriers = [spawn("ORCA", 0, 4), spawn("ORCA", 0, 5)];
    let rhino = spawn("HTNK", 1, 18);
    sim.resolve_type_handles(rules);
    Ok(RetailHarrierDockScene {
        runtime: scenario.runtime,
        player: owners[0],
        airfield,
        harriers,
        target: rhino,
    })
}

/// Explicit status-consumer ammo prior. Construction, pending release/debit
/// and rearm use their existing owner methods. These bounded transitions do
/// not substitute for the physical Attack/return/dock production fixture.
/// A "reloading" stage starts the reload clock at frame 0 once the count is
/// installed (`GameEntity::start_reloading_ammo`).
/// Returns (initialized Ammo, current Ammo, pending release).
pub fn install_status_ammo_state(
    entity: &mut crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    stage: &str,
    current: Option<i32>,
) -> (i32, i32, bool) {
    entity.initialize_ammo_from_type(object);
    let ammo = entity.ammo_mut().expect("Foot ammo initialization");
    let initialized = ammo.current();
    match stage {
        "full" | "reloading" => {}
        "depleted" | "rearmed" => {
            ammo.begin_release();
            ammo.consume_release(false);
            if stage == "rearmed" {
                ammo.reload_round();
            }
        }
        _ => panic!("unknown explicit status ammo prior {stage}"),
    }
    if let Some(current) = current {
        ammo.set_current_for_test(current);
    }
    let installed = (initialized, ammo.current(), ammo.release_pending());
    if stage == "reloading" {
        entity.start_reloading_ammo(object, 0);
    }
    installed
}
/// Explicit DrawExtras consumer prior; repair lifecycle tests use ToggleRepair.
pub fn install_status_repair(entity: &mut crate::sim::game_entity::GameEntity, repairing: bool) {
    entity.building.repairing.set_for_test(repairing);
}
