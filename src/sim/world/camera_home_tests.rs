use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::world::house_base::house_base_coordinate;
use crate::sim::world::house_base::house_outside_zones;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::sim_state_access::rng_state;

fn fixture() -> (Simulation, RuleSet, OverlayTypeRegistry, [InternedId; 2]) {
    fixture_with_ignore(false)
}

fn fixture_with_ignore(
    ignore: bool,
) -> (Simulation, RuleSet, OverlayTypeRegistry, [InternedId; 2]) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        &format!(
            "[Countries]\n0=LocalCountry\n1=OtherCountry\n[LocalCountry]\n[OtherCountry]\n\
             [General]\nBaseUnit=BASEUNIT\n\
             [VehicleTypes]\n0=BASEUNIT\n1=OTHERUNIT\n\
             [BASEUNIT]\nStrength=300\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n{}\
             [OTHERUNIT]\nStrength=300\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
             DeploysInto=YARD\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
             [BuildingTypes]\n0=YARD\n1=OTHER\n\
             [YARD]\nStrength=500\nCost=1000\nFoundation=1x1\nConstructionYard=yes\n\
             Factory=BuildingType\n\
             [OTHER]\nStrength=500\nCost=1000\nFoundation=1x1\nUndeploysInto=BASEUNIT\n",
            if ignore {
                "IgnoreForBaseCenter=yes\n"
            } else {
                ""
            }
        ),
    );
    let houses = std::array::from_fn(|i| {
        let name = sim.interner.intern(if i == 0 { "Local" } else { "Other" });
        let country = sim.interner.intern(if i == 0 {
            "LocalCountry"
        } else {
            "OtherCountry"
        });
        sim.houses.register(HouseState::new(
            name,
            i as u8,
            Some(country),
            i == 0,
            10000,
            10,
        ));
        name
    });
    sim.session.set_current_house_for_test(Some(houses[0]));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    (sim, rules, registry, houses)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, x: u16, y: u16) -> u64 {
    sim.spawn_object(kind, owner, x, y, 0, rules).unwrap()
}

fn clear_base(sim: &mut Simulation, owner: InternedId) {
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_base_geometry_for_test(None, 0);
    house.set_alternate_base_center_for_test((0, 0));
}

fn query(sim: &Simulation, rules: &RuleSet) -> Option<[i32; 3]> {
    let cells = sim
        .map
        .resolved_terrain
        .as_ref()
        .map(NativeCellQuery::canonical);
    home_camera_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        rules,
        cells.as_ref(),
    )
}

fn coord(sim: &Simulation, id: u64) -> [i32; 3] {
    let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
    let point = object_get_coords(
        entity,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    [point.x, point.y, point.z]
}

#[test]
fn home_uses_native_reverse_yard_primary_limbo_and_other_building_priorities() {
    // Original7315A0 controls: earliest_yard, primary_newer/older,
    // skip_limbo_primary, yard_ignores_health_alive and last_other.
    // Steam gamemd. The original observes GetCoords ABI inputs;
    // these checks use actual production objects and their shared coordinate owner.
    let (mut sim, rules, _, houses) = fixture();
    let first = spawn(&mut sim, &rules, "YARD", "Local", 15, 15);
    let other = spawn(&mut sim, &rules, "OTHER", "Local", 17, 15);
    let second = spawn(&mut sim, &rules, "YARD", "Local", 19, 15);
    clear_base(&mut sim, houses[0]);
    sim.production.clear_primary_factory(first);
    sim.production.clear_primary_factory(second);
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert_eq!(
        query(&sim, &rules),
        Some(coord(&sim, first)),
        "no primary: earliest yard"
    );
    sim.production.set_primary_factory_for_test(second);
    assert_eq!(query(&sim, &rules), Some(coord(&sim, second)));
    sim.production.clear_primary_factory(second);
    sim.production.set_primary_factory_for_test(first);
    assert_eq!(query(&sim, &rules), Some(coord(&sim, first)));
    sim.substrate
        .entities
        .status_mut_for_test(first)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    assert_eq!(query(&sim, &rules), Some(coord(&sim, second)));
    {
        let (_, mut first_hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(first)
            .unwrap();
        first_hot
            .status_mut()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        first_hot
            .status_mut()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(false);
        first_hot.health_mut().set_for_test(0);
    }
    assert_eq!(
        query(&sim, &rules),
        Some(coord(&sim, first)),
        "health/alive do not add admission gates"
    );
    sim.substrate
        .entities
        .status_mut_for_test(first)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    sim.substrate
        .entities
        .status_mut_for_test(second)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    assert_eq!(
        query(&sim, &rules),
        Some(coord(&sim, other)),
        "UndeploysInto does not make a ConstructionYard"
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
    let last_other = spawn(&mut sim, &rules, "OTHER", "Local", 21, 15);
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    clear_base(&mut sim, houses[0]);
    assert_eq!(query(&sim, &rules), Some(coord(&sim, last_other)));
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

#[test]
fn home_base_units_use_retained_count_rule_membership_and_existing_human_player_query() {
    // Original last_base_unit, skip_limbo_unit, campaign_control_house,
    // current_house_unit_count_gate and other_building_blocks_unit_scan.
    let (mut sim, rules, _, houses) = fixture();
    let first = spawn(&mut sim, &rules, "BASEUNIT", "Local", 15, 17);
    let other = spawn(&mut sim, &rules, "BASEUNIT", "Other", 17, 17);
    let misleading = spawn(&mut sim, &rules, "OTHERUNIT", "Local", 19, 17);
    let last = spawn(&mut sim, &rules, "BASEUNIT", "Local", 21, 17);
    clear_base(&mut sim, houses[0]);
    assert!(sim.houses[&houses[0]].tracking().vehicles() != 0);
    assert_eq!(query(&sim, &rules), Some(coord(&sim, last)));
    sim.substrate
        .entities
        .status_mut_for_test(last)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    assert_eq!(
        query(&sim, &rules),
        Some(coord(&sim, first)),
        "DeploysInto is not BaseUnit membership"
    );
    assert_ne!(coord(&sim, misleading), coord(&sim, first));
    sim.houses
        .get_mut(&houses[1])
        .unwrap()
        .set_player_control_for_test(true);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    assert_eq!(query(&sim, &rules), Some(coord(&sim, other)));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    assert_eq!(query(&sim, &rules), Some(coord(&sim, first)));
    let building = spawn(&mut sim, &rules, "OTHER", "Local", 16, 15);
    clear_base(&mut sim, houses[0]);
    assert_eq!(
        query(&sim, &rules),
        Some(coord(&sim, building)),
        "an ordinary building suppresses the MCV scan"
    );

    let (mut empty_owner, rules, _, houses) = fixture();
    spawn(&mut empty_owner, &rules, "BASEUNIT", "Other", 16, 17);
    empty_owner
        .session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    empty_owner
        .houses
        .get_mut(&houses[1])
        .unwrap()
        .set_player_control_for_test(true);
    assert_eq!(empty_owner.houses[&houses[0]].tracking().vehicles(), 0);
    assert_eq!(query(&empty_owner, &rules), None);
}

/// Original RA2 reads its centre coordinate (`HouseClass+0x53BC`) itself:
/// the centre cell's centre at height 0, with no alternate centre, and cell
/// (0,0)'s centre is not the empty coordinate (Which_Zone `0x004EAD40`,
/// PickRandomCellInZone `0x004ECA50`).
#[test]
fn ra2_base_coordinate_is_the_centre_at_height_zero() {
    let (mut sim, _, _, houses) = fixture();
    let house = sim.houses.get_mut(&houses[0]).unwrap();
    house.set_base_center((18, 19));
    house.set_alternate_base_center_for_test((19, 20));
    assert_eq!(
        house_base_coordinate(&sim.houses, houses[0], None, true),
        [18 * 256 + 128, 19 * 256 + 128, 0]
    );
    let house = sim.houses.get_mut(&houses[0]).unwrap();
    house.set_base_center((0, 0));
    assert_eq!(
        house_base_coordinate(&sim.houses, houses[0], None, true),
        [128, 128, 0]
    );
}

#[test]
fn home_base_fallback_is_shared_and_local_input_cannot_write_simulation_dummy() {
    let (mut sim, rules, _, houses) = fixture();
    let other = spawn(&mut sim, &rules, "OTHER", "Local", 15, 15);
    let origin = (18, 19);
    sim.houses
        .get_mut(&houses[0])
        .unwrap()
        .set_base_center(origin);
    let cells = sim
        .map
        .resolved_terrain
        .as_ref()
        .map(NativeCellQuery::canonical);
    let base = house_base_coordinate(&sim.houses, houses[0], cells.as_ref(), false);
    assert_eq!(
        query(&sim, &rules),
        Some(base),
        "50DF30 overrides the other-Building fallback"
    );
    assert_ne!(base, coord(&sim, other));
    sim.houses
        .get_mut(&houses[0])
        .unwrap()
        .set_alternate_base_center_for_test((19, 20));
    let cells = sim
        .map
        .resolved_terrain
        .as_ref()
        .map(NativeCellQuery::canonical);
    let alternate = house_base_coordinate(&sim.houses, houses[0], cells.as_ref(), false);
    assert_ne!(alternate, base);
    assert_eq!(query(&sim, &rules), Some(alternate));
    let yard = spawn(&mut sim, &rules, "YARD", "Local", 17, 15);
    sim.houses
        .get_mut(&houses[0])
        .unwrap()
        .set_alternate_base_center_for_test((500, 500));
    let dummy = effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
    );
    dummy.stamp_coord(7, 9);
    let before = sim.state_hash();
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let isolated = NativeCellQuery::isolated(sim.map.resolved_terrain.as_ref().unwrap());
    assert_eq!(
        home_camera_coordinate(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &rules,
            Some(&isolated)
        ),
        Some(coord(&sim, yard))
    );
    assert_eq!(
        sim.state_hash(),
        before,
        "H's isolated query does not mutate peer state"
    );
    assert_eq!(dummy.snapshot().coord, (7, 9));
    assert_eq!(query(&sim, &rules), Some(coord(&sim, yard)));
    assert_eq!(
        dummy.snapshot().coord,
        (500, 500),
        "the base query runs even when the yard wins"
    );
    assert_eq!(
        sim.state_hash(),
        before,
        "unretained Dummy coordinates follow the existing hash policy"
    );
    dummy.stamp_coord(7, 9);
    house_outside_zones(
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        houses[0],
        [100, 100, 0],
        false,
    );
    assert_eq!(
        dummy.snapshot().coord,
        (500, 500),
        "WhichZone uses the same corrected coordinate owner"
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

#[test]
fn home_primary_and_base_geometry_survive_real_snapshot_restore() {
    let (mut sim, rules, _, houses) = fixture();
    let first = spawn(&mut sim, &rules, "YARD", "Local", 15, 15);
    let second = spawn(&mut sim, &rules, "YARD", "Local", 19, 15);
    sim.production.set_primary_factory_for_test(second);
    sim.houses
        .get_mut(&houses[0])
        .unwrap()
        .set_alternate_base_center_for_test((18, 19));
    let expected = query(&sim, &rules);
    assert_eq!(expected, Some(coord(&sim, second)));
    assert_ne!(expected, Some(coord(&sim, first)));
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Home camera", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    resolve_type_handles(&mut restored.interner, &mut restored.rule_handles, &rules);
    assert_eq!(query(&restored, &rules), expected);
    restored.session.set_current_house_for_test(None);
    assert_eq!(query(&restored, &rules), None, "headless boundary");
}

/// CenterCameraOnPlayerTechnos (`0x004AC4F0`) averages the Location of the
/// current player's Technos out of Limbo, whatever their class or ID, at Z 0.
/// Another house's earlier building does not count. With none, the opening
/// view is the base coordinate; an observer with no base gets no native view.
#[test]
fn opening_view_averages_player_technos_else_takes_the_base() {
    let (mut sim, rules, registry, houses) = fixture();
    spawn(&mut sim, &rules, "YARD", "Other", 15, 15);
    let unit = spawn(&mut sim, &rules, "BASEUNIT", "Local", 16, 17);
    let building = spawn(&mut sim, &rules, "OTHER", "Local", 20, 19);
    let limbo = spawn(&mut sim, &rules, "BASEUNIT", "Local", 18, 17);
    sim.substrate
        .entities
        .status_mut_for_test(limbo)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    let location = |sim: &Simulation, id: u64| {
        crate::sim::movement::ground_pose::position_world_xy(
            &sim.substrate.entities.get(id).unwrap().position,
        )
    };
    let ([ux, uy], [bx, by]) = (location(&sim, unit), location(&sim, building));
    let (x, y) = ((ux + bx) / 2, (uy + by) / 2);
    assert_eq!(
        opening_view_on_player_technos(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.interner,
            &rules,
            None,
        ),
        Some(([x, y, 0], ((x / 256) as u16, (y / 256) as u16)))
    );
    // The non-campaign post-map pass publishes it for the loader.
    let roster = crate::map::houses::HouseRoster::default();
    let output = sim
        .finalize_scenario_post_map(crate::sim::scenario_post_map::ScenarioPostMapInput {
            map_width: 33,
            map_height: 33,
            fill_silos: false,
            rules: &rules,
            construction_rules: crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            overlay_registry: &registry,
            house_roster: &roster,
            skirmish_session: None,
            campaign_map: None,
            stage_home_global: None,
        })
        .unwrap();
    assert_eq!(output.opening_view_coord, Some([x, y, 0]));
    assert_eq!(
        output.opening_view_cell,
        Some(((x / 256) as u16, (y / 256) as u16))
    );

    for id in [unit, building] {
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);
    }
    sim.houses
        .get_mut(&houses[0])
        .unwrap()
        .set_base_center((18, 19));
    let [x, y, _] = house_base_coordinate(&sim.houses, houses[0], None, false);
    assert_eq!(
        opening_view_on_player_technos(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.interner,
            &rules,
            None,
        ),
        Some(([x, y, 0], (18, 19)))
    );
    clear_base(&mut sim, houses[0]);
    assert_eq!(
        opening_view_on_player_technos(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.interner,
            &rules,
            None,
        ),
        None
    );
}

#[test]
fn opening_view_keeps_both_axes_for_a_large_starting_force() {
    use crate::sim::{combat::Health, game_entity::GameEntity};

    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    sim.session.set_current_house_for_test(Some(owner));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session.set_map_width_for_test(1016);
    sim.session.set_map_height_for_test(1016);
    sim.set_playfield_bounds_for_test(Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(504, 2, 5, 500, 500),
    ));
    let kind = sim.interner.intern("MTNK");
    let rules = RuleSet::from_ini(
        &crate::rules::ini_parser::IniFile::from_str("[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n"),
    )
    .unwrap();
    // A map can give the local house units before the opening camera runs.
    // Both sums exceed i32 even though every unit fits in the playable area.
    for id in 0..20_000u16 {
        let (mut tank, mut hot) = GameEntity::new_at_frame_zero_for_test(
            u64::from(id) + 1,
            450 + id % 200,
            450 + id / 200,
            0,
            0,
            owner,
            Health::new(300),
            kind,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        tank.seldom
            .discovery
            .set_owned_by_current_house_for_test(true);
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.substrate.entities.insert_pair((tank, hot));
    }
    assert_eq!(
        opening_view_on_player_technos(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.interner,
            &rules,
            None,
        ),
        Some(([140_800, 128_000, 0], (550, 500)))
    );
}

/// Phobos `DisplayClass_ComputeStartPosition_IllegalCoords`
/// (`Ext/House/Hooks.cpp:111-120`, `0x4AC534`): an `IgnoreForBaseCenter=yes`
/// starting techno is skipped from both the sum and the count, leaving the
/// House base coordinate in place; the key absent keeps the scanned centre.
#[test]
fn an_ignored_starting_techno_leaves_the_start_position_scan() {
    for (ignore, expected) in [(true, (18, 19)), (false, (16, 17))] {
        let (mut sim, rules, _, houses) = fixture_with_ignore(ignore);
        assert_eq!(
            rules
                .object("BASEUNIT")
                .unwrap()
                .phobos_ignore_for_base_center,
            ignore
        );
        spawn(&mut sim, &rules, "BASEUNIT", "Local", 16, 17);
        sim.houses
            .get_mut(&houses[0])
            .unwrap()
            .set_base_center((18, 19));
        let view = opening_view_on_player_technos(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.interner,
            &rules,
            None,
        )
        .expect("the current House has a base coordinate");
        assert_eq!(view.1, expected, "IgnoreForBaseCenter={ignore}");
    }
}
