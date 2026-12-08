//! Firestorm ice on a synthetic snow grid (docs/en/ts-ice.md).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::terrain_rules::LandType;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::occupancy::CellListInsertion;

/// Ice1/2/3Set, WaterSet and ShorePieces, apart so no window overlaps.
const TILES: IceTiles = IceTiles {
    ice: [100, 200, 300],
    water: 20,
    shore: 400,
};

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nIceCrackingWeight=2\nIceBreakingWeight=4\n\
         [AudioVisual]\nIceGrowthRate=1\nIceSolidifyFrameTime=500\n\
         [VehicleTypes]\n0=LIGHT\n1=HEAVY\n\
         [LIGHT]\nStrength=100\nWeight=2\n[HEAVY]\nStrength=100\nWeight=4\n",
    ))
    .unwrap()
}

/// A 12x12 grid of Ice1's solid tile, running ice when `ice` is set.
fn snow(ice: bool) -> Simulation {
    let mut sim = Simulation::new();
    super::super::lifecycle_tests::install_common_raw_terrain(&mut sim, 12, 12, 0, None);
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    if ice {
        terrain.test_install_ice_catalog(TILES);
    }
    for y in 0..12 {
        for x in 0..12 {
            terrain.set_ice_tile((x, y), TILES.ice[0], true);
            terrain.recalc_ice_cell((x, y));
        }
    }
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    sim.session.set_ice_growth(1);
    sim.session.set_binary_frame_for_test(10);
    sim
}

/// A unit of `kind` facing north on the ground of `cell`.
fn place(sim: &mut Simulation, id: u64, kind: &str, cell: (u16, u16)) {
    let owner = sim.interner.intern("Americans");
    let mut entity = GameEntity::test_default(id, kind, "Americans", cell.0, cell.1);
    entity.set_type_ref_for_test(sim.interner.intern(kind));
    entity.set_owner_for_test(owner);
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_object_alive_for_test(true);
    sim.substrate.entities.insert(entity);
    sim.substrate.occupancy.add(
        cell.0,
        cell.1,
        id,
        MovementLayer::Ground,
        None,
        CellListInsertion::PrependNonBuilding,
    );
}

fn tile(sim: &Simulation, cell: (u16, u16)) -> (i32, u8) {
    let cell = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cell(cell.0, cell.1)
        .unwrap();
    (cell.final_tile_index, cell.land_type)
}

fn arrive(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    sim.unit_arrival_ice(id, rules, None, &mut FrameEffects::default());
}

#[test]
fn heavy_units_crack_then_break_the_ice_and_what_stood_there_sinks() {
    let rules = rules();
    // A snow map without the ice sets: no draw, no tile write, no list.
    let mut sim = snow(false);
    place(&mut sim, 1, "HEAVY", (5, 5));
    let rng = sim.scenario_rng.native_state_hex();
    arrive(&mut sim, &rules, 1);
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
    assert_eq!(tile(&sim, (5, 5)).0, TILES.ice[0]);
    assert!(sim.map.ice_cracks.is_empty());
    assert!(!sim.substrate.entities.get(1).unwrap().sinking.is_active());

    let mut sim = snow(true);
    place(&mut sim, 1, "LIGHT", (5, 5));
    arrive(&mut sim, &rules, 1);
    assert!(TILES.is_cracked(tile(&sim, (5, 5)).0));
    assert_eq!(
        *sim.map.ice_cracks,
        [CrackedIce {
            cell: (5, 5),
            frame: 510
        }]
    );
    assert!(!sim.substrate.entities.get(1).unwrap().sinking.is_active());

    // Facing north breaks the 2x2 footprint stepping north-east.
    place(&mut sim, 2, "HEAVY", (5, 5));
    let before = position_world_coord(&sim.substrate.entities.get(2).unwrap().position);
    arrive(&mut sim, &rules, 2);
    for cell in [(5, 5), (5, 4), (6, 5), (6, 4)] {
        let (tile, land) = tile(&sim, cell);
        assert!(TILES.is_edge_piece(tile), "{cell:?} {tile}");
        assert_eq!(land, LandType::Water.as_index(), "{cell:?}");
    }
    assert_eq!(tile(&sim, (4, 5)).1, LandType::Ice.as_index());
    for id in [1, 2] {
        let sinking = sim.substrate.entities.get(id).unwrap().sinking;
        assert!(sinking.is_active() && sinking.is_ice(), "{id}");
    }

    // The hull drifts three leptons north and nine down per frame.
    assert!(!sim.tick_ship_sinking(2, &rules, None, &mut FrameEffects::default()));
    let after = position_world_coord(&sim.substrate.entities.get(2).unwrap().position);
    assert_eq!(
        (after.x, after.y, after.z),
        (before.x, before.y - 3, before.z - 9)
    );
}

/// VERA deviation (docs/en/ts-ice.md): a heavy hull on open water breaks
/// nothing, though the water and the ice beside it make a breakable
/// footprint.
#[test]
fn a_heavy_unit_on_open_water_breaks_no_ice() {
    let rules = rules();
    let mut sim = snow(true);
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .set_ice_tile((5, 5), TILES.water, true);
    place(&mut sim, 1, "HEAVY", (5, 5));
    let rng = sim.scenario_rng.native_state_hex();
    arrive(&mut sim, &rules, 1);
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
    assert_eq!(tile(&sim, (5, 5)).0, TILES.water);
    assert_eq!(tile(&sim, (6, 4)).0, TILES.ice[0]);
    assert!(!sim.substrate.entities.get(1).unwrap().sinking.is_active());
}

#[test]
fn cracked_ice_freezes_once_its_solidify_frame_has_passed() {
    let rules = rules();
    let mut sim = snow(true);
    place(&mut sim, 1, "LIGHT", (5, 5));
    arrive(&mut sim, &rules, 1);
    assert_eq!(sim.map.ice_cracks.len(), 1);

    sim.session.set_binary_frame_for_test(510);
    solidify_ice(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.navigation_requests,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        &mut sim.dirty_cells,
        &rules,
        None,
    );
    assert!(TILES.is_cracked(tile(&sim, (5, 5)).0));
    assert_eq!(sim.map.ice_cracks.len(), 1);

    sim.session.set_binary_frame_for_test(511);
    solidify_ice(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.navigation_requests,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        &mut sim.dirty_cells,
        &rules,
        None,
    );
    let (frozen, land) = tile(&sim, (5, 5));
    assert!(TILES.is_crackable(frozen), "{frozen}");
    assert_eq!(land, LandType::Ice.as_index());
    assert!(sim.map.ice_cracks.is_empty());
}

#[test]
fn growth_refreezes_ice_water_each_time_its_timer_runs_out() {
    let rules = rules();
    let mut sim = snow(true);
    // An ice/water edge piece on a cell the map lets grow ice.
    let open = TILES.ice[0] + 0x20;
    let thaw = |sim: &mut Simulation| {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        terrain.set_ice_tile((5, 5), open, true);
        terrain.recalc_ice_cell((5, 5));
        terrain.cell_mut_for_test(5, 5).unwrap().legacy_ice_byte = 1;
    };
    thaw(&mut sim);
    assert_eq!(tile(&sim, (5, 5)).1, LandType::Water.as_index());

    // The constructor's timer has run out: grow now, then every 900 frames.
    tick_ice_growth(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.navigation_requests,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.dynamic_terrain_cells,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        &mut sim.dirty_cells,
        &rules,
        None,
    );
    assert_eq!(tile(&sim, (5, 5)).1, LandType::Ice.as_index());

    thaw(&mut sim);
    sim.session.set_binary_frame_for_test(909);
    tick_ice_growth(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.navigation_requests,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.dynamic_terrain_cells,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        &mut sim.dirty_cells,
        &rules,
        None,
    );
    assert_eq!(tile(&sim, (5, 5)).0, open);

    sim.session.set_binary_frame_for_test(910);
    tick_ice_growth(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.navigation_requests,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.dynamic_terrain_cells,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        &mut sim.dirty_cells,
        &rules,
        None,
    );
    assert!(TILES.is_crackable(tile(&sim, (5, 5)).0));
}

#[test]
#[ignore = "slow; CI runs it"]
fn ice_lake_grizzly_cracks_the_crossing_and_rhino_sinks() {
    use crate::headless_scenario::{battle_session, load_session};
    use crate::sim::command::Command;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let Some((root, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let map = "vera-ice-lake.map";
    let launch = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
    let mut scene = load_session(&root, map, 17, launch).expect("ordinary bundled skirmish");
    let player = scene.sim().session.current_house().unwrap();
    let owner = scene.sim().resolve(player).to_owned();
    let mut drive = |kind, from: (u16, u16), to: (u16, u16)| {
        let runtime = &mut scene.runtime;
        let id = runtime
            .simulation
            .spawn_object(
                kind,
                owner.as_str(),
                from.0,
                from.1,
                0,
                &runtime.resources.rules,
            )
            .unwrap();
        assert!(runtime.apply_command_for_test(
            &owner,
            &Command::Move {
                entity_id: id,
                target_rx: to.0,
                target_ry: to.1,
            }
        ));
        id
    };

    // Start on opposite dry banks so one tank's damage cannot affect the other.
    let crossing = (56, 72);
    let grizzly = drive("MTNK", (55, 72), crossing);
    let rhino = drive("HTNK", (74, 53), (63, 63));
    for _ in 0..180 {
        scene.tick();
        if !scene.sim().map.ice_cracks.is_empty()
            && scene
                .sim()
                .entities()
                .get(rhino)
                .is_some_and(|unit| unit.sinking.is_ice())
        {
            break;
        }
    }

    let sim = scene.sim();
    assert!(
        ice_tiles(sim.map.resolved_terrain.as_ref())
            .unwrap()
            .is_cracked(tile(sim, crossing).0)
    );
    assert!(!sim.entities().get(grizzly).unwrap().sinking.is_active());
    let rhino = sim.entities().get(rhino).expect("Rhino entering the water");
    assert!(rhino.sinking.is_ice());
    assert_eq!(
        tile(sim, (rhino.position.rx(), rhino.position.ry())).1,
        LandType::Water.as_index()
    );
}

fn naval_ice_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nIceCrackingWeight=2\nIceBreakingWeight=4\n\
         [AudioVisual]\nIceGrowthRate=1\nIceSolidifyFrameTime=500\n\
         [Water]\nFloat=100%\n\
         [Ice]\nTrack=100%\nWheel=100%\nFloat=0%\n\
         [VehicleTypes]\n0=HEAVY\n1=BSUB\n\
         [HEAVY]\nStrength=100\nWeight=4\nSpeedType=Track\nMovementZone=Normal\n\
         [BSUB]\nStrength=100\nWeight=4\nNaval=yes\nSpeedType=Float\nMovementZone=Water\n\
         Speed=4\nLocomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n",
    ))
    .unwrap()
}

fn finalize_ice_navigation(sim: &mut Simulation, rules: &RuleSet) {
    let rebuild = sim.navigation_requests.take().land;
    let mut frame_overlay_removals = Vec::new();
    let _ = crate::sim::world::sim_navigation_rebuild::finalize_frame_overlays_and_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut frame_overlay_removals,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        rules,
        None,
        rebuild,
        false,
        false,
    );
}

/// Regression test for post-save-load full zone rebuilds (e.g. ice breaking
/// after loading a saved skirmish on Arctic Circle Ice Passages):
/// `restore_user_loaded_land` clears `Cell+0x4C` (`zone_type`) to `GROUND` on
/// every cell to mirror native `CellClass::Load` (`0x00483A12`), leaving
/// `ZoneGrid`'s retained `Map+0x68` plane as the authoritative movement-class
/// owner for untouched cells. A later dynamic zone rebuild must consume those
/// retained classes rather than re-reading zeroed `Cell+0x4C` bytes, or else
/// untouched water becomes `GROUND` and ships inside newly broken ice are
/// trapped in an isolated puddle.
#[test]
fn post_user_load_ice_break_preserves_ocean_water_zones_and_naval_routing() {
    use crate::map::resolved_terrain::zone_class;

    let rules = naval_ice_rules();
    let mut sim = Simulation::new();
    super::super::lifecycle_tests::install_common_raw_terrain(&mut sim, 12, 12, 0, None);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let span = 12_i32;
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: span,
        off_fc: -span,
        off_100: -span,
        off_104: span * 2,
        off_108: span * 2,
    }));
    sim.set_playfield_size_height_for_test(Some(span));
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    sim.session.set_ice_growth(1);
    sim.session.set_binary_frame_for_test(10);
    sim.session.set_current_house_for_test(Some(owner));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(12, 12);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);

    // Open water across (2..10, 2..10), with a 2x2 ice patch at (5..7, 4..6).
    let open_water = TILES.ice[0] + 0x3f;
    {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        terrain.test_install_ice_catalog(TILES);
        for y in 0..12 {
            for x in 0..12 {
                let is_open_water = (2..10).contains(&x)
                    && (2..10).contains(&y)
                    && !((5..=6).contains(&x) && (4..=5).contains(&y));
                let tile_id = if is_open_water {
                    open_water
                } else {
                    TILES.ice[0]
                };
                terrain.set_ice_tile((x, y), tile_id, true);
                assert!(terrain.recalc_ice_cell((x, y)).is_some());
            }
        }
        assert_eq!(
            terrain.cell(3, 5).unwrap().zone_type,
            zone_class::WATER,
            "initial ocean cell must classify as WATER before save"
        );
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));

    // Simulate a user save/load: ZoneGrid round-trips through its retained
    // Map+0x68 serialization (entering pending_native_load), and
    // restore_user_loaded_land clears Cell+0x4C (`zone_type`) to GROUND.
    let saved_land = {
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        terrain
            .capture_user_saved_template(terrain)
            .expect("capture saved template")
            .user_load_land_values()
            .expect("saved land values")
    };
    let saved_zones =
        serde_json::to_string(sim.map.zone_grid.as_ref().unwrap()).expect("serialize ZoneGrid");
    sim.map.zone_grid = Some(serde_json::from_str(&saved_zones).expect("deserialize ZoneGrid"));
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .restore_user_loaded_land(&saved_land)
        .expect("restore user loaded land");
    assert_eq!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(3, 5)
            .unwrap()
            .zone_type,
        zone_class::GROUND,
        "CellClass::Load clears Cell+0x4C to GROUND"
    );
    assert!(sim.rebuild_dynamic_navigation(&rules));

    // Break the 2x2 ice patch at (5,5) -> (5,5), (5,4), (6,5), (6,4) become Water.
    place(&mut sim, 1, "HEAVY", (5, 5));
    arrive(&mut sim, &rules, 1);
    assert!(sim.navigation_requests.land);
    finalize_ice_navigation(&mut sim, &rules);

    // Untouched ocean cells must STILL have zone_class::WATER and share a Water
    // zone with the newly broken ice cell (5,5).
    let zones = sim.map.zone_grid.as_ref().unwrap();
    assert_eq!(
        zones.base_movement_class_at(3, 5),
        Some(zone_class::WATER),
        "untouched ocean must not revert to GROUND after post-load rebuild"
    );
    assert_eq!(
        zones.base_movement_class_at(8, 5),
        Some(zone_class::WATER),
        "untouched ocean on far side must remain WATER"
    );
    assert_eq!(
        zones.base_movement_class_at(0, 0),
        Some(zone_class::GROUND),
        "untouched ice border remains GROUND"
    );
    assert_eq!(
        zones.base_movement_class_at(5, 5),
        Some(zone_class::WATER),
        "broken ice cell became WATER"
    );
    assert!(
        zones.can_reach(
            MovementZone::Water,
            (5, 5),
            MovementLayer::Ground,
            (3, 5),
            MovementLayer::Ground,
        ),
        "broken ice cell must connect to untouched west ocean"
    );
    assert!(
        zones.can_reach(
            MovementZone::Water,
            (5, 5),
            MovementLayer::Ground,
            (8, 5),
            MovementLayer::Ground,
        ),
        "broken ice cell must connect to untouched east ocean"
    );
    assert_eq!(
        zones.get_zone_id_nonbridge_native((5, 5), MovementZone::Water),
        zones.get_zone_id_nonbridge_native((3, 5), MovementZone::Water),
        "native Water zone IDs must match across broken ice and ocean"
    );

    // A Boomer Submarine standing on the broken ice cell clicking open water at
    // (3, 5) must route directly to (3, 5) rather than clamping to the puddle rim.
    sim.substrate.occupancy.remove(5, 5, 1);
    sim.substrate.entities.remove(1);
    let bsub = sim
        .spawn_object("BSUB", "Americans", 5, 5, 0, &rules)
        .expect("spawn BSUB on broken ice water");
    let dest = sim
        .cell_click_destination(owner, bsub, (3, 5), false, &rules)
        .expect("naval click resolves");
    assert_eq!(
        dest,
        Some((3, 5)),
        "naval unit on broken ice must navigate into untouched ocean"
    );
}

/// Regression test for fresh-game ice breakage: `publish_ice_run` calls
/// `publish_recalculated_cells` (which updates both `PathGrid` and
/// `ZoneGrid.base_topology.movement_classes`) before `navigation.land_changed()`.
/// At frame end, `NavigationCaches::rebuild_zones` must not early-return on the
/// reuse check when `base_topology.movement_classes` was mutated without yet
/// rebuilding `zone_ids`, `maps`, and `hierarchy`.
#[test]
fn fresh_game_ice_break_merges_separated_water_zones() {
    let rules = naval_ice_rules();
    let mut sim = snow(true);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);

    // West ocean (2..5, 2..10) and east ocean (7..10, 2..10) separated by a
    // 2-column vertical ice barrier at x=5..=6.
    let open_water = TILES.ice[0] + 0x3f;
    {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        for y in 2..10 {
            for x in 2..10 {
                let tile_id = if (5..=6).contains(&x) {
                    TILES.ice[0]
                } else {
                    open_water
                };
                terrain.set_ice_tile((x, y), tile_id, true);
                assert!(terrain.recalc_ice_cell((x, y)).is_some());
            }
        }
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    assert!(
        !sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Water,
            (3, 5),
            MovementLayer::Ground,
            (8, 5),
            MovementLayer::Ground,
        ),
        "ice barrier separates west and east water zones initially"
    );

    // Breaking ice at (5,5) opens (5,5), (5,4), (6,5), (6,4) across the barrier.
    place(&mut sim, 1, "HEAVY", (5, 5));
    arrive(&mut sim, &rules, 1);
    assert!(sim.navigation_requests.land);
    finalize_ice_navigation(&mut sim, &rules);

    assert!(
        sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Water,
            (3, 5),
            MovementLayer::Ground,
            (8, 5),
            MovementLayer::Ground,
        ),
        "breaking the ice channel must rebuild Water zones and connect west/east oceans"
    );
}

#[test]
fn post_user_load_action_40_recalc_clears_user_load_flag_and_expands_zones() {
    use crate::map::playfield::PlayfieldBounds;
    use crate::map::resolved_terrain::zone_class;

    let rules = naval_ice_rules();
    let mut sim = Simulation::new();
    super::super::lifecycle_tests::install_common_raw_terrain(&mut sim, 12, 12, 0, None);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let initial_bounds = PlayfieldBounds {
        base: 12,
        off_fc: -12,
        off_100: -12,
        off_104: 24,
        off_108: 24,
    };
    sim.set_playfield_bounds_for_test(Some(initial_bounds));
    {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        // Mark cell (9, 9) initially outside playfield in retained ZoneGrid,
        // on Ice (`Wheel=100%` in `naval_ice_rules`) so Action 40 admits it as GROUND.
        let ice_land = crate::sim::pathfinding::passability::LandType::Ice.as_index();
        let ice_costs = terrain.land_speed_costs(i32::from(ice_land));
        let cell = terrain.cell_mut_for_test(9, 9).unwrap();
        cell.land_type = ice_land;
        cell.speed_costs = ice_costs;
        cell.outside_playfield = true;
        cell.zone_type = zone_class::OUTSIDE;
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    assert_eq!(
        sim.map
            .zone_grid
            .as_ref()
            .unwrap()
            .base_movement_class_at(9, 9),
        Some(zone_class::OUTSIDE)
    );

    // Simulate user save load clearing Cell+0x4C to GROUND.
    let saved_land = {
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        terrain
            .capture_user_saved_template(terrain)
            .expect("capture saved template")
            .user_load_land_values()
            .expect("saved land values")
    };
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .restore_user_loaded_land(&saved_land)
        .unwrap();
    assert!(
        sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .zone_types_cleared_by_user_load()
    );

    // Action 40 recalculates playfield attributes for every cell, clearing the
    // user-load flag so the subsequent full zone rebuild reads recomputed cells
    // rather than leaving newly admitted cells stuck OUTSIDE.
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .recalc_playfield_attributes(initial_bounds);
    assert!(
        !sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .zone_types_cleared_by_user_load()
    );
    let path_grid = sim.map.path_grid.clone().unwrap();
    crate::sim::world::sim_navigation_rebuild::rebuild_zone_grid_full(
        sim.playfield_bounds(),
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        path_grid,
    );
    assert_eq!(
        sim.map
            .zone_grid
            .as_ref()
            .unwrap()
            .base_movement_class_at(9, 9),
        Some(zone_class::GROUND),
        "Action 40 playfield recalc after user load must admit newly inside cells"
    );
}

#[test]
fn bridge_only_frame_finalization_preserves_incremental_zone_reuse() {
    let rules = naval_ice_rules();
    let mut sim = snow(true);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    assert!(sim.rebuild_dynamic_navigation(&rules));

    // Refresh a cell attribute without changing PathGrid (mirroring incremental
    // bridge or wall publication), then finalize with only `bridge_state_changed`.
    {
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let zones = sim.map.zone_grid.as_mut().unwrap();
        let _ = zones.refresh_base_cell_attributes_at(terrain, 4, 4);
    }
    let ptr_before = sim
        .map
        .zone_grid
        .as_ref()
        .and_then(|z| z.map_for(MovementZone::Normal))
        .unwrap()
        .zone_ids_slice()
        .as_ptr() as usize;

    let mut removals = Vec::new();
    let _ = crate::sim::world::sim_navigation_rebuild::finalize_frame_overlays_and_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut removals,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &mut sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        sim.map.bridge_state.as_ref(),
        &mut sim.map.overlay_grid,
        &rules,
        None,
        false,
        true,
        false,
    );
    let ptr_after = sim
        .map
        .zone_grid
        .as_ref()
        .and_then(|z| z.map_for(MovementZone::Normal))
        .unwrap()
        .zone_ids_slice()
        .as_ptr() as usize;
    assert_eq!(
        ptr_before, ptr_after,
        "bridge-only finalization must reuse unchanged ZoneGrid rather than rebuilding"
    );
}
