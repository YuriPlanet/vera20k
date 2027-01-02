//! Building placement tests — verifies foundation overlap detection, placement validity,
//! and per-owner placement pool management for the production system.

use super::{
    BuildingPlacementError, ProductionCategory, ProductionPlacement,
    place_production_with_overlays, placement_preview_for_owner_with_overlays,
    ready_buildings_for_owner,
};
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::BuildingUp;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::has_active_radar;
use crate::sim::world::Simulation;

// Re-use test helpers from the main production_tests module.
use super::tests::{
    build_catalog_rules, placement_radius_rules, spawn_structure, stamp_type_foundation,
};

mod refund_log_capture {
    use std::sync::{Mutex, OnceLock};

    static MESSAGES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    struct Logger;

    impl log::Log for Logger {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Warn
        }

        fn log(&self, record: &log::Record<'_>) {
            if self.enabled(record.metadata()) {
                MESSAGES
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(record.args().to_string());
            }
        }

        fn flush(&self) {}
    }

    static LOGGER: Logger = Logger;

    pub(super) fn install() {
        static ONCE: OnceLock<()> = OnceLock::new();
        ONCE.get_or_init(|| {
            let _ = log::set_logger(&LOGGER);
            log::set_max_level(log::LevelFilter::Warn);
        });
    }

    pub(super) fn mark() -> usize {
        MESSAGES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    pub(super) fn messages_since(mark: usize) -> Vec<String> {
        let messages = MESSAGES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        messages[mark.min(messages.len())..].to_vec()
    }
}
use crate::rules::art_data::ArtRegistry;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::mission::MissionType;
use crate::sim::world::cost_of;

fn stock_refinery_completion_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=Soviet\n[InfantryTypes]\n\
         [VehicleTypes]\n\
         0=CMIN\n\
         1=HARV\n\
         2=BLOCKER\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         0=GACNST\n\
         1=NACNST\n\
         2=GAREFN\n\
         3=NAREFN\n\
         4=NAINDP\n\
         [GACNST]\nOwner=Americans,Alliance,Russians,Soviet\n\
         Factory=BuildingType\n\
         [NACNST]\nOwner=Americans,Alliance,Russians,Soviet\n\
         Factory=BuildingType\n\
         [GAREFN]\nOwner=Americans,Alliance,Russians,Soviet\nStrength=1000\n\
         Refinery=yes\nDockUnload=yes\n\
         FreeUnit=CMIN\n\
         [NAREFN]\nOwner=Americans,Alliance,Russians,Soviet\nStrength=1000\n\
         Refinery=yes\nDockUnload=yes\n\
         FreeUnit=HARV\n\
         [CMIN]\n\
         SpeedType=Track\n\
         Harvester=yes\n\
         Dock=GAREFN\n\
         Cost=1400\n\
         Speed=4\n\
         Storage=20\n\
         [HARV]\n\
         Harvester=yes\n\
         Dock=NAREFN\n\
         Cost=1400\n\
         Speed=4\n\
         Storage=20\n\
         [BLOCKER]\n\
         Cost=1\n\
         Speed=0\n\
         [NAINDP]\n\
         Strength=1000\n\
         FactoryPlant=yes\n\
         UnitsCostBonus=.75\n[Clear]\nBuildable=yes\n",
    );
    let art_ini = IniFile::from_str(
        "[GACNST]\n\
         Foundation=4x4\n\
         [NACNST]\n\
         Foundation=4x4\n\
         [GAREFN]\n\
         Foundation=4x3\n\
         [NAREFN]\n\
         Foundation=4x3\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini)
        .expect("stock refinery completion rules should parse");
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art_ini));
    rules
}

fn ready_and_place(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    rx: u16,
    ry: u16,
) -> u64 {
    ready_building(sim, rules, owner, type_id);
    let owner_id = sim.interner.intern(owner);
    let type_ref = sim.interner.get(type_id).expect("ready type interned");
    assert!(place_building(sim, rules, owner, type_id, (rx, ry), None));
    sim.substrate
        .entities
        .values()
        .find(|entity| {
            entity.owner() == owner_id
                && entity.type_ref() == type_ref
                && entity.position.rx() == rx
                && entity.position.ry() == ry
                && entity.category().is_structure()
        })
        .map(|entity| entity.stable_id())
        .expect("placed building should exist")
}

fn set_ticks_until_completion(sim: &mut Simulation, stable_id: u64, ticks: u16) {
    let now = sim.session.binary_frame() as i32;
    let (building, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(stable_id)
        .expect("placed building should have BuildingUp");
    let (stage, mission) = hot.stage_and_mission_mut();
    assert!(
        building.building_up(*mission),
        "placed building should have BuildingUp"
    );
    building.install_building_up(
        stage,
        mission,
        BuildingUp::completing_in_ticks(i32::from(ticks), now),
        now,
    );
}

fn block_building_foundation(
    path_grid: &mut PathGrid,
    rules: &RuleSet,
    type_id: &str,
    rx: u16,
    ry: u16,
) {
    let foundation = &rules
        .object(type_id)
        .expect("building rules should exist")
        .foundation;
    let (width, height) = foundation.dimensions();
    for y in ry..ry + height {
        for x in rx..rx + width {
            path_grid.set_blocked(x, y, true);
        }
    }
}

fn unit_ids(sim: &Simulation, owner: &str, type_id: &str) -> Vec<u64> {
    sim.substrate
        .entities
        .values()
        .filter(|entity| {
            entity.category().is_unit()
                && sim
                    .interner
                    .resolve(entity.owner())
                    .eq_ignore_ascii_case(owner)
                && sim
                    .interner
                    .resolve(entity.type_ref())
                    .eq_ignore_ascii_case(type_id)
        })
        .map(|entity| entity.stable_id())
        .collect()
}

/// The nearby-cell search's candidate pool for the stock 4x3 refinery fixture
/// below, in the search's own visit order.
///
/// The search is seeded from the building's NORTH-WEST footprint cell — (20,20)
/// here — and walks square Chebyshev rings: segment 1 emits North then South for
/// `d = -r..=r`, segment 2 emits West then East for the interior rows. Ring 0 is
/// the seed itself, which the refinery occupies. On ring 1 the three cells that
/// fall on the 4x3 footprint — (20,21), (21,21) and (21,20) — are refused for the
/// same reason, leaving these five in this order. The fixture grid is flat, so
/// every survivor classifies as a direct candidate and the per-ring early-out
/// stops collection at ring 1: this list IS the pool the frame-counter modulo
/// indexes, not merely a subset of it.
///
/// Not parity: the search takes the arguments OnConstructionComplete pushes
/// (instruction reading) through the shared search port, but no native run of
/// this scene has derived the landing cell. These tests ratchet the mechanism
/// (seed, ring order, occupancy, frame-counter selection), not gamemd's cell.
const STOCK_4X3_FALLBACK_POOL: [(u16, u16); 5] = [(19, 19), (19, 21), (20, 19), (21, 19), (19, 20)];

/// [`complete_stock_allied_refinery`] on clear ground that `override_cell`
/// edits; also returns whether the completion tick reported a spawn.
fn complete_stock_allied_refinery_on(
    start_frame: u32,
    extra_blockers: &[(u16, u16)],
    override_cell: impl FnMut(&mut ResolvedTerrainCell),
) -> (Simulation, u64, bool) {
    let mut sim = placement_sim();
    sim.session.set_binary_frame_for_test(start_frame);
    let rules = stock_refinery_completion_rules();
    let mut grid = PathGrid::new(64, 64);
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 14, 20);
    let refinery_id = ready_and_place(&mut sim, &rules, "Americans", "GAREFN", 20, 20);
    block_building_foundation(&mut grid, &rules, "GAREFN", 20, 20);
    for &(rx, ry) in extra_blockers {
        sim.spawn_object("BLOCKER", "Russians", rx, ry, 0, &rules)
            .expect("fixture blocker should spawn");
    }
    install_refinery_test_terrain_on(&mut sim, override_cell);
    set_ticks_until_completion(&mut sim, refinery_id, 1);

    let completion = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    (sim, refinery_id, completion.spawned_entities)
}

fn resolved_clear_grid_with_override(
    width: u16,
    height: u16,
    mut override_cell: impl FnMut(&mut ResolvedTerrainCell),
) -> ResolvedTerrainGrid {
    let clear_speed_costs = SpeedCostProfile {
        float: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        ..crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS
    };
    crate::map::resolved_terrain::test_grid(width, height, |rx, ry| {
        let mut cell = ResolvedTerrainCell {
            speed_costs: clear_speed_costs,
            base_speed_costs: clear_speed_costs,
            ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
        };
        override_cell(&mut cell);
        cell
    })
}

/// A Simulation on 64x64 clear ground inside the playfield, the MapClass
/// inputs placement always reads.
fn placement_sim() -> Simulation {
    let mut sim = Simulation::new();
    install_refinery_test_terrain(&mut sim);
    sim
}

/// Install the MapClass inputs that active UnitClass::Unlimbo and the
/// FreeUnit searches always see: the playfield, the Map Size, the cells and
/// their zones. Blocker fixtures are inserted before this call so they model
/// objects already occupying the bay rather than a second constructor
/// placement.
fn install_refinery_test_terrain(sim: &mut Simulation) {
    install_refinery_test_terrain_on(sim, |_| {});
}

fn install_refinery_test_terrain_on(
    sim: &mut Simulation,
    override_cell: impl FnMut(&mut ResolvedTerrainCell),
) {
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -100,
        off_100: -100,
        off_104: 200,
        off_108: 200,
    }));
    sim.set_playfield_size_height_for_test(Some(64));
    let terrain = resolved_clear_grid_with_override(64, 64, override_cell);
    sim.map.zone_grid = Some(
        crate::sim::pathfinding::test_support::ZoneGrid::build_with_terrain(
            &PathGrid::from_resolved_terrain(&terrain),
            &terrain,
            &[],
            64,
            64,
        )
        .into(),
    );
    sim.map.resolved_terrain = Some(terrain);
}

fn build_off_ally_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=Soviet\n[InfantryTypes]\n\
         [VehicleTypes]\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         0=GACNST\n\
         1=GAPOWR\n\
         [GACNST]\nOwner=Americans,Alliance,Russians,Soviet\n\
         Strength=1000\n\
         Armor=wood\n\
         Foundation=2x2\n\
         BaseNormal=yes\n\
         Factory=BuildingType\n\
         EligibileForAllyBuilding=yes\n\
         [GAPOWR]\nOwner=Americans,Alliance,Russians,Soviet\n\
         Strength=750\n\
         Armor=wood\n\
         Foundation=2x2\n\
         Adjacent=0\n[Clear]\nBuildable=yes\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[GACNST]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n"),
    )
    .expect("BuildOffAlly placement rules and ART should parse")
}

fn mark_allied(sim: &mut Simulation, a: &str, b: &str) {
    let a = a.to_ascii_uppercase();
    let b = b.to_ascii_uppercase();
    sim.house_alliances_mut_for_test()
        .entry(a.clone())
        .or_default()
        .insert(b.clone());
    sim.house_alliances_mut_for_test()
        .entry(b)
        .or_default()
        .insert(a);
}

fn ready_building(sim: &mut Simulation, rules: &RuleSet, owner: &str, type_id: &str) {
    let owner_id = sim.interner.intern(owner);
    let type_id = sim.interner.intern(type_id);
    super::complete_held_building_for_test(sim, rules, owner_id, type_id);
}

/// Place `owner`'s ready `type_id` at `cell` through Place_Production.
fn place_building(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    cell: (u16, u16),
    overlays: Option<&OverlayTypeRegistry>,
) -> bool {
    place_production_with_overlays(
        sim,
        rules,
        owner,
        ProductionPlacement::Building {
            type_id: type_id.into(),
            cell,
        },
        overlays,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .is_ok()
}

/// The placement cursor's preview of `owner`'s `type_id` at `cell`.
fn preview_at(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    cell: (u16, u16),
    overlays: Option<&OverlayTypeRegistry>,
) -> super::BuildingPlacementPreview {
    placement_preview_for_owner_with_overlays(sim, rules, owner, type_id, cell.0, cell.1, overlays)
        .expect("a known building type has a preview")
}

/// A PLACE event for `owner`'s ready `type_id` at `cell`, executing on `tick`.
fn place_event(
    owner: crate::sim::intern::InternedId,
    type_id: crate::sim::intern::InternedId,
    (rx, ry): (u16, u16),
    tick: u64,
) -> CommandEnvelope {
    CommandEnvelope::new(owner, tick, Command::PlaceReadyBuilding { type_id, rx, ry })
}

fn stock_power_contract_rules() -> RuleSet {
    let fixture = IniFile::from_str(
        "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=Soviet\n[InfantryTypes]\n\
         [VehicleTypes]\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         0=GACNST\n\
         1=GAPOWR\n\
         2=AMRADR\n\
         [GACNST]\nOwner=Americans,Alliance,Russians,Soviet\n\
         Strength=1000\n\
         Armor=concrete\n\
         Adjacent=2\n\
         Power=0\n\
         Factory=BuildingType\n\
         [GAPOWR]\nOwner=Americans,Alliance,Russians,Soviet\n\
         TechLevel=1\n\
         BuildCat=Power\n\
         Strength=750\n\
         Armor=wood\n\
         Adjacent=2\n\
         Power=200\n\
         [AMRADR]\nOwner=Americans,Alliance,Russians,Soviet\n\
         TechLevel=1\n\
         BuildCat=Tech\n\
         Strength=600\n\
         Armor=steel\n\
         Adjacent=2\n\
         Power=-50\n\
         Radar=yes\n[Clear]\nBuildable=yes\n",
    );
    RuleSet::from_ini(&fixture).expect("stock power-contract fixture should parse")
}

#[test]
fn a_completed_building_waits_in_its_factory_for_placement() {
    let mut sim = placement_sim();
    let rules = build_catalog_rules();

    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    let americans = sim.interner.intern("Americans");
    let gacnst = sim.interner.intern("GACNST");
    super::house_for_test(&mut sim.interner, &mut sim.houses, "Americans")
        .economy_mut()
        .set_credits_for_test(50_000);
    let built_before = sim.houses[&americans].stats().built();
    // Arm the Building build in the registry and complete it; the Strip's
    // publish then announces the held building once.
    super::tests::arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "GACNST",
        ProductionCategory::Building,
        1,
    );
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(americans, ProductionCategory::Building)
    );

    super::publish_production_changes_for_tests(&mut sim, &rules, americans);
    let held = sim
        .production
        .factories()
        .view(americans, ProductionCategory::Building)
        .expect("completed building remains held by its Factory");
    assert!(held.complete_object().is_some());
    assert!(held.object.and_then(|object| object.entity_id).is_some());
    assert_eq!(
        ready_buildings_for_owner(&sim.interner, &sim.production, &rules, "Americans")
            .into_iter()
            .map(|item| item.type_id)
            .collect::<Vec<_>>(),
        vec![gacnst]
    );
    let held_id = held.object.unwrap().entity_id.unwrap();
    let rng = sim.scenario_rng.logical_state();
    for _ in 0..3 {
        super::publish_production_changes_for_tests(&mut sim, &rules, americans);
    }
    // Record_Last_Built waits for the placement (`0x004FB4B7`).
    assert_eq!(sim.houses[&americans].stats().built(), built_before);
    assert_eq!(
        super::lifecycle_tests::held_id(&sim, americans, ProductionCategory::Building),
        held_id
    );
    assert_eq!(
        ready_buildings_for_owner(&sim.interner, &sim.production, &rules, "Americans")
            .into_iter()
            .map(|item| item.type_id)
            .collect::<Vec<_>>(),
        vec![gacnst]
    );
    assert_eq!(sim.sound_events.iter().filter(|event| matches!(event, crate::sim::world::SimSoundEvent::BuildingComplete { owner, .. } if *owner == americans)).count(), 1);
    assert_eq!(sim.scenario_rng.logical_state(), rng);
}

/// A second PLACE of one ready building in the same frame (a same-team player
/// placed that product first) has nothing left to hold or retry. It must
/// resolve the pending foundation, or its red cells stay marked on the terrain.
#[test]
fn a_second_place_of_one_ready_building_resolves_the_pending_foundation() {
    let mut sim = placement_sim();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let rules = stock_power_contract_rules();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    let americans = sim.interner.intern("Americans");

    ready_building(&mut sim, &rules, "Americans", "GAPOWR");
    let before = sim.lifecycle_outputs.as_slice().len();

    assert!(place_building(
        &mut sim,
        &rules,
        "Americans",
        "GAPOWR",
        (12, 10),
        None
    ));
    assert!(!place_building(
        &mut sim,
        &rules,
        "Americans",
        "GAPOWR",
        (12, 10),
        None
    ));

    let placement: Vec<_> = sim.lifecycle_outputs.as_slice()[before..]
        .iter()
        .copied()
        .filter(|fact| {
            matches!(
                fact,
                crate::sim::world::LifecycleOutput::BuildingPlacementSucceeded { .. }
                    | crate::sim::world::LifecycleOutput::BuildingPlacementRefused { .. }
            )
        })
        .collect();
    assert_eq!(
        placement,
        vec![
            crate::sim::world::LifecycleOutput::BuildingPlacementSucceeded { owner: americans },
            crate::sim::world::LifecycleOutput::BuildingPlacementRefused {
                owner: americans,
                category: ProductionCategory::Building,
                cell: (12, 10),
            },
        ]
    );
}

/// Mobile unit PLACE refusals (including duplicate shared-House auto-exit
/// `PlaceRecord`s at `(0, 0)`) and sentinel-cell building PLACE refusals must
/// never emit `BuildingPlacementRefused` or disturb active building placement.
#[test]
fn mobile_and_sentinel_not_ready_places_never_emit_building_placement_refused() {
    let mut sim = placement_sim();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let rules = stock_power_contract_rules();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    let before = sim.lifecycle_outputs.as_slice().len();

    for category in [ProductionCategory::Infantry, ProductionCategory::Vehicle] {
        let res = place_production_with_overlays(
            &mut sim,
            &rules,
            "Americans",
            ProductionPlacement::Mobile { category },
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(res, Err(crate::sim::command::CommandRefusal::NotReady));
    }

    for sentinel in [(0, 0), (u16::MAX, u16::MAX)] {
        let res = place_production_with_overlays(
            &mut sim,
            &rules,
            "Americans",
            ProductionPlacement::Building {
                type_id: "GAPOWR".into(),
                cell: sentinel,
            },
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(res, Err(crate::sim::command::CommandRefusal::NotReady));
    }

    let refused_count = sim.lifecycle_outputs.as_slice()[before..]
        .iter()
        .filter(|fact| {
            matches!(
                fact,
                crate::sim::world::LifecycleOutput::BuildingPlacementRefused { .. }
            )
        })
        .count();
    assert_eq!(refused_count, 0);
}

/// When no active Construction Yard exists at execution time (`object_find_factory`
/// returns `None`, e.g. yard selling or lost), PLACE returns `CannotPlace` early
/// without Unlimbo or retry and must still emit `BuildingPlacementRefused` so
/// the saved pending foundation drops its cells while the ready object stays held.
#[test]
fn missing_construction_yard_emits_building_placement_refused() {
    let mut sim = placement_sim();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let rules = stock_power_contract_rules();
    let americans = sim.interner.intern("Americans");
    ready_building(&mut sim, &rules, "Americans", "GAPOWR");
    let before = sim.lifecycle_outputs.as_slice().len();

    let res = place_production_with_overlays(
        &mut sim,
        &rules,
        "Americans",
        ProductionPlacement::Building {
            type_id: "GAPOWR".into(),
            cell: (12, 10),
        },
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(res, Err(crate::sim::command::CommandRefusal::CannotPlace));

    let refused: Vec<_> = sim.lifecycle_outputs.as_slice()[before..]
        .iter()
        .copied()
        .filter(|fact| {
            matches!(
                fact,
                crate::sim::world::LifecycleOutput::BuildingPlacementRefused { .. }
            )
        })
        .collect();
    assert_eq!(
        refused,
        vec![
            crate::sim::world::LifecycleOutput::BuildingPlacementRefused {
                owner: americans,
                category: ProductionCategory::Building,
                cell: (12, 10),
            }
        ]
    );
    assert!(
        sim.production
            .factories()
            .view(americans, ProductionCategory::Building)
            .and_then(|f| f.complete_object())
            .is_some(),
        "held building remains ready in factory"
    );
}

#[test]
fn stock_gapowr_placement_restores_power_and_radar_during_buildup() {
    let mut sim = placement_sim();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let rules = stock_power_contract_rules();
    let grid = PathGrid::new(64, 64);

    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "AMRADR", 10, 14);

    let americans = sim.interner.intern("Americans");
    let gapowr = sim.interner.intern("GAPOWR");

    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    let outage = sim
        .power_states
        .get(&americans)
        .expect("stock radar house should have derived power state");
    assert_eq!(outage.total_output(), 0);
    assert_eq!(outage.total_drain(), 50);
    assert!(outage.is_low_power());
    assert!(
        !has_active_radar(sim.power_states.as_map(), americans),
        "stock American radar must be offline during house low power"
    );

    ready_building(&mut sim, &rules, "Americans", "GAPOWR");
    let place = place_event(americans, gapowr, (12, 10), sim.session.tick() + 1);

    let tick = sim.advance_tick(&[place], Some(&rules), Some(&grid), None, 67);
    assert_eq!(tick.executed_commands, 1);

    let (_, placed, placed_hot) = sim
        .substrate
        .entities
        .iter_with_hot()
        .find(|(_, entity, _)| {
            entity.owner() == americans
                && entity.type_ref() == gapowr
                && entity.position.rx() == 12
                && entity.position.ry() == 10
        })
        .expect("production command should place stock GAPOWR");
    assert!(
        placed.building_up(placed_hot.mission()),
        "power recovery must occur while the placement buildup is still active"
    );

    // Native Unlimbo requests a house power reassessment, but exact event-vs-
    // House update ordering within the placement command frame remains
    // unverified. Advance to the next guaranteed assessment while buildup is
    // still active rather than certifying an unsupported one-frame claim.
    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    assert!(
        sim.substrate
            .entities
            .iter_with_hot()
            .any(|(_, entity, hot)| {
                entity.owner() == americans
                    && entity.type_ref() == gapowr
                    && entity.building_up(hot.mission())
            }),
        "GAPOWR must still be in its visible buildup during reassessment"
    );

    let recovered = sim
        .power_states
        .get(&americans)
        .expect("post-placement tick should reassess stock power");
    assert_eq!(recovered.total_output(), 200);
    assert_eq!(recovered.total_drain(), 50);
    assert!(!recovered.is_low_power());
    assert!(
        has_active_radar(sim.power_states.as_map(), americans),
        "existing stock American radar should recover while GAPOWR is building up"
    );
}

/// Ares 3.0 BuildingClass_Place_SkipFreeUnits (10036860, hook 0x446AAF): a
/// refinery opened again, as ChronoWarp puts one back with +6E4 clear,
/// delivers no second FreeUnit.
#[test]
fn ares_free_unit_comes_from_the_first_opening_only() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut sim = placement_sim();
    let rules = stock_refinery_completion_rules();
    let mut grid = PathGrid::new(64, 64);
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 14, 20);
    let refinery_id = ready_and_place(&mut sim, &rules, "Americans", "GAREFN", 20, 20);
    block_building_foundation(&mut grid, &rules, "GAREFN", 20, 20);
    install_refinery_test_terrain(&mut sim);
    set_ticks_until_completion(&mut sim, refinery_id, 1);
    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    assert_eq!(unit_ids(&sim, "Americans", "CMIN").len(), 1);
    sim.substrate
        .entities
        .get_mut(refinery_id)
        .unwrap()
        .building_art
        .clear_actually_placed();
    sim.grand_opening(
        refinery_id,
        false,
        false,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        sim.substrate
            .entities
            .get(refinery_id)
            .unwrap()
            .building_art
            .actually_placed()
    );
    assert_eq!(unit_ids(&sim, "Americans", "CMIN").len(), 1);
}

/// OnConstructionComplete's searches push SpeedType 2, Wheel (`0x00446CC0`,
/// `0x00446E03`), not the free unit's own. Ground a Wheel unit crosses but a
/// Track unit cannot therefore stays a candidate: when the frame modulo
/// picks it, the Track CMIN's own Can_Enter_Cell refuses it on both
/// searches and the house is refunded (`0x00446E71..0x00446E8F`); on every
/// other frame the CMIN lands on the stock pool as before.
#[test]
fn free_unit_search_asks_wheel_ground_whatever_the_free_units_speed_type() {
    const WHEEL_ONLY: (u16, u16) = (19, 19);
    for frame in 0..(STOCK_4X3_FALLBACK_POOL.len() as u32 * 2) {
        let (sim, _, spawned) = complete_stock_allied_refinery_on(frame, &[], |cell| {
            if (cell.rx, cell.ry) == WHEEL_ONLY {
                cell.speed_costs.track =
                    Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
                cell.base_speed_costs.track =
                    Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
            }
        });
        let pick = STOCK_4X3_FALLBACK_POOL[(frame as usize) % STOCK_4X3_FALLBACK_POOL.len()];
        let cmin_ids = unit_ids(&sim, "Americans", "CMIN");
        if pick == WHEEL_ONLY {
            assert!(
                !spawned && cmin_ids.is_empty(),
                "frame {frame}: the Wheel-only pick is refused and refunded"
            );
            continue;
        }
        assert!(spawned, "frame {frame}");
        assert_eq!(cmin_ids.len(), 1, "frame {frame}: the FreeUnit is placed");
        let miner = sim.substrate.entities.get(cmin_ids[0]).unwrap();
        assert_eq!(
            (miner.position.rx(), miner.position.ry()),
            pick,
            "frame {frame}"
        );
    }
}

#[test]
fn refinery_refund_warning_names_a_repeated_house_by_its_stored_name() {
    use crate::sim::house_state::HouseState;
    use crate::util::native_x87::NativeF32Bits;

    refund_log_capture::install();
    let mut sim = placement_sim();
    let rules = stock_refinery_completion_rules();
    sim.session.set_binary_frame_for_test(0);
    let country = sim.interner.intern("Americans");
    let duplicate = sim.interner.intern("\0HOUSE:7:RefundOwner");
    let mut house = HouseState::new(duplicate, 0, Some(country), true, 5000, 10);
    house.initialize_scenario_name("RefundOwner");
    sim.houses_mut_for_test().register(house);
    let owner = sim.interner.resolve(duplicate).to_owned();
    let marker = refund_log_capture::mark();
    let mut grid = PathGrid::new(64, 64);
    spawn_structure(&mut sim, &rules, 1, &owner, "GACNST", 14, 20);
    let refinery_id = ready_and_place(&mut sim, &rules, &owner, "GAREFN", 20, 20);
    block_building_foundation(&mut grid, &rules, "GAREFN", 20, 20);
    // Every Wheel candidate is impassable for the Track free unit, so the
    // primary cell and both fallback searches refuse it and it is refunded.
    install_refinery_test_terrain_on(&mut sim, |cell| {
        cell.speed_costs.track = Some(NativeF32Bits::POSITIVE_ZERO);
        cell.base_speed_costs.track = Some(NativeF32Bits::POSITIVE_ZERO);
    });
    set_ticks_until_completion(&mut sim, refinery_id, 1);
    let completion = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    assert!(!completion.spawned_entities);
    assert!(unit_ids(&sim, &owner, "CMIN").is_empty());
    let warning = refund_log_capture::messages_since(marker)
        .into_iter()
        .find(|line| {
            // Other tests of this process log the same refusal.
            line.contains("could not place free unit") && line.contains("RefundOwner")
        })
        .expect("refused free unit must log its refund");
    assert!(warning.contains("refunded"), "{warning}");
    assert!(warning.contains("to RefundOwner"), "{warning}");
    assert!(
        !warning.contains("HOUSE:") && !warning.contains('\0'),
        "{warning}"
    );
    assert_eq!(sim.house_display_name(duplicate), "RefundOwner");
}

#[test]
fn place_ready_building_requires_base_normal_provider_within_adjacent_range() {
    let rules = placement_radius_rules();

    let mut sim = placement_sim();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    // Display4A8FC5 queries the actually marked Building in each ring cell.
    // The raw helper starts with a 1x1 footprint; install fixed ART before
    // remarking the provider, as construction does before Building Mark.
    sim.remove_entity_occupancy(1);
    stamp_type_foundation(&mut sim, &rules, 1);
    assert!(sim.mark_entity_put(1, crate::sim::world::UninitContext::new(&rules)));
    assert_eq!(
        sim.occupancy().first_building_on_layer(
            11,
            10,
            crate::sim::movement::locomotor::MovementLayer::Ground
        ),
        Some(1),
        "the ART footprint's east cell must actually contain the provider"
    );
    ready_building(&mut sim, &rules, "Americans", "GAPOWR");

    let placed = place_building(&mut sim, &rules, "Americans", "GAPOWR", (12, 10), None);
    assert!(placed);

    let mut far_sim = placement_sim();
    spawn_structure(&mut far_sim, &rules, 1, "Americans", "GACNST", 10, 10);
    far_sim.remove_entity_occupancy(1);
    stamp_type_foundation(&mut far_sim, &rules, 1);
    assert!(far_sim.mark_entity_put(1, crate::sim::world::UninitContext::new(&rules)));
    ready_building(&mut far_sim, &rules, "Americans", "GAPOWR");
    // GAPOWR has Adjacent=0: its expanded ring at (20,10) cannot reach
    // the yard's marked 2x2 footprint at (10,10).
    let placed = place_building(&mut far_sim, &rules, "Americans", "GAPOWR", (20, 10), None);
    assert!(!placed);
}

#[test]
fn build_area_origin_cells_match_the_placement_proximity_query() {
    let rules = placement_radius_rules();
    let mut sim = placement_sim();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "GACNST", 14, 10);
    for provider in [1, 2] {
        sim.remove_entity_occupancy(provider);
        stamp_type_foundation(&mut sim, &rules, provider);
        assert!(sim.mark_entity_put(provider, crate::sim::world::UninitContext::new(&rules)));
    }
    let owner = sim.interner.get("Americans").unwrap();
    let obj = rules.object("GAPOWR").unwrap();
    let origins: std::collections::BTreeSet<_> = sim
        .build_area_origin_cells(&rules, owner, obj)
        .into_iter()
        .collect();
    assert!(origins.contains(&(12, 10)), "overlapping areas merge");
    assert!(
        !origins.contains(&(10, 10)),
        "the provider footprint is excluded"
    );
    assert!(!origins.contains(&(20, 10)));
    for ry in 4..=22 {
        for rx in 4..=24 {
            assert_eq!(
                origins.contains(&(rx, ry)),
                sim.is_within_build_area(&rules, "Americans", obj, rx, ry),
                "origin ({rx}, {ry})"
            );
        }
    }
}

#[test]
fn build_area_perimeter_cells_include_the_whole_foundation() {
    let rules = placement_radius_rules();
    let mut sim = placement_sim();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    sim.remove_entity_occupancy(1);
    stamp_type_foundation(&mut sim, &rules, 1);
    assert!(sim.mark_entity_put(1, crate::sim::world::UninitContext::new(&rules)));
    let owner = sim.interner.get("Americans").unwrap();
    let obj = rules.object("GAPOWR").unwrap();
    let origins = sim.build_area_origin_cells(&rules, owner, obj);
    let southern_origin = origins
        .iter()
        .copied()
        .max_by_key(|&(_, ry)| ry)
        .expect("a provider admits origins");
    let (width, height) = obj.foundation.dimensions();
    assert!(height > 1, "GAPOWR must exercise a multi-row foundation");
    let bottom_right = (
        southern_origin.0 + width - 1,
        southern_origin.1 + height - 1,
    );
    assert!(
        !origins.contains(&bottom_right),
        "the origin grid stops above the southern foundation edge"
    );

    let terrain = sim.resolved_terrain().unwrap();
    let area: std::collections::BTreeSet<_> = crate::sim::production::build_area_foundation_cells(
        obj,
        &origins,
        terrain.width(),
        terrain.height(),
    )
    .into_iter()
    .collect();
    assert!(
        area.contains(&bottom_right),
        "the perimeter must include the southernmost foundation's bottom row"
    );
}

#[test]
fn build_area_foundation_cells_keep_custom_shapes_and_map_edges() {
    let rules = placement_radius_rules();
    let obj = rules.object("GAPOWR").unwrap();
    assert_eq!(
        crate::sim::production::build_area_foundation_cells(obj, &[(62, 62)], 64, 64),
        vec![(62, 62), (62, 63), (63, 62), (63, 63)],
        "a foundation at the map edge is clipped to the map"
    );
    assert_eq!(
        crate::sim::production::build_area_foundation_cells(obj, &[(63, 63)], 64, 64),
        vec![(63, 63)],
        "cells beyond the map are not part of the perimeter"
    );

    let row = crate::rules::foundation::custom_tests::native_rows()
        .into_iter()
        .find(|row| row["name"] == "sparse_holes")
        .unwrap();
    let rules = crate::rules::foundation::custom_tests::rules(&row);
    let obj = rules.object("CUSTOM_TEST").unwrap();
    assert_eq!(
        crate::sim::production::build_area_foundation_cells(obj, &[(10, 10)], 64, 64),
        vec![(9, 10), (10, 10), (10, 11), (11, 11)],
        "a custom foundation keeps its holes rather than filling its bounding box"
    );
}

#[test]
fn wall_preview_hides_the_connecting_line_when_the_origin_is_blocked() {
    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n[BuildingTypes]\n0=GACNST\n1=GAWALL\n\
         [OverlayTypes]\n0=GAWALL\n[Clear]\nBuildable=yes\n\
         [GACNST]\nOwner=Americans\nFactory=BuildingType\nStrength=1000\nBaseNormal=yes\n\
         [GAWALL]\nOwner=Americans\nWall=yes\nGuardRange=5\nAdjacent=2\nStrength=300\n",
    );
    let art =
        IniFile::from_str("[GACNST]\nFoundation=2x2\n[GAWALL]\nFoundation=1x1\nToOverlay=GAWALL\n");
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let registry = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let mut sim = placement_sim();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    ready_building(&mut sim, &rules, "Americans", "GAWALL");
    let owner = sim.interner.get("Americans").unwrap();
    let wall = registry.id_for_name("GAWALL").unwrap();
    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(64, 64);
    overlays.place_owned_wall(6, 10, wall, 0, owner);
    sim.map.overlay_grid = Some(overlays);

    // Both cursor positions face the same wall across clear ground. The yard
    // occupies (10, 10), one cell east of the valid placement.
    for (x, valid) in [(9, true), (10, false), (9, true)] {
        let preview = preview_at(
            &sim,
            &rules,
            "Americans",
            "GAWALL",
            (x, 10),
            Some(&registry),
        );
        assert!(preview.in_build_area);
        assert_eq!(preview.valid, valid);
        let [origin] = preview.cells.as_slice() else {
            panic!("expected one wall marker")
        };
        assert_eq!((origin.coord, origin.valid), ((x, 10), valid));
        let line: Vec<_> = preview
            .wall_autofill_cells
            .iter()
            .map(|cell| (cell.coord, cell.valid))
            .collect();
        if valid {
            assert_eq!(line, [((8, 10), true), ((7, 10), true)]);
        } else {
            assert_eq!(
                preview.reason,
                Some(BuildingPlacementError::OverlapsStructure)
            );
            assert!(line.is_empty());
        }
    }
    assert!(!place_building(
        &mut sim,
        &rules,
        "Americans",
        "GAWALL",
        (10, 10),
        Some(&registry)
    ));
}

#[test]
fn shrouded_placement_markers_require_proximity_and_a_resolved_to_tile() {
    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n\
         [BuildingTypes]\n0=GACNST\n1=MORPH\n2=UNRESOLVED\n3=GAPOWR\n4=UPGRADE\n\
         [GACNST]\nOwner=Americans\nStrength=1000\nFactory=BuildingType\nBaseNormal=yes\n\
         [MORPH]\nOwner=Americans\nStrength=100\nAdjacent=0\nToTile=SOURCE01\n\
         [UNRESOLVED]\nOwner=Americans\nStrength=100\nAdjacent=0\nToTile=ABSENT\n\
         [GAPOWR]\nOwner=Americans\nStrength=100\nAdjacent=0\nUpgrades=1\n\
         [UPGRADE]\nOwner=Americans\nStrength=100\nAdjacent=0\nToTile=SOURCE01\n\
         PowersUpBuilding=GAPOWR\nPowersUpToLevel=1\n\
         [Clear]\nBuildable=yes\n",
    );
    let art = IniFile::from_str(
        "[GACNST]\nFoundation=1x1\n[MORPH]\nFoundation=1x1\n\
         [UNRESOLVED]\nFoundation=1x1\n[GAPOWR]\nFoundation=1x1\n[UPGRADE]\nFoundation=1x1\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let near = (11, 10);
    let far = (20, 10);
    let host = (40, 40);
    for (type_id, cell, in_range, tile_resolved, upgrade_host) in [
        ("MORPH", near, true, true, false),
        ("MORPH", far, false, true, false),
        ("UNRESOLVED", near, true, false, false),
        ("GAPOWR", near, true, false, false),
        ("UPGRADE", host, false, true, true),
    ] {
        let mut sim = placement_sim();
        crate::map::resolved_terrain::install_clear_test_catalog(
            sim.map.resolved_terrain.as_mut().unwrap(),
            0,
        );
        spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
        spawn_structure(&mut sim, &rules, 2, "Americans", "GAPOWR", host.0, host.1);
        ready_building(&mut sim, &rules, "Americans", type_id);
        let viewer = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(viewer));
        sim.fog = crate::sim::vision::FogState::new(64, 64);
        sim.fog.ensure_viewer(viewer);
        let query = crate::map::resolved_terrain::NativeCellQuery::isolated(
            sim.resolved_terrain().unwrap(),
        );
        assert!(crate::sim::vision::cell_is_shrouded(
            &sim.fog, &query, viewer, cell
        ));

        let preview = preview_at(&sim, &rules, "Americans", type_id, cell, None);
        let obj = rules.object(type_id).unwrap();
        assert_eq!(
            sim.is_within_build_area(&rules, "Americans", obj, cell.0, cell.1),
            in_range,
            "{type_id} at {cell:?}"
        );
        assert_eq!(
            preview.in_build_area,
            in_range || upgrade_host,
            "{type_id} at {cell:?}"
        );
        assert_eq!(
            preview.foundation_visible, tile_resolved,
            "{type_id} at {cell:?}"
        );
        assert_eq!(preview.cells.len(), 1);
        assert_eq!(preview.cells[0].coord, cell);
        assert_eq!(
            preview.cells[0].valid,
            in_range && tile_resolved,
            "{type_id} at {cell:?}"
        );
        // The fixture's clear tile is non-Morphable. The green marker can
        // bypass that check on shrouded ground while placement still blocks.
        // A compatible upgrade host independently admits placement.
        if upgrade_host {
            assert!(preview.valid);
        } else {
            assert_eq!(preview.reason, Some(BuildingPlacementError::BlockedTerrain));
        }
    }
}

#[test]
fn base_normal_false_structures_do_not_extend_build_area() {
    let mut sim = placement_sim();
    let rules = placement_radius_rules();

    spawn_structure(&mut sim, &rules, 1, "Americans", "GAGAP", 10, 10);
    // PLACE needs this house's yard; keep it far from the gap generator, so
    // only GAGAP could cover (12,10).
    spawn_structure(&mut sim, &rules, 2, "Americans", "GACNST", 50, 50);
    for provider in [1, 2] {
        sim.remove_entity_occupancy(provider);
        stamp_type_foundation(&mut sim, &rules, provider);
        assert!(sim.mark_entity_put(provider, crate::sim::world::UninitContext::new(&rules)));
    }
    let owner = sim.interner.get("Americans").unwrap();
    let obj = rules.object("GAPOWR").unwrap();
    let origins: std::collections::BTreeSet<_> = sim
        .build_area_origin_cells(&rules, owner, obj)
        .into_iter()
        .collect();
    assert!(!origins.contains(&(12, 10)), "BaseNormal=no lends no area");
    assert!(
        origins.contains(&(52, 50)),
        "the real yard still lends area"
    );
    ready_building(&mut sim, &rules, "Americans", "GAPOWR");

    let preview = preview_at(&sim, &rules, "Americans", "GAPOWR", (12, 10), None);
    assert_eq!(preview.reason, Some(BuildingPlacementError::OutOfBuildArea));
    let placed = place_building(&mut sim, &rules, "Americans", "GAPOWR", (12, 10), None);
    assert!(!placed);
    let placed = place_building(&mut sim, &rules, "Americans", "GAPOWR", (52, 50), None);
    assert!(placed, "the yard's own area admits the same building");
}

/// BuildOffAlly lends an allied structure's build area only while the game
/// option is on and the structure is `EligibileForAllyBuilding=`.
#[test]
fn build_off_ally_lends_an_eligible_allied_provider_only_while_enabled() {
    let rules = build_off_ally_rules();
    for (build_off_ally, provider, admitted) in [
        (true, "GACNST", true),
        (false, "GACNST", false),
        (true, "GAPOWR", false),
    ] {
        let mut sim = placement_sim();
        sim.session.game_options_mut_for_test().build_off_ally = build_off_ally;
        spawn_structure(&mut sim, &rules, 1, "Alliance", provider, 10, 10);
        // PLACE still needs this house's producer; only its radius comes from
        // the nearby ally. Keep the own yard outside this placement's build area.
        spawn_structure(&mut sim, &rules, 2, "Americans", "GACNST", 50, 50);
        mark_allied(&mut sim, "Americans", "Alliance");
        for provider in [1, 2] {
            sim.remove_entity_occupancy(provider);
            stamp_type_foundation(&mut sim, &rules, provider);
            assert!(sim.mark_entity_put(provider, crate::sim::world::UninitContext::new(&rules)));
        }
        let owner = sim.interner.get("Americans").unwrap();
        let obj = rules.object("GAPOWR").unwrap();
        let origins: std::collections::BTreeSet<_> = sim
            .build_area_origin_cells(&rules, owner, obj)
            .into_iter()
            .collect();
        assert_eq!(origins.contains(&(12, 10)), admitted);
        ready_building(&mut sim, &rules, "Americans", "GAPOWR");

        let placed = place_building(&mut sim, &rules, "Americans", "GAPOWR", (12, 10), None);
        assert_eq!(
            placed, admitted,
            "BuildOffAlly={build_off_ally}, {provider}"
        );
    }
}

/// BuildOffAlly lends the area only when the provider's house is allied
/// with the placer's (`HouseClass::IsAlliedWith @ 0x004F9A50`, asked by the
/// provider's house at `0x004A900E`): the placer's own one-way alliance with
/// the provider lends nothing.
#[test]
fn build_off_ally_asks_the_providers_house_about_the_placer() {
    let rules = build_off_ally_rules();
    for (asker, other, admitted) in [
        ("Alliance", "Americans", true),
        ("Americans", "Alliance", false),
    ] {
        let mut sim = placement_sim();
        sim.session.game_options_mut_for_test().build_off_ally = true;
        spawn_structure(&mut sim, &rules, 1, "Alliance", "GACNST", 10, 10);
        spawn_structure(&mut sim, &rules, 2, "Americans", "GACNST", 50, 50);
        sim.house_alliances_mut_for_test()
            .entry(asker.to_ascii_uppercase())
            .or_default()
            .insert(other.to_ascii_uppercase());
        for provider in [1, 2] {
            sim.remove_entity_occupancy(provider);
            stamp_type_foundation(&mut sim, &rules, provider);
            assert!(sim.mark_entity_put(provider, crate::sim::world::UninitContext::new(&rules)));
        }
        ready_building(&mut sim, &rules, "Americans", "GAPOWR");

        let placed = place_building(&mut sim, &rules, "Americans", "GAPOWR", (12, 10), None);
        assert_eq!(placed, admitted, "{asker} allies {other}");
    }
}

/// ExitObject's aircraft arm (`BuildingClass::ExitObject_Main @ 0x00443CB4`):
/// the airfield unlimboes each aircraft it builds at the dock coordinate for
/// it, a contact it does not hold yet answering the centre (`0x00447B20`);
/// HELLO links the next free slot (TETHER leaves an `AirportBound=` aircraft
/// untethered, `0x006F4B4B`), and the aircraft steps onto that slot's
/// `DockingOffset` and takes the airfield as its dock (`+0x6CC`).
#[test]
fn an_airfield_puts_each_aircraft_it_builds_on_its_own_pad() {
    use crate::sim::movement::ground_pose;
    for (production_key, extended, docking_key) in [
        (false, false, false),
        (true, true, false),
        (false, false, true),
        (true, true, true),
    ] {
        let production_key_line = if production_key {
            "PoseDir.Production=64\n"
        } else {
            ""
        };
        let docking_key_line = if docking_key {
            "AircraftDockingDir=32\n"
        } else {
            ""
        };
        let source = format!(
            "[AudioVisual]\nPoseDir=2\n{production_key_line}\
         [Countries]\n0=Americans\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n0=ORCA\n\
         [BuildingTypes]\n0=GAAIRC\n\
         [ORCA]\nCost=1200\nStrength=150\nSpeed=14\nTechLevel=1\nOwner=Americans\nAmmo=1\n\
         Landable=yes\nAirportBound=yes\nFighter=yes\nPrimary=TestGun\nDock=GAAIRC\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [GAAIRC]\nOwner=Americans\nStrength=1000\nFactory=AircraftType\nHelipad=yes\n\
         UnitReload=yes\nNumberOfDocks=4\n{docking_key_line}\
         [TestGun]\nDamage=10\nRange=6\nROF=60\nProjectile=TestShot\nWarhead=TestWH\n\
         [TestShot]\nROT=0\n[TestWH]\nVerses=100%\n"
        );
        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&source))
            .expect("airfield rules");
        rules.general.extended_aircraft_missions = extended;
        rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
            "[GAAIRC]\nFoundation=3x2\nDockingOffset0=0,-128,0\nDockingOffset1=0,128,0\n\
         DockingOffset2=256,-128,0\nDockingOffset3=256,128,0\n",
        )));
        let mut sim = placement_sim();
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 50_000, 10,
            ));
        let airfield = sim
            .spawn_object("GAAIRC", "Americans", 20, 20, 0, &rules)
            .expect("airfield");
        let centre = ground_pose::object_get_coords(
            sim.substrate.entities.get(airfield).unwrap(),
            sim.substrate.entities.on_bridge(airfield),
            sim.map.resolved_terrain.as_ref(),
        );
        for (slot, [dx, dy]) in [[0, -128], [0, 128]].into_iter().enumerate() {
            assert!(
                super::enqueue_by_type(
                    &mut sim,
                    &rules,
                    "Americans",
                    "ORCA",
                    &mut crate::sim::world::FrameEffects::default(),
                    false,
                )
                .is_ok()
            );
            let built = super::lifecycle_tests::held_id(&sim, owner, ProductionCategory::Aircraft);
            let cost = cost_of(
                &sim.interner,
                &sim.houses,
                owner,
                rules.object("ORCA").unwrap(),
                &rules,
            );
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .economy_mut()
                .spend_money(cost);
            assert!(
                sim.production
                    .factories_mut()
                    .test_arm_ready(owner, ProductionCategory::Aircraft)
            );
            assert!(super::dispatch_production_changes_for_tests(
                &mut sim, &rules
            ));
            let (plane, hot) = sim.substrate.entities.get_with_hot(built).unwrap();
            assert!(!hot.status().in_limbo(), "slot {slot}: placed");
            // Phobos `GetLandingDir` checks the factory's
            // `AircraftDockingDir` before both production defaults. Without
            // the key, `0x443FC7` leaves Primary on stock PoseDir, while
            // `0x44402E` writes PoseDir.Production to Secondary (and to
            // Primary too when ExtendedAircraftMissions is on).
            let expected_body = if docking_key {
                0x2000
            } else if production_key && extended {
                0x4000
            } else {
                0x0200
            };
            assert_eq!(
                sim.substrate
                    .entities
                    .body_facing_current(plane.stable_id(), sim.session.binary_frame())
                    .unwrap(),
                expected_body,
                "slot {slot}: dock direction precedes Primary production default"
            );
            let expected_barrel = if docking_key {
                0x2000
            } else if production_key {
                0x4000
            } else {
                0x0200
            };
            assert_eq!(
                plane
                    .barrel_facing
                    .as_ref()
                    .expect("an aircraft has a SecondaryFacing")
                    .current(sim.session.binary_frame()),
                expected_barrel,
                "slot {slot}: dock direction precedes Secondary production default"
            );
            let at = ground_pose::position_world_coord(&plane.position);
            assert_eq!(
                [at.x, at.y],
                [centre.x + dx, centre.y + dy],
                "slot {slot}: on its pad"
            );
            assert_eq!(plane.seldom.radio_contacts.slot(0), Some(airfield));
            assert_eq!(plane.seldom.tether.partner(), None, "TETHER");
            assert_eq!(
                plane.ammo().and_then(|ammo| ammo.dock()),
                Some(airfield),
                "+0x6CC"
            );
            assert_eq!(
                sim.substrate
                    .entities
                    .mission(plane.stable_id())
                    .unwrap()
                    .current()
                    .known(),
                Some(MissionType::Guard)
            );
            let pad = sim.substrate.entities.get(airfield).unwrap();
            assert_eq!(pad.seldom.radio_contacts.slot(slot), Some(built));
        }
    }
}

/// A false effective `AircraftDockingDir.DefaultToPoseDir` reaches the first
/// `BuildingClass_ExitObject` query (`0x443FC7`, `isProduction=false`) and
/// faces the unlimboed aircraft with the factory's current facing. The second
/// query (`0x44402E`, `isProduction=true`) skips that branch and still writes
/// `PoseDir.Production` to SecondaryFacing.
#[test]
fn a_false_docking_default_uses_the_factory_facing_on_unlimbo_only() {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[AudioVisual]\nPoseDir=2\nPoseDir.Production=64\n\
         AircraftDockingDir.DefaultToPoseDir=no\n\
         [General]\nPhobos=yes\n\
         [Countries]\n0=Americans\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n0=ORCA\n\
         [BuildingTypes]\n0=GAAIRC\n\
         [ORCA]\nCost=1200\nStrength=150\nSpeed=14\nTechLevel=1\nOwner=Americans\nAmmo=1\n\
         Landable=yes\nAirportBound=yes\nFighter=yes\nPrimary=TestGun\nDock=GAAIRC\n\
         Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
         [GAAIRC]\nOwner=Americans\nStrength=1000\nFactory=AircraftType\nHelipad=yes\n\
         UnitReload=yes\nNumberOfDocks=1\nStartFacing=32\n\
         [TestGun]\nDamage=10\nRange=6\nROF=60\nProjectile=TestShot\nWarhead=TestWH\n\
         [TestShot]\nROT=0\n[TestWH]\nVerses=100%\n",
    ))
    .expect("airfield rules");
    assert!(rules.phobos());
    assert!(!rules.general.aircraft_docking_dir_default_to_pose_dir);
    rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
        "[GAAIRC]\nFoundation=3x2\nDockingOffset0=0,-128,0\n",
    )));
    let mut sim = placement_sim();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    let airfield = sim
        .spawn_object("GAAIRC", "Americans", 20, 20, 32, &rules)
        .expect("airfield");
    assert!(
        super::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "ORCA",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let built = super::lifecycle_tests::held_id(&sim, owner, ProductionCategory::Aircraft);
    let cost = cost_of(
        &sim.interner,
        &sim.houses,
        owner,
        rules.object("ORCA").unwrap(),
        &rules,
    );
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .spend_money(cost);
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(owner, ProductionCategory::Aircraft)
    );
    assert!(super::dispatch_production_changes_for_tests(
        &mut sim, &rules
    ));
    let (plane, hot) = sim.substrate.entities.get_with_hot(built).unwrap();
    assert!(!hot.status().in_limbo(), "placed");
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(plane.stable_id(), sim.session.binary_frame())
            .unwrap(),
        0x2000,
        "0x443FC7 uses the factory facing when DefaultToPoseDir is false"
    );
    assert_eq!(
        plane
            .barrel_facing
            .as_ref()
            .expect("SecondaryFacing")
            .current(sim.session.binary_frame()),
        0x4000,
        "0x44402E is production and still uses PoseDir.Production"
    );
    assert_eq!(plane.seldom.radio_contacts.slot(0), Some(airfield));
}

/// GrandOpening 446EE2..446FAA: a `HoverPad=yes` building with
/// `SeparateAircraft=no` constructs the first `[General] PadAircraft` at its
/// dock, faces it with the building's `AircraftDockingDir` (or
/// `PoseDir.Production` without one), queues Guard and answers HELLO/TETHER.
#[test]
fn a_hover_pad_grand_opening_spawns_its_pad_aircraft() {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[AudioVisual]\nPoseDir=2\nPoseDir.Production=64\n\
         [General]\nSeparateAircraft=no\nPadAircraft=ORCA\n\
         [Countries]\n0=Americans\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n0=ORCA\n\
         [BuildingTypes]\n0=HAAIR\n\
         [ORCA]\nCost=1200\nStrength=150\nSpeed=14\nTechLevel=1\nOwner=Americans\nAmmo=1\n\
         Landable=yes\nAirportBound=yes\nFighter=yes\nPrimary=TestGun\nDock=HAAIR\n\
         Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
         [HAAIR]\nOwner=Americans\nStrength=1000\nHoverPad=yes\nHelipad=yes\n\
         NumberOfDocks=1\nAircraftDockingDir=32\n\
         [TestGun]\nDamage=10\nRange=6\nROF=60\nProjectile=TestShot\nWarhead=TestWH\n\
         [TestShot]\nROT=0\n[TestWH]\nVerses=100%\n",
    ))
    .expect("hover pad rules");
    rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
        "[HAAIR]\nFoundation=3x2\nDockingOffset0=0,-128,0\n",
    )));
    let mut sim = placement_sim();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    let pad = sim
        .spawn_object("HAAIR", "Americans", 20, 20, 0, &rules)
        .expect("hover pad");
    let plane = sim
        .substrate
        .entities
        .values()
        .find(|entity| entity.category().is_aircraft())
        .expect("one PadAircraft");
    assert_eq!(sim.interner.resolve(plane.type_ref()), "ORCA");
    assert_eq!(
        sim.substrate
            .entities
            .body_facing_current(plane.stable_id(), sim.session.binary_frame())
            .unwrap(),
        0x2000,
        "AircraftDockingDir reaches PrimaryFacing before PoseDir.Production"
    );
    assert_eq!(
        plane
            .barrel_facing
            .as_ref()
            .expect("aircraft SecondaryFacing")
            .current(sim.session.binary_frame()),
        0x2000,
        "AircraftDockingDir reaches SecondaryFacing before PoseDir.Production"
    );
    assert_eq!(
        sim.substrate
            .entities
            .mission(plane.stable_id())
            .unwrap()
            .current()
            .known(),
        Some(MissionType::Guard)
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(pad)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        Some(plane.stable_id()),
        "HELLO links the aircraft to the pad"
    );
    assert_eq!(
        plane.seldom.radio_contacts.slot(0),
        Some(pad),
        "aircraft transmits HELLO to the pad so both sides hold the contact"
    );
}

/// NPatch bug-fix item 49 (#2954): a manual PLACE from a war factory that is
/// still constructing is refused before the selector's accept/refund tail,
/// so the finished vehicle remains held instead of being released.
fn npatch_manual_place_holds_an_unfinished_war_factory_product_with(npatch: bool, fix: bool) {
    let mut sim = placement_sim();
    let mut rules = super::tests::factory_rules();
    rules.set_npatch_fixes_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let grid = PathGrid::new(64, 64);
    sim.install_fixture_path_grid(Some(&grid));

    super::tests::spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 10, 10);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .building_body_mut_for_test()
        .unwrap()
        .set_state_for_test(0);
    let americans = sim.interner.intern("Americans");
    sim.production.set_primary_factory_for_test(1);

    super::tests::arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "MTNK",
        ProductionCategory::Vehicle,
        0,
    );
    let held = super::lifecycle_tests::held_id(&sim, americans, ProductionCategory::Vehicle);
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(americans, ProductionCategory::Vehicle)
    );

    let refusal = place_production_with_overlays(
        &mut sim,
        &rules,
        "Americans",
        ProductionPlacement::Mobile {
            category: ProductionCategory::Vehicle,
        },
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        refusal,
        Err(crate::sim::command::CommandRefusal::CannotPlace)
    );
    assert!(
        sim.substrate.entities.in_limbo(held),
        "the finished vehicle stays held"
    );
}

#[test]
fn npatch_manual_place_holds_an_unfinished_war_factory_product() {
    npatch_manual_place_holds_an_unfinished_war_factory_product_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_manual_place_holds_an_unfinished_war_factory_product() {
    npatch_manual_place_holds_an_unfinished_war_factory_product_with(false, true);
}

/// Kratos `Allow*AsBaseNormal`: rules with one ground unit (`MTNK`), one
/// jumpjet unit (`JETTANK`), one aircraft (`HORNET`) and one stock building.
fn kratos_base_normal_rules(
    combat: &str,
    ground_extra: &str,
    jumpjet_extra: &str,
    aircraft_extra: &str,
) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n\
         [InfantryTypes]\n0=SHOCK\n[VehicleTypes]\n0=MTNK\n1=JETTANK\n\
         [AircraftTypes]\n0=HORNET\n[BuildingTypes]\n0=GACNST\n1=GAPOWR\n\
         [CombatDamage]\n{combat}\n\
         [GACNST]\nOwner=Americans,Alliance,Russians\nStrength=1000\nArmor=wood\n\
         Foundation=2x2\nBaseNormal=yes\nFactory=BuildingType\n\
         [GAPOWR]\nOwner=Americans,Alliance,Russians\nStrength=750\nArmor=wood\n\
         Foundation=2x2\nAdjacent=0\n\
         [SHOCK]\nOwner=Americans,Alliance,Russians\nStrength=100\nArmor=none\n\
         Speed=4\nSpeedType=Foot\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n{ground_extra}\n\
         [MTNK]\nOwner=Americans,Alliance,Russians\nStrength=300\nArmor=heavy\n\
         Speed=6\nSpeedType=Track\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n{ground_extra}\n\
         [JETTANK]\nOwner=Americans,Alliance,Russians\nStrength=300\nArmor=heavy\n\
         Speed=8\nSpeedType=Track\nLocomotor={{92612C46-F71F-11D1-AC9F-006008055BB5}}\n{jumpjet_extra}\n\
         [HORNET]\nOwner=Americans,Alliance,Russians\nStrength=200\nArmor=light\n\
         Speed=14\nSpeedType=Fly\nLocomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n{aircraft_extra}\n\
         [Clear]\nBuildable=yes\n"
    ));
    RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[GACNST]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n"),
    )
    .expect("Kratos BaseNormal placement rules should parse")
}

fn register_test_owner(sim: &mut Simulation, owner: &str) -> crate::sim::intern::InternedId {
    let owner_id = sim.interner.intern(owner);
    sim.houses.get_or_register_for_test(owner_id, || {
        crate::sim::house_state::HouseState::new(owner_id, 0, None, true, 50_000, 10)
    });
    owner_id
}

fn spawn_test_unit(
    sim: &mut Simulation,
    rules: &RuleSet,
    type_id: &str,
    owner: &str,
    rx: u16,
    ry: u16,
) -> u64 {
    register_test_owner(sim, owner);
    sim.spawn_object(type_id, owner, rx, ry, 0, rules)
        .unwrap_or_else(|| panic!("{type_id} should spawn"))
}

fn unit_ring_origins(sim: &Simulation, rules: &RuleSet, owner: &str) -> Vec<(u16, u16)> {
    let owner_id = sim.interner.get(owner).expect("owner interned");
    sim.build_area_origin_cells(&rules, owner_id, rules.object("GAPOWR").unwrap())
}

#[test]
fn kratos_unit_base_normal_lends_its_cell_to_the_owner() {
    let rules = kratos_base_normal_rules("AllowUnitAsBaseNormal=yes", "BaseNormal=yes", "", "");
    let mut sim = placement_sim();
    spawn_test_unit(&mut sim, &rules, "MTNK", "Americans", 12, 10);
    let owner = sim.interner.get("Americans").unwrap();
    assert_eq!(sim.build_area_provider_cells(&rules, owner), vec![(12, 10)]);

    let obj = rules.object("GAPOWR").unwrap();
    assert!(sim.is_within_build_area(&rules, "Americans", obj, 13, 10));
    assert!(unit_ring_origins(&sim, &rules, "Americans").contains(&(13, 10)));
    assert!(
        !sim.is_within_build_area(&rules, "Russians", obj, 13, 10),
        "an enemy unit lends no base area"
    );
    spawn_structure(&mut sim, &rules, 99, "Americans", "GACNST", 50, 50);
    ready_building(&mut sim, &rules, "Americans", "GAPOWR");
    assert!(
        place_building(&mut sim, &rules, "Americans", "GAPOWR", (13, 10), None),
        "authoritative placement admits the unit's build area"
    );
}

#[test]
fn kratos_unit_base_normal_needs_the_global_switch() {
    let rules = kratos_base_normal_rules("", "BaseNormal=yes", "", "");
    assert!(
        rules.kratos(),
        "the per-unit BaseNormal key turns Kratos on"
    );
    let mut sim = placement_sim();
    spawn_test_unit(&mut sim, &rules, "MTNK", "Americans", 12, 10);
    let owner = sim.interner.get("Americans").unwrap();
    assert!(sim.build_area_provider_cells(&rules, owner).is_empty());
    let obj = rules.object("GAPOWR").unwrap();
    assert!(!sim.is_within_build_area(&rules, "Americans", obj, 13, 10));
}

#[test]
fn kratos_unit_base_normal_ally_override_uses_kratos_can_be_base() {
    let rules = kratos_base_normal_rules(
        "AllowUnitAsBaseNormal=yes",
        "BaseNormal=yes\nEligibileForAllyBuilding=yes",
        "",
        "",
    );
    let mut sim = placement_sim();
    sim.session.game_options_mut_for_test().build_off_ally = false;
    spawn_test_unit(&mut sim, &rules, "MTNK", "Alliance", 12, 10);
    register_test_owner(&mut sim, "Americans");
    mark_allied(&mut sim, "Americans", "Alliance");
    let owner = sim.interner.get("Americans").unwrap();
    assert_eq!(sim.build_area_provider_cells(&rules, owner), vec![(12, 10)]);
    let obj = rules.object("GAPOWR").unwrap();
    // Kratos CanBeBase tests EligibleForAllyBuilding directly, without the
    // stock BuildOffAlly game option.
    assert!(!sim.session.game_options().build_off_ally);
    assert!(sim.is_within_build_area(&rules, "Americans", obj, 13, 10));
    assert!(
        !sim.is_within_build_area(&rules, "Russians", obj, 13, 10),
        "a non-allied house cannot build there"
    );
}

#[test]
fn kratos_unit_base_normal_ally_requires_eligible() {
    let rules = kratos_base_normal_rules("AllowUnitAsBaseNormal=yes", "BaseNormal=yes", "", "");
    let mut sim = placement_sim();
    spawn_test_unit(&mut sim, &rules, "MTNK", "Alliance", 12, 10);
    register_test_owner(&mut sim, "Americans");
    mark_allied(&mut sim, "Americans", "Alliance");
    let owner = sim.interner.get("Americans").unwrap();
    assert!(sim.build_area_provider_cells(&rules, owner).is_empty());
    let obj = rules.object("GAPOWR").unwrap();
    assert!(!sim.is_within_build_area(&rules, "Americans", obj, 13, 10));
}

#[test]
fn kratos_aircraft_cannot_lend_base_area() {
    let rules = kratos_base_normal_rules(
        "AllowUnitAsBaseNormal=yes\nAllowJumpjetAsBaseNormal=yes",
        "",
        "",
        "BaseNormal=yes\nEligibileForAllyBuilding=yes",
    );
    let mut sim = placement_sim();
    spawn_test_unit(&mut sim, &rules, "HORNET", "Americans", 12, 10);
    let owner = sim.interner.get("Americans").unwrap();
    assert!(
        sim.build_area_provider_cells(&rules, owner).is_empty(),
        "mobile nodes exclude AircraftType"
    );
    let obj = rules.object("GAPOWR").unwrap();
    assert!(!sim.is_within_build_area(&rules, "Americans", obj, 13, 10));
}

#[test]
fn kratos_jumpjet_stationary_counts_but_moving_needs_the_jumpjet_switch() {
    let moving_off =
        kratos_base_normal_rules("AllowUnitAsBaseNormal=yes", "", "BaseNormal=yes", "");
    let mut sim = placement_sim();
    let unit = spawn_test_unit(&mut sim, &moving_off, "JETTANK", "Americans", 12, 10);
    let owner = sim.interner.get("Americans").unwrap();
    assert_eq!(
        sim.build_area_provider_cells(&moving_off, owner),
        vec![(12, 10)],
        "a stationary jumpjet is an ordinary unit"
    );
    {
        let entity = sim.substrate.entities.get_mut(unit).unwrap();
        let runtime = entity
            .locomotor
            .as_mut()
            .and_then(|loco| loco.jumpjet_runtime_mut())
            .expect("jumpjet runtime");
        *runtime = runtime.clone().with_moving_for_test(true);
    }
    assert!(
        sim.build_area_provider_cells(&moving_off, owner).is_empty(),
        "a moving jumpjet is excluded without AllowJumpjetAsBaseNormal"
    );

    let moving_on = kratos_base_normal_rules(
        "AllowUnitAsBaseNormal=yes\nAllowJumpjetAsBaseNormal=yes",
        "",
        "BaseNormal=yes",
        "",
    );
    let mut sim = placement_sim();
    let unit = spawn_test_unit(&mut sim, &moving_on, "JETTANK", "Americans", 12, 10);
    {
        let entity = sim.substrate.entities.get_mut(unit).unwrap();
        let runtime = entity
            .locomotor
            .as_mut()
            .and_then(|loco| loco.jumpjet_runtime_mut())
            .expect("jumpjet runtime");
        *runtime = runtime.clone().with_moving_for_test(true);
    }
    let owner = sim.interner.get("Americans").unwrap();
    assert_eq!(
        sim.build_area_provider_cells(&moving_on, owner),
        vec![(12, 10)]
    );
}

#[test]
fn kratos_jumpjet_switch_works_without_the_unit_switch() {
    let rules = kratos_base_normal_rules("AllowJumpjetAsBaseNormal=yes", "", "BaseNormal=yes", "");
    let mut sim = placement_sim();
    let unit = spawn_test_unit(&mut sim, &rules, "JETTANK", "Americans", 12, 10);
    {
        let entity = sim.substrate.entities.get_mut(unit).unwrap();
        let runtime = entity
            .locomotor
            .as_mut()
            .and_then(|loco| loco.jumpjet_runtime_mut())
            .expect("jumpjet runtime");
        *runtime = runtime.clone().with_moving_for_test(true);
    }
    let owner = sim.interner.get("Americans").unwrap();
    assert_eq!(sim.build_area_provider_cells(&rules, owner), vec![(12, 10)]);
}

#[test]
fn kratos_mobile_provider_joins_batched_build_area_and_respects_bounds() {
    let rules = kratos_base_normal_rules("AllowUnitAsBaseNormal=yes", "BaseNormal=yes", "", "");
    let mut sim = placement_sim();
    spawn_test_unit(&mut sim, &rules, "MTNK", "Americans", 12, 10);
    let owner = sim.interner.get("Americans").unwrap();
    let providers = |bounds| {
        crate::sim::production::BuildAreaProviders::of_in_bounds(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.debug_tools,
            &sim.house_alliances,
            &sim.houses,
            &rules,
            owner,
            bounds,
        )
    };
    let obj = rules.object("GAPOWR").unwrap();
    let all = providers(None);
    assert!(all.admits(obj, 13, 10));
    assert!(!all.admits(obj, 20, 10));
    let kept = providers(Some((12, 10, 12, 10)));
    assert!(kept.admits(obj, 13, 10));
    let excluded = providers(Some((13, 10, 13, 10)));
    assert!(
        !excluded.admits(obj, 13, 10),
        "a mobile provider outside provider_bounds is not collected"
    );
}

#[test]
fn phobos_adjacent_prohibit_is_not_short_circuited_by_an_allowed_provider() {
    use crate::sim::production::{
        BuildAreaProviderSnapshot, build_area_origin_cells_from_snapshots,
    };

    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[BuildingTypes]\n0=HOST\n1=CAND\n2=OTHER\n\
         [HOST]\nStrength=100\n[CAND]\nStrength=100\nAdjacent=1\n\
         Adjacent.Disallowed=HOST\nAdjacent.Disallowed.Prohibit=yes\n\
         [OTHER]\nStrength=100\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[CAND]\nFoundation=1x1\n"),
    )
    .unwrap();
    let candidate = rules.object("CAND").unwrap();
    let allowed = BuildAreaProviderSnapshot {
        cells: vec![(8, 8)],
        type_id: Some("OTHER".to_owned()),
        own: true,
    };
    let prohibited = BuildAreaProviderSnapshot {
        cells: vec![(8, 8)],
        type_id: Some("HOST".to_owned()),
        own: true,
    };
    assert!(
        !build_area_origin_cells_from_snapshots(candidate, &[allowed.clone()], 16, 16).is_empty()
    );
    assert!(
        build_area_origin_cells_from_snapshots(candidate, &[allowed, prohibited], 16, 16)
            .is_empty(),
        "a prohibited provider must reject every origin even when an allowed provider comes first"
    );
}

#[test]
fn destroyable_obstacle_footprint_removal_restores_every_cell_zone() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[Countries]\n0=Americans\n[BuildingTypes]\n0=OBST\n\
         [Clear]\nBuildable=yes\n\
         [OBST]\nOwner=Americans\nStrength=1000\nArmor=concrete\nFoundation=2x1\n\
         IsDestroyableObstacle=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[OBST]\nFoundation=2x1\n"),
    )
    .expect("destroyable obstacle fixture should parse");
    let mut sim = placement_sim();
    // A two-cell footprint along the top map edge: the first removed cell scans
    // its sibling obstacle cell before external ground, while no later cell
    // reaches the four-transition full rebuild. Both cells must still rejoin
    // the surrounding ground zone after removal.
    spawn_structure(&mut sim, &rules, 1, "Americans", "OBST", 10, 0);
    let terrain = sim.resolved_terrain().expect("terrain");
    for (x, y) in [(10, 0), (11, 0)] {
        assert_eq!(
            terrain.cell(x, y).expect("obstacle cell").zone_type,
            crate::map::resolved_terrain::zone_class::WALL
        );
    }

    assert!(sim.unmark_entity_remove(1, crate::sim::world::UninitContext::new(&rules)));
    let terrain = sim.resolved_terrain().expect("terrain");
    let zones = sim.map.zone_grid.as_ref().expect("zone grid");
    let normal = zones
        .map_for(crate::rules::locomotor_type::MovementZone::Normal)
        .expect("normal movement zone map");
    let neighbor_zone = normal.zone_at(
        12,
        0,
        crate::sim::movement::locomotor::MovementLayer::Ground,
    );
    assert_ne!(neighbor_zone, crate::sim::pathfinding::zone::ZONE_INVALID);
    for (x, y) in [(10, 0), (11, 0)] {
        assert_eq!(
            terrain.cell(x, y).expect("obstacle cell").zone_type,
            crate::map::resolved_terrain::zone_class::GROUND
        );
        assert_eq!(
            normal.zone_at(x, y, crate::sim::movement::locomotor::MovementLayer::Ground),
            neighbor_zone,
            "cell ({x}, {y}) must rejoin the surrounding ground zone"
        );
    }
}

fn phobos_adjacent_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[Countries]\n0=Americans\n[InfantryTypes]\n\
         [VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n\
         0=GACNST\n1=HOST\n2=OTHER\n3=CAND_ALLOW\n4=CAND_DISALLOW\n\
         5=CAND_PROHIBIT\n6=CAND_PROHIBIT_DIST\n7=CAND_NO_BUILDUP\n\
         [GACNST]\nFactory=BuildingType\nStrength=1000\nArmor=wood\n\
         Owner=Americans\nFoundation=2x2\nBaseNormal=yes\nCost=3000\nTechLevel=1\n\
         [HOST]\nStrength=100\nOwner=Americans\nFoundation=1x1\nBaseNormal=yes\n\
         NoBuildAreaOnBuildup=yes\n\
         [OTHER]\nStrength=100\nOwner=Americans\nFoundation=1x1\nBaseNormal=yes\n\
         [CAND_ALLOW]\nStrength=100\nOwner=Americans\nFoundation=1x1\n\
         Adjacent=0\nAdjacent.Allowed=HOST\nCost=100\nTechLevel=1\n\
         [CAND_DISALLOW]\nStrength=100\nOwner=Americans\nFoundation=1x1\n\
         Adjacent=0\nAdjacent.Disallowed=HOST\nCost=100\nTechLevel=1\n\
         [CAND_PROHIBIT]\nStrength=100\nOwner=Americans\nFoundation=1x1\n\
         Adjacent=0\nAdjacent.Disallowed=HOST\nAdjacent.Disallowed.Prohibit=yes\n\
         Cost=100\nTechLevel=1\n\
         [CAND_PROHIBIT_DIST]\nStrength=100\nOwner=Americans\nFoundation=1x1\n\
         Adjacent=0\nAdjacent.Disallowed=HOST\nAdjacent.Disallowed.Prohibit=yes\n\
         Adjacent.Disallowed.ProhibitDistance=2\nCost=100\nTechLevel=1\n\
         [CAND_NO_BUILDUP]\nStrength=100\nOwner=Americans\nFoundation=1x1\n\
         Adjacent=0\nCost=100\nTechLevel=1\n\
         [Clear]\nBuildable=yes\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str(
            "[GACNST]\nFoundation=2x2\n[HOST]\nFoundation=1x1\n\
             [OTHER]\nFoundation=1x1\n[CAND_ALLOW]\nFoundation=1x1\n\
             [CAND_DISALLOW]\nFoundation=1x1\n[CAND_PROHIBIT]\nFoundation=1x1\n\
             [CAND_PROHIBIT_DIST]\nFoundation=1x1\n\
             [CAND_NO_BUILDUP]\nFoundation=1x1\n",
        ),
    )
    .expect("adjacent rules should parse")
}

fn adjacent_world(providers: &[(&str, u16, u16)]) -> (Simulation, RuleSet) {
    let rules = phobos_adjacent_rules();
    let mut sim = placement_sim();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 4, 4);
    for (index, (kind, x, y)) in providers.iter().enumerate() {
        spawn_structure(
            &mut sim,
            &rules,
            2 + index as u64,
            "Americans",
            kind,
            *x,
            *y,
        );
    }
    (sim, rules)
}

fn within_build_area(sim: &Simulation, rules: &RuleSet, kind: &str, x: u16, y: u16) -> bool {
    sim.is_within_build_area(rules, "Americans", rules.object(kind).unwrap(), x, y)
}

fn set_host_mission(sim: &mut Simulation, id: u64, mission: crate::sim::mission::MissionType) {
    let (_, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(id)
        .expect("host hot slot");
    hot.mission_mut()
        .set_current_for_test(crate::sim::mission::MissionId::from_known(mission), 0);
}

#[test]
fn phobos_adjacent_filters_control_runtime_build_area() {
    let (sim, rules) = adjacent_world(&[("HOST", 8, 8)]);
    assert!(within_build_area(&sim, &rules, "CAND_ALLOW", 9, 8));
    assert!(!within_build_area(&sim, &rules, "CAND_ALLOW", 10, 8));
    assert!(
        !within_build_area(&sim, &rules, "CAND_DISALLOW", 9, 8),
        "Adjacent.Disallowed without Prohibit skips the only provider"
    );
    assert!(!within_build_area(&sim, &rules, "CAND_PROHIBIT", 9, 8));

    let (sim, rules) = adjacent_world(&[("HOST", 8, 8), ("OTHER", 11, 10)]);
    assert!(
        !within_build_area(&sim, &rules, "CAND_ALLOW", 10, 10),
        "Adjacent.Allowed only admits HOST; OTHER is skipped"
    );
    assert!(within_build_area(&sim, &rules, "CAND_ALLOW", 9, 8));
    assert!(within_build_area(&sim, &rules, "CAND_DISALLOW", 12, 10));
    assert!(within_build_area(&sim, &rules, "CAND_PROHIBIT", 10, 10));
    assert!(
        !within_build_area(&sim, &rules, "CAND_PROHIBIT_DIST", 10, 10),
        "ProhibitDistance=2 forbids building within two cells of HOST"
    );
    assert!(within_build_area(
        &sim,
        &rules,
        "CAND_PROHIBIT_DIST",
        12,
        10
    ));

    let (mut sim, rules) = adjacent_world(&[("HOST", 8, 8)]);
    set_host_mission(&mut sim, 2, crate::sim::mission::MissionType::Guard);
    assert!(within_build_area(&sim, &rules, "CAND_NO_BUILDUP", 9, 8));
    set_host_mission(&mut sim, 2, crate::sim::mission::MissionType::Construction);
    assert!(
        !within_build_area(&sim, &rules, "CAND_NO_BUILDUP", 9, 8),
        "NoBuildAreaOnBuildup hides the host while it plays its buildup"
    );
}

#[test]
fn phobos_adjacent_filters_gate_real_building_placement() {
    let (mut sim, rules) = adjacent_world(&[("HOST", 8, 8)]);
    ready_building(&mut sim, &rules, "Americans", "CAND_ALLOW");
    assert!(place_building(
        &mut sim,
        &rules,
        "Americans",
        "CAND_ALLOW",
        (9, 8),
        None
    ));

    let (mut sim, rules) = adjacent_world(&[("HOST", 8, 8)]);
    ready_building(&mut sim, &rules, "Americans", "CAND_DISALLOW");
    assert!(!place_building(
        &mut sim,
        &rules,
        "Americans",
        "CAND_DISALLOW",
        (9, 8),
        None
    ));

    let (mut sim, rules) = adjacent_world(&[("HOST", 8, 8), ("OTHER", 11, 10)]);
    ready_building(&mut sim, &rules, "Americans", "CAND_PROHIBIT_DIST");
    assert!(!place_building(
        &mut sim,
        &rules,
        "Americans",
        "CAND_PROHIBIT_DIST",
        (10, 10),
        None
    ));

    let (mut sim, rules) = adjacent_world(&[("HOST", 8, 8), ("OTHER", 11, 10)]);
    ready_building(&mut sim, &rules, "Americans", "CAND_DISALLOW");
    assert!(place_building(
        &mut sim,
        &rules,
        "Americans",
        "CAND_DISALLOW",
        (10, 10),
        None
    ));

    let (mut sim, rules) = adjacent_world(&[("HOST", 8, 8)]);
    set_host_mission(&mut sim, 2, crate::sim::mission::MissionType::Construction);
    ready_building(&mut sim, &rules, "Americans", "CAND_NO_BUILDUP");
    assert!(!place_building(
        &mut sim,
        &rules,
        "Americans",
        "CAND_NO_BUILDUP",
        (9, 8),
        None
    ));

    let (mut sim, rules) = adjacent_world(&[("HOST", 8, 8)]);
    set_host_mission(&mut sim, 2, crate::sim::mission::MissionType::Guard);
    ready_building(&mut sim, &rules, "Americans", "CAND_NO_BUILDUP");
    assert!(place_building(
        &mut sim,
        &rules,
        "Americans",
        "CAND_NO_BUILDUP",
        (9, 8),
        None
    ));
}
fn destroyable_obstacle_rules(phobos: bool) -> RuleSet {
    let phobos_value = if phobos { "yes" } else { "no" };
    let ini = IniFile::from_str(&format!(
        "[General]\nPhobos={phobos_value}\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=OBST\n1=PLAIN_OBST\n\
         [InfantryTypes]\n0=ARMED_I\n1=UNARMED_I\n\
         [VehicleTypes]\n0=ARMED_V\n1=UNARMED_V\n\
         [OBST]\nOwner=Americans,Russians\nStrength=300\nArmor=concrete\n\
         Foundation=1x1\nIsDestroyableObstacle=yes\n\
         [PLAIN_OBST]\nOwner=Americans,Russians\nStrength=300\nArmor=concrete\n\
         Foundation=1x1\nIsDestroyableObstacle=no\n\
         [ARMED_I]\nStrength=100\nSpeedType=Foot\nPrimary=GUN\n\
         MovementZone=InfantryDestroyer\n\
         Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
         [UNARMED_I]\nStrength=100\nSpeedType=Foot\n\
         MovementZone=InfantryDestroyer\n\
         Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
         [ARMED_V]\nStrength=100\nSpeedType=Track\nPrimary=GUN\n\
         MovementZone=AmphibiousDestroyer\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
         [UNARMED_V]\nStrength=100\nSpeedType=Track\n\
         MovementZone=AmphibiousDestroyer\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
         [GUN]\nDamage=10\nROF=20\nRange=5\nProjectile=TESTPROJ\nWarhead=WH\n\
         [TESTPROJ]\nAG=yes\n\
         [Warheads]\n0=WH\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Clear]\nBuildable=yes\n"
    ));
    RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str("[OBST]\nFoundation=1x1\n[PLAIN_OBST]\nFoundation=1x1\n"),
    )
    .expect("destroyable obstacle rules should parse")
}

fn register_house(sim: &mut Simulation, name: &str) -> crate::sim::intern::InternedId {
    let id = sim.interner.intern(name);
    sim.houses.get_or_register_for_test(id, || {
        crate::sim::house_state::HouseState::new(id, 0, None, true, 50_000, 10)
    });
    id
}

fn add_entry_mover(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    name: &str,
    category: crate::map::entities::EntityCategory,
    kind: crate::rules::locomotor_type::LocomotorKind,
) {
    let owner = sim.interner.intern("Americans");
    let mut mover =
        crate::sim::game_entity::GameEntity::test_default(id, name, "Americans", 18, 20);
    mover.set_owner_for_test(owner);
    mover.set_type_ref_for_test(sim.interner.intern(name));
    mover.set_category_for_test(category);
    mover.locomotor = Some(crate::sim::movement::locomotor::LocomotorState::for_test_kind(kind));
    sim.test_parts_mut().substrate.entities.insert(mover);
    sim.test_parts_mut()
        .substrate
        .entities
        .status_mut_for_test(id)
        .unwrap()
        .set_in_playfield_for_test(true);
    let _ = rules;
}

fn obstacle_entry(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    cell: (i16, i16),
) -> Result<u8, String> {
    let identity = sim
        .test_parts()
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity(cell);
    sim.entry_reads(rules).foot_can_enter(
        id,
        identity,
        crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
    )
}

#[test]
fn destroyable_obstacle_marks_footprint_wall_and_connects_destroyer_zones() {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::movement::locomotor::MovementLayer;

    let rules = destroyable_obstacle_rules(true);
    let mut sim = placement_sim();
    register_house(&mut sim, "Americans");
    register_house(&mut sim, "Russians");
    spawn_structure(&mut sim, &rules, 1, "Russians", "OBST", 20, 20);
    spawn_structure(&mut sim, &rules, 2, "Americans", "OBST", 22, 20);
    spawn_structure(&mut sim, &rules, 3, "Russians", "PLAIN_OBST", 24, 20);
    let terrain = sim.resolved_terrain().expect("terrain");
    assert_eq!(
        terrain.cell(20, 20).unwrap().zone_type,
        crate::map::resolved_terrain::zone_class::WALL
    );
    assert_eq!(
        terrain.cell(22, 20).unwrap().zone_type,
        crate::map::resolved_terrain::zone_class::WALL
    );
    assert_eq!(
        terrain.cell(24, 20).unwrap().zone_type,
        crate::map::resolved_terrain::zone_class::GROUND,
        "IsDestroyableObstacle=no keeps the stock building zone"
    );
    let grid = crate::sim::pathfinding::PathGrid::from_resolved_terrain(
        sim.resolved_terrain().expect("terrain"),
    );
    sim.rebuild_zone_grid(&grid);
    let zones = sim.map.zone_grid.as_ref().expect("zone grid");
    let normal = zones.map_for(MovementZone::Normal).unwrap();
    assert_ne!(
        normal.zone_at(20, 20, MovementLayer::Ground),
        normal.zone_at(19, 20, MovementLayer::Ground),
        "Normal cannot enter the WALL-classified building cell"
    );
    for mz in [
        MovementZone::Destroyer,
        MovementZone::InfantryDestroyer,
        MovementZone::AmphibiousDestroyer,
    ] {
        let map = zones.map_for(mz).unwrap();
        assert_eq!(
            map.zone_at(20, 20, MovementLayer::Ground),
            map.zone_at(19, 20, MovementLayer::Ground),
            "{mz:?} keeps the obstacle cell in the ground zone"
        );
    }
}

#[test]
fn destroyable_obstacle_requires_a_phobos_game() {
    let rules = destroyable_obstacle_rules(false);
    let mut sim = placement_sim();
    register_house(&mut sim, "Americans");
    register_house(&mut sim, "Russians");
    spawn_structure(&mut sim, &rules, 1, "Russians", "OBST", 20, 20);
    let zone = sim
        .resolved_terrain()
        .unwrap()
        .cell(20, 20)
        .unwrap()
        .zone_type;
    assert_ne!(zone, crate::map::resolved_terrain::zone_class::WALL);
}

#[test]
fn destroyable_obstacle_can_enter_requires_an_armed_enemy_mover() {
    use crate::map::entities::EntityCategory;
    use crate::rules::locomotor_type::LocomotorKind;

    let rules = destroyable_obstacle_rules(true);
    let mut sim = placement_sim();
    register_house(&mut sim, "Americans");
    register_house(&mut sim, "Russians");
    spawn_structure(&mut sim, &rules, 1, "Russians", "OBST", 20, 20);
    spawn_structure(&mut sim, &rules, 2, "Americans", "OBST", 22, 20);
    add_entry_mover(
        &mut sim,
        &rules,
        90,
        "ARMED_I",
        EntityCategory::Infantry,
        LocomotorKind::Walk,
    );
    add_entry_mover(
        &mut sim,
        &rules,
        91,
        "UNARMED_I",
        EntityCategory::Infantry,
        LocomotorKind::Walk,
    );
    add_entry_mover(
        &mut sim,
        &rules,
        92,
        "ARMED_V",
        EntityCategory::Unit,
        LocomotorKind::Drive,
    );
    add_entry_mover(
        &mut sim,
        &rules,
        93,
        "UNARMED_V",
        EntityCategory::Unit,
        LocomotorKind::Drive,
    );
    assert_eq!(obstacle_entry(&sim, &rules, 90, (20, 20)), Ok(5));
    assert_eq!(obstacle_entry(&sim, &rules, 91, (20, 20)), Ok(7));
    assert_eq!(obstacle_entry(&sim, &rules, 92, (20, 20)), Ok(5));
    assert_eq!(obstacle_entry(&sim, &rules, 93, (20, 20)), Ok(7));
    assert_eq!(
        obstacle_entry(&sim, &rules, 90, (22, 20)),
        Ok(7),
        "an allied obstacle still refuses entry"
    );
}
