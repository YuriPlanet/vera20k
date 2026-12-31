use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::base_plan::pack_base_plan_cell;
use crate::sim::house_state::HouseState;

/// A country's economy: a yard (a `BuildingType` factory), a refinery, a war
/// factory, a plain building, a gate, an unsellable building, a harvester
/// and an MCV, all ownable by `Americans`.
const RULES: &str = "[General]\nBaseUnit=MCV\nHarvesterUnit=HARV\n\
    [AI]\nBuildConst=YARD\nBuildRefinery=REFN\nBuildWeapons=WEAP\n\
    [Countries]\n0=Americans\n[Americans]\nSide=GDI\n\
    [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=HARV\n1=MCV\n\
    [BuildingTypes]\n0=YARD\n1=REFN\n2=WEAP\n3=PLAIN\n4=GATE\n5=BUNKER\n\
    [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\nCost=3000\n\
    Owner=Americans\n\
    [REFN]\nStrength=1000\nRefinery=yes\nResourceDestination=yes\nCost=2000\nOwner=Americans\n\
    [WEAP]\nStrength=1000\nWeaponsFactory=yes\nFactory=UnitType\nCost=2000\nOwner=Americans\n\
    [PLAIN]\nStrength=1000\nCost=600\nOwner=Americans\n\
    [GATE]\nStrength=1000\nGate=yes\nCost=300\nOwner=Americans\n\
    [BUNKER]\nStrength=1000\nUnsellable=yes\nCost=900\nOwner=Americans\n\
    [HARV]\nStrength=600\nHarvester=yes\nResourceGatherer=yes\nCost=1400\nOwner=Americans\n\
    Speed=4\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [MCV]\nStrength=1000\nCost=3000\nOwner=Americans\nSpeed=4\n\
    Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [Clear]\nBuildable=yes\n";

fn rules() -> RuleSet {
    rules_from(RULES)
}

fn rules_from(ini: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(ini)).unwrap();
    for building in ["YARD", "REFN", "WEAP", "PLAIN", "GATE", "BUNKER"] {
        rules.set_buildup_control_for_test(building, [0, 17, 3]);
    }
    rules
}

/// A skirmish computer house `AIHouse` of `Americans` holding `credits`,
/// with its production on, on flat ground.
fn fixture(credits: i32) -> (Simulation, RuleSet, InternedId) {
    fixture_with(rules(), credits)
}

fn fixture_with(rules: RuleSet, credits: i32) -> (Simulation, RuleSet, InternedId) {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, Some(country), false, credits, 10);
    house.enable_scripted_production();
    sim.houses.register(house);
    (sim, rules, owner)
}

fn spawn(
    sim: &mut Simulation,
    rules: &RuleSet,
    type_id: &str,
    owner: &str,
    cell: (u16, u16),
) -> u64 {
    sim.spawn_object(type_id, owner, cell.0, cell.1, 0, rules)
        .unwrap()
}

fn node(rules: &RuleSet, type_id: &str, cell: (i32, i32)) -> BasePlanNode {
    BasePlanNode {
        type_or_control: rules.building_type_index(type_id).unwrap(),
        packed_cell: pack_base_plan_cell(cell.0, cell.1),
        filled: true,
        retry_count: 0,
    }
}

/// The house's buildings at `cells`, each on its own plan node, in order.
fn plan(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    buildings: &[(&str, (u16, u16))],
) -> Vec<u64> {
    let ids = buildings
        .iter()
        .map(|&(type_id, cell)| spawn(sim, rules, type_id, "AIHouse", cell))
        .collect();
    let nodes = buildings
        .iter()
        .map(|&(type_id, (x, y))| node(rules, type_id, (i32::from(x), i32::from(y))))
        .collect();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(nodes);
    ids
}

fn set_credits(sim: &mut Simulation, owner: InternedId, credits: i32) {
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(credits);
}

fn selling(sim: &Simulation, id: u64) -> bool {
    sim.substrate
        .entities
        .mission(id)
        .is_some_and(|mission| mission.current() == MissionId::from_known(MissionType::Selling))
}

fn hunting(sim: &Simulation, owner: InternedId) -> bool {
    sim.houses[&owner].strategy_emergency().all_to_hunt_bias()
}

fn plan_types(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> Vec<(String, (i16, i16))> {
    sim.houses[&owner]
        .base_plan()
        .nodes()
        .iter()
        .map(|node| {
            let name = rules
                .building_type_at(node.type_or_control)
                .map_or(String::new(), |ty| ty.id.clone());
            (name, unpack_base_plan_cell(node.packed_cell))
        })
        .collect()
}

/// The yard's factory starts a build of `type_id` (`BuildingClass::
/// Factory_AI`'s new factory for the house's building choice).
fn yard_builds(sim: &mut Simulation, rules: &RuleSet, owner: InternedId, yard: u64, type_id: &str) {
    let choice = rules.building_type_index(type_id).unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, choice, true);
    crate::sim::production::factory_ai(sim, rules, yard, None, &mut FrameEffects::default());
    assert!(sim.production.factories().building_factory(yard).is_some());
}

#[test]
fn a_house_with_a_refinery_and_a_miner_needs_nothing() {
    let (mut sim, rules, owner) = fixture(0);
    spawn(&mut sim, &rules, "REFN", "AIHouse", (14, 10));
    spawn(&mut sim, &rules, "HARV", "AIHouse", (20, 20));
    let tracking = sim.houses[&owner].tracking();
    assert_eq!(
        (
            tracking.resource_destinations(),
            tracking.resource_gatherers()
        ),
        (1, 1)
    );
    assert!(!check_build_need(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.session,
        &sim.houses,
        &rules,
        owner
    ));
}

/// Without a refinery a yard's house can make money only above the
/// refinery's price (`0x004F680F`, strict), and must rebuild only below it
/// (`0x004FDCBB`): one credit short is a need, the price itself is none.
#[test]
fn a_house_must_rebuild_a_refinery_it_cannot_pay_for() {
    let (mut sim, rules, owner) = fixture(0);
    spawn(&mut sim, &rules, "YARD", "AIHouse", (10, 10));
    for (credits, need) in [(1999, true), (2000, false), (2001, false)] {
        set_credits(&mut sim, owner, credits);
        assert_eq!(
            check_build_need(
                &sim.substrate.entities,
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &rules,
                owner
            ),
            need,
            "{credits}"
        );
    }
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_is_human_for_test(true);
    set_credits(&mut sim, owner, 0);
    assert!(
        !check_build_need(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            &rules,
            owner
        ),
        "a human house"
    );
}

/// A country without a `HarvesterUnit=` type (retail Yuri's) makes money with
/// a gatherer and no refinery (`0x004F67AF`); one with a harvester type and
/// no refinery makes it only above the refinery's price (`0x004F6807`).
#[test]
fn a_country_without_a_harvester_type_earns_with_any_gatherer() {
    for harvester_type in [true, false] {
        let rules = if harvester_type {
            rules()
        } else {
            rules_from(&RULES.replace("HarvesterUnit=HARV\n", ""))
        };
        let (mut sim, rules, owner) = fixture_with(rules, 0);
        spawn(&mut sim, &rules, "YARD", "AIHouse", (10, 10));
        spawn(&mut sim, &rules, "HARV", "AIHouse", (20, 20));
        assert_eq!(
            check_build_need(
                &sim.substrate.entities,
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &rules,
                owner
            ),
            harvester_type,
            "harvester type {harvester_type}"
        );
    }
}

/// A refinery the yard is building is waited for while the money covers
/// what its factory still owes (`Factory+0x60`).
#[test]
fn the_need_waits_for_the_refinery_the_yard_is_building() {
    let (mut sim, rules, owner) = fixture(1500);
    let yard = spawn(&mut sim, &rules, "YARD", "AIHouse", (10, 10));
    let refinery = rules.building_type_index("REFN").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .set_for_test(0, refinery, true);
    assert!(
        check_build_need(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            &rules,
            owner
        ),
        "no factory holds it"
    );
    yard_builds(&mut sim, &rules, owner, yard, "REFN");
    for (owed, need) in [(1000, false), (1500, false), (1501, true)] {
        sim.production
            .factories_mut()
            .test_building_factory_mut(yard)
            .unwrap()
            .set_balance_for_test(owed);
        assert_eq!(
            check_build_need(
                &sim.substrate.entities,
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &rules,
                owner
            ),
            need,
            "{owed}"
        );
    }
}

/// With a refinery standing, a harvester the house has chosen is waited for
/// while the money covers what the factory building it still owes
/// (`0x004FDAFF..0x004FDBB2`).
#[test]
fn the_need_waits_for_the_harvester_the_war_factory_is_building() {
    let (mut sim, rules, owner) = fixture(1000);
    spawn(&mut sim, &rules, "REFN", "AIHouse", (14, 10));
    let factory = spawn(&mut sim, &rules, "WEAP", "AIHouse", (20, 10));
    let harvester = rules
        .type_array_index(ObjectCategory::Vehicle, "HARV")
        .unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_unit_choices_mut()
        .set(UnitChoiceKind::Unit, harvester);
    assert!(
        check_build_need(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            &rules,
            owner
        ),
        "no factory holds it"
    );
    crate::sim::production::factory_ai(
        &mut sim,
        &rules,
        factory,
        None,
        &mut FrameEffects::default(),
    );
    for (owed, need) in [(1000, false), (1001, true)] {
        sim.production
            .factories_mut()
            .test_building_factory_mut(factory)
            .expect("the war factory builds the harvester")
            .set_balance_for_test(owed);
        assert_eq!(
            check_build_need(
                &sim.substrate.entities,
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &rules,
                owner
            ),
            need,
            "{owed}"
        );
    }
}

/// With a refinery on the map the walk over BuildingClass::Array reads as
/// many buildings as the house owns, whoever owns them: another house's
/// refinery building up among the first holds the need off.
#[test]
fn another_houses_refinery_building_up_first_holds_the_need() {
    for first in [true, false] {
        let (mut sim, rules, owner) = fixture(0);
        let (name, country) = (
            sim.interner.intern("Other"),
            sim.interner.intern("Americans"),
        );
        sim.houses
            .register(HouseState::new(name, 0, Some(country), false, 0, 10));
        let other = |sim: &mut Simulation| {
            let id = spawn(sim, &rules, "REFN", "Other", (30, 30));
            sim.substrate
                .mission_assign_exact(
                    id,
                    MissionId::from_known(MissionType::Construction),
                    sim.session.binary_frame(),
                )
                .unwrap();
        };
        if first {
            other(&mut sim);
        }
        spawn(&mut sim, &rules, "YARD", "AIHouse", (10, 10));
        spawn(&mut sim, &rules, "REFN", "AIHouse", (14, 10));
        if !first {
            other(&mut sim);
        }
        // No miner and 0 credits: the harvester's price is beyond them.
        sim.substrate.entities.reset_live_row_visits_for_test();
        let need = check_build_need(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            &rules,
            owner,
        );
        assert_eq!(
            sim.substrate.entities.live_row_visits_for_test(),
            0,
            "a build-need check must not walk the whole store"
        );
        assert_eq!(need, !first, "first {first}");
    }
}

/// RA2's Check_Build_Need walks only the owner's structures looking for a
/// refinery under construction, not every entity in the store.
#[test]
fn ra2_build_need_reads_only_the_owner_and_structure_indexes() {
    let mut rules = rules();
    rules.set_ra2_for_test(true);
    let (mut sim, rules, owner) = fixture_with(rules, 0);
    spawn(&mut sim, &rules, "REFN", "AIHouse", (14, 10));
    let building = spawn(&mut sim, &rules, "REFN", "AIHouse", (18, 10));
    sim.substrate
        .mission_assign_exact(
            building,
            MissionId::from_known(MissionType::Construction),
            sim.session.binary_frame(),
        )
        .unwrap();
    for index in 0..16 {
        spawn(
            &mut sim,
            &rules,
            "MCV",
            "AIHouse",
            (20 + index % 8, 20 + index / 8),
        );
    }

    sim.substrate.entities.reset_live_row_visits_for_test();
    assert!(!check_build_need(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.session,
        &sim.houses,
        &rules,
        owner
    ));
    assert_eq!(
        sim.substrate.entities.live_row_visits_for_test(),
        0,
        "the RA2 refinery scan must use the owner's structure index"
    );
}

/// The rebuild sells from the last node down until the balance and the
/// refunds to come exceed the refinery's price, abandons the house's
/// production and plans the refinery at the first open node.
#[test]
fn the_rebuild_sells_from_the_last_node_until_it_can_pay() {
    let (mut sim, rules, owner) = fixture(1000);
    let ids = plan(
        &mut sim,
        &rules,
        owner,
        &[
            ("YARD", (10, 10)),
            ("PLAIN", (14, 10)),
            ("PLAIN", (18, 10)),
            ("PLAIN", (22, 10)),
        ],
    );
    // The lost refinery's node, never filled, is the first open node.
    let lost = BasePlanNode {
        filled: false,
        ..node(&rules, "REFN", (30, 10))
    };
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .nodes_mut_for_test()
        .insert(1, lost);
    yard_builds(&mut sim, &rules, owner, ids[0], "PLAIN");
    let held = sim
        .production
        .factories()
        .building_factory(ids[0])
        .and_then(|factory| factory.object())
        .and_then(|object| object.entity_id)
        .unwrap();
    assert!(check_build_need(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.session,
        &sim.houses,
        &rules,
        owner
    ));

    manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

    // 1000 + 600 is not above 2000; 1000 + 1200 is.
    let sold: Vec<bool> = ids.iter().map(|&id| selling(&sim, id)).collect();
    assert_eq!(sold, [false, false, true, true]);
    assert!(
        sim.production
            .factories()
            .building_factory(ids[0])
            .is_none()
    );
    assert!(
        sim.substrate.entities.get(held).is_none(),
        "the held object goes"
    );
    // Nothing was paid on the build, so its abandon refunds nothing.
    assert_eq!(sim.houses[&owner].economy().credits(), 1000);
    let house = &sim.houses[&owner];
    assert_eq!(
        house.ai_production().building_choice(),
        rules.building_type_index("REFN").unwrap()
    );
    assert_eq!(house.ai_production().mode(), 1);
    assert_eq!(
        plan_types(&sim, &rules, owner),
        [
            ("YARD".into(), (10, 10)),
            ("REFN".into(), (0, 0)),
            ("REFN".into(), (30, 10)),
            ("PLAIN".into(), (14, 10)),
            ("PLAIN".into(), (18, 10)),
            ("PLAIN".into(), (22, 10)),
        ]
    );
    assert!(!hunting(&sim, owner));
}

/// A replay takes the new plan from the recording and does the rest itself.
#[test]
fn a_replay_rebuilds_from_the_recorded_plan() {
    let (mut live, rules, owner) = fixture(1000);
    plan(
        &mut live,
        &rules,
        owner,
        &[
            ("YARD", (10, 10)),
            ("PLAIN", (14, 10)),
            ("PLAIN", (18, 10)),
            ("PLAIN", (22, 10)),
        ],
    );
    let mut viewer = live.clone();
    live.begin_action_capture().unwrap();
    viewer.play_computer_inputs().unwrap();
    manage_build_queue(&mut live, &rules, owner, None, &mut FrameEffects::default());
    let recorded = live.take_frame_actions().computers;
    assert_eq!(recorded.len(), 1);
    viewer.queue_computer_inputs(&recorded).unwrap();
    manage_build_queue(&mut viewer, &rules, owner, None, &mut FrameEffects::default());
    viewer.check_computer_inputs().unwrap();
    let (seen, played) = (&live.houses[&owner], &viewer.houses[&owner]);
    assert_eq!(played.ai_production().mode(), 1);
    assert_eq!(
        played.ai_production().building_choice(),
        seen.ai_production().building_choice()
    );
    assert_eq!(played.base_plan(), seen.base_plan());
    assert_eq!(viewer.state_hash(), live.state_hash());
}

/// With a refinery and a war factory standing, the house rebuilds its
/// harvester: the Unit choice in production mode 2.
#[test]
fn a_house_with_a_refinery_and_a_war_factory_rebuilds_its_harvester() {
    let (mut sim, rules, owner) = fixture(500);
    let ids = plan(
        &mut sim,
        &rules,
        owner,
        &[
            ("YARD", (10, 10)),
            ("REFN", (14, 10)),
            ("WEAP", (18, 10)),
            ("PLAIN", (22, 10)),
            ("PLAIN", (26, 10)),
        ],
    );
    assert_eq!(sim.houses[&owner].tracking().war_factories(), 1);
    assert!(check_build_need(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.session,
        &sim.houses,
        &rules,
        owner
    ));

    manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

    // 500 + 600 is not above the harvester's 1400; 500 + 1200 is.
    let sold: Vec<bool> = ids.iter().map(|&id| selling(&sim, id)).collect();
    assert_eq!(sold, [false, false, false, true, true]);
    let house = &sim.houses[&owner];
    assert_eq!(
        house.ai_unit_choices().get(UnitChoiceKind::Unit),
        rules
            .type_array_index(ObjectCategory::Vehicle, "HARV")
            .unwrap()
    );
    assert_eq!(house.ai_production().mode(), 2);
    assert_eq!(house.ai_production().building_choice(), -1);
    assert_eq!(house.base_plan().nodes().len(), 5, "no node is planned");
    assert!(!hunting(&sim, owner));
}

/// What a factory still owes for what it builds.
fn set_owed(sim: &mut Simulation, factory: u64, owed: i32) {
    sim.production
        .factories_mut()
        .test_building_factory_mut(factory)
        .expect("a factory at work")
        .set_balance_for_test(owed);
}

/// The war factory starts a unit of `type_id`.
fn war_factory_builds(sim: &mut Simulation, rules: &RuleSet, factory: u64, type_id: &str) {
    let owner = sim.substrate.entities.get(factory).unwrap().owner();
    let unit = rules.type_array_index(ObjectCategory::Vehicle, type_id);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_unit_choices_mut()
        .set(UnitChoiceKind::Unit, unit.unwrap());
    let effects = &mut FrameEffects::default();
    crate::sim::production::factory_ai(sim, rules, factory, None, effects);
}

/// The buildings that a computer holds for a player who may come back.
fn held_base(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    buildings: &[(&str, (u16, u16))],
) -> Vec<u64> {
    let house = sim.houses.get_mut(&owner).unwrap();
    house.seat_stand_in_for_test();
    house.enable_scripted_production();
    plan(sim, rules, owner, buildings)
}

/// VERA: such a base sells nothing for the miner it lacks. The building it
/// has begun goes instead, if that pays for a miner the base can build and
/// the money at hand doesn't.
#[test]
fn a_held_base_drops_its_other_orders_for_a_miner() {
    let needs_gate = RULES.replace("[HARV]\n", "[HARV]\nPrerequisite=GATE\n");
    for (ini, credits, paid, dropped) in [
        (RULES, 0, 600, false),
        (RULES, 899, 500, false),
        (RULES, 900, 500, true),
        (RULES, 1_400, 500, false),
        (needs_gate.as_str(), 900, 500, false),
    ] {
        let (mut sim, rules, owner) = fixture_with(rules_from(ini), 1_000);
        let ids = held_base(
            &mut sim,
            &rules,
            owner,
            &[
                ("YARD", (10, 10)),
                ("REFN", (14, 10)),
                ("WEAP", (18, 10)),
                ("PLAIN", (22, 10)),
            ],
        );
        yard_builds(&mut sim, &rules, owner, ids[0], "PLAIN");
        set_owed(&mut sim, ids[0], 600 - paid);
        set_credits(&mut sim, owner, credits);

        manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

        assert!(!ids.iter().any(|&id| selling(&sim, id)), "{credits}");
        assert!(!hunting(&sim, owner), "{credits}");
        let factories = sim.production.factories();
        assert_eq!(factories.building_factory(ids[0]).is_none(), dropped);
        let house = &sim.houses[&owner];
        let (balance, mode, unit) = (
            house.economy().credits(),
            house.ai_production().mode(),
            house.ai_unit_choices().get(UnitChoiceKind::Unit),
        );
        let miner = rules.type_array_index(ObjectCategory::Vehicle, "HARV");
        if dropped {
            assert_eq!((balance, mode, Some(unit)), (1_400, 2, miner));
        } else {
            assert_eq!((balance, mode, unit), (credits, 0, -1));
        }
    }
}

/// A miner that is under way goes on from where it is.
#[test]
fn a_held_base_finishes_the_miner_it_has_begun() {
    for (credits, paid, dropped) in [(0, 199, false), (0, 200, true), (200, 200, false)] {
        let (mut sim, rules, owner) = fixture(1_000);
        let ids = held_base(
            &mut sim,
            &rules,
            owner,
            &[("YARD", (10, 10)), ("REFN", (14, 10)), ("WEAP", (18, 10))],
        );
        yard_builds(&mut sim, &rules, owner, ids[0], "PLAIN");
        set_owed(&mut sim, ids[0], 600 - paid);
        war_factory_builds(&mut sim, &rules, ids[2], "HARV");
        set_owed(&mut sim, ids[2], 200);
        set_credits(&mut sim, owner, credits);

        manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

        let factories = sim.production.factories();
        assert_eq!(factories.building_factory(ids[0]).is_none(), dropped);
        let miner = factories.building_factory(ids[2]).expect("the miner stays");
        assert_eq!(miner.balance(), 200);
        let house = &sim.houses[&owner];
        assert_eq!(house.ai_production().mode(), if dropped { 2 } else { 0 });
        assert_eq!(
            Some(house.ai_unit_choices().get(UnitChoiceKind::Unit)),
            rules.type_array_index(ObjectCategory::Vehicle, "HARV")
        );
    }
}

/// A refinery takes power. The base pays for the plants it still needs as
/// well, and none is dropped for a refinery. Without a yard the units go on.
#[test]
fn a_held_base_drops_what_it_can_for_a_refinery() {
    let rules = RULES
        .replace("[General]\n", "[General]\nPrerequisitePower=POWR,BIGP\n")
        .replace("[AI]\n", "[AI]\nBuildPower=POWR,BIGP\n")
        .replace("5=BUNKER\n", "5=BUNKER\n6=POWR\n7=BIGP\n")
        .replace("[REFN]\n", "[REFN]\nPower=-50\nPrerequisite=POWER\n")
        .replace(
            "[HARV]",
            "[POWR]\nStrength=750\nPower=200\nCost=800\nOwner=Americans\n\
             [BIGP]\nStrength=750\nPower=900\nCost=1000\nOwner=Americans\n[HARV]",
        );
    // The refinery takes 2000 credits and 50 power. A plant gives 200 for 800.
    for (yard, drain, credits, orders, dropped) in [
        (true, 150, 1_000, &[("MCV", 1_799)][..], false),
        (true, 150, 1_000, &[("MCV", 1_800)], true),
        (true, 151, 1_000, &[("MCV", 2_599)], false),
        (true, 151, 1_000, &[("MCV", 2_600)], true),
        (true, 150, 1_000, &[("POWR", 500), ("MCV", 1_299)], false),
        (true, 150, 1_000, &[("POWR", 500), ("MCV", 1_300)], true),
        (true, 150, 1_900, &[("BIGP", 900)], false),
        (false, 150, 1_000, &[("MCV", 1_800)], false),
    ] {
        let case = format!("{yard} {drain} {orders:?}");
        let ini = rules.replace("[WEAP]\n", &format!("[WEAP]\nPower=-{drain}\n"));
        let (mut sim, rules, owner) = fixture_with(rules_from(&ini), 10_000);
        let ids = held_base(
            &mut sim,
            &rules,
            owner,
            &[("YARD", (10, 10)), ("WEAP", (18, 10))],
        );
        for &(order, paid) in orders {
            let factory = if order == "MCV" {
                war_factory_builds(&mut sim, &rules, ids[1], order);
                ids[1]
            } else {
                yard_builds(&mut sim, &rules, owner, ids[0], order);
                ids[0]
            };
            let cost = rules.object(order).unwrap().cost;
            set_owed(&mut sim, factory, cost - paid);
        }
        set_credits(&mut sim, owner, credits);
        if !yard {
            sim.despawn_entity_for_test(ids[0]);
        }

        manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

        assert!(!hunting(&sim, owner), "{case}");
        assert!(!selling(&sim, ids[1]), "{case}");
        let left = sim.production.factories().owner_holders_last_first(owner);
        assert_eq!(left.is_empty(), dropped, "{case}");
        let house = &sim.houses[&owner];
        assert_eq!(house.ai_production().mode(), i32::from(dropped), "{case}");
        let paid: i32 = orders.iter().map(|&(_, paid)| paid).sum();
        let refund = if dropped { paid } else { 0 };
        assert_eq!(house.economy().credits(), credits + refund, "{case}");
        let refinery = ("REFN".to_string(), (0, 0));
        let is_planned = plan_types(&sim, &rules, owner).contains(&refinery);
        assert_eq!(is_planned, dropped, "{case}");
    }
}

/// A house that cannot pay even after selling every node keeps its
/// production and sends everything to hunt.
#[test]
fn a_house_that_cannot_pay_keeps_its_production_and_hunts() {
    let (mut sim, rules, owner) = fixture(100);
    let yard = spawn(&mut sim, &rules, "YARD", "AIHouse", (10, 10));
    let ids = plan(&mut sim, &rules, owner, &[("PLAIN", (14, 10))]);
    yard_builds(&mut sim, &rules, owner, yard, "PLAIN");

    manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

    assert!(selling(&sim, ids[0]));
    assert!(sim.production.factories().building_factory(yard).is_some());
    assert_eq!(
        sim.houses[&owner].ai_production().building_choice(),
        rules.building_type_index("PLAIN").unwrap()
    );
    assert!(hunting(&sim, owner));
}

/// A house that pays only by selling its first node still plans the
/// refinery (no node is open, so at 1), then sends everything to hunt. A
/// sold `Gate=` node and an unsellable building's node leave the plan.
#[test]
fn paying_at_the_first_node_rebuilds_then_hunts() {
    let (mut sim, rules, owner) = fixture(0);
    let ids = plan(
        &mut sim,
        &rules,
        owner,
        &[("YARD", (10, 10)), ("GATE", (14, 10)), ("BUNKER", (18, 10))],
    );

    manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

    // The bunker's node goes unsold; the gate's 300 and the yard's 3000
    // pass 2000 at the first node.
    let sold: Vec<bool> = ids.iter().map(|&id| selling(&sim, id)).collect();
    assert_eq!(sold, [true, true, false]);
    assert_eq!(
        plan_types(&sim, &rules, owner),
        [("YARD".into(), (10, 10)), ("REFN".into(), (0, 0))]
    );
    let house = &sim.houses[&owner];
    assert_eq!(
        house.ai_production().building_choice(),
        rules.building_type_index("REFN").unwrap()
    );
    assert!(hunting(&sim, owner));
}

/// A house whose first open node is its first, the lost yard's, abandons its
/// production and clears its choices once the sale pays, but plans and
/// chooses nothing: everything is sent to hunt (`0x004FE143`).
#[test]
fn a_house_whose_yard_node_is_open_rebuilds_nothing_and_hunts() {
    let (mut sim, rules, owner) = fixture(1800);
    let ids = plan(
        &mut sim,
        &rules,
        owner,
        &[("PLAIN", (14, 10)), ("PLAIN", (18, 10))],
    );
    let lost_yard = BasePlanNode {
        filled: false,
        ..node(&rules, "YARD", (10, 10))
    };
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .nodes_mut_for_test()
        .insert(0, lost_yard);
    // A war factory off the plan builds a harvester.
    let factory = spawn(&mut sim, &rules, "WEAP", "AIHouse", (30, 10));
    let harvester = rules
        .type_array_index(ObjectCategory::Vehicle, "HARV")
        .unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_unit_choices_mut()
        .set(UnitChoiceKind::Unit, harvester);
    crate::sim::production::factory_ai(
        &mut sim,
        &rules,
        factory,
        None,
        &mut FrameEffects::default(),
    );
    assert!(
        sim.production
            .factories()
            .building_factory(factory)
            .is_some()
    );
    assert!(check_build_need(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.session,
        &sim.houses,
        &rules,
        owner
    ));

    manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

    // 1800 and the last plain's 600 pass the refinery's 2000.
    let sold: Vec<bool> = ids.iter().map(|&id| selling(&sim, id)).collect();
    assert_eq!(sold, [false, true]);
    assert!(
        sim.production
            .factories()
            .building_factory(factory)
            .is_none()
    );
    assert_eq!(
        plan_types(&sim, &rules, owner),
        [
            ("YARD".into(), (10, 10)),
            ("PLAIN".into(), (14, 10)),
            ("PLAIN".into(), (18, 10))
        ]
    );
    let house = &sim.houses[&owner];
    assert_eq!(house.ai_unit_choices().get(UnitChoiceKind::Unit), -1);
    assert_eq!(house.ai_production().building_choice(), -1);
    assert_eq!(house.ai_production().mode(), 0);
    assert!(hunting(&sim, owner));
}

/// A sale that empties the plan leaves the last node's bytes in slot 0; the
/// refinery native then writes at slot 1, past the count, and the count
/// takes in slot 0 instead: the plan holds the sold gate again.
#[test]
fn a_sale_that_empties_the_plan_gets_its_last_node_back() {
    let (mut sim, rules, owner) = fixture(1800);
    spawn(&mut sim, &rules, "YARD", "AIHouse", (10, 10));
    let ids = plan(&mut sim, &rules, owner, &[("GATE", (14, 10))]);

    manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

    assert!(selling(&sim, ids[0]));
    assert_eq!(plan_types(&sim, &rules, owner), [("GATE".into(), (14, 10))]);
    let house = &sim.houses[&owner];
    // The gate still stands, so its node is not open and nothing is chosen.
    assert_eq!(house.ai_production().building_choice(), -1);
    assert_eq!(house.ai_production().mode(), 1);
    assert!(hunting(&sim, owner));
}

/// The strategy tick asks for the need first and acts after the missing
/// factory's sell-off: every building is then selling, so the rebuild drops
/// their nodes unsold and, unable to pay, hunts.
#[test]
fn the_strategy_rebuilds_after_the_missing_factorys_sell_off() {
    let (mut sim, rules, owner) = fixture(0);
    let ids = plan(
        &mut sim,
        &rules,
        owner,
        &[("PLAIN", (14, 10)), ("PLAIN", (18, 10))],
    );
    assert!(check_build_need(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.session,
        &sim.houses,
        &rules,
        owner
    ));
    // Past the emergency block's 900 frames after the (constructor's) last
    // attack at frame 0, which would hold the house in state three.
    sim.session.set_binary_frame_for_test(1000);

    crate::sim::house_strategy::update_strategy(
        &mut sim,
        &rules,
        owner,
        None,
        &mut FrameEffects::default(),
    );

    assert!(ids.iter().all(|&id| selling(&sim, id)));
    assert!(sim.houses[&owner].base_plan().nodes().is_empty());
    assert!(hunting(&sim, owner));
}

/// Every retail skirmish country has the economy types the bodies read
/// unchecked (the module's null-dereference residual is dormant). Only
/// Yuri's has no harvester (`HarvesterUnit=HARV,CMIN`) and takes the arms
/// without one.
#[test]
fn retail_countries_have_their_economy_types() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let countries = [
        "Americans",
        "Alliance",
        "French",
        "Germans",
        "British",
        "Africans",
        "Arabs",
        "Confederation",
        "Russians",
        "YuriCountry",
    ];
    for country in countries {
        let side = rules.country_side_index_raw(country).unwrap();
        let bit = rules.country_owner_mask(country);
        for super_weapons in [false, true] {
            for list in [&rules.build_refinery_types, &rules.build_weapons_types] {
                assert!(
                    first_buildable_from_array(&rules, list, country, side, super_weapons)
                        .is_some(),
                    "{country}: {list:?}"
                );
            }
        }
        assert_eq!(
            first_owner_compatible_harvester(&rules, bit).is_some(),
            country != "YuriCountry",
            "{country}"
        );
        assert!(
            first_owner_compatible(
                &rules,
                &rules.general.base_unit_types,
                ObjectCategory::Vehicle,
                bit
            )
            .is_some(),
            "{country}"
        );
    }
    assert!(rules.build_refinery_types.len() >= 2);
}

/// Original RA2's Check_Build_Need (game.exe `0x004E8D80`) prices both
/// entries of `BuildRefinery=` (`0x004E8FB9..0x004E8FF7`) and of
/// `HarvesterUnit=` (`0x004E8E87..0x004E8EC5`) by index, ownable or not, and
/// needs a rebuild only below both; gamemd prices the country's first
/// buildable refinery or ownable harvester. Each list's second type here is
/// Russian and cheaper.
#[test]
fn ra2_needs_a_rebuild_only_below_both_listed_prices() {
    let ini = RULES
        .replace("HarvesterUnit=HARV\n", "HarvesterUnit=HARV,CMIN\n")
        .replace("BuildRefinery=REFN\n", "BuildRefinery=REFN,REF2\n")
        .replace("0=HARV\n1=MCV\n", "0=HARV\n1=MCV\n2=CMIN\n")
        .replace("5=BUNKER\n", "5=BUNKER\n6=REF2\n")
        .replace(
            "[Clear]",
            "[CMIN]\nStrength=600\nHarvester=yes\nResourceGatherer=yes\nCost=1000\n\
             Owner=Russians\nSpeed=4\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [REF2]\nStrength=1000\nRefinery=yes\nResourceDestination=yes\nCost=1000\n\
             Owner=Russians\n[Clear]",
        );
    for ra2 in [false, true] {
        let mut rules = rules_from(&ini);
        rules.set_ra2_for_test(ra2);
        // Without a refinery: 1200 is short of REFN's 2000 only.
        let (mut sim, rules, owner) = fixture_with(rules, 1200);
        let need = |sim: &Simulation| {
            check_build_need(
                &sim.substrate.entities,
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &rules,
                owner,
            )
        };
        assert_eq!(need(&sim), !ra2, "ra2 {ra2}: no refinery, 1200");
        set_credits(&mut sim, owner, 999);
        assert!(need(&sim), "ra2 {ra2}: no refinery, 999");
        // With one: 1200 is short of HARV's 1400 only.
        spawn(&mut sim, &rules, "REFN", "AIHouse", (14, 10));
        set_credits(&mut sim, owner, 1200);
        assert_eq!(need(&sim), !ra2, "ra2 {ra2}: a refinery, 1200");
        set_credits(&mut sim, owner, 999);
        assert!(need(&sim), "ra2 {ra2}: a refinery, 999");
    }
}

/// Original RA2's Manage_Build_Queue (game.exe `0x004E90F0`) sells every
/// node building without CanSell (`0x004E91D5..0x004E9309`), so the
/// `Unsellable=` bunker goes first and its refund counts, and drops every
/// later node of the refinery's type once it plans the refinery
/// (`0x004E9584..0x004E9622`), here the lost refinery's.
#[test]
fn ra2_rebuild_sells_any_node_building_and_drops_later_refinery_nodes() {
    let mut rules = rules();
    rules.set_ra2_for_test(true);
    let (mut sim, rules, owner) = fixture_with(rules, 1000);
    let ids = plan(
        &mut sim,
        &rules,
        owner,
        &[
            ("YARD", (10, 10)),
            ("PLAIN", (14, 10)),
            ("BUNKER", (18, 10)),
        ],
    );
    let lost = BasePlanNode {
        filled: false,
        ..node(&rules, "REFN", (30, 10))
    };
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .nodes_mut_for_test()
        .insert(1, lost);

    manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());

    // 1000 + 900 is not above 2000; 1000 + 1500 is.
    let sold: Vec<bool> = ids.iter().map(|&id| selling(&sim, id)).collect();
    assert_eq!(sold, [false, true, true]);
    assert_eq!(
        plan_types(&sim, &rules, owner),
        [
            ("YARD".into(), (10, 10)),
            ("REFN".into(), (0, 0)),
            ("PLAIN".into(), (14, 10)),
            ("BUNKER".into(), (18, 10)),
        ]
    );
    assert_eq!(sim.houses[&owner].ai_production().mode(), 1);
    assert!(!hunting(&sim, owner));
}

/// [`RULES`] with a Battle Bunker that infantry may occupy and a rifleman.
fn bunker_rules() -> RuleSet {
    let ini = RULES
        .replace("[InfantryTypes]\n", "[InfantryTypes]\n0=E1\n")
        .replace("5=BUNKER\n", "5=BUNKER\n6=BNKR\n")
        .replace(
            "[HARV]",
            "[BNKR]\nTechLevel=1\nStrength=600\nCost=500\nOwner=Americans\nCanBeOccupied=yes\n\
             MaxNumberOccupants=5\n\
             [E1]\nStrength=125\nCost=200\nOwner=Americans\nOccupier=yes\n[HARV]",
        );
    let mut rules = rules_from(&ini);
    rules.set_buildup_control_for_test("BNKR", [0, 17, 3]);
    rules
}

/// A Hard house of `profile` (none: the original AI) with no credits and a
/// yard, a plain building and a Battle Bunker on its plan's nodes, a rifleman
/// inside the bunker when `manned`.
fn bunker_house(
    profile: Option<crate::rules::vera_ai::AiProfile>,
    manned: bool,
) -> (Simulation, RuleSet, InternedId, Vec<u64>) {
    let (mut sim, rules, owner) = fixture_with(bunker_rules(), 0);
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    if let Some(profile) = profile {
        house.play_ai_profile(profile, &rules, 0, 0);
    }
    let ids = plan(
        &mut sim,
        &rules,
        owner,
        &[("YARD", (10, 10)), ("PLAIN", (14, 10)), ("BNKR", (18, 10))],
    );
    if manned {
        let rifleman = spawn(&mut sim, &rules, "E1", "AIHouse", (24, 10));
        sim.techno_limbo_with_context(rifleman, crate::sim::world::UninitContext::new(&rules));
        assert!(
            sim.substrate
                .attach_garrison_occupant(ids[2], rifleman)
                .is_some()
        );
    }
    (sim, rules, owner, ids)
}

fn keeps(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    crate::sim::house_strategy::keeps_manned_bunker(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &sim.type_tech_levels,
        rules,
        id,
    )
}

fn crew(sim: &Simulation, id: u64) -> usize {
    sim.substrate.entities.get(id).map_or(0, |building| {
        building.passenger_role().occupants().ids().len()
    })
}

/// `KeepMannedBunkers=`: only the selectable VERA AI's Battle Bunker with
/// infantry inside stays out of the house's sales; not an empty one, not
/// another building, not the stable profile's or the original AI's.
#[test]
fn only_vera_ais_manned_battle_bunker_stays_out_of_its_sales() {
    use crate::rules::vera_ai::AiProfile;
    for (profile, manned, kept) in [
        (Some(AiProfile::Adaptive), true, true),
        (Some(AiProfile::Adaptive), false, false),
        (Some(AiProfile::Vera), true, false),
        (None, true, false),
    ] {
        let (sim, rules, _, ids) = bunker_house(profile, manned);
        assert_eq!(crew(&sim, ids[2]), usize::from(manned));
        assert_eq!(keeps(&sim, &rules, ids[2]), kept, "{profile:?} {manned}");
        assert!(
            !keeps(&sim, &rules, ids[1]),
            "{profile:?}: a plain building"
        );
    }
}

#[test]
fn a_crew_does_not_protect_a_civilian_garrison_from_sale() {
    use crate::rules::vera_ai::AiProfile;
    let (mut sim, rules, _, ids) = bunker_house(Some(AiProfile::Adaptive), true);
    sim.supply_object_tech_level_for_test(rules.object("BNKR").unwrap(), -1);
    assert_eq!(crew(&sim, ids[2]), 1);
    assert!(!keeps(&sim, &rules, ids[2]));
}

/// The house's own sales leave the selectable VERA AI's manned Battle Bunker
/// and its crew alone: the economy rebuild's sale (from the last node down),
/// the fire sale and the all-to-hunt. With the stable profile each of them
/// sells it (the all-to-hunt pulls its crew out).
#[test]
fn vera_ai_sells_no_battle_bunker_from_under_its_crew() {
    use crate::rules::vera_ai::AiProfile;
    for (profile, kept) in [(AiProfile::Adaptive, true), (AiProfile::Vera, false)] {
        let (mut sim, rules, owner, ids) = bunker_house(Some(profile), true);
        manage_build_queue(&mut sim, &rules, owner, None, &mut FrameEffects::default());
        let sold: Vec<bool> = ids.iter().map(|&id| selling(&sim, id)).collect();
        assert_eq!(sold[2], !kept, "rebuild, {profile:?}: {sold:?}");
        assert!(sold[1], "rebuild, {profile:?}: {sold:?}");
        if kept {
            assert!(plan_types(&sim, &rules, owner).contains(&("BNKR".to_owned(), (18, 10))));
            assert_eq!(crew(&sim, ids[2]), 1);
        }

        let (mut sim, rules, owner, ids) = bunker_house(Some(profile), true);
        crate::sim::house_strategy::fire_sale(
            &mut sim,
            &rules,
            owner,
            None,
            &mut FrameEffects::default(),
        );
        let sold: Vec<bool> = ids.iter().map(|&id| selling(&sim, id)).collect();
        assert_eq!(sold, [true, true, !kept], "fire sale, {profile:?}");

        let (mut sim, rules, owner, ids) = bunker_house(Some(profile), true);
        crate::sim::house_strategy::all_to_hunt(
            &mut sim,
            &rules,
            owner,
            None,
            &mut FrameEffects::default(),
        );
        assert_eq!(
            crew(&sim, ids[2]),
            usize::from(kept),
            "all to hunt, {profile:?}"
        );
    }
}

#[test]
fn a_commander_waits_for_its_own_refinery_to_deliver_the_first_miner() {
    for own in [true, false] {
        let (mut sim, rules, owner) = fixture(0);
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Vera, &rules, 0, 0);
        let other = sim.interner.intern("Other");
        let country = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(other, 0, Some(country), false, 0, 10));
        let theirs = spawn(&mut sim, &rules, "REFN", "Other", (24, 24));
        spawn(&mut sim, &rules, "YARD", "AIHouse", (10, 10));
        let ours = spawn(&mut sim, &rules, "REFN", "AIHouse", (14, 10));
        sim.substrate
            .mission_assign_exact(
                if own { ours } else { theirs },
                MissionId::from_known(MissionType::Construction),
                sim.session.binary_frame(),
            )
            .unwrap();
        assert_eq!(
            check_build_need(
                &sim.substrate.entities,
                &sim.interner,
                &sim.production,
                &sim.session,
                &sim.houses,
                &rules,
                owner,
            ),
            !own
        );
    }
}
