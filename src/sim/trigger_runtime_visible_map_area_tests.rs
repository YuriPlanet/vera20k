//! Trigger action 40, Change visible map area: its parameter read, the playfield
//! it sets in the same frame, and what the cells it adds reveal.

use super::*;

#[test]
fn change_visible_map_area_uses_native_parameter_indices_and_atoi() {
    let fields = vec![
        "991".to_string(),
        "-774".to_string(),
        "2cells".to_string(),
        "41".to_string(),
        "junk".to_string(),
        "+38tail".to_string(),
        "A".to_string(),
    ];
    assert_eq!(parse_visible_map_area(&fields), Some([2, 41, 0, 38]));
    assert_eq!(parse_visible_map_area(&fields[..5]), None);
}

#[test]
fn trigger_action_40_normalizes_and_refreshes_authority_same_frame() {
    use crate::map::map_file::MapHeader;
    use crate::map::playfield::PlayfieldBounds;
    use crate::map::resolved_terrain::zone_class;
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::pathfinding::PathGrid;
    use crate::sim::pathfinding::zone_map::ZONE_INVALID;

    // Stock all06umd-shaped payload: 40,0,0,2,41,56,38,A. With params equal
    // to chunk[1..], ParamType/Param3 are the first two zeroes and LocalSize
    // is exactly params[2..=5].
    let map = trigger_fixture_map(
        "[Triggers]\nAREA=Neutral,<none>,Change visible map area,0,1,1,1,0\n\
         [Events]\nAREA=1,47,0,0\n[Actions]\nAREA=1,40,0,0,2,41,56,38,A\n\
         [Tags]\nAREA_TAG=0,Change visible map area,AREA\n",
    );
    let header = MapHeader {
        theater: "TEMPERATE".to_string(),
        fill: "Clear".to_string(),
        level: 0,
        width: 80,
        height: 58,
        local_left: 2,
        local_top: 4,
        local_width: 76,
        local_height: 48,
    };
    let mut sim = Simulation::new();
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    sim.install_playfield_from_map_header(&header);
    let initial_bounds = sim.playfield_bounds().expect("initial playfield");
    let mut terrain = flat_trigger_playfield_terrain(100, 100);
    terrain.recalc_playfield_attributes(initial_bounds);
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    sim.map.resolved_terrain = Some(terrain);
    rebuild_zone_grid(
        sim.playfield_bounds(),
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &path_grid,
    );
    install_map_triggers(&mut sim, &map);
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );

    let before_zone = sim
        .map
        .zone_grid
        .as_ref()
        .and_then(|zones| zones.map_for(MovementZone::Normal))
        .expect("normal zone")
        .zone_at(50, 50, MovementLayer::Ground);
    assert_ne!(before_zone, ZONE_INVALID);
    assert!(
        !sim.map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(50, 50)
            .unwrap()
            .outside_playfield
    );

    let tick = ordinary_master_frame(&mut sim, None, None, true);

    assert_eq!(
        sim.playfield_bounds(),
        Some(PlayfieldBounds {
            base: 80,
            off_fc: 2,
            off_100: 41,
            off_104: 56,
            // Raw 38 clips to Size bottom 17, then the six-cell margin caps 11.
            off_108: 11,
        })
    );
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    assert!(terrain.cell(50, 50).unwrap().outside_playfield);
    assert_eq!(terrain.cell(50, 50).unwrap().zone_type, zone_class::OUTSIDE);
    assert!(!terrain.cell(85, 85).unwrap().outside_playfield);
    assert_eq!(terrain.cell(85, 85).unwrap().zone_type, zone_class::GROUND);
    let zones = sim.map.zone_grid.as_ref().expect("zones rebuilt");
    let normal = zones.map_for(MovementZone::Normal).expect("normal zone");
    assert_eq!(normal.zone_at(50, 50, MovementLayer::Ground), ZONE_INVALID);
    assert_ne!(normal.zone_at(85, 85, MovementLayer::Ground), ZONE_INVALID);
    assert!(sim.dirty_cells.radar().is_empty());
    assert_eq!(sim.dirty_cells.radar_generation(), 0);
    assert_eq!(sim.playfield_revision(), 1);
    assert_eq!(tick.state_hash, Some(sim.state_hash()));

    // FUN_006E21E0 rebuilds radar surfaces for every firing. A second writer
    // must not disappear behind the persistent per-cell dirty-list dedup gate.
    assert!(sim.change_visible_map_area(
        [4, 40, 54, 12],
        crate::sim::world::UninitContext::new(crate::rules::ruleset::RuleSet::empty_for_test())
    ));
    assert_eq!(sim.playfield_revision(), 2);
    assert!(sim.change_visible_map_area(
        [4, 40, 54, 12],
        crate::sim::world::UninitContext::new(crate::rules::ruleset::RuleSet::empty_for_test())
    ));
    assert_eq!(sim.playfield_revision(), 3);
    assert!(sim.dirty_cells.radar().is_empty());

    let bytes = GameSnapshot::save(&sim, 0, 0, "all06umd.map", 0);
    let restored = GameSnapshot::load(&bytes)
        .expect("action-40 snapshot loads")
        .sim;
    assert_eq!(restored.playfield_bounds(), sim.playfield_bounds());
    assert_eq!(
        restored.playfield_size_height(),
        sim.playfield_size_height()
    );
    assert_eq!(restored.playfield_revision(), sim.playfield_revision());
}

/// A flat 100x100 map whose playfield action 40 grows from `[30, 20, 8, 6]`
/// to [`ACTION40_GROWN`], with the cells that growth adds.
fn action40_growth_fixture() -> (Simulation, Vec<(u16, u16)>) {
    use crate::map::map_file::MapHeader;
    use crate::map::playfield::PlayfieldBounds;

    let header = MapHeader {
        theater: "TEMPERATE".to_string(),
        fill: "Clear".to_string(),
        level: 0,
        width: 80,
        height: 58,
        local_left: 30,
        local_top: 20,
        local_width: 8,
        local_height: 6,
    };
    let mut sim = Simulation::new();
    sim.install_playfield_from_map_header(&header);
    let initial = sim.playfield_bounds().unwrap();
    let expanded = PlayfieldBounds::from_raw_local_size(80, 58, ACTION40_GROWN);
    let added = (0u16..100)
        .flat_map(|ry| (0u16..100).map(move |rx| (rx, ry)))
        .filter(|&(rx, ry)| {
            expanded.contains_height_aware_packed(rx.into(), ry.into(), 0, 0)
                && !initial.contains_height_aware_packed(rx.into(), ry.into(), 0, 0)
        })
        .collect();
    sim.fog.set_width_for_test(100);
    sim.fog.set_height_for_test(100);
    sim.map.resolved_terrain = Some(flat_trigger_playfield_terrain(100, 100));
    (sim, added)
}

#[test]
fn techno_playfield_action_40_exact_recompute_and_mobile_reveal_callback() {
    use crate::map::playfield::PlayfieldBounds;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::Health;
    use crate::sim::house_state::HouseState;

    let (mut sim, candidates) = action40_growth_fixture();
    let expanded = PlayfieldBounds::from_raw_local_size(80, 58, ACTION40_GROWN);
    let mobile_cell = candidates
        .get(candidates.len() / 2)
        .copied()
        .expect("expansion adds cells");
    let building_cell = candidates
        .iter()
        .copied()
        .max_by_key(|&(rx, ry)| {
            i32::from(rx).abs_diff(i32::from(mobile_cell.0))
                + i32::from(ry).abs_diff(i32::from(mobile_cell.1))
        })
        .expect("distant expansion cell");
    assert!(mobile_cell.0.abs_diff(building_cell.0) + mobile_cell.1.abs_diff(building_cell.1) > 10);
    let veteran_probe = [(3i32, 0i32), (-3, 0), (0, 3), (0, -3)]
        .into_iter()
        .find_map(|(dx, dy)| {
            let rx = i32::from(mobile_cell.0) + dx;
            let ry = i32::from(mobile_cell.1) + dy;
            (rx >= 0
                && ry >= 0
                && rx < 100
                && ry < 100
                && expanded.contains_height_aware_packed(rx, ry, 0, 0))
            .then_some((rx as u16, ry as u16))
        })
        .expect("effective veteran sight probe");
    // `UpdateReveal @ 0x0070AF50`: the veteran bonus is `ftol(Sight *
    // VeteranSight)` for a `SIGHT`-ability type, so the probe at distance 3
    // needs `1 * 3` and the ability — not the old additive `1 + 3`.
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nVeteranSight=3\nRevealByHeight=no\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nVeteranAbilities=SIGHT\n",
    ))
    .expect("effective-sight action fixture");

    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), true, 0, 10));
    let mobile_type = sim.interner.intern("MTNK");
    let building_type = sim.interner.intern("GAPOWR");
    let mobile = GameEntity::new_at_frame_zero_for_test(
        1,
        mobile_cell.0,
        mobile_cell.1,
        0,
        0,
        owner,
        Health::new(100),
        mobile_type,
        EntityCategory::Unit,
        100,
        1,
        true,
    );
    let building = GameEntity::new_at_frame_zero_for_test(
        2,
        building_cell.0,
        building_cell.1,
        0,
        0,
        owner,
        Health::new(100),
        building_type,
        EntityCategory::Structure,
        0,
        1,
        false,
    );
    sim.substrate.entities.insert_pair(mobile);
    sim.substrate.entities.insert_pair(building);
    for id in [1, 2] {
        let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    }

    assert!(sim.change_visible_map_area(
        ACTION40_GROWN,
        crate::sim::world::UninitContext::new(&rules)
    ));
    assert!(sim.substrate.entities.in_playfield(1));
    assert!(sim.substrate.entities.in_playfield(2));
    assert!(
        sim.fog
            .is_cell_revealed(owner, mobile_cell.0, mobile_cell.1)
    );
    assert!(
        sim.fog
            .is_cell_revealed(owner, veteran_probe.0, veteran_probe.1),
        "0x0070ADC0 callback must use the shared veteran-adjusted sight, not raw VisionRange"
    );
    assert!(
        !sim.fog
            .is_cell_revealed(owner, building_cell.0, building_cell.1),
        "FUN_006E21E0 excludes BuildingClass from the false-to-true callback"
    );

    assert!(sim.change_visible_map_area(
        [30, 20, 8, 6],
        crate::sim::world::UninitContext::new(&rules)
    ));
    assert!(!sim.substrate.entities.in_playfield(1));
    assert!(!sim.substrate.entities.in_playfield(2));
    assert!(sim.change_visible_map_area(
        ACTION40_GROWN,
        crate::sim::world::UninitContext::new(&rules)
    ));
    assert!(sim.substrate.entities.in_playfield(1));
    assert!(sim.substrate.entities.in_playfield(2));
}

/// Places one live, out-of-Limbo object per `(owner, type, category, health)`
/// on `added` cells far apart, with sight 1 and ids from 1; returns the cells.
fn action40_objects(
    sim: &mut Simulation,
    added: &[(u16, u16)],
    objects: &[(crate::sim::intern::InternedId, &str, EntityCategory, i32)],
) -> Vec<(u16, u16)> {
    let step = (added.len() - 1) / objects.len().saturating_sub(1).max(1);
    let cells: Vec<_> = (0..objects.len()).map(|i| added[i * step]).collect();
    for (i, a) in cells.iter().enumerate() {
        for b in &cells[i + 1..] {
            assert!(a.0.abs_diff(b.0) + a.1.abs_diff(b.1) > 6, "{a:?} {b:?}");
        }
    }
    for (index, (&(rx, ry), &(owner, type_name, category, health))) in
        cells.iter().zip(objects).enumerate()
    {
        let type_ref = sim.interner.intern(type_name);
        let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            index as u64 + 1,
            rx,
            ry,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(health),
            type_ref,
            category,
            0,
            1,
            category == EntityCategory::Unit,
        );
        let status = hot.status_mut_for_test();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        sim.substrate.entities.insert_pair((entity, hot));
    }
    cells
}

fn action40_rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[General]\nRevealByHeight=no\n[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n1=DRON\n",
    ))
    .expect("action 40 sight fixture")
}

/// `MapClass::Set_Clipped_LocalSize @ 0x00567230` Sees for a 0 -> 1 flip
/// whose owner passes IsHumanPlayer `0x0050B6F0` (in a campaign, IsHuman or
/// PlayerControl) and that is alive and out of Limbo. It tests no Health, so
/// an infantry corpse (Health 0) reveals; a dying SHP wreck does not, since
/// its native UnInit cleared IsAlive.
#[test]
fn action40_sees_for_corpses_and_player_controlled_houses_not_wrecks() {
    use crate::sim::house_state::HouseState;

    let (mut sim, added) = action40_growth_fixture();
    let player = sim.interner.intern("Americans");
    let controlled = sim.interner.intern("British");
    let computer = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(player, 0, Some(player), true, 0, 10));
    let mut british = HouseState::new(controlled, 0, Some(controlled), false, 0, 10);
    british.set_player_control_for_test(true);
    sim.houses.register(british);
    sim.houses
        .register(HouseState::new(computer, 1, Some(computer), false, 0, 10));
    let objects = [
        (player, "E1", EntityCategory::Infantry, 0),
        (controlled, "MTNK", EntityCategory::Unit, 100),
        (computer, "MTNK", EntityCategory::Unit, 100),
        (player, "DRON", EntityCategory::Unit, 0),
    ];
    let cells = action40_objects(&mut sim, &added, &objects);
    sim.substrate
        .entities
        .status_mut_for_test(4)
        .unwrap()
        .death_mut_for_test()
        .set_dying_for_test(true);

    let rules = action40_rules();
    assert!(sim.change_visible_map_area(
        ACTION40_GROWN,
        crate::sim::world::UninitContext::new(&rules)
    ));
    let revealed = objects
        .iter()
        .zip(cells)
        .map(|(&(house, ..), (rx, ry))| sim.fog.is_cell_revealed(house, rx, ry))
        .collect::<Vec<_>>();
    assert_eq!(revealed, [true, true, false, false]);
}

/// In a network game 0x0050B6F0 passes only on the owner's own client
/// (0x0050B716), so See writes only the owner's map: not an ally's, which
/// `AllyReveal=` would otherwise admit.
#[test]
fn action40_network_see_writes_only_the_owners_map() {
    use crate::sim::house_state::HouseState;

    let (mut sim, added) = action40_growth_fixture();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
    let owner = sim.interner.intern("Americans");
    let ally = sim.interner.intern("British");
    for (side, house) in [(0, owner), (1, ally)] {
        sim.houses
            .register(HouseState::new(house, side, Some(house), true, 0, 10));
    }
    sim.house_alliances_mut_for_test()
        .insert("AMERICANS".into(), ["BRITISH".to_string()].into());
    let cells = action40_objects(
        &mut sim,
        &added,
        &[(owner, "MTNK", EntityCategory::Unit, 100)],
    );

    let rules = action40_rules();
    assert!(rules.general.ally_reveal);
    assert!(sim.change_visible_map_area(
        ACTION40_GROWN,
        crate::sim::world::UninitContext::new(&rules)
    ));
    let (rx, ry) = cells[0];
    assert!(sim.fog.is_cell_revealed(owner, rx, ry));
    assert!(!sim.fog.is_cell_revealed(ally, rx, ry));
}
