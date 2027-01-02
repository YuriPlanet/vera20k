//! Shared native-shaped world fixture for live cell entry and bridge publication tests.
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::{ini_parser::IniFile, locomotor_type::MovementZone, ruleset::RuleSet};
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::{
    bridge_state::BridgeRuntimeState,
    overlay_grid::OverlayGrid,
    pathfinding::{PathGrid, zone::ZoneGrid},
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

/// Phobos gattling vehicle whose stage-1 weapon (`Weapon3`) can damage walls
/// while its primary (`Weapon1`) cannot, with OverlayTypes id 0 as a wooden
/// wall. Used by the Phobos wall-hook call-site regression tests.
pub fn gattling_wall_fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    fixture_with_rules(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=GAT\n\
         [GAT]\nStrength=100\nSpeedType=Track\nSpeed=5\nTurretCount=1\n\
         IsGattling=yes\nWeaponCount=4\n\
         Weapon1=W0\nWeapon2=W1\nWeapon3=W2\nWeapon4=W3\n\
         [WeaponTypes]\n0=W0\n1=W1\n2=W2\n3=W3\n\
         [W0]\nDamage=10\nROF=20\nRange=5\nProjectile=P\nWarhead=SA\n\
         [W1]\nDamage=10\nROF=20\nRange=5\nProjectile=P\nWarhead=SA\n\
         [W2]\nDamage=10\nROF=20\nRange=5\nProjectile=P\nWarhead=Super\n\
         [W3]\nDamage=10\nROF=20\nRange=5\nProjectile=P\nWarhead=Super\n\
         [SA]\nWall=no\nWood=no\n\
         [Super]\nWall=yes\nWood=yes\n\
         [Projectiles]\n0=P\n\
         [P]\nAG=yes\nAA=no\n\
         [O0]\nWall=yes\nArmor=Wood\n",
    )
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

/// The row of the bridge in [`broken_bridge_beside_a_ford`].
pub const FORD_BRIDGE_ROW: u16 = 19;

/// A river over columns 18 to 21 with a broken high bridge across it on
/// [`FORD_BRIDGE_ROW`] and a ford from row 26 on, and an Engineer at the
/// bridge's west end.
pub fn broken_bridge_beside_a_ford() -> (Simulation, RuleSet, u64) {
    use crate::map::bridge_rim_tiles::HighBridgeRimTiles;
    use crate::map::resolved_terrain::zone_class;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::sim_geo::{BridgeEndpointRecord, BridgeRecordKind};

    let (mut sim, rules, _) =
        fixture_with_rules("[Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\nBuildable=no\n");
    sim.native_unique_ids =
        Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(1000));
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 17, FORD_BRIDGE_ROW, 0, &rules)
        .unwrap();
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    crate::map::resolved_terrain::install_water_repair_test_catalog_with_rules(
        terrain,
        &rules.terrain_rules,
    );
    terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
    let water = LandType::Water.as_index();
    let costs = terrain.land_speed_costs(i32::from(water));
    for y in 0..26 {
        for x in 18..=21 {
            let cell = terrain.cell_mut_for_test(x, y).unwrap();
            cell.final_tile_index = 1;
            cell.land_type = water;
            cell.base_land_type = water;
            cell.speed_costs = costs;
            cell.base_speed_costs = costs;
            cell.zone_type = zone_class::WATER;
            cell.ground_walk_blocked = true;
        }
    }
    terrain.test_set_high_bridge_rim_tiles(HighBridgeRimTiles {
        base: 100,
        top_left: [8, 8],
        bottom_right: [7, 7],
        ..HighBridgeRimTiles::ABSENT
    });
    for (x, tile, sub, flags) in [(17, 107, 8, 0x180), (22, 106, 4, 0)] {
        let cell = terrain.cell_mut_for_test(x, FORD_BRIDGE_ROW).unwrap();
        cell.final_tile_index = tile;
        cell.final_sub_tile = sub;
        cell.bridge_facts.raw_flags |= flags;
    }
    sim.map
        .bridge_state
        .as_mut()
        .unwrap()
        .test_set_endpoint_records(vec![BridgeEndpointRecord {
            endpoint_a: (17, FORD_BRIDGE_ROW),
            endpoint_b: (22, FORD_BRIDGE_ROW),
            active: false,
            bridge_kind: BridgeRecordKind::High,
        }]);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    (sim, rules, engineer)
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
