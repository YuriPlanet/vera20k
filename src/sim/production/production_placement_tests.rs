//! Building placement tests — verifies foundation overlap detection, placement validity,
//! and per-owner placement pool management for the production system.

use super::{
    BuildingPlacementError, ProductionCategory, ProductionPlacement,
    place_production_with_overlays, placement_preview_for_owner_with_overlays,
    ready_buildings_for_owner,
};
use crate::map::entities::EntityCategory;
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
                && entity.category() == EntityCategory::Structure
        })
        .map(|entity| entity.stable_id())
        .expect("placed building should exist")
}

fn set_ticks_until_completion(sim: &mut Simulation, stable_id: u64, ticks: u16) {
    let now = sim.session.binary_frame() as i32;
    let building = sim
        .substrate
        .entities
        .get_mut(stable_id)
        .expect("placed building should have BuildingUp");
    assert!(
        building.building_up(),
        "placed building should have BuildingUp"
    );
    building.install_building_up(BuildingUp::completing_in_ticks(i32::from(ticks), now), now);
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
            entity.category() == EntityCategory::Unit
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
    *sim.map.zone_grid = Some(
        crate::sim::pathfinding::zone_map::ZoneGrid::build_with_terrain(
            &PathGrid::from_resolved_terrain(&terrain),
            &terrain,
            &[],
            64,
            64,
        )
        .into(),
    );
    *sim.map.resolved_terrain = Some(terrain);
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

    let placed = sim
        .substrate
        .entities
        .values()
        .find(|entity| {
            entity.owner() == americans
                && entity.type_ref() == gapowr
                && entity.position.rx() == 12
                && entity.position.ry() == 10
        })
        .expect("production command should place stock GAPOWR");
    assert!(
        placed.building_up(),
        "power recovery must occur while the placement buildup is still active"
    );

    // Native Unlimbo requests a house power reassessment, but exact event-vs-
    // House update ordering within the placement command frame remains
    // unverified. Advance to the next guaranteed assessment while buildup is
    // still active rather than certifying an unsupported one-frame claim.
    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    assert!(
        sim.substrate.entities.values().any(|entity| {
            entity.owner() == americans && entity.type_ref() == gapowr && entity.building_up()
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
