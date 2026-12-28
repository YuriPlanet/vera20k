//! Shared native-shaped world fixture for live cell entry and bridge publication tests.
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::{ini_parser::IniFile, locomotor_type::MovementZone, ruleset::RuleSet};
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::{
    bridge_state::BridgeRuntimeState,
    overlay_grid::OverlayGrid,
    pathfinding::{PathGrid, zone_map::ZoneGrid},
    world::Simulation,
};
use std::sync::Arc;

pub fn fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    fixture_with_rules("")
}

/// The local player may approach (16, 18) from either bank, on two
/// independent spans. Shared by tactical input and live simulation tests.
pub fn crossing_fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    use crate::map::bridge_spans::BridgeSpans;
    use crate::sim::house_state::HouseState;
    let (mut sim, rules, registry) = fixture_with_rules(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, None, false, 1000, 10);
    house.set_player_control_for_test(true);
    sim.houses.register(house);
    let ini = IniFile::from_str(
        "[Map]\nSize=0,0,16,16\n[VERABridgeSpans]\n1=Concrete,X,13,18,19,18,4\n2=Wood,Y,16,14,16,21,8\n[VERABridgeHuts]\n0=12,15,1,Start",
    );
    let t = sim.map.resolved_terrain.as_mut().unwrap();
    for (x, y, z) in [(12, 18, 4), (20, 18, 4), (16, 13, 8), (16, 22, 8)] {
        t.cell_mut_for_test(x, y).unwrap().level = z;
    }
    t.install_bridge_spans(
        BridgeSpans::parse(&ini, &crate::map::map_file::parse_header(&ini).unwrap())
            .unwrap()
            .unwrap(),
    );
    sim.map.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
        t,
        true,
        300,
        (16, 16),
    ));
    assert!(sim.rebuild_dynamic_navigation(&rules));
    (sim, rules, registry)
}

pub fn fixture_with_rules(
    extra: &str,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    fixture_with_rules_and_fixed_art(extra, &IniFile::from_str(""))
}

/// Build the ordinary entry fixture with explicit ART available to native type reads.
pub fn fixture_with_rules_and_fixed_art(
    extra: &str,
    art: &IniFile,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    // Every part but the Simulation is a function of `extra` and `art`, so a
    // test process builds them once per pair. Each copy of the terrain gets
    // its own Dummy cell, in the state the zone build left.
    let key = (extra.to_owned(), art.content_hash());
    let parts = crate::test_fixture::once_per_process(key, || {
        Some(Arc::new(FixtureParts::build(extra, art)))
    })
    .expect("entry fixture parts");
    let mut terrain = parts.terrain.clone();
    terrain.bind_shared_cell_dummy(parts.terrain.shared_cell_dummy().fork_query_identity());
    let rules = parts.rules.clone().with_fresh_serial();
    let mut sim = Simulation::with_seed(31);
    // Match production initialization: every registered type exists before
    // building the derived table, including types first spawned after load.
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    sim.playfield_bounds = Some(parts.bounds);
    // Map Size height, which map load installs with the bounds
    // (`install_playfield_from_map_header`).
    sim.playfield_size_height = Some(16);
    sim.session.set_map_width_for_test(33);
    sim.session.set_map_height_for_test(33);
    sim.map.overlay_grid = Some(OverlayGrid::new(33, 33));
    sim.map.bridge_state = Some(parts.bridges.clone());
    sim.map.zone_grid = Some(parts.zones.clone().into());
    sim.map.path_grid = Some(Arc::new(parts.path.clone()));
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
    // Map load also sizes the ore queue stores from the same `[Map] Size`
    // rect (`initialize_native_tiberium_queues`); this map holds no ore.
    let frame = sim.session.binary_frame();
    sim.ore_growth_state.reset_native_tiberium_classes_for_rect(
        (16, 16),
        rules.tiberium_types.len(),
        frame,
    );
    for p in [(15, 15), (16, 15), (17, 14), (17, 15), (17, 16)] {
        assert!(crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (p.0, p.1),
            sim.playfield_bounds,
            sim.map.resolved_terrain.as_ref()
        ));
    }
    (sim, rules, parts.rules.overlay_registry().clone())
}

/// The rules and map of one entry fixture.
struct FixtureParts {
    rules: RuleSet,
    bounds: crate::map::playfield::PlayfieldBounds,
    terrain: ResolvedTerrainGrid,
    bridges: BridgeRuntimeState,
    path: PathGrid,
    zones: ZoneGrid,
}

impl FixtureParts {
    fn build(extra: &str, art: &IniFile) -> Self {
        let mut text = String::from(
            "[InfantryTypes]\n0=ENGINEER\n1=JUMPJET\n[JUMPJET]\nStrength=125\nSpeed=9\nSpeedType=Hover\nMovementZone=Fly\nJumpjetSpeed=30\nJumpjetHeight=500\nJumpjetClimb=20\nJumpJet=yes\nBalloonHover=yes\nHoverAttack=yes\nLocomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n[AircraftTypes]\n0=HORNET\n[HORNET]\nLandable=yes\nSpeed=12\nSpeedType=Winged\nStrength=75\nLocomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n[BuildingTypes]\n0=CABHUT\n[ENGINEER]\nEngineer=yes\nSpeed=4\nSpeedType=Foot\nStrength=75\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n[CABHUT]\nBridgeRepairHut=yes\nFoundation=1x1\nStrength=200\n[Warheads]\n0=SA\n1=Super\n[Super]\nInfDeath=2\nPenetratesBunker=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[CombatDamage]\nC4Warhead=SA\n[SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[OverlayTypes]\n",
        );
        for id in 0..=238 {
            text.push_str(&format!("{id}=O{id}\n"));
        }
        for id in 0..=238 {
            text.push_str(&format!("[O{id}]\nLand=Clear\nNoUseTileLandType=no\n"));
        }
        for land in crate::rules::terrain_rules::LandType::ALL.iter().take(9) {
            text.push_str(&format!(
                "[{}]\nFoot=100%\nTrack=100%\nWheel=100%\nBuildable=yes\n",
                land.section_name()
            ));
        }
        let mut ini = IniFile::from_str(&text);
        ini.merge(&IniFile::from_str(extra));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(art));
        let mut terrain = ResolvedTerrainGrid::from_cells(
            33,
            33,
            (0..33)
                .flat_map(|y| {
                    (0..33).map(move |x| {
                        crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, 0, false)
                    })
                })
                .collect(),
        );
        crate::map::resolved_terrain::install_ordinary_repair_test_catalog(&mut terrain);
        terrain.test_set_high_bridge_set_starts(Some(100), Some(200));
        let terrain_rules = crate::rules::terrain_rules::TerrainRules::from_ini(&ini);
        let costs = terrain_rules
            .semantics_for_land_type(0)
            .unwrap()
            .speed_costs;
        for y in 0..33 {
            for x in 0..33 {
                let c = terrain.cell_mut_for_test(x, y).unwrap();
                c.speed_costs = costs;
                c.base_speed_costs = costs;
            }
        }
        let bounds =
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(16, 0, 0, 16, 16);
        let bridges =
            BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 300, (16, 16));
        let path = PathGrid::from_resolved_terrain(&terrain);
        let zones = ZoneGrid::build_with_native_map_context(
            &path,
            &terrain,
            bridges.endpoint_records(),
            Some((16, 16)),
            Some(bounds),
        );
        assert!(zones.hierarchy_for(MovementZone::Normal).is_some());
        Self {
            rules,
            bounds,
            terrain,
            bridges,
            path,
            zones,
        }
    }
}
