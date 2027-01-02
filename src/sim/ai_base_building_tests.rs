use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::power_system::PowerState;
use crate::sim::world::install_session_admission;
use serde_json::Value;

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/ai_base_building_oracle.json")
}

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

#[test]
fn suggest_new_object_matches_original_raw_factory_dispatch_table() {
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_no_factories_events.json",
    ))
    .unwrap();
    let dispatch = &corpus["factory"]["suggest_dispatch"];
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[VehicleTypes]\n0=U\n[InfantryTypes]\n0=I\n[AircraftTypes]\n0=A\n[B]\n[U]\n[I]\n[A]\n",
    )).unwrap();
    let mut sim = Simulation::with_seed(31);
    let owner = sim.interner.intern("AI");
    let mut house = HouseState::new(owner, 0, None, false, 1000, 10);
    house.ai_production_mut().set_for_test(0, 0, true);
    for kind in [
        UnitChoiceKind::Unit,
        UnitChoiceKind::Infantry,
        UnitChoiceKind::Aircraft,
    ] {
        house.ai_unit_choices_mut().set(kind, 0);
    }
    sim.houses.register(house);
    // Original jump targets load the existing four House choices. The saved
    // byte table establishes aliases; this is control-flow/data evidence,
    // not an execution of a complete native production queue.
    for row in corpus["factory"]["rtti_name_table"].as_array().unwrap() {
        let rtti = int(&row["value"]) as i32;
        let entry = dispatch["aliases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|alias| int(&alias["rtti"]) == i64::from(rtti))
            .map_or(int(&dispatch["default_entry"]), |alias| {
                int(&alias["entry"])
            });
        let expected = match entry {
            0x4fbddc => Some("B"),
            0x4fbdaf => Some("U"),
            0x4fbdc6 => Some("I"),
            0x4fbd99 => Some("A"),
            0x4fbdf3 => None,
            _ => panic!("unreviewed native jump target {entry:x}"),
        };
        assert_eq!(
            suggest_new_object(&sim.houses, &rules, owner, rtti, false)
                .map(|object| object.id.as_str()),
            expected,
            "{row}"
        );
    }
}

/// The oracle's BuildingTypes, in its array order, then the economy's lists
/// and the walls' types (the oracle's 13 and 14).
fn rules(advanced_prerequisite: &str) -> RuleSet {
    let text = format!(
        "[General]\nWallTower=WALLTOWER\nGDIPowerPlant=GPOWER\nNodRegularPower=NPOWER\n\
         NodAdvancedPower=NAPOWER\nThirdPowerPlant=TPOWER\nAIAlternateProductionCreditCutoff=2000\n\
         AIPickWallDefensePercent=30,50,70\n\
         [AI]\nBuildConst=YARD\nBuildBarracks=BARRA,BARRB\nBuildWeapons=WEAPA,WEAPB\n\
         ConcreteWalls=WALL\n\
         [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=GPOWER\n1=NPOWER\n2=NAPOWER\n3=TPOWER\n4=YARD\n5=DRAINER\n\
         6=WALLTOWER\n7=DOCK\n8=PLAIN\n9=BARRA\n10=BARRB\n11=WEAPA\n12=WEAPB\n\
         13=WALL\n14=GUARDED\n\
         [GPOWER]\nPower=100\n[NPOWER]\nPower=100\n[NAPOWER]\nPower=200\n{advanced_prerequisite}\n\
         [TPOWER]\nPower=100\n[YARD]\nConstructionYard=yes\nPower=-50\n[DRAINER]\nPower=-50\n\
         [WALLTOWER]\n[DOCK]\nNaval=yes\n[PLAIN]\n[BARRA]\n[BARRB]\n[WEAPA]\n[WEAPB]\n\
         [WALL]\nWall=yes\n[GUARDED]\nStrength=500\nProtectWithWall=yes\n"
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&text),
        &IniFile::from_str("[GUARDED]\nFoundation=2x2\n"),
    )
    .unwrap()
}

fn computer_house(game_mode_nonzero: bool) -> (Simulation, InternedId) {
    let mut sim = Simulation::new();
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(game_mode_nonzero),
    );
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 10_000, 10));
    (sim, owner)
}

#[test]
fn managed_ai_base_controls_reservation_and_production_together() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let campaign = ScenarioGameMode::from_game_mode(0);
    let skirmish = ScenarioGameMode::from_game_mode(5);
    let campaign_rules = campaign.stock_rule_policy(None);
    let rules = rules("");
    let building = rules.object("PLAIN").unwrap();
    for (mode, policy, site_admitted, production_mode) in [
        (campaign, campaign_rules, true, 0),
        (skirmish, skirmish.stock_rule_policy(None), false, 2),
        (
            campaign,
            campaign_rules.with_uses_managed_ai_base(true),
            false,
            2,
        ),
        (campaign, campaign_rules.with_uses_ai_economy(true), true, 0),
    ] {
        let (mut sim, owner) = computer_house(false);
        install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, None, policy);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .set_credits_for_test(0);

        assert_eq!(
            reserved_near(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.base_reservations,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &rules,
                owner,
                building,
                (20, 20)
            ),
            site_admitted,
        );
        economy_state_machine(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &sim.power_states,
            &rules,
            owner,
            true,
        );
        assert_eq!(sim.houses[&owner].ai_production().mode(), production_mode);
    }
}

#[test]
fn the_placement_retry_wait_matches_native() {
    let oracle = oracle();
    let mut general = rules("").general;
    for row in oracle["placement_delay"].as_array().unwrap() {
        general.placement_delay = f64::from_bits(row["minutes_bits"].as_u64().unwrap());
        assert_eq!(
            i64::from(general.placement_delay_frames()),
            int(&row["frames"]),
            "{row}"
        );
    }
}

const EXIT_RULES: &str = "[General]\nAIAlternateProductionCreditCutoff=2000\n\
    MaximumBuildingPlacementFailures=2\n\
    [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=TANK\n\
    [BuildingTypes]\n0=YARD\n1=PLAIN\n\
    [YARD]\nStrength=1000\nConstructionYard=yes\n\
    [PLAIN]\nStrength=1000\n\
    [TANK]\nStrength=300\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [Clear]\nBuildable=yes\n";

/// A skirmish computer house with a yard at (12, 12) and one plan node, PLAIN
/// at (16, 16) with its foundation reserved, inside the fixture's
/// `In_Bounds` diamond; the finished PLAIN waits in limbo. Returns the yard
/// and the product.
fn exit_fixture() -> (Simulation, RuleSet, InternedId, u64, u64) {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(EXIT_RULES),
        &IniFile::from_str("[YARD]\nFoundation=2x2\n[PLAIN]\nFoundation=2x2\n"),
    )
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 10_000, 10));
    let yard = sim
        .spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    let plain = rules.building_type_index("PLAIN").unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
        type_or_control: plain,
        packed_cell: pack_base_plan_cell(16, 16),
        filled: false,
        retry_count: 0,
    }]);
    for (x, y) in [(16, 16), (17, 16), (16, 17), (17, 17)] {
        sim.substrate
            .base_reservations
            .reserve(sim.map.resolved_terrain.as_ref(), x, y, 0);
    }
    let product = sim
        .construct_object_limbo_at_height(
            "PLAIN",
            "AIHouse",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    (sim, rules, owner, yard, product)
}

#[test]
fn planned_upgrades_install_once_per_host_and_advance_the_yard() {
    let (mut sim, rules, owner, yard, hosts) = upgrade_fixture(2);
    let upgrade = rules.building_type_index("TURBINE").unwrap();
    // The first site has no host. Keep it available for a later rebuild.
    let nodes = [9, 16, 19].map(|x| BasePlanNode {
        type_or_control: upgrade,
        packed_cell: pack_base_plan_cell(x, 16),
        filled: false,
        retry_count: 0,
    });
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(nodes.to_vec());
    for (i, host) in hosts.into_iter().enumerate() {
        let mut effects = crate::sim::world::FrameEffects::default();
        let product = sim
            .construct_object_limbo_at_height(
                "TURBINE",
                "AIHouse",
                0,
                0,
                0,
                0,
                &rules,
                &mut effects,
            )
            .unwrap();
        assert_eq!(
            exit_building(&mut sim, &rules, yard, product, None, &mut effects),
            BuildingExit::Placed,
        );
        // The factory records the temporary before the end-of-frame delete pass.
        assert!(sim.pending_delete().contains_object(&product));
        assert_eq!(
            sim.substrate
                .entities
                .get(host)
                .unwrap()
                .building_upgrades()
                .count(),
            1
        );
        assert_eq!(
            find_node(
                &sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.houses,
                sim.map.overlay_grid.as_ref(),
                &rules,
                owner,
                upgrade,
                None
            ),
            (i == 0).then_some(2),
        );
    }
    sim.assess_power_for_test(&rules);
    assert_eq!(sim.power_states()[&owner].effective_totals(), (700, 0));
    sim.spawn_object("PLAIN", "AIHouse", 9, 16, 0, &rules)
        .unwrap();
    assert_eq!(
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            -1,
            None,
        ),
        Some(0),
    );
}

fn upgrade_fixture(slots: i32) -> (Simulation, RuleSet, InternedId, u64, [u64; 2]) {
    let ini = EXIT_RULES
        .replace("1=PLAIN", "1=PLAIN\n2=TURBINE\n3=RADAR\n4=COIL")
        .replace("[PLAIN]", &format!("[PLAIN]\nPower=200\nUpgrades={slots}"));
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "{ini}\n[TURBINE]\nStrength=100\nPowersUpBuilding=PLAIN\nPowersUpToLevel=-1\nPower=150\n[COIL]\nStrength=100\nPowersUpBuilding=PLAIN\nPowersUpToLevel=-1\n[RADAR]\nStrength=100\nPowersUpBuilding=PLAIN\nPowersUpToLevel=1\n"
        )),
        &IniFile::from_str("[YARD]\nFoundation=2x2\n[PLAIN]\nFoundation=2x2\n"),
    )
    .unwrap();
    let (mut sim, owner) = computer_house(false);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let yard = sim
        .spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    let hosts = [16, 19].map(|x| {
        sim.spawn_object("PLAIN", "AIHouse", x, 16, 0, &rules)
            .unwrap()
    });
    (sim, rules, owner, yard, hosts)
}

#[test]
fn an_aircraft_blocks_fixed_upgrades_but_a_generated_order_can_use_another_host() {
    use crate::sim::occupancy::CellListInsertion;

    let (mut sim, rules, owner, yard, [blocked, free]) = upgrade_fixture(2);
    let turbine = rules.building_type_index("TURBINE").unwrap();
    let fixed = pack_base_plan_cell(16, 16);
    let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
    plan.rebuild([turbine, turbine]);
    plan.assign_site(0, fixed);
    let next = |sim: &mut Simulation| {
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            turbine,
            None,
        )
    };
    assert_eq!(next(&mut sim), Some(0));
    let aircraft = 60;
    let plane = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        aircraft,
        16,
        16,
        0,
        0,
        owner,
        crate::sim::combat::Health::new(100),
        sim.interner.intern("PARKED"),
        EntityCategory::Aircraft,
        0,
        10,
        true,
    );
    sim.substrate.entities.insert_pair(plane);
    sim.substrate.occupancy.add(
        16,
        16,
        aircraft,
        MovementLayer::Ground,
        None,
        CellListInsertion::PrependNonBuilding,
    );
    assert_eq!(next(&mut sim), Some(1));
    let mut effects = crate::sim::world::FrameEffects::default();
    let product = sim
        .construct_object_limbo_at_height("TURBINE", "AIHouse", 0, 0, 0, 0, &rules, &mut effects)
        .unwrap();
    assert_eq!(
        exit_building(&mut sim, &rules, yard, product, None, &mut effects),
        BuildingExit::Placed
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(blocked)
            .unwrap()
            .building_upgrades()
            .count(),
        0
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(free)
            .unwrap()
            .building_upgrades()
            .count(),
        1
    );
    assert_eq!(sim.houses[&owner].base_plan().nodes()[0].packed_cell, fixed);
    assert_eq!(next(&mut sim), None);
    sim.substrate.occupancy.remove(16, 16, aircraft);
    assert_eq!(next(&mut sim), Some(0));
}

#[test]
fn unplaced_upgrade_uses_one_free_host_and_respects_the_next_fixed_site() {
    let (mut sim, rules, owner, yard, [reserved, free]) = upgrade_fixture(2);
    let upgrade = rules.building_type_index("TURBINE").unwrap();
    let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
    plan.rebuild([upgrade, upgrade]);
    plan.assign_site(1, pack_base_plan_cell(16, 16));
    let mut effects = crate::sim::world::FrameEffects::default();
    let product = sim
        .construct_object_limbo_at_height("TURBINE", "AIHouse", 0, 0, 0, 0, &rules, &mut effects)
        .unwrap();
    assert_eq!(
        exit_building(&mut sim, &rules, yard, product, None, &mut effects),
        BuildingExit::Placed
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(reserved)
            .unwrap()
            .building_upgrades()
            .count(),
        0
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(free)
            .unwrap()
            .building_upgrades()
            .count(),
        1
    );
    assert_eq!(
        sim.houses[&owner].base_plan().nodes()[0].packed_cell,
        pack_base_plan_cell(19, 16)
    );
    sim.spawn_object("PLAIN", "AIHouse", 9, 16, 0, &rules)
        .unwrap();
    assert_eq!(
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            upgrade,
            None
        ),
        Some(1)
    );
}

#[test]
fn a_different_fixed_upgrade_keeps_its_required_first_slot() {
    let (mut sim, rules, owner, _, _) = upgrade_fixture(2);
    let turbine = rules.building_type_index("TURBINE").unwrap();
    let radar = rules.building_type_index("RADAR").unwrap();
    let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
    plan.rebuild([turbine, radar]);
    plan.assign_site(1, pack_base_plan_cell(16, 16));
    let selected = planned_upgrade_site(
        &sim.substrate,
        &sim.interner,
        &sim.houses,
        &rules,
        owner,
        0,
        rules.building_type_at(turbine).unwrap(),
        Some(&sim.house_alliances),
    );
    assert_eq!(selected, Some(pack_base_plan_cell(19, 16)));
}

#[test]
fn repeated_fixed_orders_each_install_one_upgrade_up_to_capacity() {
    let (mut sim, rules, owner, yard, [host, _]) = upgrade_fixture(2);
    let turbine = rules.building_type_index("TURBINE").unwrap();
    let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
    plan.rebuild([turbine; 3]);
    for index in 0..3 {
        plan.assign_site(index, pack_base_plan_cell(16, 16));
    }
    for count in 0..=2 {
        let next = find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            turbine,
            None,
        );
        assert_eq!(next, (count < 2).then_some(count));
        assert_eq!(
            sim.substrate
                .entities
                .get(host)
                .unwrap()
                .building_upgrades()
                .count() as usize,
            count
        );
        if next.is_some() {
            let mut effects = crate::sim::world::FrameEffects::default();
            let product = sim
                .construct_object_limbo_at_height(
                    "TURBINE",
                    "AIHouse",
                    0,
                    0,
                    0,
                    0,
                    &rules,
                    &mut effects,
                )
                .unwrap();
            assert_eq!(
                exit_building(&mut sim, &rules, yard, product, None, &mut effects),
                BuildingExit::Placed
            );
        }
    }
}

#[test]
fn a_partly_filled_fixed_order_reserves_its_remaining_slot() {
    let (mut sim, rules, owner, yard, _) = upgrade_fixture(2);
    let turbine = rules.building_type_index("TURBINE").unwrap();
    let coil = rules.building_type_index("COIL").unwrap();
    let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
    plan.rebuild([coil, turbine, turbine]);
    for index in [1, 2] {
        plan.assign_site(index, pack_base_plan_cell(16, 16));
    }
    for kind in ["TURBINE", "COIL", "TURBINE"] {
        let mut effects = crate::sim::world::FrameEffects::default();
        let product = sim
            .construct_object_limbo_at_height(kind, "AIHouse", 0, 0, 0, 0, &rules, &mut effects)
            .unwrap();
        assert_eq!(
            exit_building(&mut sim, &rules, yard, product, None, &mut effects),
            BuildingExit::Placed,
            "{kind}",
        );
    }
    assert_eq!(
        sim.houses[&owner].base_plan().nodes()[0].packed_cell,
        pack_base_plan_cell(19, 16)
    );
}

#[test]
fn a_host_without_upgrade_slots_does_not_keep_the_yard_busy() {
    let (mut sim, rules, owner, _, _) = upgrade_fixture(0);
    let turbine = rules.building_type_index("TURBINE").unwrap();
    let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
    plan.rebuild([turbine, turbine]);
    plan.assign_site(1, pack_base_plan_cell(16, 16));
    assert_eq!(
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            -1,
            None,
        ),
        None,
    );
}

fn node_state(sim: &Simulation, owner: InternedId) -> Vec<((i16, i16), i32)> {
    sim.houses[&owner]
        .base_plan()
        .nodes()
        .iter()
        .map(|node| (unpack_base_plan_cell(node.packed_cell), node.retry_count))
        .collect()
}

#[test]
fn opening_or_requested_placements_wake_the_adaptive_commander() {
    for (frame, requested, expected) in
        [(3599, false, 3599), (3600, false, 3620), (3600, true, 3600)]
    {
        let (mut sim, rules, owner, yard, product) = exit_fixture();
        sim.session.set_binary_frame_for_test(frame);
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
        let state = house.vera_commander_mut().unwrap();
        state.next_think = 3620;
        if requested {
            state.wanted_building = rules.building_type_index("PLAIN");
        }
        let mut effects = crate::sim::world::FrameEffects::default();
        assert_eq!(
            exit_building(&mut sim, &rules, yard, product, None, &mut effects),
            BuildingExit::Placed
        );
        assert_eq!(
            sim.houses[&owner].vera_commander().unwrap().next_think,
            expected
        );
        let pending = |sim: &Simulation| {
            request_just_placed(
                &sim.session,
                &sim.houses[&owner],
                &sim.substrate,
                &sim.interner,
                &rules,
            )
        };
        assert_eq!(pending(&sim), requested);
        sim.session.set_binary_frame_for_test(frame + 1);
        assert!(!pending(&sim));
    }
}

#[test]
fn a_unit_of_the_house_on_the_site_makes_the_yard_try_later() {
    let (mut sim, rules, owner, yard, product) = exit_fixture();
    let tank = sim
        .spawn_object("TANK", "AIHouse", 17, 17, 0, &rules)
        .unwrap();

    for count in 1..=2 {
        let exit = exit_building(
            &mut sim,
            &rules,
            yard,
            product,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(exit, BuildingExit::TryLater);
        assert!(sim.substrate.entities.in_limbo(product));
        assert_eq!(node_state(&sim, owner), [((16, 16), count)]);
    }
    assert!(sim.substrate.entities.get(tank).is_some());
    let mut retained = sim.clone();
    install_session_admission(
        &mut retained.session,
        &mut retained.mapgen_rng,
        crate::sim::scenario_session::ScenarioGameMode::Skirmish,
        None,
        sim.session
            .rule_policy()
            .with_ai_base(crate::rules::rule_policy::AiBasePolicy::RetainAuthoredNodes),
    );
    assert_eq!(
        exit_building(
            &mut retained,
            &rules,
            yard,
            product,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        BuildingExit::TryLater
    );
    assert_eq!(node_state(&retained, owner), [((16, 16), 3)]);

    // The third failure passes MaximumBuildingPlacementFailures=2: the node
    // goes.
    let exit = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(exit, BuildingExit::TryLater);
    assert!(node_state(&sim, owner).is_empty());
}

#[test]
fn a_human_yard_places_nothing() {
    let (mut sim, rules, owner, yard, product) = exit_fixture();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_is_human_for_test(true);

    let exit = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(exit, BuildingExit::Failed);
    assert!(sim.substrate.entities.in_limbo(product));
    assert_eq!(node_state(&sim, owner), [((16, 16), 0)]);
}

#[test]
fn a_remote_outpost_extends_ordinary_placement_when_home_has_no_space() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[SuperWeaponTypes]\n0=Storm\n[Storm]\nType=LightningStorm\n\
         [BuildingTypes]\n0=POST\n1=POWER\n2=LAB\n3=STORMPOWER\n\
         [POST]\nStrength=500\nNeedsEngineer=yes\nBaseNormal=yes\nUnitRepair=yes\n\
         [POWER]\nPower=100\nStrength=500\n[LAB]\nPower=-100\nStrength=500\n\
         [STORMPOWER]\nPower=100\nStrength=500\nSuperWeapons=Storm\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 3, 72);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.get("Russians").unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
    house.set_base_center((12, 12));
    house.anchor_base_plan((12, 12));
    sim.spawn_object("POST", "Russians", 49, 34, 0, &rules)
        .unwrap();
    let site = |ty| {
        super::open_site(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.house_alliances,
            &sim.houses,
            &sim.map,
            &rules,
            owner,
            rules.object(ty).unwrap(),
        )
    };
    let at = site("POWER").unwrap();
    assert!(
        at.0 > 40
            && sim.player_build_area_admits(&rules, owner, rules.object("POWER").unwrap(), at)
    );
    assert_eq!(site("LAB"), None);
    // This power plant has no primary or secondary grant. Its only grant
    // comes from the Ares list, and it needs the same protection.
    let protected = rules.object("STORMPOWER").unwrap();
    assert!(protected.super_weapon.is_none() && protected.super_weapon2.is_none());
    assert_eq!(protected.additional_super_weapons().len(), 1);
    assert!(!crate::sim::ai_tech_sites::is_tech_building(protected));
    assert_eq!(site("STORMPOWER"), None);
}

#[test]
fn brutal_vera_relocates_a_reserved_building_site_outside_the_players_build_area() {
    let (mut sim, rules, owner, yard, product) = exit_fixture();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Vera, &rules, 0, 0);
    house.set_base_center((12, 12));
    house
        .base_plan_mut()
        .assign_site(0, pack_base_plan_cell(22, 22));
    for x in 22..24 {
        for y in 22..24 {
            sim.substrate
                .base_reservations
                .reserve(sim.map.resolved_terrain.as_ref(), x, y, 0);
        }
    }
    let before = sim.clone();
    let building = rules.object("PLAIN").unwrap();
    assert!(!before.player_build_area_admits(&rules, owner, building, (22, 22)));
    assert_eq!(
        exit_building(
            &mut sim,
            &rules,
            yard,
            product,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ),
        BuildingExit::Placed
    );
    let pos = &sim.substrate.entities.get(product).unwrap().position;
    assert!(before.player_build_area_admits(
        &rules,
        owner,
        building,
        (pos.rx() as i16, pos.ry() as i16)
    ));
}

/// NPSE gives a naval producer its own vehicle choice: `0x4FBDAF -> 0xC2F130`
/// reads `House+0x16130` while the producing building is `Naval=`, and
/// `House+0x5650` otherwise. A stock game has no naval slot and keeps reading
/// the war factory's pick. `DisableParallelAIQueues=no` is the NPatch key that
/// turns the `npatch_switch` on for this fixture.
#[test]
fn a_naval_producer_reads_its_own_vehicle_choice() {
    // `FactoryType::for_production_rtti`: 1 and 40 are the unit factory RTTIs.
    let unit_type_rtti = 40;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[VehicleTypes]\n0=U\n1=SHIP\n[General]\n\
         DisableParallelAIQueues=no\n[U]\n[SHIP]\nNaval=yes\n",
    ))
    .unwrap();
    assert!(
        rules.npatch(),
        "the fixture's NPatch key turns the switch on"
    );
    let mut sim = Simulation::with_seed(37);
    let owner = sim.interner.intern("AI");
    let mut house = HouseState::new(owner, 0, None, false, 1000, 10);
    house.ai_unit_choices_mut().set(UnitChoiceKind::Unit, 0);
    house
        .ai_unit_choices_mut()
        .set(UnitChoiceKind::NavalUnit, 1);
    sim.houses.register(house);

    assert_eq!(
        suggest_new_object(&sim.houses, &rules, owner, unit_type_rtti, false)
            .map(|object| object.id.as_str()),
        Some("U"),
        "a land producer keeps the land channel"
    );
    let naval = suggest_new_object(&sim.houses, &rules, owner, unit_type_rtti, true)
        .map(|object| object.id.as_str());
    assert_eq!(
        naval,
        Some("SHIP"),
        "the NPatch game's naval producer reads its own channel"
    );
}

/// Ares hook body `0x1001DDC0`: when no candidate passes CanBuild and the
/// prerequisite filter (this house has no Construction Yard), the splice takes
/// the country's first listed plant (`0x1001DEA2..0x1001DEC6`) without a draw.
#[test]
fn ares_power_plants_fall_back_to_the_first_candidate_without_a_draw() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Greece\n[Greece]\nAI.PowerPlants=NAAPWR,NAPOWR\n\
         [BuildingTypes]\n0=GAPOWR\n1=NAAPWR\n2=NAPOWR\n3=RADAR\n\
         [GAPOWR]\n[NAAPWR]\n[NAPOWR]\n[RADAR]\nPower=-50\n\
         [General]\nGDIPowerPlant=GAPOWR\n",
    ))
    .expect("country power plant rules");
    let mut sim = Simulation::new();
    let country = sim.interner.intern("Greece");
    let owner = sim.interner.intern("AI");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 10_000, 10));
    sim.power_states
        .map_mut_for_test()
        .insert(owner, PowerState::default());
    let before = sim.scenario_rng.logical_state();
    let radar = rules.object("RADAR").expect("consumer type");
    assert_eq!(
        super::power_plant_to_splice(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.houses,
            &sim.power_states,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            owner,
            radar
        ),
        rules.building_type_index("NAAPWR"),
    );
    assert_eq!(sim.scenario_rng.logical_state(), before, "no draw");
}

/// Rules with a yard and one war factory type, `extra` appended.
fn war_factory_rules(extra: &str) -> RuleSet {
    war_factory_tech_rules(extra, None)
}

fn war_factory_tech_rules(extra: &str, lab_level: Option<i32>) -> RuleSet {
    let tech = lab_level.map_or("", |_| "BuildTech=BARR");
    let unlock = lab_level
        .map(|level| format!("TechLevel={level}\nPrerequisite=POWR"))
        .unwrap_or_default();
    RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "[AI]\nBuildConst=YARD\nBuildWeapons=WEAP\n{tech}\n\
             [Countries]\n0=Americans\n[Americans]\nSide=Allied\n\
             [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n\
             [BuildingTypes]\n0=YARD\n1=WEAP\n2=POWR\n3=BARR\n\
             [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\nOwner=Americans\n\
             [WEAP]\nStrength=1000\nFactory=UnitType\nOwner=Americans\nTechLevel=1\n{extra}\n\
             [POWR]\nStrength=1000\nOwner=Americans\n\
             [BARR]\nStrength=1000\nOwner=Americans\n{unlock}\n\
             [Clear]\nBuildable=yes\n"
        )),
        &IniFile::from_str(
            "[YARD]\nFoundation=2x2\n[WEAP]\nFoundation=2x2\n\
             [POWR]\nFoundation=2x2\n[BARR]\nFoundation=2x2\n",
        ),
    )
    .unwrap()
}

/// The war factory nodes in the plan of a Hard skirmish computer house that
/// plays `profile` and holds `credits`, once it has chosen its next
/// building: before, it has a yard and its plan's one node, a war factory,
/// stands at (16, 16).
fn war_factories_planned(
    rules: &RuleSet,
    profile: crate::rules::vera_ai::AiProfile,
    credits: i32,
) -> usize {
    planned_with_existing(rules, profile, credits, 1, false)
}

fn planned_with_existing(
    rules: &RuleSet,
    profile: crate::rules::vera_ai::AiProfile,
    credits: i32,
    factories: i32,
    lab: bool,
) -> usize {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, Some(country), false, credits, 10);
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(profile, rules, 0, 0);
    sim.houses.register(house);
    sim.spawn_object("YARD", "AIHouse", 12, 12, 0, rules)
        .unwrap();
    if lab {
        sim.spawn_object("BARR", "AIHouse", 12, 20, 0, rules)
            .unwrap();
    }
    let weap = rules.building_type_index("WEAP").unwrap();
    let mut nodes = Vec::new();
    for n in 0..factories {
        let x = 16 + 4 * n;
        sim.spawn_object("WEAP", "AIHouse", x as u16, 16, 0, rules)
            .unwrap();
        nodes.push(BasePlanNode {
            type_or_control: weap,
            packed_cell: pack_base_plan_cell(x, 16),
            filled: true,
            retry_count: 0,
        });
    }
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(nodes);
    choose_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &mut sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        owner,
        None,
    );
    sim.houses[&owner]
        .base_plan()
        .nodes()
        .iter()
        .filter(|node| node.type_or_control == weap)
        .count()
}

#[test]
fn a_third_war_factory_waits_only_for_a_supported_tech_path() {
    use crate::rules::vera_ai::AiProfile;
    let profile = AiProfile::Adaptive;
    for (level, built, count) in [(1, false, 2), (1, true, 3), (-1, false, 3), (0, false, 3)] {
        let rules = war_factory_tech_rules("", (level != 0).then_some(level));
        assert_eq!(
            planned_with_existing(&rules, profile, 30000, 2, built),
            count,
            "{level} {built}"
        );
    }
}

/// VERA improvement: a VERA AI house that holds `ExtraFactoryCredits=` plans
/// a second war factory once its first stands; with a credit less, or as
/// Original AI, it plans none.
#[test]
fn a_vera_ai_house_with_money_to_spare_plans_another_war_factory() {
    use crate::rules::vera_ai::AiProfile;
    let rules = war_factory_rules("");
    let ai = rules.ai_rules(AiProfile::Vera);
    assert!(ai.vera_war_factory_counts().unwrap()[0] > 1);
    let credits = ai.vera_extra_factory_credits().unwrap()[0];
    assert_eq!(war_factories_planned(&rules, AiProfile::Vera, credits), 2);
    assert_eq!(
        war_factories_planned(&rules, AiProfile::Vera, credits - 1),
        1
    );
    assert_eq!(
        war_factories_planned(&rules, AiProfile::Original, credits),
        1
    );
}

/// VERA improvement: VERA AI plans its extra war factory after the war
/// factories its plan holds, even where a node before them is still open,
/// so one that finds no site is known as the extra one and moves to the end
/// of the plan instead of holding up the base.
#[test]
fn a_vera_ai_house_plans_its_extra_war_factory_after_the_ones_it_has() {
    use crate::rules::vera_ai::AiProfile;
    let rules = war_factory_rules("");
    let yard = rules.building_type_index("YARD").unwrap();
    let weap = rules.building_type_index("WEAP").unwrap();
    let credits = rules
        .ai_rules(AiProfile::Vera)
        .vera_extra_factory_credits()
        .unwrap()[0];
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, Some(country), false, credits, 10);
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
    sim.houses.register(house);
    sim.spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("WEAP", "AIHouse", 16, 16, 0, &rules)
        .unwrap();
    // The yard's node, a node not yet built, then the standing war factory.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(
            [(yard, 12, true), (yard, 24, false), (weap, 16, true)]
                .into_iter()
                .map(|(type_or_control, at, filled)| BasePlanNode {
                    type_or_control,
                    packed_cell: pack_base_plan_cell(at, at),
                    filled,
                    retry_count: 0,
                })
                .collect(),
        );
    choose_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &mut sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &sim.ext_modules,
        &rules,
        owner,
        None,
    );
    let types: Vec<i32> = sim.houses[&owner]
        .base_plan()
        .nodes()
        .iter()
        .map(|node| node.type_or_control)
        .collect();
    assert_eq!(types, [yard, yard, weap, weap]);
}

/// A player's BuildLimit also limits Brutal VERA. NPatch's AI-only limit
/// belongs to the legacy computer production rules.
#[test]
fn brutal_vera_plans_an_extra_war_factory_under_the_players_build_limit() {
    use crate::rules::vera_ai::AiProfile;
    for (limit, expected) in [
        ("BuildLimit=1", 1),
        ("AIBuildLimit=1", 2),
        ("BuildLimit=1\nAIBuildLimit=2", 1),
    ] {
        let rules = war_factory_rules(limit);
        assert_eq!(rules.npatch(), limit.contains("AIBuildLimit"), "{limit}");
        let credits = rules
            .ai_rules(AiProfile::Vera)
            .vera_extra_factory_credits()
            .unwrap()[0];
        assert_eq!(
            war_factories_planned(&rules, AiProfile::Vera, credits),
            expected,
            "{limit}"
        );
    }
}

/// VERA improvement: a VERA AI house's extra war factory that found no site
/// forgets it and moves to the end of the plan, so the buildings after it
/// still go up; its first war factory, and Original AI's second, keep their
/// places, as the original keeps every node's.
#[test]
fn a_vera_ai_house_s_extra_war_factory_without_a_site_waits_at_the_end_of_its_plan() {
    use crate::rules::vera_ai::AiProfile;
    let rules = war_factory_rules("");
    let yard = rules.building_type_index("YARD").unwrap();
    let weap = rules.building_type_index("WEAP").unwrap();
    let plan = [(yard, 12), (weap, 16), (weap, 20), (yard, 24)];
    let cell = |at| pack_base_plan_cell(at, at);
    let after_failure = |profile: AiProfile, index: usize| {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("AIHouse");
        let country = sim.interner.intern("Americans");
        let mut house = HouseState::new(owner, 0, Some(country), false, 0, 10);
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(profile, &rules, 0, 0);
        house.base_plan_mut().set_nodes_for_test(
            plan.iter()
                .map(|&(type_or_control, at)| BasePlanNode {
                    type_or_control,
                    packed_cell: cell(at),
                    filled: false,
                    retry_count: 0,
                })
                .collect(),
        );
        sim.houses.register(house);
        let at = plan[index].1 as i16;
        forget_failed_site(&mut sim.houses, &rules, owner, Some(index), (at, at));
        sim.houses[&owner]
            .base_plan()
            .nodes()
            .iter()
            .map(|node| (node.type_or_control, node.packed_cell))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        after_failure(AiProfile::Vera, 2),
        [
            (yard, cell(12)),
            (weap, cell(16)),
            (yard, cell(24)),
            (weap, 0)
        ]
    );
    assert_eq!(
        after_failure(AiProfile::Vera, 1),
        [
            (yard, cell(12)),
            (weap, 0),
            (weap, cell(20)),
            (yard, cell(24))
        ]
    );
    assert_eq!(
        after_failure(AiProfile::Original, 2),
        [
            (yard, cell(12)),
            (weap, cell(16)),
            (weap, 0),
            (yard, cell(24))
        ]
    );
}

/// game.exe `AI_Choose_Building @ 0x004E9660` (`0x004E9985..0x004E9A95`):
/// original RA2 splices a power plant during a blackout and beside a drained
/// building, which gamemd's `0x004FE74D..0x004FE77C` refuse, and gives a
/// side 2 house the Nod plant, where gamemd gives `ThirdPowerPlant=`.
#[test]
fn ra2_splices_power_without_the_blackout_and_drain_gates() {
    let ini = "[BuildingTypes]\n0=GAPOWR\n1=NAPOWR\n2=YAPOWR\n3=RADAR\n\
               [GAPOWR]\n[NAPOWR]\n[YAPOWR]\n[RADAR]\nPower=-50\n\
               [General]\nGDIPowerPlant=GAPOWR\nNodRegularPower=NAPOWR\n\
               ThirdPowerPlant=YAPOWR\n";
    for ra2 in [false, true] {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(ini)).expect("power plant rules");
        rules.set_ra2_for_test(ra2);
        let radar = rules.object("RADAR").expect("consumer type");
        for (side, gated, yr_plant, ra2_plant) in [
            (0, false, Some("GAPOWR"), Some("GAPOWR")),
            (0, true, None, Some("GAPOWR")),
            (2, false, Some("YAPOWR"), Some("NAPOWR")),
        ] {
            let mut sim = Simulation::new();
            let owner = sim.interner.intern("AI");
            sim.houses
                .register(HouseState::new(owner, side, None, false, 10_000, 10));
            let mut power = PowerState::default();
            if gated {
                power.set_has_drained_power_source_for_test(true);
                power.start_blackout(0, 100);
            }
            sim.power_states.map_mut_for_test().insert(owner, power);
            let plant = if ra2 { ra2_plant } else { yr_plant };
            assert_eq!(
                super::power_plant_to_splice(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.production,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &sim.houses,
                    &sim.power_states,
                    &sim.trigger_runtime,
                    &sim.ext_modules,
                    &rules,
                    owner,
                    radar
                ),
                plant.and_then(|plant| rules.building_type_index(plant)),
                "ra2 {ra2}, side {side}, gated {gated}"
            );
        }
    }
}

/// Phobos `[AI] AIForbidConYard=yes` (`BuildingClass_KickOutUnit_
/// CleanUpAIBuildingSpace @ 0x4451F8`): the yard's finished Construction Yard
/// fails without a site search, and the node is marked placed with no retries
/// so the next plan step runs (`BuildFailed @ 0x445696`).
#[test]
fn ai_forbid_con_yard_fails_the_build_and_marks_its_node() {
    let (mut sim, mut rules, owner, yard, _) = exit_fixture();
    rules.general.ai_forbid_con_yard = true;
    rules.set_phobos_for_test(true);
    let yard_type = rules.building_type_index("YARD").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![BasePlanNode {
            type_or_control: yard_type,
            packed_cell: pack_base_plan_cell(16, 16),
            filled: false,
            retry_count: 0,
        }]);
    let product = sim
        .construct_object_limbo_at_height(
            "YARD",
            "AIHouse",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();

    let exit = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(exit, BuildingExit::Failed);
    let node = sim.houses[&owner].base_plan().nodes()[0];
    assert!(node.filled, "the gate marks the node placed");
    assert_eq!(node.retry_count, 0, "and clears its attempts");
    assert!(
        sim.substrate.entities.get(product).is_some(),
        "the product waits in limbo; only the placement is refused"
    );
}

const CLEAN_WALL_RULES: &str = "[General]\nAIAlternateProductionCreditCutoff=2000\n\
    MaximumBuildingPlacementFailures=2\n\
    [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=TANK\n\
    [BuildingTypes]\n0=YARD\n1=WALL\n2=GUARDED\n\
    [YARD]\nStrength=1000\nConstructionYard=yes\n\
    [WALL]\nStrength=300\nWall=yes\nGuardRange=4\n\
    [GUARDED]\nStrength=500\nProtectWithWall=yes\n\
    [TANK]\nStrength=300\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [Clear]\nBuildable=yes\n";

fn clean_wall_fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    InternedId,
    u64,
    u64,
) {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(CLEAN_WALL_RULES),
        &IniFile::from_str(
            "[YARD]\nFoundation=2x2\n[WALL]\nFoundation=1x1\nToOverlay=WALL\n[GUARDED]\nFoundation=1x1\n",
        ),
    )
    .unwrap();
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &IniFile::from_str("[General]\n[OverlayTypes]\n0=WALL\n[WALL]\nWall=yes\nStrength=300\n"),
        None,
    );
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 10_000, 10));
    let yard = sim
        .spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    let wall = rules.building_type_index("WALL").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![BasePlanNode {
            type_or_control: wall,
            packed_cell: pack_base_plan_cell(16, 16),
            filled: false,
            retry_count: 0,
        }]);
    sim.substrate
        .base_reservations
        .reserve(sim.map.resolved_terrain.as_ref(), 16, 16, 0);
    let product = sim
        .construct_object_limbo_at_height(
            "WALL",
            "AIHouse",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    (sim, rules, registry, owner, yard, product)
}

/// Phobos `AICleanWallNode` (`BuildingClass_KickOutUnit_CleanUpAIBuildingSpace
/// @ 0x4451F8`): the wall is admitted only while one of its eight neighbours
/// holds a `ProtectWithWall=` building.
#[test]
fn a_wall_needs_a_protect_with_wall_neighbour_to_be_admitted() {
    let (mut sim, mut rules, _registry, owner, yard, product) = clean_wall_fixture();
    rules.general.ai_clean_wall_node = true;
    rules.set_phobos_for_test(true);

    let exit = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        exit,
        BuildingExit::Failed,
        "a wall without a ProtectWithWall neighbour is refused"
    );
    assert!(
        sim.houses[&owner].base_plan().nodes().is_empty(),
        "and its wall node is removed"
    );

    assert!(!wall_protected_by_neighbour(
        &sim.substrate.entities,
        &sim.interner,
        &sim.substrate.occupancy,
        &rules,
        (16, 16),
    ));

    sim.spawn_object("GUARDED", "AIHouse", 17, 16, 0, &rules)
        .unwrap();
    assert!(wall_protected_by_neighbour(
        &sim.substrate.entities,
        &sim.interner,
        &sim.substrate.occupancy,
        &rules,
        (16, 16),
    ));
}

/// Phobos `AINodeWallsOnly=yes` (`0x5887C1`, `0x5885D1`): a direction is
/// admitted only when its adjacent cell is a base node of the same wall type.
#[test]
fn a_wall_run_starts_only_from_a_base_node() {
    let (sim, rules, _registry, owner, _yard, _product) = clean_wall_fixture();
    let wall = rules.object("WALL").unwrap();

    assert!(crate::sim::production::wall_cell_is_base_node(
        &sim.houses,
        &rules,
        owner,
        wall,
        (16, 16)
    ));
    assert!(!crate::sim::production::wall_cell_is_base_node(
        &sim.houses,
        &rules,
        owner,
        wall,
        (20, 20)
    ));
}

/// Phobos `AINodeWallsOnly=yes`: `autofill_walls` extends a run into a
/// direction only when the adjacent cell is a matching base node; with the
/// key off both cardinal directions extend.
#[test]
fn ai_node_walls_only_extends_the_run_into_a_matching_node() {
    for (gate, west_wall) in [(true, false), (false, true)] {
        let (mut sim, mut rules, registry, owner, _yard, _product) = clean_wall_fixture();
        rules.general.ai_node_walls_only = gate;
        rules.set_phobos_for_test(true);
        let wall_type = rules.building_type_index("WALL").unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .base_plan_mut()
            .set_nodes_for_test(vec![BasePlanNode {
                type_or_control: wall_type,
                packed_cell: pack_base_plan_cell(17, 16),
                filled: false,
                retry_count: 0,
            }]);
        let wall = rules.object("WALL").unwrap();
        let wall_overlay = registry.id_for_name("WALL").expect("wall overlay");
        // `flat_ground` builds a 32x32 resolved terrain.
        sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
        for x in [14, 18] {
            let cell = sim
                .map
                .overlay_grid
                .as_mut()
                .expect("overlay grid")
                .cell_mut_for_test(x, 16);
            cell.overlay_id = Some(wall_overlay);
            cell.wall_owner = Some(owner);
        }
        crate::sim::production::autofill_walls(
            &mut sim,
            &rules,
            &registry,
            wall,
            (16, 16),
            owner,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let has_wall = |x, y| {
            sim.map.overlay_grid.as_ref().is_some_and(|grid| {
                let cell = grid.cell(x, y);
                cell.overlay_id == Some(wall_overlay) && cell.wall_owner == Some(owner)
            })
        };
        assert!(has_wall(17, 16), "gate={gate}: east run");
        assert_eq!(has_wall(15, 16), west_wall, "gate={gate}: west run");
    }
}

/// Phobos `BaseClass_GetBaseNodeIndex_CheckValidBaseNode @ 0x42EB8E`: the
/// open-node (`-1`) lookup rejects a placed Construction Yard node, so the plan
/// moves on instead of replanning the yard through `node_may_replan`.
#[test]
fn ai_forbid_con_yard_rejects_a_placed_yard_node_in_the_open_node_scan() {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nAIAlternateProductionCreditCutoff=2000\n[AI]\nAIForbidConYard=yes\n\
             [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n\
             [BuildingTypes]\n0=YARD\n1=PLAIN\n\
             [YARD]\nConstructionYard=yes\nPower=10\n[PLAIN]\nPower=-5\n",
        ),
        &IniFile::from_str("[YARD]\nFoundation=2x2\n[PLAIN]\nFoundation=2x2\n"),
    )
    .unwrap();
    assert!(rules.phobos());
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("AIHouse");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 10_000, 10));
    let yard = rules.building_type_index("YARD").unwrap();
    let plain = rules.building_type_index("PLAIN").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![
            BasePlanNode {
                type_or_control: yard,
                packed_cell: pack_base_plan_cell(16, 16),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: plain,
                packed_cell: pack_base_plan_cell(20, 20),
                filled: false,
                retry_count: 0,
            },
        ]);

    let find = |sim: &Simulation, rules: &RuleSet| {
        let mut houses = sim.houses.clone();
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut houses,
            sim.map.overlay_grid.as_ref(),
            rules,
            owner,
            -1,
            None,
        )
    };
    assert_eq!(
        find(&sim, &rules),
        Some(0),
        "a campaign returns the open node at 0x0042EB7D, before the hook"
    );
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    assert_eq!(find(&sim, &rules), Some(1), "the yard node is skipped");
    rules.set_phobos_for_test(false);
    assert_eq!(
        find(&sim, &rules),
        Some(0),
        "without the Phobos switch the placed node is replanned as before"
    );
}

/// `NumConYards` (`ConYards.Count`) counts `BuildingClass` objects: a unit
/// whose type carries `ConstructionYard=yes` must not answer the
/// `AIAutoDeployMCV` / `AISetBaseCenter` gate.
#[test]
fn a_unit_with_the_yard_flag_is_not_a_construction_yard() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=YARD\n[VehicleTypes]\n0=YARDU\n\
             [InfantryTypes]\n[AircraftTypes]\n\
             [YARD]\nConstructionYard=yes\n[YARDU]\nConstructionYard=yes\n",
        ),
        &IniFile::from_str("[YARD]\nFoundation=2x2\n[YARDU]\n"),
    )
    .unwrap();
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("AIHouse");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 10_000, 10));
    for (id, name, category) in [
        (
            1u64,
            "YARD",
            crate::map::entities::EntityCategory::Structure,
        ),
        (2, "YARDU", crate::map::entities::EntityCategory::Unit),
    ] {
        sim.substrate.entities.insert_pair(
            crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                id,
                12,
                12,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(500),
                sim.interner.intern(name),
                category,
                0,
                5,
                false,
            ),
        );
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
    }

    assert_eq!(
        con_yard_count(&sim.substrate.entities, &sim.interner, &rules, owner),
        1,
        "only the building counts"
    );
}

#[test]
fn next_gen_expands_its_perimeter_when_funded_or_under_pressure() {
    use crate::rules::vera_ai::AiProfile;
    let rules = war_factory_rules("IsBaseDefense=yes");
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, Some(country), false, 1200, 10);
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    sim.houses.register(house);

    let mut nodes = Vec::new();
    for at in [8, 12, 16, 20] {
        sim.spawn_object("WEAP", "AIHouse", at, 12, 0, &rules)
            .unwrap();
        nodes.push(BasePlanNode {
            type_or_control: rules.building_type_index("WEAP").unwrap(),
            packed_cell: pack_base_plan_cell(i32::from(at), 12),
            filled: true,
            retry_count: 0,
        });
    }
    nodes.push(BasePlanNode {
        type_or_control: -1,
        packed_cell: 0,
        filled: false,
        retry_count: 0,
    });
    nodes.push(BasePlanNode {
        type_or_control: rules.building_type_index("YARD").unwrap(),
        packed_cell: 0,
        filled: false,
        retry_count: 0,
    });
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(nodes);
    let next = |sim: &mut Simulation| {
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            -1,
            None,
        )
    };
    assert_eq!(next(&mut sim), Some(5));
    let state = sim.vera_commander_mut(owner).unwrap();
    state.army.raid = 3200;
    state.army.raid_frame = 1;
    assert_eq!(next(&mut sim), Some(4));
    sim.vera_commander_mut(owner).unwrap().army.raid = 0;
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .add_credits(3000);
    assert_eq!(next(&mut sim), Some(4));
}

/// VERA: a computer house with `[General] BuildingProductionQueue=` keeps one
/// more planned building while its current choice waits. Stock leaves the
/// tail empty.
#[test]
fn building_production_queue_queues_the_next_planned_computer_building() {
    // The plan holds WEAP, POWR and BARR after the filled yard. The tail takes
    // the first open node after WEAP (POWR), not the later BARR, so it follows
    // the plan's order rather than its tail.
    for queue in [false, true] {
        let rules = war_factory_rules(if queue {
            "[General]\nBuildingProductionQueue=yes\n"
        } else {
            ""
        });
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.interner.intern("AIHouse");
        let country = sim.interner.intern("Americans");
        let house = HouseState::new(owner, 0, Some(country), false, 1000, 10);
        sim.houses.register(house);
        sim.spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
            .unwrap();
        let yard = rules.building_type_index("YARD").unwrap();
        let weap = rules.building_type_index("WEAP").unwrap();
        let power = rules.building_type_index("POWR").unwrap();
        let barr = rules.building_type_index("BARR").unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .base_plan_mut()
            .set_nodes_for_test(vec![
                BasePlanNode {
                    type_or_control: yard,
                    packed_cell: pack_base_plan_cell(12, 12),
                    filled: true,
                    retry_count: 0,
                },
                BasePlanNode {
                    type_or_control: weap,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
                BasePlanNode {
                    type_or_control: power,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
                BasePlanNode {
                    type_or_control: barr,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
            ]);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .ai_production_mut()
            .set_for_test(0, weap, true);
        choose_building(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &mut sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            owner,
            None,
        );
        let expected = if queue { vec![power] } else { Vec::new() };
        assert_eq!(
            sim.houses[&owner].ai_production().queued_buildings(),
            expected,
            "queue switch {queue}"
        );
    }
}

/// VERA: the AI tail advances only when the current building leaves the
/// yard, and empties when the option is off.
#[test]
fn ai_building_queue_advances_in_order_or_clears_without_the_option() {
    let mut state = HouseAiProduction::default();
    state.building_choice = 7;
    assert!(state.push_queued_building(8));
    assert!(state.push_queued_building(9));
    assert!(!state.push_queued_building(8), "no duplicate");
    state.advance_building_choice(true);
    assert_eq!(state.building_choice(), 8);
    assert_eq!(state.queued_buildings(), &[9]);
    state.retain_queued_buildings(|type_index| type_index == 9);
    assert_eq!(state.queued_buildings(), &[9]);
    state.retain_queued_buildings(|_| false);
    assert!(state.queued_buildings().is_empty());
    state.advance_building_choice(false);
    assert_eq!(state.building_choice(), -1);
    assert!(state.queued_buildings().is_empty());

    let mut full = HouseAiProduction::default();
    for type_index in 0..4 {
        assert!(full.push_queued_building(type_index));
    }
    assert!(!full.push_queued_building(4), "the fourth slot is the cap");
    assert_eq!(full.queued_buildings().len(), 4);
}

/// A save can carry any `queued_buildings_len`; the fixed tail clamps it
/// instead of panicking.
#[test]
fn ai_building_queue_clamps_a_corrupt_save_length() {
    let mut state = HouseAiProduction::default();
    state.queued_buildings_len = 255;
    assert_eq!(state.queued_buildings().len(), 4);
    state.advance_building_choice(true);
    assert_eq!(state.queued_buildings().len(), 3);
}

fn building_queue_order_rules() -> RuleSet {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nBuildingProductionQueue=yes\nGDIPowerPlant=POWR\n\
             [AI]\nBuildConst=YARD\nBuildPower=POWR\nBuildWeapons=WEAP\n\
             [Countries]\n0=Americans\n[Americans]\nSide=GDI\n\
             [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n\
             [BuildingTypes]\n0=YARD\n1=POWR\n2=BARR\n3=WEAP\n4=LAB\n5=SW\n\
             [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\nOwner=Americans\n\
             [POWR]\nStrength=1000\nPower=200\nOwner=Americans\n\
             [BARR]\nStrength=1000\nPower=-10\nPrerequisite=POWR\nOwner=Americans\n\
             [WEAP]\nStrength=1000\nPower=-50\nPrerequisite=POWR\nFactory=UnitType\nOwner=Americans\n\
             [LAB]\nStrength=1000\nPower=-100\nPrerequisite=POWR\nOwner=Americans\n\
             [SW]\nStrength=1000\nPower=-200\nPrerequisite=LAB\nOwner=Americans\n\
             [Clear]\nBuildable=yes\n",
        ),
        &IniFile::from_str(
            "[YARD]\nFoundation=2x2\n[POWR]\nFoundation=2x2\n[BARR]\nFoundation=2x2\n\
             [WEAP]\nFoundation=2x2\n[LAB]\nFoundation=2x2\n[SW]\nFoundation=2x2\n",
        ),
    )
    .unwrap();
    for building in ["YARD", "POWR", "BARR", "WEAP", "LAB", "SW"] {
        rules.set_buildup_control_for_test(building, [0, 17, 3]);
    }
    rules
}

fn run_choose_building(sim: &mut Simulation, rules: &RuleSet, owner: InternedId) {
    choose_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &mut sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        owner,
        None,
    );
}

/// Regression (#6368): with `BuildingProductionQueue=yes`, the AI building tail
/// must stop at `-1` defense/wall nodes instead of jumping over them to queue
/// later tech/superweapon buildings.
#[test]
fn ai_building_queue_does_not_skip_defense_or_wall_control_nodes() {
    let rules = building_queue_order_rules();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 5000, 10));
    sim.spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("POWR", "AIHouse", 16, 12, 0, &rules)
        .unwrap();
    // Provide ample live power so only the `-1` control node blocks queueing.
    sim.power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .set_total_output_for_test(500);
    let yard = rules.building_type_index("YARD").unwrap();
    let powr = rules.building_type_index("POWR").unwrap();
    let barr = rules.building_type_index("BARR").unwrap();
    let weap = rules.building_type_index("WEAP").unwrap();
    let lab = rules.building_type_index("LAB").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![
            BasePlanNode {
                type_or_control: yard,
                packed_cell: pack_base_plan_cell(12, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: powr,
                packed_cell: pack_base_plan_cell(16, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: barr,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: -1,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: weap,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: lab,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
        ]);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, barr, true);

    run_choose_building(&mut sim, &rules, owner);

    assert!(
        sim.houses[&owner]
            .ai_production()
            .queued_buildings()
            .is_empty(),
        "queue must stop at the -1 wall/defense node rather than skipping to WEAP/LAB"
    );
}

/// Regression (#6368): with `BuildingProductionQueue=yes`, the AI stops queueing
/// before a structure whose power drain would exceed output (including pending
/// drains ahead of it), and splices a power plant before building it. It also
/// truncates already-queued draining structures if power drops before exit.
#[test]
fn ai_building_queue_respects_power_budget_and_truncates_on_power_loss() {
    let rules = building_queue_order_rules();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 5000, 10));
    sim.spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("POWR", "AIHouse", 16, 12, 0, &rules)
        .unwrap();
    // Live power: output 200, drain 0.
    sim.power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .set_total_output_for_test(200);
    // Current: BARR (-10). Next: WEAP (-50) -> cumulative 60 <= 200 (fits).
    // Next: LAB (-100) -> cumulative 160 <= 200 (fits).
    // Next: SW (-200, needs LAB) -> fails both prerequisite and power (360 > 200).
    let yard = rules.building_type_index("YARD").unwrap();
    let powr = rules.building_type_index("POWR").unwrap();
    let barr = rules.building_type_index("BARR").unwrap();
    let weap = rules.building_type_index("WEAP").unwrap();
    let lab = rules.building_type_index("LAB").unwrap();
    let sw = rules.building_type_index("SW").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![
            BasePlanNode {
                type_or_control: yard,
                packed_cell: pack_base_plan_cell(12, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: powr,
                packed_cell: pack_base_plan_cell(16, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: barr,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: weap,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: lab,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: sw,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
        ]);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, barr, true);

    // Three planner passes: WEAP and LAB queue cleanly, SW is held back.
    for _ in 0..3 {
        run_choose_building(&mut sim, &rules, owner);
    }
    assert_eq!(
        sim.houses[&owner].ai_production().queued_buildings(),
        &[weap, lab]
    );

    // Raise live drain to 100 (output 200): BARR (-10) + WEAP (-50) = 160 <= 200,
    // while adding LAB (-100) reaches 260 > 200, so LAB is truncated out of the tail.
    sim.power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .set_total_drain_for_test(100);
    run_choose_building(&mut sim, &rules, owner);
    assert_eq!(
        sim.houses[&owner].ai_production().queued_buildings(),
        &[weap],
        "LAB must be truncated once cumulative drain exceeds live power output"
    );

    // Raise live drain further to 160 so after BARR (-10) is placed (total
    // drain 170), WEAP (-50) would reach 220 > 200; exit_building must refuse
    // to promote WEAP and clear back to -1 so choose_building splices a POWR
    // before WEAP.
    sim.spawn_object("BARR", "AIHouse", 20, 12, 0, &rules)
        .unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .nodes_mut_for_test()[2] = BasePlanNode {
        type_or_control: barr,
        packed_cell: pack_base_plan_cell(20, 12),
        filled: true,
        retry_count: 0,
    };
    sim.power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .set_total_drain_for_test(170);
    assert!(
        !can_promote_queued_building(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            owner,
            None,
            None,
        ),
        "exit_building must not promote WEAP when live power cannot cover it"
    );

    // After clearing building_choice, choose_building splices POWR ahead of WEAP.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .clear_building_choice();
    run_choose_building(&mut sim, &rules, owner);
    assert_eq!(
        sim.houses[&owner].base_plan().nodes()[3].type_or_control,
        powr,
        "choose_building must splice POWR ahead of WEAP before building it"
    );
}

/// After a Soviet Battle Lab, either defense alone fits the power budget.
/// Even when planning ahead, Easy must put a power plant between them.
#[test]
fn ai_building_queue_easy_adds_power_between_defenses_after_the_battle_lab() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::scenario_session::ScenarioGameMode;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    for (queue, fix) in [(false, false), (true, false), (false, true), (true, true)] {
        rules.general.building_production_queue = queue;
        rules.general.fix_original_bugs = fix;
        let mut sim = Simulation::new();
        sim.session.set_game_mode(ScenarioGameMode::Skirmish);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.interner.intern("Russians");
        let mut house = HouseState::new(owner, 1, Some(owner), false, 10_000, 10);
        house.set_difficulty_for_test(HouseDifficulty::Easy);
        house.play_ai_profile(AiProfile::Original, &rules, 0, 0);
        sim.houses.register(house);
        for (name, x, y) in [
            ("NACNST", 5, 5),
            ("NAPOWR", 12, 5),
            ("NAHAND", 18, 5),
            ("NARADR", 5, 12),
            ("NATECH", 12, 12),
        ] {
            sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap();
        }

        let index = |name| rules.building_type_index(name).unwrap();
        let node = |name, packed_cell| BasePlanNode {
            type_or_control: index(name),
            packed_cell,
            filled: packed_cell != 0,
            retry_count: 0,
        };
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .base_plan_mut()
            .set_nodes_for_test(vec![
                node("NATECH", pack_base_plan_cell(12, 12)),
                node("TESLA", 0),
                node("NAFLAK", 0),
            ]);
        let tesla = rules.object("TESLA").unwrap().power_drain();
        let flak = rules.object("NAFLAK").unwrap().power_drain();
        assert!(tesla > 0 && flak > 0);
        let power = sim.power_states.house_mut(owner);
        let base_drain = 200;
        power.set_total_drain_for_test(base_drain);
        power.set_total_output_for_test(base_drain + tesla + flak);

        let case = format!("queue={queue}, fix={fix}");
        run_choose_building(&mut sim, &rules, owner);
        run_choose_building(&mut sim, &rules, owner);
        let production = sim.houses[&owner].ai_production();
        assert_eq!(production.building_choice(), index("TESLA"), "{case}");
        let flak_order = [index("NAFLAK")];
        assert_eq!(
            production.queued_buildings(),
            if queue { &flak_order[..] } else { &[] },
            "{case}"
        );

        // Losing spare capacity must drop just the second order.
        sim.power_states
            .house_mut(owner)
            .set_total_output_for_test(base_drain + tesla.max(flak));
        run_choose_building(&mut sim, &rules, owner);
        let production = sim.houses[&owner].ai_production();
        assert_eq!(production.building_choice(), index("TESLA"), "{case}");
        assert!(production.queued_buildings().is_empty(), "{case}");

        sim.spawn_object("TESLA", "Russians", 18, 12, 0, &rules)
            .unwrap();
        let house = sim.houses.get_mut(&owner).unwrap();
        house.base_plan_mut().nodes_mut_for_test()[1] = node("TESLA", pack_base_plan_cell(18, 12));
        house.ai_production_mut().advance_building_choice(queue);
        sim.power_states
            .house_mut(owner)
            .set_total_drain_for_test(base_drain + tesla);

        // One decision inserts the plant, the next chooses it for construction.
        run_choose_building(&mut sim, &rules, owner);
        run_choose_building(&mut sim, &rules, owner);
        let house = &sim.houses[&owner];
        let plant = index(if fix { "NANRCT" } else { "NAPOWR" });
        assert_eq!(house.ai_production().building_choice(), plant, "{case}");
        assert_eq!(
            house.base_plan().nodes()[3].type_or_control,
            index("NAFLAK"),
            "{case}"
        );
    }
}

/// Regression (#6368): a building whose prerequisite is not yet on the map is
/// never pre-queued into the AI tail.
#[test]
fn ai_building_queue_waits_for_prerequisites() {
    let rules = building_queue_order_rules();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 5000, 10));
    sim.spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    // Enough power output on paper, but POWR is still building (not yet on map).
    sim.power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .set_total_output_for_test(500);
    let yard = rules.building_type_index("YARD").unwrap();
    let powr = rules.building_type_index("POWR").unwrap();
    let barr = rules.building_type_index("BARR").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![
            BasePlanNode {
                type_or_control: yard,
                packed_cell: pack_base_plan_cell(12, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: powr,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: barr,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
        ]);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, powr, true);

    run_choose_building(&mut sim, &rules, owner);

    assert!(
        sim.houses[&owner]
            .ai_production()
            .queued_buildings()
            .is_empty(),
        "BARR must not be pre-queued while its POWR prerequisite is not yet standing"
    );
}

/// Regression (#6368): `queue_next_planned_building` stops at destroyed
/// (`filled: true`) open nodes awaiting replanning and at duplicate open nodes
/// of the current choice rather than letting later buildings jump ahead.
#[test]
fn ai_building_queue_stops_at_destroyed_and_duplicate_open_nodes() {
    let rules = building_queue_order_rules();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 5000, 10));
    sim.spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("POWR", "AIHouse", 16, 12, 0, &rules)
        .unwrap();
    sim.power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .set_total_output_for_test(500);
    let yard = rules.building_type_index("YARD").unwrap();
    let powr = rules.building_type_index("POWR").unwrap();
    let barr = rules.building_type_index("BARR").unwrap();
    let weap = rules.building_type_index("WEAP").unwrap();
    let lab = rules.building_type_index("LAB").unwrap();

    // Case 1: destroyed filled node (WEAP at empty cell 24,12) sits between
    // current BARR and unfilled LAB. LAB must NOT jump ahead of the rebuild.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![
            BasePlanNode {
                type_or_control: yard,
                packed_cell: pack_base_plan_cell(12, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: powr,
                packed_cell: pack_base_plan_cell(16, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: barr,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: weap,
                packed_cell: pack_base_plan_cell(24, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: lab,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
        ]);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, barr, true);
    run_choose_building(&mut sim, &rules, owner);
    assert!(
        sim.houses[&owner]
            .ai_production()
            .queued_buildings()
            .is_empty(),
        "LAB must not jump ahead of a destroyed filled WEAP node"
    );

    // Case 2: two consecutive unfilled BARR nodes before WEAP. WEAP must NOT
    // jump ahead of the second BARR.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![
            BasePlanNode {
                type_or_control: yard,
                packed_cell: pack_base_plan_cell(12, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: powr,
                packed_cell: pack_base_plan_cell(16, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: barr,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: barr,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: weap,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
        ]);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, barr, true);
    run_choose_building(&mut sim, &rules, owner);
    assert!(
        sim.houses[&owner]
            .ai_production()
            .queued_buildings()
            .is_empty(),
        "WEAP must not jump ahead of a second open BARR node"
    );
}

/// Regression (#6368): `exit_building` promotes the queued head only on
/// `BuildingExit::Placed` (after placement succeeds), clears on `TryLater` /
/// `Failed`, and `abandon_house_factories` (`settle_abandoned`) clears the
/// building choice and queue instead of promoting past power/plan-order checks
/// or double-advancing.
#[test]
fn exit_building_promotes_only_on_placed_and_abandon_clears_queue() {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nBuildingProductionQueue=yes\nGDIPowerPlant=POWR\n\
             [AI]\nBuildConst=YARD\nBuildPower=POWR\nBuildWeapons=WEAP\n\
             [Countries]\n0=Americans\n[Americans]\nSide=GDI\n\
             [InfantryTypes]\n[AircraftTypes]\n\
             [VehicleTypes]\n0=TANK\n\
             [BuildingTypes]\n0=YARD\n1=POWR\n2=BARR\n3=WEAP\n4=LAB\n\
             [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\nOwner=Americans\n\
             [POWR]\nStrength=1000\nPower=200\nOwner=Americans\n\
             [BARR]\nStrength=1000\nPower=-10\nPrerequisite=POWR\nOwner=Americans\n\
             [WEAP]\nStrength=1000\nPower=-50\nPrerequisite=POWR\nFactory=UnitType\nOwner=Americans\n\
             [LAB]\nStrength=1000\nPower=-100\nPrerequisite=POWR\nOwner=Americans\n\
             [TANK]\nStrength=300\nSpeed=4\nOwner=Americans\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [Clear]\nBuildable=yes\n",
        ),
        &IniFile::from_str(
            "[YARD]\nFoundation=2x2\n[POWR]\nFoundation=2x2\n[BARR]\nFoundation=2x2\n\
             [WEAP]\nFoundation=2x2\n[LAB]\nFoundation=2x2\n",
        ),
    )
    .unwrap();
    for building in ["YARD", "POWR", "BARR", "WEAP", "LAB"] {
        rules.set_buildup_control_for_test(building, [0, 17, 3]);
    }

    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 5000, 10));
    let yard = sim
        .spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("POWR", "AIHouse", 16, 12, 0, &rules)
        .unwrap();
    sim.power_states
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .set_total_output_for_test(500);
    let yard_idx = rules.building_type_index("YARD").unwrap();
    let powr_idx = rules.building_type_index("POWR").unwrap();
    let barr_idx = rules.building_type_index("BARR").unwrap();
    let weap_idx = rules.building_type_index("WEAP").unwrap();
    let lab_idx = rules.building_type_index("LAB").unwrap();

    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![
            BasePlanNode {
                type_or_control: yard_idx,
                packed_cell: pack_base_plan_cell(12, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: powr_idx,
                packed_cell: pack_base_plan_cell(16, 12),
                filled: true,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: barr_idx,
                packed_cell: pack_base_plan_cell(20, 16),
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: weap_idx,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
            BasePlanNode {
                type_or_control: lab_idx,
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            },
        ]);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, barr_idx, true);
    for _ in 0..2 {
        run_choose_building(&mut sim, &rules, owner);
    }
    assert_eq!(
        sim.houses[&owner].ai_production().queued_buildings(),
        &[weap_idx, lab_idx]
    );

    // 1. Friendly unit on the planned site -> BuildingExit::TryLater clears
    // building_choice and queue instead of prematurely promoting WEAP.
    let tank = sim
        .spawn_object("TANK", "AIHouse", 20, 16, 0, &rules)
        .unwrap();
    let product = sim
        .construct_object_limbo_at_height(
            "BARR",
            "AIHouse",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let outcome = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(outcome, BuildingExit::TryLater);
    assert_eq!(sim.houses[&owner].ai_production().building_choice(), -1);
    assert!(
        sim.houses[&owner]
            .ai_production()
            .queued_buildings()
            .is_empty()
    );

    // 2. Remove the blocking unit, re-queue [WEAP, LAB], and place BARR ->
    // BuildingExit::Placed promotes WEAP cleanly.
    sim.uninit_with_context(tank, crate::sim::world::UninitContext::new(&rules));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, barr_idx, true);
    for _ in 0..2 {
        run_choose_building(&mut sim, &rules, owner);
    }
    assert_eq!(
        sim.houses[&owner].ai_production().queued_buildings(),
        &[weap_idx, lab_idx]
    );
    let outcome = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(outcome, BuildingExit::Placed);
    assert_eq!(
        sim.houses[&owner].ai_production().building_choice(),
        weap_idx,
        "Placed BARR must promote WEAP"
    );
    assert_eq!(
        sim.houses[&owner].ai_production().queued_buildings(),
        &[lab_idx]
    );

    // 3. Abandoning an active building factory clears building_choice and queue
    // rather than promoting LAB past power/order checks.
    let weap_type_id = sim.interner.intern("WEAP");
    sim.production
        .factories_mut()
        .create_building_factory_for_test(
            yard,
            owner,
            crate::sim::production::ProductionCategory::Building,
            weap_type_id,
            1,
            2000,
        );
    crate::sim::production::abandon_house_factories(
        &mut sim,
        &rules,
        owner,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.houses[&owner].ai_production().building_choice(),
        -1,
        "abandoning a building factory must clear building_choice instead of promoting LAB"
    );
    assert!(
        sim.houses[&owner]
            .ai_production()
            .queued_buildings()
            .is_empty()
    );
}

#[test]
fn a_robot_center_needed_by_the_tanks_lab_does_not_wait_for_the_tank() {
    for requirement in ["CONTROL", "RADAR"] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPrerequisiteRadar=CONTROL\n\
             [VehicleTypes]\n0=SKIMMER\n[SKIMMER]\nStrength=180\nSpeed=10\nPoweredUnit=yes\n\
             Primary=Gun\nMovementZone=AmphibiousDestroyer\nPrerequisite=CONTROL,LAB\n\
             [Gun]\nDamage=30\nRange=5\n\
             [BuildingTypes]\n0=CONTROL\n1=LAB\n[CONTROL]\nStrength=600\nPowersUnit=SKIMMER\n\
             [LAB]\nStrength=600\nPrerequisite={requirement}\n",
        )))
        .unwrap();
        let (mut sim, owner) = computer_house(true);
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
        house
            .base_plan_mut()
            .rebuild(["CONTROL", "LAB"].map(|name| rules.building_type_index(name).unwrap()));
        assert_eq!(
            find_node(
                &sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.houses,
                None,
                &rules,
                owner,
                -1,
                None,
            ),
            Some(0),
            "{requirement}"
        );
    }
}

#[test]
fn a_robot_center_must_complete_a_whole_purchase_route_before_price_matters() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=SKIMMER\n[SKIMMER]\nStrength=180\nSpeed=10\nPoweredUnit=yes\n\
         Primary=Gun\nMovementZone=AmphibiousDestroyer\nPrerequisite=OLD,LAB\n\
         Prerequisite.Lists=1\nPrerequisite.List1=CONTROL\n[Gun]\nDamage=30\nRange=5\n\
         [BuildingTypes]\n0=OLD\n1=CONTROL\n2=LAB\n\
         [OLD]\nStrength=600\nCost=100\nPowersUnit=SKIMMER\n\
         [CONTROL]\nStrength=600\nCost=600\nPowersUnit=SKIMMER\n[LAB]\nStrength=600\n",
    ))
    .unwrap();
    let (mut sim, owner) = computer_house(true);
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
    house
        .base_plan_mut()
        .rebuild(["OLD", "CONTROL"].map(|name| rules.building_type_index(name).unwrap()));
    house
        .vera_commander_mut()
        .unwrap()
        .plan_mut_for_test()
        .unit
        .push(
            rules
                .type_array_index(ObjectCategory::Vehicle, "SKIMMER")
                .unwrap(),
        );
    assert_eq!(
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            -1,
            None,
        ),
        Some(1)
    );
}

#[test]
fn an_unneeded_robot_center_waits_without_blocking_the_next_node() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n[Americans]\nSide=Allied\n\
         [VehicleTypes]\n0=ROBO\n1=SKIMMER\n[ROBO]\nStrength=200\n\
         [SKIMMER]\nStrength=180\nSpeed=10\nPoweredUnit=yes\nPrimary=Gun\n\
         MovementZone=AmphibiousDestroyer\nPrerequisite=CONTROL\n[Gun]\nDamage=30\nRange=5\n\
         [BuildingTypes]\n0=GAROBO\n1=CONTROL\n2=POWR\n3=DECOY\n\
         [GAROBO]\nStrength=600\nPowersUnit=ROBO\n\
         [CONTROL]\nStrength=600\nPowersUnit=skimmer\n\
         [DECOY]\nStrength=600\nPowersUnit=SKIMMER\n\
         [POWR]\nStrength=600\nPower=100\nPowersUnit=SKIMMER",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.interner.intern("AIHouse");
    let mut house = HouseState::new(owner, 0, None, false, 5000, 10);
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
    house.base_plan_mut().set_nodes_for_test(
        ["CONTROL", "POWR"]
            .into_iter()
            .map(|name| BasePlanNode {
                type_or_control: rules.building_type_index(name).unwrap(),
                packed_cell: 0,
                filled: false,
                retry_count: 0,
            })
            .collect(),
    );
    sim.houses.register(house);
    let next = |sim: &mut Simulation| {
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            -1,
            None,
        )
    };
    assert_eq!(next(&mut sim), Some(1));
    sim.vera_commander_mut(owner).unwrap().army.land_reach = Some(false);
    assert_eq!(next(&mut sim), Some(1));
    let index = |name| {
        rules
            .type_array_index(ObjectCategory::Vehicle, name)
            .unwrap()
    };
    sim.vera_commander_mut(owner)
        .unwrap()
        .plan_mut_for_test()
        .unit
        .push(index("ROBO"));
    assert_eq!(next(&mut sim), Some(1));
    sim.vera_commander_mut(owner)
        .unwrap()
        .plan_mut_for_test()
        .unit
        .push(index("SKIMMER"));
    assert_eq!(next(&mut sim), Some(0));
    // Another node powers the same tank but cannot unlock it.
    let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
    plan.insert(
        0,
        BasePlanNode {
            type_or_control: rules.building_type_index("DECOY").unwrap(),
            packed_cell: 0,
            filled: false,
            retry_count: 0,
        },
    );
    assert_eq!(next(&mut sim), Some(1));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .remove(0);
    sim.vera_commander_mut(owner)
        .unwrap()
        .plan_mut_for_test()
        .unit
        .clear();
    let choice = |sim: &mut Simulation, id| {
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .ai_unit_choices_mut()
            .set(UnitChoiceKind::Unit, id);
    };
    choice(&mut sim, index("SKIMMER"));
    assert_eq!(next(&mut sim), Some(0));
    choice(&mut sim, -1);
    sim.spawn_object("ROBO", "AIHouse", 7, 7, 0, &rules)
        .unwrap();
    assert_eq!(next(&mut sim), Some(1));
    sim.spawn_object("SKIMMER", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    assert_eq!(next(&mut sim), Some(0));

    // Power is still needed if the only available site cannot unlock production.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .rebuild([rules.building_type_index("DECOY").unwrap()]);
    assert_eq!(next(&mut sim), Some(0));
}

#[test]
fn vera_rebuilds_a_lost_lab_once_and_keeps_repeatable_airfields() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n[Americans]\nSide=Allied\n\
         [AI]\nBuildConst=YARD\nBuildTech=Research\nBuildRadar=Scan,FLIGHT,DETECT\n\
         [BuildingTypes]\n0=RESEARCH\n1=SCAN\n2=FLIGHT\n3=DETECT\n4=YARD\n[YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\n[DETECT]\nStrength=500\nRadar=yes\nSensorArray=yes\nSensorsSight=15\n\
         [RESEARCH]\nStrength=600\n[SCAN]\nStrength=500\nRadar=yes\n\
         [FLIGHT]\nStrength=500\nRadar=yes\nFactory=AircraftType\nHelipad=yes",
    ), &IniFile::from_str("[RESEARCH]\nFoundation=2x2\n[SCAN]\nFoundation=2x2\n[FLIGHT]\nFoundation=2x2\n")).unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("AIHouse");
    let mut house = HouseState::new(owner, 0, None, false, 5000, 10);
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
    house.base_plan_mut().set_nodes_for_test(
        ["RESEARCH", "SCAN", "FLIGHT", "DETECT"]
            .into_iter()
            .map(|name| BasePlanNode {
                type_or_control: rules.building_type_index(name).unwrap(),
                ..Default::default()
            })
            .collect(),
    );
    sim.houses.register(house);
    let next = |sim: &mut Simulation, wanted| {
        find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            None,
            &rules,
            owner,
            wanted,
            None,
        )
    };
    let lab = rules.building_type_index("RESEARCH").unwrap();
    assert_eq!(next(&mut sim, -1), Some(0));
    let id = sim
        .spawn_object("RESEARCH", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    assert_eq!(next(&mut sim, lab), None);
    assert_eq!(next(&mut sim, -1), Some(1));
    sim.spawn_object("SCAN", "AIHouse", 16, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("FLIGHT", "AIHouse", 18, 16, 0, &rules)
        .unwrap();
    assert_eq!(next(&mut sim, -1), Some(2));
    sim.spawn_object("DETECT", "AIHouse", 22, 16, 0, &rules)
        .unwrap();
    assert_eq!(
        next(&mut sim, rules.building_type_index("DETECT").unwrap()),
        Some(3)
    );
    let node = &sim.houses[&owner].base_plan().nodes()[0];
    assert!(!node_is_open_in_plan(
        &sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.houses,
        None,
        &rules,
        owner,
        0,
        node,
        None,
        None,
    ));
    // A capture between selection and production clears the stale order
    // without tying up the construction yard.
    let yard = sim
        .spawn_object("YARD", "AIHouse", 8, 10, 0, &rules)
        .unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.enable_ai_deploy_latches();
    house.ai_production_mut().set_for_test(0, lab, true);
    crate::sim::production::factory_ai(
        &mut sim,
        &rules,
        yard,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(sim.houses[&owner].ai_production().building_choice(), -1);
    assert!(
        sim.production
            .factories()
            .iter_insertion_ordered()
            .is_empty()
    );
    // A second lab already in production must not fall through to
    // ordinary placement after the first one came online.
    let mut effects = crate::sim::world::FrameEffects::default();
    let pending = sim
        .construct_object_limbo_at_height("RESEARCH", "AIHouse", 0, 0, 0, 0, &rules, &mut effects)
        .unwrap();
    assert_eq!(
        exit_building_placement(
            &mut sim,
            &rules,
            owner,
            rules.object("RESEARCH").unwrap(),
            pending,
            None,
            &mut effects,
        ),
        BuildingExit::Failed,
    );
    let enemy = sim.interner.intern("Other");
    sim.houses
        .register(HouseState::new(enemy, 1, None, false, 5000, 10));
    sim.change_owner(id, enemy);
    assert_eq!(next(&mut sim, -1), Some(0));
}

#[test]
fn radar_with_a_repeatable_bonus_keeps_its_plan_slot() {
    for bonus in [
        "OrePurifier=yes",
        "FactoryPlant=yes",
        "InfantryGainSelfHeal=1",
        "UnitsGainSelfHeal=1",
        "SecretLab=yes",
    ] {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[Countries]\n0=Americans\n[Americans]\nSide=Allied\n\
             [AI]\nBuildRadar=HUB\n[BuildingTypes]\n0=HUB\n\
             [HUB]\nStrength=500\nRadar=yes\n{bonus}\n"
        )))
        .unwrap();
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("AIHouse");
        let mut house = HouseState::new(owner, 0, None, false, 5000, 10);
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
        let hub = rules.building_type_index("HUB").unwrap();
        house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
            type_or_control: hub,
            ..Default::default()
        }]);
        sim.houses.register(house);
        sim.spawn_object("HUB", "AIHouse", 12, 12, 0, &rules)
            .unwrap();
        assert_eq!(
            find_node(
                &sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.houses,
                None,
                &rules,
                owner,
                hub,
                None,
            ),
            Some(0),
            "{bonus}"
        );
    }
}

#[test]
fn gap_generator_adds_coverage_only_at_a_legal_site() {
    let owner = Simulation::new().interner.intern("House");
    let field = |x, y, radius| crate::sim::vision::GapGeneratorSource {
        stable_id: 0,
        owner,
        rx: x,
        ry: y,
        radius,
    };
    let choose = |existing: &[_], radius: i32, wide: bool, blocked: bool| {
        let mut assets = [
            ((10, 10), 500),
            ((11, 10), 500),
            ((10, 11), 500),
            ((22, 10), 900),
            ((22, 11), 900),
            ((23, 10), 900),
        ]
        .map(|(cell, cost)| ExposedBuilding {
            cells: vec![cell],
            cost,
        });
        if wide {
            assets[5].cells.push((26, 10));
        }
        gap_search(
            (16, 10),
            assets.into(),
            existing,
            |x, y| Some(field(x as u16, y as u16, radius)),
            |x, y| (y == 10 && (x == 10 || (!blocked && x == 22))).then_some((x as i16, y as i16)),
        )
    };
    assert_eq!(choose(&[], 3, false, false), Some((22, 10)));
    assert_eq!(choose(&[], 3, false, true), Some((10, 10)));
    assert_eq!(choose(&[field(22, 10, 3)], 3, false, false), Some((10, 10)));
    assert_eq!(
        choose(&[field(22, 10, 3), field(10, 10, 3)], 3, false, false),
        None
    );
    assert_eq!(choose(&[], 0, false, false), None);
    assert_eq!(choose(&[field(12, 7, 10)], 3, false, false), None);
    // A cell exactly four cells out is beyond a radius-three field.
    assert_eq!(choose(&[], 3, true, false), Some((10, 10)));
    assert_eq!(choose(&[field(26, 10, 1)], 3, true, false), Some((22, 10)));
}

#[test]
fn gap_coverage_projects_every_tile_at_even_and_odd_elevations() {
    use crate::map::resolved_terrain::ResolvedTerrainCell;
    let owner = Simulation::new().interner.intern("House");
    let terrain = ResolvedTerrainGrid::from_cells(
        64,
        64,
        (0..64)
            .flat_map(|y| (0..64).map(move |x| ResolvedTerrainCell::clear_for_test(x, y)))
            .collect(),
    );
    let field = crate::sim::vision::GapGeneratorSource {
        stable_id: 1,
        owner,
        rx: 30,
        ry: 30,
        radius: 10,
    };
    let choose = |x: u16, height: u8, existing: &[_]| {
        let mut surface = terrain.clone();
        surface.cell_mut_for_test(x, 30).unwrap().level = height;
        let cells = gap_foundation(&surface, (x, 30), &"1x1".into()).unwrap();
        let assets = vec![
            ExposedBuilding {
                cells: vec![(28, 30)],
                cost: 100,
            },
            ExposedBuilding {
                cells: vec![(30, 32)],
                cost: 100,
            },
            ExposedBuilding { cells, cost: 100 },
        ];
        gap_search(
            (30, 30),
            assets,
            existing,
            |a, b| ((a, b) == (30, 30)).then_some(field),
            |_, _| Some((30, 30)),
        )
    };
    let site = Some((30, 30));
    // On the near edge a higher tile moves out of reach. On the far
    // edge it moves into reach, unless its second cell still shows.
    assert_eq!(choose(20, 0, &[]), site);
    assert_eq!(choose(20, 2, &[]), None);
    assert_eq!(choose(20, 1, &[]), None);
    assert_eq!(choose(41, 0, &[]), None);
    assert_eq!(choose(41, 2, &[]), site);
    assert_eq!(choose(41, 1, &[]), None);
    let other = crate::sim::vision::GapGeneratorSource {
        stable_id: 2,
        rx: 42,
        radius: 1,
        ..field
    };
    assert_eq!(choose(41, 1, &[other]), site);
    let mut edge = terrain;
    edge.cell_mut_for_test(0, 0).unwrap().level = 2;
    assert!(gap_foundation(&edge, (0, 0), &"2x2".into()).is_none());
}

#[test]
fn gap_placement_uses_the_live_field_and_respects_production_control() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[AI]\nBuildConst=YARD\n[Countries]\n0=Americans\n1=Russians\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=YARD\n1=SHOP\n2=SCREEN\n3=BEACON\n\
         [YARD]\nConstructionYard=yes\nFactory=BuildingType\nStrength=1000\nCost=3000\nOwner=Russians\nBaseNormal=yes\n\
         [SHOP]\nStrength=500\nCost=1000\nOwner=Russians\nBaseNormal=yes\n\
         [BEACON]\nStrength=500\nCost=5000\nRevealToAll=yes\nOwner=Russians\nBaseNormal=yes\n\
         [SCREEN]\nStrength=500\nCost=1000\nGapGenerator=yes\nGapRadiusInCells=10\nOwner=Russians\nTechLevel=1\nAdjacent=3\n",
    );
    let art = IniFile::from_str(
        "[YARD]\nFoundation=3x3\n[SHOP]\nFoundation=2x2\n[SCREEN]\nFoundation=1x1\n[BEACON]\nFoundation=2x2\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.get("Russians").unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_country_for_test(Some(owner));
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    house.set_base_center_for_test(Some((31, 31)));
    house.anchor_base_plan((31, 31));
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(64, 64));
    let yard = sim
        .spawn_object("YARD", "Russians", 30, 30, 0, &rules)
        .unwrap();
    sim.spawn_object("SHOP", "Russians", 26, 30, 0, &rules)
        .unwrap();
    let screen = rules.object("SCREEN").unwrap();
    assert!(sim.gap_site(&rules, owner, screen).is_none());
    let mut beacon = sim.clone();
    beacon
        .spawn_object("BEACON", "Russians", 35, 30, 0, &rules)
        .unwrap();
    assert!(rules.object("BEACON").unwrap().reveal_to_all);
    assert!(beacon.gap_site(&rules, owner, screen).is_none());
    sim.spawn_object("SHOP", "Russians", 35, 30, 0, &rules)
        .unwrap();
    let site = sim.gap_site(&rules, owner, screen).unwrap();
    // A commander request ahead of an open plan node must reach the
    // construction yard and suppress a second order while it waits.
    let mut order = sim.clone();
    let house = order.houses.get_mut(&owner).unwrap();
    house.economy_mut().add_credits(5000);
    house.enable_ai_deploy_latches();
    house.base_plan_mut().set_nodes_for_test(vec![
        BasePlanNode {
            type_or_control: rules.building_type_index("YARD").unwrap(),
            packed_cell: pack_base_plan_cell(30, 30),
            filled: true,
            ..Default::default()
        },
        BasePlanNode {
            type_or_control: rules.building_type_index("SHOP").unwrap(),
            ..Default::default()
        },
    ]);
    order.bring_base_building_forward(owner, screen.base_plan_type_index);
    assert_eq!(
        order.houses[&owner].base_plan().nodes()[1].type_or_control,
        screen.base_plan_type_index
    );
    run_choose_building(&mut order, &rules, owner);
    assert_eq!(
        order.houses[&owner].ai_production().building_choice(),
        screen.base_plan_type_index
    );
    assert!(crate::sim::commander_bridge::gap_order_pending(
        &order.houses[&owner],
        order.production(),
        order.interner(),
        &rules,
        owner
    ));
    let mut legacy = sim.clone();
    legacy
        .houses
        .get_mut(&owner)
        .unwrap()
        .play_ai_profile(AiProfile::Vera, &rules, 0, 0);
    assert!(legacy.gap_site(&rules, owner, screen).is_none());
    let mut claimed = sim.clone();
    assert_eq!(
        claimed.claim_for_test(
            "Russians",
            vera20k_wasm_ext_abi::DOMAIN_PRODUCTION as u8,
            &rules
        ),
        vera20k_wasm_ext_abi::Status::Ok
    );
    assert!(claimed.gap_site(&rules, owner, screen).is_none());

    let mut effects = FrameEffects::default();
    let product = sim
        .construct_object_limbo_at_height("SCREEN", "Russians", 0, 0, 0, 0, &rules, &mut effects)
        .unwrap();
    assert_eq!(
        exit_building(&mut sim, &rules, yard, product, None, &mut effects),
        BuildingExit::Placed
    );
    let placed = sim.entities().get(product).unwrap();
    assert_eq!(
        (placed.position.rx() as i16, placed.position.ry() as i16),
        site
    );
    assert!(sim.gap_site(&rules, owner, screen).is_none());
    // A product that has just left the yard finishes construction before concealing.
    let mut active = legacy;
    active
        .houses
        .get_mut(&owner)
        .unwrap()
        .play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    let id = active
        .spawn_object(
            "SCREEN",
            "Russians",
            site.0 as u16,
            site.1 as u16,
            0,
            &rules,
        )
        .unwrap();
    assert!(active.gap_site(&rules, owner, screen).is_none());
    active
        .entity_mut_for_test(id)
        .unwrap()
        .set_building_online_for_test(false);
    assert!(active.gap_site(&rules, owner, screen).is_some());
}

#[test]
fn gap_requests_leave_spare_money_and_power_and_skip_queued_orders() {
    use crate::sim::commander_bridge::{gap_budget, gap_order_pending};
    let mut grid = PowerState::default();
    grid.set_total_output_for_test(300);
    grid.set_total_drain_for_test(100);
    assert!(gap_budget(&grid, 0, 3500, 1000, -100));
    assert!(!gap_budget(&grid, 0, 3499, 1000, -100));
    assert!(!gap_budget(&grid, 0, 3500, 1000, -101));
    assert!(!gap_budget(&grid, 0, i32::MAX, i32::MAX, -100));
    grid.set_has_drained_power_source_for_test(true);
    assert!(!gap_budget(&grid, 0, 3500, 1000, -100));
    grid.set_has_drained_power_source_for_test(false);
    grid.start_blackout(0, 90);
    assert!(!gap_budget(&grid, 0, 3500, 1000, -100));
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=OTHER\n1=SCREEN\n2=COMBAT\n[SCREEN]\nGapGenerator=yes\n[COMBAT]\nBuildCat=Combat\nGapGenerator=yes\n",
    ))
    .unwrap();
    let sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
    let owner = sim.interner.get("Russians").unwrap();
    let mut house = HouseState::new(owner, 0, None, false, 5000, 10);
    let pending =
        |h: &HouseState| gap_order_pending(h, sim.production(), sim.interner(), &rules, owner);
    assert!(!pending(&house));
    let screen = rules.building_type_index("SCREEN").unwrap();
    house.ai_production_mut().set_for_test(0, screen, true);
    assert!(pending(&house));
    house.ai_production_mut().clear_building_choice();
    assert!(house.ai_production_mut().push_queued_building(screen));
    assert!(pending(&house));
    use crate::sim::production::ProductionCategory;
    let clean = HouseState::new(owner, 0, None, false, 5000, 10);
    for (id, category) in [
        ("SCREEN", ProductionCategory::Building),
        ("COMBAT", ProductionCategory::Defense),
    ] {
        let mut producing = sim.clone();
        producing.intern_rule_type_ids(&rules);
        assert_eq!(
            crate::sim::production::category_for_object(rules.object(id).unwrap()),
            category
        );
        let kind = producing.interner.get(id).unwrap();
        assert!(
            producing
                .production_mut_for_test()
                .factories_mut()
                .test_enqueue_kernel(owner, category, kind, 1, 1000)
        );
        assert!(gap_order_pending(
            &clean,
            producing.production(),
            producing.interner(),
            &rules,
            owner
        ));
    }
}

/// VERA: a base its player may come back to builds no soldiers beside its
/// first miner, also where that is no `HarvesterUnit=` (Yuri's Slave Miner).
#[test]
fn a_held_base_builds_any_first_miner_alone() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nHarvesterUnit=HARV\n[Countries]\n0=YuriCountry\n[YuriCountry]\nSide=Nod\n\
         [VehicleTypes]\n0=HARV\n1=SMIN\n2=TANK\n\
         [HARV]\nStrength=1\nOwner=Russians\nResourceGatherer=yes\n\
         [SMIN]\nStrength=1\nOwner=YuriCountry\nResourceGatherer=yes\n\
         [TANK]\nStrength=1\nOwner=YuriCountry\n",
    ))
    .unwrap();
    for (held, choice, miners, alone) in [
        (true, "SMIN", 0, true),
        (true, "SMIN", 1, false),
        (true, "TANK", 0, false),
        (false, "SMIN", 0, false),
    ] {
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.interner.intern("AIHouse");
        let country = sim.interner.intern("YuriCountry");
        let mut house = HouseState::new(owner, 0, Some(country), false, 0, 10);
        if held {
            house.seat_stand_in_for_test();
        }
        let unit = rules.type_array_index(ObjectCategory::Vehicle, choice);
        house
            .ai_unit_choices_mut()
            .set(UnitChoiceKind::Unit, unit.unwrap());
        sim.houses.register(house);
        for _ in 0..miners {
            sim.spawn_object("SMIN", "AIHouse", 12, 12, 0, &rules)
                .unwrap();
        }
        assert_eq!(
            super::unit_choice_is_harvester(&sim.interner, &sim.houses, &rules, owner),
            alone,
            "{held} {choice} {miners}"
        );
    }
}

#[test]
fn foreign_powers_up_host_is_candidate_only_for_matching_owner_relation() {
    fn selected(spec: &str, host_owner: &str) -> Option<u32> {
        let text = format!(
            "[General]\nPhobos=yes\n\
             [BuildingTypes]\n0=PLAIN\n1=OTHER\n2=UPGRADE\n\
             [PLAIN]\nStrength=100\nUpgrades=1\n\
             [OTHER]\nStrength=100\nUpgrades=1\n\
             [UPGRADE]\nStrength=100\nPowersUp.Buildings=PLAIN,OTHER\n\
             PowersUp.Owner={spec}\n"
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(&text),
            &IniFile::from_str("[PLAIN]\nFoundation=1x1\n[OTHER]\nFoundation=1x1\n"),
        )
        .unwrap();
        assert!(rules.phobos(), "fixture enables Phobos rules");
        let upgrade_object = rules.object("UPGRADE").unwrap();
        assert!(upgrade_object.building_upgrade().matches_host("PLAIN"));
        let (mut sim, owner) = computer_house(false);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let other = sim.interner.intern(host_owner);
        let country = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(other, 0, Some(country), false, 1000, 10));
        if host_owner == "AllyHouse" && matches!(spec, "allies" | "ally" | "team") {
            let host_key = host_owner.to_ascii_uppercase();
            for (a, b) in [
                ("AIHOUSE", host_key.as_str()),
                (host_key.as_str(), "AIHOUSE"),
            ] {
                sim.house_alliances_mut_for_test()
                    .insert(a.to_string(), [b.to_string()].into_iter().collect());
            }
        }
        let host_id = sim
            .spawn_object("PLAIN", host_owner, 16, 16, 0, &rules)
            .expect("foreign host should spawn on clear ground");
        assert_eq!(
            sim.substrate.entities.get(host_id).unwrap().owner(),
            other,
            "host belongs to the foreign house"
        );
        let upgrade = rules.building_type_index("UPGRADE").unwrap();
        let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
        plan.rebuild([upgrade]);
        planned_upgrade_site(
            &sim.substrate,
            &sim.interner,
            &sim.houses,
            &rules,
            owner,
            0,
            rules.object("UPGRADE").unwrap(),
            Some(&sim.house_alliances),
        )
    }
    let cell = Some(pack_base_plan_cell(16, 16));
    assert_eq!(selected("allies", "AllyHouse"), cell);
    assert_eq!(selected("owner", "AllyHouse"), None);
    assert_eq!(selected("all", "EnemyHouse"), cell);
    assert_eq!(selected("enemies", "EnemyHouse"), cell);
    assert_eq!(selected("allies", "EnemyHouse"), None);
}
