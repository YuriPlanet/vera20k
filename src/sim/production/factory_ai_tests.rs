use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell};
use crate::sim::house_state::HouseState;
use crate::sim::pathfinding::PathGrid;

const RULES: &str = "[General]\nPlacementDelay=.05\nAIAlternateProductionCreditCutoff=10\n\
    [AI]\nBuildConst=YARD\n\
    [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=TANK\n\
    [BuildingTypes]\n0=YARD\n1=PLAIN\n\
    [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\n\
    [PLAIN]\nStrength=1000\nCost=100\n\
    [TANK]\nStrength=300\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [Clear]\nBuildable=yes\n";

/// A skirmish computer house with its production latches set, 1000 credits,
/// a yard at (12, 12) and one plan node, PLAIN at (16, 16) with its
/// foundation reserved, inside the fixture's `In_Bounds` diamond.
struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    path: PathGrid,
    owner: InternedId,
    yard: u64,
}

fn fixture() -> Fixture {
    fixture_with(RULES)
}

fn fixture_with(rules: &str) -> Fixture {
    let art = IniFile::from_str("[YARD]\nFoundation=2x2\n[PLAIN]\nFoundation=2x2\n");
    fixture_from_sources(&IniFile::from_str(rules), &art)
}

fn fixture_from_sources(ini: &IniFile, art: &IniFile) -> Fixture {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(ini, art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(art));
    let mut sim = Simulation::new();
    let path = crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let mut house = HouseState::new(owner, 0, None, false, 1_000, 10);
    house.enable_ai_deploy_latches();
    house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
        type_or_control: rules.building_type_index("PLAIN").unwrap(),
        packed_cell: pack_base_plan_cell(16, 16),
        filled: false,
        retry_count: 0,
    }]);
    sim.houses.register(house);
    let yard = sim
        .spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    for (x, y) in [(16, 16), (17, 16), (16, 17), (17, 17)] {
        sim.substrate
            .base_reservations
            .reserve(sim.map.resolved_terrain.as_ref(), x, y, 0);
    }
    Fixture {
        sim,
        rules,
        path,
        owner,
        yard,
    }
}

impl Fixture {
    fn tick(&mut self) {
        self.sim
            .advance_tick(&[], Some(&self.rules), Some(&self.path), None, 67);
    }

    /// The yard's object while its factory holds one.
    fn held_object(&self) -> Option<u64> {
        self.sim
            .production
            .factories()
            .building_factory(self.yard)
            .and_then(|factory| factory.object())
            .and_then(|object| object.entity_id)
    }

    fn placed(&self) -> Option<(u16, u16)> {
        self.sim
            .substrate
            .entities
            .values_with_status()
            .find(|(e, status)| {
                !status.is_dying()
                    && !status.in_limbo()
                    && self.sim.interner.resolve(e.type_ref()) == "PLAIN"
            })
            .map(|(e, _)| (e.position.rx(), e.position.ry()))
    }
}

#[test]
fn the_yard_builds_its_choice_and_places_it_on_the_node() {
    let mut f = fixture();
    let mut frames = 0;
    while f.placed().is_none() && frames < 3000 {
        f.tick();
        frames += 1;
    }
    assert_eq!(f.placed(), Some((16, 16)), "after {frames} frames");
    let house = &f.sim.houses[&f.owner];
    assert_eq!(house.economy().credits(), 900, "paid for");
    assert_eq!(house.stats().built(), 1, "Record_Last_Built");
    assert_eq!(
        house.produced_count(
            ObjectCategory::Building,
            f.rules.building_type_index("PLAIN").unwrap()
        ),
        1
    );
    assert!(f.held_object().is_none(), "the yard's factory is gone");
}

/// AI4501A4 records after ExitObject has consumed its wall. The original
/// deferred-delete boundary preserves type and raw ctor Location for that
/// call; Rust's earlier disposal must preserve the same input facts.
#[test]
fn ai_wall_consumption_keeps_its_accounting_and_one_creation_cue() {
    let mut source = RULES.replace(
        "[PLAIN]\n",
        "[PLAIN]\nWall=yes\nCreateSound=FixtureWallCreated\n",
    );
    source.push_str(
        "\n[OverlayTypes]\n0=PLAIN\n[SoundList]\n0=FixtureWallCreated\n\
         [FixtureWallCreated]\nSounds=wall\n",
    );
    let ini = IniFile::from_str(&source);
    let art =
        IniFile::from_str("[YARD]\nFoundation=2x2\n[PLAIN]\nFoundation=2x2\nToOverlay=PLAIN\n");
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&ini);
    let mut f = fixture_from_sources(&ini, &art);
    f.rules.bind_type_sound_references(&ini, &sounds);
    let wall = f.rules.object("PLAIN").unwrap();
    assert!(wall.wall);
    assert_eq!(wall.to_overlay.as_deref(), Some("PLAIN"));
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    f.sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let mut held = None;
    for _ in 0..3_000 {
        f.sim
            .advance_tick(&[], Some(&f.rules), Some(&f.path), Some(&registry), 67);
        held = f.held_object().or(held);
        if f.sim.houses[&f.owner].stats().built() != 0 {
            break;
        }
    }
    let held = held.expect("the AI factory constructed its paid wall");
    assert_eq!(f.sim.houses[&f.owner].economy().credits(), 900);
    assert_eq!(f.sim.houses[&f.owner].stats().built(), 1);
    assert!(!f.sim.substrate.entities.contains(held));
    assert!(
        f.held_object().is_none(),
        "the completed AI factory was removed"
    );
    let cues = f
        .sim
        .sound_events
        .iter()
        .filter_map(|event| {
            let crate::sim::world::SimSoundEvent::VocAt {
                sound_id,
                audible_to,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } = event
            else {
                return None;
            };
            (sound_id.name_in(&f.rules) == "FixtureWallCreated").then_some((
                *audible_to,
                *rx,
                *ry,
                *sub_x,
                *sub_y,
                *world_z_leptons,
            ))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        cues,
        [(
            None,
            0,
            0,
            crate::util::fixed_math::SimFixed::ZERO,
            crate::util::fixed_math::SimFixed::ZERO,
            0
        )]
    );
}

const AI_LIMIT_RULES_TAIL: &str = "[InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=TANK\n1=TANK2\n\
    [BuildingTypes]\n0=YARD\n1=PLAIN\n2=WEAP\n\
    [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\n\
    [PLAIN]\nStrength=1000\nCost=100\n\
    [WEAP]\nStrength=1000\nFactory=UnitType\nCost=200\n\
    [TANK]\nStrength=300\nSpeed=5\nCost=100\n{TAIL}\n\
    Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [TANK2]\nStrength=300\nSpeed=5\nCost=100\n\
    Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [Clear]\nBuildable=yes\n";

/// The shared fixture plus two computer war factories and the preset vehicle
/// choice, for the NPSE per-type, reservation and legacy limit tests. They drive
/// `factory_ai` directly, so no strategy pass rewrites the preset choice.
fn ai_limit_fixture(general: &str, tank_tail: &str) -> (Fixture, u64, u64) {
    let rules = format!(
        "[General]\nPlacementDelay=.05\nAIAlternateProductionCreditCutoff=10\n{general}\n{}",
        AI_LIMIT_RULES_TAIL.replace("{TAIL}", tank_tail)
    );
    two_war_factories(fixture_with(&rules))
}

fn two_war_factories(mut f: Fixture) -> (Fixture, u64, u64) {
    let weap_1 = f
        .sim
        .spawn_object("WEAP", "AIHouse", 8, 8, 0, &f.rules)
        .unwrap();
    let weap_2 = f
        .sim
        .spawn_object("WEAP", "AIHouse", 8, 12, 0, &f.rules)
        .unwrap();
    f.sim
        .houses
        .get_mut(&f.owner)
        .unwrap()
        .ai_unit_choices_mut()
        .set(crate::sim::ai_unit_choice::UnitChoiceKind::Unit, 0);
    (f, weap_1, weap_2)
}

fn ai_limit_holds(f: &Fixture, building: u64) -> bool {
    f.sim
        .production
        .factories()
        .building_factory(building)
        .and_then(|factory| factory.object())
        .is_some()
}

fn ai_limit_visit(f: &mut Fixture, building: u64) {
    factory_ai(
        &mut f.sim,
        &f.rules,
        building,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
}

/// A non-positive `AIBuildLimit=` compares by magnitude against the
/// produced and owned counts (the native negated signed compares), so
/// `-1` blocks once one tank exists.
#[test]
fn aibuild_limit_non_positive_compares_the_magnitude() {
    let (mut f, weap_1, _) = ai_limit_fixture("", "AIBuildLimit=-1");
    f.sim
        .spawn_object("TANK", "AIHouse", 14, 14, 0, &f.rules)
        .unwrap();
    ai_limit_visit(&mut f, weap_1);
    assert!(
        !ai_limit_holds(&f, weap_1),
        "one owned tank is already at the magnitude"
    );
    assert_eq!(
        f.sim.houses[&f.owner]
            .ai_unit_choices()
            .get(crate::sim::ai_unit_choice::UnitChoiceKind::Unit),
        -1
    );
}

/// The ext173 gate reads the house's tracked table for every class; the stock
/// `CheckBuildLimit` swaps in the runway-pad count for an `AirportBound=`
/// aircraft instead. A capped aircraft with no airfield would look blocked
/// through `CanBuild`, but the AI gate has to compare the type's own count.
#[test]
fn the_gate_compares_an_airport_bound_aircraft_by_its_own_count() {
    let f = fixture_with(
        "[General]\nEnableAIBuildLimitation=yes\nPlacementDelay=.05\n\
         AIAlternateProductionCreditCutoff=10\n\
         [InfantryTypes]\n[AircraftTypes]\n0=HELI\n[VehicleTypes]\n0=TANK\n\
         [BuildingTypes]\n0=YARD\n1=PLAIN\n2=WEAP\n\
         [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\n\
         [PLAIN]\nStrength=1000\nCost=100\n\
         [WEAP]\nStrength=1000\nFactory=UnitType\nCost=200\n\
         [TANK]\nStrength=300\nSpeed=5\nCost=100\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [HELI]\nStrength=300\nCost=100\nBuildLimit=1\nAirportBound=yes\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [Clear]\nBuildable=yes\n",
    );
    let heli = f.rules.object("HELI").expect("HELI is an aircraft type");
    assert!(heli.airport_bound);
    assert!(
        crate::sim::production::can_build::check_build_limit(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.type_tech_levels,
            &f.sim.production,
            &f.sim.session,
            &f.sim.debug_tools,
            &f.sim.houses,
            &f.sim.trigger_runtime,
            &f.sim.ext_modules,
            &f.rules,
            f.owner,
            heli
        ),
        "the stock CanBuild branch compares runway pads, not the limit"
    );
    assert!(
        !super::ai_build_limit_blocks(
            &f.sim.interner,
            &f.sim.houses,
            &f.rules,
            f.owner,
            heli,
            heli.build_limit
        ),
        "the gate compares the house's count of the type"
    );
}

/// Retail default: the house's war factories all fetch the same standing
/// choice and clone it, like the cloning vats (NPSE 1.4.11.4). This guards
/// the behavior the switch exists to suppress.
#[test]
fn without_the_switch_both_war_factories_clone_the_choice() {
    let (mut f, weap_1, weap_2) = ai_limit_fixture("", "");
    assert!(!f.rules.general.disable_parallel_ai_queues);
    ai_limit_visit(&mut f, weap_1);
    assert!(
        ai_limit_holds(&f, weap_1),
        "the first factory starts the tank"
    );
    ai_limit_visit(&mut f, weap_2);
    assert!(ai_limit_holds(&f, weap_2), "the second factory clones it");
}

fn brutal_factory_fixture() -> (Fixture, u64, u64) {
    brutal_factory_fixture_with(&[])
}

fn brutal_factory_fixture_with(overrides: &[(&str, &str)]) -> (Fixture, u64, u64) {
    let types = AI_LIMIT_RULES_TAIL
        .replace("[WEAP]\n", "[WEAP]\nOwner=AIHouse\nTechLevel=1\n")
        .replace("2=WEAP\n", "2=WEAP\n3=REF\n")
        .replace("1=TANK2\n", "1=TANK2\n2=HARV\n")
        .replace(
            "Cost=100\n{TAIL}",
            "Cost=900\nOwner=AIHouse\nTechLevel=1\nBuildLimit=1",
        );
    let mut ini = format!(
        "[General]\nBuildSpeed=1\nMultipleFactory=.8\nHarvesterUnit=HARV\nAISlaveMinerNumber=3,3,3\nAIVirtualPurifiers=4,2,0\nPurifierBonus=.25\n\
         [AI]\nBuildConst=YARD\n[IQ]\nHarvester=0\n[Countries]\n0=AIHouse\n[AIHouse]\nSide=Nod\n{types}\n\
         [HARV]\nOwner=AIHouse\nTechLevel=1\nHarvester=yes\nResourceGatherer=yes\nBuildLimit=1\nCost=100\nStrength=500\nSpeed=5\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
         [REF]\nStrength=500\nRefinery=yes\n[Tiberiums]\n0=Riparius\n[Riparius]\nValue=20\n"
    );
    for &(section, keys) in overrides {
        let header = format!("[{section}]\n");
        ini = ini.replacen(&header, &format!("{header}{keys}\n"), 1);
    }
    let mut f = fixture_with(&ini);
    crate::sim::world::intern_rule_type_ids(&mut f.sim.interner, &f.rules);
    f.sim.resolve_type_handles(&f.rules);
    let house = f.sim.houses.get_mut(&f.owner).unwrap();
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Vera, &f.rules, 0, 0);
    two_war_factories(f)
}

#[test]
fn only_brutal_vera_refuses_unlocked_civilian_infantry() {
    use crate::rules::vera_ai::AiProfile::{Original, Vera};
    use crate::sim::house_state::HouseDifficulty::{Easy, Hard, Normal};

    // Make both civilians available through ordinary skirmish training.
    // Leave each with a different civilian marker to exercise both INI keys.
    let patch = IniFile::from_str(
        "[MUMY]\nTechLevel=1\nCivilian=no\n[STLN]\nTechLevel=1\nCategory=Soldier\n",
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let rules = &retail.rules;
    for (profile, difficulty, human, player_rules, ban) in [
        (Vera, Hard, false, true, true),
        (Vera, Hard, false, false, true),
        (Vera, Normal, false, true, false),
        (Vera, Easy, false, true, false),
        (Original, Hard, false, true, false),
        (Original, Hard, true, true, false),
    ] {
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_arena(&mut sim, rules);
        let mode = crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true);
        sim.install_session_admission(
            mode,
            sim.session.multiplayer_mode_class(),
            sim.session
                .rule_policy()
                .with_vera_commander_player_rules(player_rules),
        );
        let owner = sim.interner.intern("Russians");
        let mut house = HouseState::new(owner, 1, None, human, 5000, 10);
        house.set_difficulty_for_test(difficulty);
        house.play_ai_profile(profile, rules, 0, 0);
        house.enable_ai_deploy_latches();
        sim.houses.register(house);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        sim.spawn_object("NAPOWR", "Russians", 8, 8, 0, rules)
            .unwrap();
        let barracks = sim
            .spawn_object("NAHAND", "Russians", 16, 16, 0, rules)
            .unwrap();

        for name in ["MUMY", "STLN", "E2"] {
            let allowed = !ban || name == "E2";
            let ty = rules.object(name).unwrap();
            assert_eq!(
                sim.find_factory(rules, owner, ty, false, true, true),
                allowed.then_some(barracks),
                "{profile:?} {difficulty:?} human={human}: {name}"
            );

            if ban {
                // Both AI factory paths can receive a standing choice from a saved plan.
                let index = rules
                    .type_array_index(ObjectCategory::Infantry, name)
                    .unwrap();
                sim.houses
                    .get_mut(&owner)
                    .unwrap()
                    .ai_unit_choices_mut()
                    .set(UnitChoiceKind::Infantry, index);
                factory_ai(
                    &mut sim,
                    rules,
                    barracks,
                    None,
                    &mut FrameEffects::default(),
                );
                let product = sim
                    .production
                    .factories()
                    .owner_view(owner, ProductionCategory::Infantry)
                    .and_then(|factory| factory.object)
                    .map(|p| sim.interner.resolve(p.type_id));
                assert_eq!(
                    product,
                    allowed.then_some(name),
                    "player_rules={player_rules}: {name}"
                );
                if !allowed {
                    assert_eq!(
                        sim.houses[&owner]
                            .ai_unit_choices()
                            .get(UnitChoiceKind::Infantry),
                        -1
                    );
                }
            }
        }
    }
}

#[test]
fn brutal_vera_uses_one_vehicle_queue_at_the_players_price_and_build_rate() {
    let (mut f, first, second) = brutal_factory_fixture();
    let player = f.sim.interner.intern("Player");
    f.sim
        .houses
        .register(HouseState::new(player, 0, Some(f.owner), true, 1000, 10));
    for y in [8, 12] {
        f.sim
            .spawn_object("WEAP", "Player", 20, y, 0, &f.rules)
            .unwrap();
    }
    let tank = f.rules.object("TANK").unwrap();
    assert_ne!(
        tank.owner_mask(&f.rules) & f.rules.object("WEAP").unwrap().owner_mask(&f.rules),
        0
    );
    assert!(
        f.sim
            .find_factory(&f.rules, player, tank, false, true, true)
            .is_some(),
        "the player's two completed war factories must be eligible to start the tank"
    );
    crate::sim::production::enqueue_by_type(
        &mut f.sim,
        &f.rules,
        player,
        "TANK",
        &mut crate::sim::world::FrameEffects::default(),
        false,
    )
    .unwrap();
    let primary = f
        .sim
        .find_factory(
            &f.rules,
            f.owner,
            f.rules.object("TANK").unwrap(),
            false,
            true,
            true,
        )
        .unwrap();
    let other = if primary == first { second } else { first };
    ai_limit_visit(&mut f, other);
    ai_limit_visit(&mut f, primary);
    ai_limit_visit(&mut f, other);
    assert!(!ai_limit_holds(&f, primary) && !ai_limit_holds(&f, other));
    let factories = f.sim.production.factories();
    let human = factories
        .factory(FactoryHolder::House(
            player,
            crate::sim::production::ProductionCategory::Vehicle,
        ))
        .unwrap();
    let ai = factories
        .factory(FactoryHolder::House(f.owner, ProductionCategory::Vehicle))
        .unwrap();
    assert!(
        human.step_rate_frames() > 1,
        "the tank takes more than the minimum step rate"
    );
    assert_eq!(
        (ai.balance(), ai.step_rate_frames()),
        (human.balance(), human.step_rate_frames())
    );
}

#[test]
fn brutal_vera_obeys_the_players_build_limit() {
    let (mut f, first, second) = brutal_factory_fixture();
    f.sim
        .spawn_object("TANK", "AIHouse", 20, 10, 0, &f.rules)
        .unwrap();
    ai_limit_visit(&mut f, first);
    ai_limit_visit(&mut f, second);
    assert!(
        f.sim
            .production
            .factories()
            .view(f.owner, ProductionCategory::Vehicle)
            .is_none()
    );
    assert_eq!(
        f.sim.houses[&f.owner]
            .ai_unit_choices()
            .get(UnitChoiceKind::Unit),
        -1
    );
}

#[test]
fn brutal_vera_replaces_a_capped_harvester_with_the_next_legal_unit() {
    let (mut f, first, second) = brutal_factory_fixture();
    let harvester = f
        .rules
        .type_array_index(ObjectCategory::Vehicle, "HARV")
        .unwrap();
    let tank = f
        .rules
        .type_array_index(ObjectCategory::Vehicle, "TANK")
        .unwrap();
    f.sim
        .spawn_object("HARV", "AIHouse", 20, 10, 0, &f.rules)
        .unwrap();
    let house = f.sim.houses.get_mut(&f.owner).unwrap();
    house.stamp_computer_iq(5);
    house
        .ai_unit_choices_mut()
        .set(UnitChoiceKind::Unit, harvester);
    house.vera_commander_mut().unwrap().plan_mut_for_test().unit = vec![harvester, tank];
    crate::sim::ai_unit_choice::choose(
        &crate::sim::ai_unit_choice::TeamDemand::new(
            &*f.sim.team_script_vm,
            &f.sim.substrate.entities,
            f.owner,
        ),
        &f.sim.interner,
        &f.sim.type_tech_levels,
        &f.sim.production,
        &f.sim.session,
        &f.sim.debug_tools,
        &mut f.sim.scenario_rng,
        &mut f.sim.houses,
        &f.sim.trigger_runtime,
        &f.sim.ext_modules,
        &f.rules,
        UnitChoiceKind::Unit,
    );
    assert_eq!(
        f.sim.houses[&f.owner]
            .ai_unit_choices()
            .get(UnitChoiceKind::Unit),
        tank
    );
    ai_limit_visit(&mut f, first);
    ai_limit_visit(&mut f, second);
    let order = f
        .sim
        .production
        .factories()
        .view(f.owner, ProductionCategory::Vehicle)
        .unwrap()
        .object
        .unwrap();
    assert_eq!(f.sim.interner.resolve(order.type_id), "TANK");
}

#[test]
fn brutal_vera_finishes_its_partly_paid_tank_at_a_surviving_factory() {
    let (mut f, first, second) = brutal_factory_fixture();
    let tank = f.rules.object("TANK").unwrap();
    let primary = f
        .sim
        .find_factory(&f.rules, f.owner, tank, false, true, true)
        .unwrap();
    let backup = if primary == first { second } else { first };
    ai_limit_visit(&mut f, primary);
    let holder = FactoryHolder::House(f.owner, ProductionCategory::Vehicle);
    let order = f.sim.production.factories().factory(holder).unwrap();
    let product = order.object().unwrap().entity_id.unwrap();
    let half_frame = u32::from(order.step_rate_frames()) * 25;
    for frame in 1..=half_frame {
        super::super::factory_world::step_factories_with_houses(
            &mut f.sim.production,
            &mut f.sim.houses,
            frame,
            &[],
        );
    }
    let order = f.sim.production.factories().factory(holder).unwrap();
    let (progress, balance) = (order.progress(), order.balance());
    assert!(progress > 0 && progress < PRODUCTION_STEPS && balance > 0 && balance < 900);
    let cash = f.sim.houses[&f.owner].economy().available_money();
    f.sim.techno_limbo_with_rules(primary, &f.rules);
    let order = f.sim.production.factories().factory(holder).unwrap();
    assert_eq!(
        (
            order.progress(),
            order.balance(),
            order.object().unwrap().entity_id
        ),
        (progress, balance, Some(product))
    );
    assert_eq!(f.sim.houses[&f.owner].economy().available_money(), cash);
    for frame in half_frame + 1..=half_frame + 2000 {
        super::super::factory_world::step_factories_with_houses(
            &mut f.sim.production,
            &mut f.sim.houses,
            frame,
            &[],
        );
    }
    assert_eq!(
        f.sim
            .production
            .factories()
            .factory(holder)
            .unwrap()
            .progress(),
        PRODUCTION_STEPS
    );
    ai_limit_visit(&mut f, backup);
    assert!(!f.sim.substrate.entities.in_limbo(product));
    assert_eq!(f.sim.houses[&f.owner].economy().spent_credits(), 900);
}

#[test]
fn losing_a_prerequisite_refunds_only_the_commanders_own_active_order() {
    for commander_order in [true, false] {
        let (mut f, first, second) = brutal_factory_fixture_with(&[("TANK", "Prerequisite=PLAIN")]);
        let lab = f
            .sim
            .spawn_object("PLAIN", "AIHouse", 20, 15, 0, &f.rules)
            .unwrap();
        let cash = f.sim.houses[&f.owner].economy().available_money();
        if commander_order {
            ai_limit_visit(&mut f, first);
            ai_limit_visit(&mut f, second);
        } else {
            super::super::enqueue_by_type(
                &mut f.sim,
                &f.rules,
                f.owner,
                "TANK",
                &mut FrameEffects::default(),
                false,
            )
            .unwrap();
        }
        let category = ProductionCategory::Vehicle;
        let holder = FactoryHolder::House(f.owner, category);
        let order = f
            .sim
            .production
            .factories()
            .factory(holder)
            .expect("the lab admits the tank");
        let product = order.object().unwrap().entity_id.unwrap();
        for frame in 1..=u32::from(order.step_rate_frames()) * 20 {
            super::super::factory_world::step_factories_with_houses(
                &mut f.sim.production,
                &mut f.sim.houses,
                frame,
                &[],
            );
        }
        let paid = cash - f.sim.houses[&f.owner].economy().available_money();
        assert!((1..900).contains(&paid));
        assert_eq!(
            f.rules
                .object("TANK")
                .unwrap()
                .prerequisite
                .as_slice()
                .len(),
            1
        );
        f.sim.uninit_with_rules(lab, &f.rules);
        assert!(!super::super::owns_prerequisites(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.rules,
            &f.sim.houses[&f.owner],
            f.rules.object("TANK").unwrap()
        ));
        assert!(f.sim.houses[&f.owner].tech_recheck_pending());
        assert!(
            f.sim
                .recheck_house_tech_tree(f.owner, &f.rules, &mut FrameEffects::default())
                .is_empty()
        );
        let remaining = f
            .sim
            .production
            .factories()
            .view(f.owner, category)
            .and_then(|f| f.object)
            .and_then(|o| o.entity_id);
        if commander_order {
            assert!(remaining.is_none());
            assert_eq!(f.sim.houses[&f.owner].economy().available_money(), cash);
        } else {
            assert_eq!(remaining, Some(product));
            assert_eq!(
                f.sim.houses[&f.owner].economy().available_money(),
                cash - paid
            );
        }
    }
}

#[cfg(tests_sim_c_g)]
#[test]
fn a_script_veto_advances_the_commander_to_a_permitted_order() {
    let extra = [
        (
            "General",
            "GDIPowerPlant=PLAIN\nNodRegularPower=PLAIN\nThirdPowerPlant=PLAIN",
        ),
        ("TANK2", "Owner=AIHouse\nTechLevel=1"),
        ("PLAIN", "Owner=AIHouse\nTechLevel=1\nPower=1"),
        ("YARD", "Owner=AIHouse\nTechLevel=1"),
        ("WEAP", "Power=-100"),
        ("REF", "Owner=AIHouse\nTechLevel=1"),
    ];
    for denied in ["TANK", "PLAIN"] {
        let (mut f, first, second) = brutal_factory_fixture_with(&extra);
        let handle = f.rules.type_handle(denied).unwrap().0;
        let def = vera20k_wasm_ext_abi::triggers::TriggerDef {
            house: -1,
            repeat: vera20k_wasm_ext_abi::triggers::Repeat::Repeating,
            difficulty: 0b111,
            flags: 0,
            decide_key: handle as i32,
            events: vec![vera20k_wasm_ext_abi::triggers::EventDef {
                kind: vera20k_wasm_ext_abi::decide::EVENT_PRODUCTION_QUEUED,
                op: 0,
                id: 0,
                value: 0,
                interval: 0,
                clauses: Vec::new(),
            }],
            actions: Vec::new(),
        };
        let trigger = crate::sim::trigger_runtime::ModuleTrigger::new(
            crate::sim::ext_modules::ModuleSource::Map,
            &def,
            None,
            crate::sim::trigger_runtime::TriggerScope::Global,
            Vec::new(),
            0,
        );
        f.sim
            .trigger_runtime
            .module_triggers_mut()
            .create(1, trigger);
        static VETO_DRIVER: crate::sim::ext_modules::ExtDriverVTable =
            crate::sim::ext_modules::ExtDriverVTable {
                run_phase: |_, _, _, _| {},
                decide: |sim, _, ask| {
                    let vetoed = sim
                        .trigger_runtime
                        .module_triggers()
                        .get(1)
                        .is_some_and(|t| t.decide_key() == ask.0.event.id);
                    crate::sim::ext_modules::Decided {
                        answer: Some(if vetoed { 0 } else { 1 }),
                        unasked: false,
                        area: Vec::new(),
                    }
                },
                raise_event: |_, _, _, _| {},
                apply_offer: |_, _, _, _, _, _| {},
                take_due_orders: |_, _, _, _, _, _, _, _| Vec::new(),
                raise_command_outcome: |_, _, _, _, _, _| {},
                receive_message: |_, _, _, _, _, _| Ok(()),
                restore: |_, _, _, _, _| Ok(()),
            };
        f.sim.attach_ext_driver(&VETO_DRIVER);
        let (tank, next) = (
            f.rules
                .type_array_index(ObjectCategory::Vehicle, "TANK")
                .unwrap(),
            f.rules
                .type_array_index(ObjectCategory::Vehicle, "TANK2")
                .unwrap(),
        );
        let house = f.sim.houses.get_mut(&f.owner).unwrap();
        if denied == "TANK" {
            house.vera_commander_mut().unwrap().plan_mut_for_test().unit = vec![tank, next];
            for factory in [first, second, first, second] {
                ai_limit_visit(&mut f, factory);
            }
            let order = f
                .sim
                .production
                .factories()
                .view(f.owner, ProductionCategory::Vehicle)
                .unwrap()
                .object
                .unwrap();
            assert_eq!(f.sim.interner.resolve(order.type_id), "TANK2");
        } else {
            let plain = f.rules.building_type_index("PLAIN").unwrap();
            let weap = f.rules.building_type_index("WEAP").unwrap();
            let refinery = f.rules.building_type_index("REF").unwrap();
            assert!(!house.build_const_order().is_empty());
            assert!(f.rules.object("WEAP").unwrap().power_drain() > 0);
            assert_eq!(
                f.rules.general.building_types.gdi_power_plant.as_deref(),
                Some("PLAIN")
            );
            house.base_plan_mut().set_nodes_for_test(
                [weap, refinery]
                    .into_iter()
                    .map(|ty| BasePlanNode {
                        type_or_control: ty,
                        packed_cell: 0,
                        filled: false,
                        retry_count: 0,
                    })
                    .collect(),
            );
            let yard = f.yard;
            // The first pass splices the missing plant ahead of the drain.
            // Its veto must leave the refinery reachable through ordinary choices.
            for _ in 0..5 {
                let sim = &mut f.sim;
                ai_base_building::choose_building(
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
                    &f.rules,
                    f.owner,
                    Some(f.rules.overlay_registry()),
                );
                ai_limit_visit(&mut f, yard);
            }
            let plan = f.sim.houses[&f.owner].base_plan().nodes();
            assert_eq!(plan.len(), 3);
            assert_eq!(
                plan.iter()
                    .filter(|node| node.type_or_control == plain)
                    .count(),
                1
            );
            let order = f
                .sim
                .production
                .factories()
                .view(f.owner, ProductionCategory::Building)
                .expect("one refused plant cannot block the refinery")
                .object
                .unwrap();
            assert_eq!(f.sim.interner.resolve(order.type_id), "REF");
        }
    }
}

#[test]
fn finished_structures_use_the_stock_or_ares_ready_cameo_power_rule() {
    for ares in [false, true] {
        let _read_mode = crate::rules::ares_switch::read_ares_way(ares);
        let marker = if ares { "ImmuneToAbduction=yes\n" } else { "" };
        let types = RULES
            .replace("[YARD]\n", "[YARD]\nOwner=AIHouse\nPower=-10\n")
            .replace(
                "[PLAIN]\n",
                &format!("[PLAIN]\nOwner=AIHouse\nTechLevel=1\n{marker}"),
            );
        let mut f = fixture_with(&format!(
            "[Countries]\n0=AIHouse\n[AIHouse]\nSide=Nod\n{types}"
        ));
        assert_eq!(f.rules.ares_form(), ares);
        f.sim.intern_rule_type_ids(&f.rules);
        f.sim.resolve_type_handles(&f.rules);
        let plain = f.rules.building_type_index("PLAIN").unwrap();
        let house = f.sim.houses.get_mut(&f.owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Vera, &f.rules, 0, 0);
        house.set_base_center((12, 12));
        house.ai_production_mut().set_for_test(0, plain, true);
        let yard = f.yard;
        ai_limit_visit(&mut f, yard);
        let product = f
            .sim
            .production
            .factories()
            .view(f.owner, ProductionCategory::Building)
            .expect("online yard started the building")
            .object
            .unwrap()
            .entity_id
            .unwrap();
        super::super::factory_world::step_factories_with_houses(
            &mut f.sim.production,
            &mut f.sim.houses,
            f.sim.session.binary_frame(),
            &[super::super::InstantBuildRequest {
                owner: f.owner,
                kinds: super::super::factory::ALL_FACTORY_KINDS,
            }],
        );
        assert!(
            f.sim
                .go_building_offline(yard, &f.rules, &mut FrameEffects::default())
        );
        ai_limit_visit(&mut f, yard);
        assert_eq!(f.sim.substrate.entities.in_limbo(product), ares);
        if ares {
            assert!(
                f.sim
                    .go_building_online(yard, &f.rules, &mut FrameEffects::default())
            );
            ai_limit_visit(&mut f, yard);
            assert!(!f.sim.substrate.entities.in_limbo(product));
        }
    }
}

#[test]
fn brutal_vera_retries_a_shipyard_and_uses_a_legal_shore() {
    let mut f = fixture_with(
        "[General]\nShipyard=PORT\n[AI]\nBuildConst=YARD\n[Countries]\n0=AIHouse\n[AIHouse]\nSide=Nod\n\
         [BuildingTypes]\n0=YARD\n1=PLAIN\n2=PORT\n[YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\nOwner=AIHouse\n\
         [PLAIN]\nStrength=1000\n[PORT]\nStrength=1000\nOwner=AIHouse\nTechLevel=1\nCost=100\nNaval=yes\nWaterBound=yes\n\
         [Clear]\nFloat=0%\nBuildable=yes\n[Water]\nFloat=100%\nBuildable=no\n",
    );
    f.sim.intern_rule_type_ids(&f.rules);
    f.sim.resolve_type_handles(&f.rules);
    let port = f.rules.building_type_index("PORT").unwrap();
    let house = f.sim.houses.get_mut(&f.owner).unwrap();
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Vera, &f.rules, 0, 0);
    house.set_base_center((12, 12));
    house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
        type_or_control: port,
        packed_cell: 0,
        filled: false,
        retry_count: 0,
    }]);
    let yard = f.yard;
    for shore in [false, true] {
        if shore {
            crate::sim::arena_fixture::flood(
                &mut f.sim,
                &f.rules,
                32,
                (15..30).flat_map(|x| (8..27).map(move |y| (x, y))),
            );
            // The plan's reserved water is too far from the yard. There is
            // also water inside the player's actual construction radius.
            f.sim
                .houses
                .get_mut(&f.owner)
                .unwrap()
                .base_plan_mut()
                .assign_site(0, pack_base_plan_cell(22, 22));
            f.sim.substrate.base_reservations.reserve(
                f.sim.map.resolved_terrain.as_ref(),
                22,
                22,
                0,
            );
        }
        let house = f.sim.houses.get_mut(&f.owner).unwrap();
        let allowed = house.ai_production().naval_allowed();
        assert!(allowed);
        house.ai_production_mut().set_for_test(0, port, allowed);
        ai_limit_visit(&mut f, yard);
        let category = ProductionCategory::Building;
        let queued = f
            .sim
            .production
            .factories()
            .view(f.owner, category)
            .unwrap()
            .object
            .unwrap()
            .entity_id
            .unwrap();
        super::super::factory_world::step_factories_with_houses(
            &mut f.sim.production,
            &mut f.sim.houses,
            f.sim.session.binary_frame(),
            &[super::super::InstantBuildRequest {
                owner: f.owner,
                kinds: super::super::factory::ALL_FACTORY_KINDS,
            }],
        );
        let before = f.sim.clone();
        ai_limit_visit(&mut f, yard);
        assert!(f.sim.houses[&f.owner].ai_production().naval_allowed());
        if shore {
            let (entity, status) = f.sim.substrate.entities.get_with_status(queued).unwrap();
            assert!(!status.in_limbo());
            let cell = (entity.position.rx() as i16, entity.position.ry() as i16);
            assert!(cell.0 >= 15 && cell != (22, 22), "shipyard cell {cell:?}");
            assert!(before.player_build_area_admits(
                &f.rules,
                f.owner,
                f.rules.object("PORT").unwrap(),
                cell
            ));
        } else {
            assert!(
                f.sim
                    .production
                    .factories()
                    .view(f.owner, category)
                    .is_none_or(|f| f.object.is_none())
            );
        }
    }
}

#[test]
fn commander_and_module_keep_their_own_building_delivery_across_a_claim() {
    use super::super::{ProductionPlacement, place_production_with_overlays};
    use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
    use crate::sim::world::SnapshotProcessState;

    fn claim(f: &mut Fixture, bits: u8) {
        assert_eq!(
            f.sim.claim_for_test("AIHouse", bits, &f.rules),
            vera20k_wasm_ext_abi::Status::Ok
        );
    }

    crate::test_fixture::on_game_stack(|| {
        let types = RULES
            .replace("[YARD]\n", "[YARD]\nOwner=AIHouse\n")
            .replace("[PLAIN]\n", "[PLAIN]\nOwner=AIHouse\nTechLevel=1\n");
        let mut f = fixture_with(&format!(
            "[Countries]\n0=AIHouse\n[AIHouse]\nSide=Nod\n{types}"
        ));
        f.sim.intern_rule_type_ids(&f.rules);
        f.sim.resolve_type_handles(&f.rules);
        f.sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
        let plain = f.rules.building_type_index("PLAIN").unwrap();
        let house = f.sim.houses.get_mut(&f.owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Vera, &f.rules, 0, 0);
        house.set_base_center((12, 12));
        house.ai_production_mut().set_for_test(0, plain, true);
        let yard = f.yard;
        let current = |f: &Fixture| {
            f.sim
                .production
                .factories()
                .view(f.owner, ProductionCategory::Building)
                .and_then(|factory| factory.object)
                .and_then(|object| object.entity_id)
        };
        let finish = |f: &mut Fixture| {
            super::super::factory_world::step_factories_with_houses(
                &mut f.sim.production,
                &mut f.sim.houses,
                f.sim.session.binary_frame(),
                &[super::super::InstantBuildRequest {
                    owner: f.owner,
                    kinds: super::super::factory::ALL_FACTORY_KINDS,
                }],
            );
        };
        ai_limit_visit(&mut f, yard);
        let ordered = current(&f).expect("commander ordered PLAIN");
        let terrain = f.sim.map.resolved_terrain.as_ref().unwrap().clone();
        let saved = GameSnapshot::save(&f.sim, 0, f.rules.simulation_config_hash(), "handoff", 0);
        f.sim = GameSnapshot::load(&saved)
            .unwrap()
            .restore_player_world(
                SnapshotProcessState::Live(&f.sim),
                &f.rules,
                terrain,
                Default::default(),
                PlayerSaveCells::FixtureBaseline,
            )
            .unwrap()
            .0;
        claim(&mut f, vera20k_wasm_ext_abi::DOMAIN_PRODUCTION as u8);
        finish(&mut f);
        ai_limit_visit(&mut f, yard);
        let (placed, placed_status) = f.sim.substrate.entities.get_with_status(ordered).unwrap();
        assert!(
            !placed_status.in_limbo(),
            "the commander finishes its earlier order"
        );
        let cell = (placed.position.rx(), placed.position.ry());
        assert!(current(&f).is_none());
        f.sim.techno_limbo_with_rules(ordered, &f.rules);

        super::super::enqueue_by_type(
            &mut f.sim,
            &f.rules,
            f.owner,
            "PLAIN",
            &mut FrameEffects::default(),
            false,
        )
        .unwrap();
        let scripted = current(&f).expect("module ordered PLAIN");
        claim(&mut f, 0);
        finish(&mut f);
        ai_limit_visit(&mut f, yard);
        assert_eq!(current(&f), Some(scripted));
        assert!(f.sim.substrate.entities.in_limbo(scripted));
        place_production_with_overlays(
            &mut f.sim,
            &f.rules,
            f.owner,
            ProductionPlacement::Building {
                type_id: "PLAIN".into(),
                cell,
            },
            None,
            &mut FrameEffects::default(),
        )
        .expect("the explicit placement order delivers the module's building");
        assert!(!f.sim.substrate.entities.in_limbo(scripted));
    });
}

#[test]
fn legacy_brutal_save_keeps_its_ore_bonus_and_finishes_its_factory_order() {
    use crate::sim::snapshot::GameSnapshot;
    crate::test_fixture::on_game_stack(|| {
        let legacy = crate::rules::rule_policy::RulePolicy::stock_multiplayer()
            .with_vera_commander_player_rules(false);
        assert!(!legacy.vera_commander_player_rules());

        let (mut f, _, _) = brutal_factory_fixture();
        f.sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
        f.sim.install_session_admission(
            f.sim.session.game_mode(),
            f.sim.session.multiplayer_mode_class(),
            legacy,
        );
        let refinery = f
            .sim
            .spawn_object("REF", "AIHouse", 20, 12, 0, &f.rules)
            .unwrap();
        let factory = f
            .sim
            .spawn_object("WEAP", "AIHouse", 17, 19, 0, &f.rules)
            .unwrap();
        ai_limit_visit(&mut f, factory);
        let order = f
            .sim
            .production
            .factories()
            .building_factory(factory)
            .unwrap();
        let product = order.object().unwrap().entity_id.unwrap();
        let saved_frame = u32::from(order.step_rate_frames()) * 20;
        for frame in 1..=saved_frame {
            super::super::factory_world::step_factories_with_houses(
                &mut f.sim.production,
                &mut f.sim.houses,
                frame,
                &[],
            );
        }
        let progress = f
            .sim
            .production
            .factories()
            .building_factory(factory)
            .unwrap()
            .progress();
        assert!(progress > 0 && progress < PRODUCTION_STEPS);
        let terrain = f.sim.map.resolved_terrain.as_ref().unwrap().clone();
        let saved = GameSnapshot::save(
            &f.sim,
            0,
            f.rules.simulation_config_hash(),
            "legacy-commander",
            0,
        );
        f.sim = GameSnapshot::load(&saved)
            .unwrap()
            .restore_player_world(
                crate::sim::world::SnapshotProcessState::Live(&f.sim),
                &f.rules,
                terrain,
                Default::default(),
                crate::sim::snapshot::PlayerSaveCells::FixtureBaseline,
            )
            .unwrap()
            .0;
        assert!(f.sim.houses[&f.owner].plays_commander());
        assert_eq!(f.sim.session.rule_policy(), legacy);
        assert_eq!(
            f.sim
                .production
                .factories()
                .building_factory(factory)
                .unwrap()
                .progress(),
            progress
        );
        let money = f.sim.houses[&f.owner].economy().available_money();
        crate::sim::miner::pay_refinery_owner(
            &f.sim.substrate.entities,
            &f.sim.interner,
            &f.sim.session,
            &f.sim.debug_tools,
            &mut f.sim.houses,
            &f.rules,
            refinery,
            crate::rules::tiberium_type::TiberiumTypeId(0),
            8,
            None,
        );
        assert_eq!(
            f.sim.houses[&f.owner].economy().available_money() - money,
            320
        );
        for frame in saved_frame + 1..=saved_frame + 2000 {
            super::super::factory_world::step_factories_with_houses(
                &mut f.sim.production,
                &mut f.sim.houses,
                frame,
                &[],
            );
        }
        let finished = f
            .sim
            .production
            .factories()
            .building_factory(factory)
            .unwrap();
        assert_eq!(finished.progress(), PRODUCTION_STEPS);
        assert_eq!(finished.object().unwrap().entity_id, Some(product));
        ai_limit_visit(&mut f, factory);
        assert!(
            !f.sim
                .substrate
                .entities
                .status(product)
                .expect("the restored factory delivered the same tank")
                .in_limbo()
        );
        assert!(!ai_limit_holds(&f, factory));
    });
}

/// The rules of an Ares game (`ImmuneToAbduction=` is an Ares key) with
/// `AllowParallelAIQueues=no` and two computer war factories.
fn ares_serial_fixture() -> (Fixture, u64, u64) {
    let fixture = ai_limit_fixture(
        "\n[GlobalControls]\nAllowParallelAIQueues=no",
        "ImmuneToAbduction=yes",
    );
    assert!(fixture.0.rules.ares());
    fixture
}

fn reset_vehicle_choice(f: &mut Fixture) {
    f.sim
        .houses
        .get_mut(&f.owner)
        .unwrap()
        .ai_unit_choices_mut()
        .set(UnitChoiceKind::Unit, 0);
}

/// Ares `BuildingClass_Update_Factory` (hook `0x4502F4`, Ares.dll
/// `10024E00`) under `AllowParallelAIQueues=no`: the first war factory claims
/// the vehicle slot and the second waits, with no forbid key. The product's
/// exit (`0x444119`, `10024DC0`) frees the slot whoever holds it.
#[test]
fn ares_serial_ai_queues_hold_a_second_war_factory_until_the_exit() {
    let (mut f, weap_1, weap_2) = ares_serial_fixture();
    ai_limit_visit(&mut f, weap_1);
    ai_limit_visit(&mut f, weap_2);
    assert!(ai_limit_holds(&f, weap_1));
    assert!(!ai_limit_holds(&f, weap_2), "one war factory at a time");
    let product = f
        .sim
        .production
        .factories()
        .building_factory(weap_1)
        .and_then(|factory| factory.object())
        .and_then(|object| object.entity_id)
        .unwrap();
    super::super::production_queue::exit_produced_object(
        &mut f.sim,
        &f.rules,
        weap_1,
        product,
        (8, 9),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    reset_vehicle_choice(&mut f);
    ai_limit_visit(&mut f, weap_2);
    assert!(ai_limit_holds(&f, weap_2), "the exit freed the slot");
}

/// PointerExpired4CA580 clears only the held pointer; it does not run the
/// C2EFB4 Abandon release. The remaining reservation must save and hash.
#[test]
fn parallel_reservation_survives_product_expiry_and_state_roundtrip() {
    let (mut f, first, second) = ai_limit_fixture("DisableParallelAIQueues=yes", "");
    ai_limit_visit(&mut f, first);
    let product = f
        .sim
        .production
        .factories()
        .building_factory(first)
        .unwrap()
        .object()
        .unwrap()
        .entity_id
        .unwrap();
    assert!(f.sim.discard_constructed_limbo(
        product,
        &f.rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(!ai_limit_holds(&f, first));
    ai_limit_visit(&mut f, second);
    assert!(
        !ai_limit_holds(&f, second),
        "pointer expiry does not release the reservation"
    );
    f.sim.validate_restored_factory_state(&f.rules).unwrap();
    let saved = serde_json::to_string(f.sim.houses[&f.owner].ai_production()).unwrap();
    let state_hash = f.sim.state_hash();
    {
        let state = f.sim.houses.get_mut(&f.owner).unwrap().ai_production_mut();
        state.release_parallel(ObjectCategory::Vehicle, false);
        assert!(state.reserve_parallel(ObjectCategory::Infantry, false));
    }
    assert_ne!(
        f.sim.state_hash(),
        state_hash,
        "different reserved classes hash differently"
    );
    *f.sim.houses.get_mut(&f.owner).unwrap().ai_production_mut() = Default::default();
    assert_ne!(
        f.sim.state_hash(),
        state_hash,
        "reservation participates in the state hash"
    );
    *f.sim.houses.get_mut(&f.owner).unwrap().ai_production_mut() =
        serde_json::from_str(&saved).unwrap();
    assert_eq!(f.sim.state_hash(), state_hash);
    ai_limit_visit(&mut f, second);
    assert!(
        !ai_limit_holds(&f, second),
        "restored reservation still blocks"
    );
}

/// A rules set whose WEAP is a real war factory, for the exit-owner hold.
const UNFINISHED_FACTORY_RULES: &str = "[General]\nPlacementDelay=.05\nAIAlternateProductionCreditCutoff=10\n\
    [AI]\nBuildConst=YARD\n\
    [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=TANK\n\
    [BuildingTypes]\n0=YARD\n1=PLAIN\n2=WEAP\n\
    [YARD]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\n\
    [PLAIN]\nStrength=1000\nCost=100\n\
    [WEAP]\nStrength=1000\nFactory=UnitType\nWeaponsFactory=yes\nCost=200\n\
    [TANK]\nStrength=300\nSpeed=5\nCost=100\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [Clear]\nBuildable=yes\n";

/// NPatch bug-fix item 49 (#2954): the exit owner holds a war factory that is
/// still constructing (`Building+534` is 0) with the placement-wait outcome,
/// so the finished vehicle stays in limbo until the factory completes.
fn npatch_exit_holds_a_constructing_war_factory_with(npatch: bool, fix: bool) {
    let mut f = fixture_with(UNFINISHED_FACTORY_RULES);
    f.rules.set_npatch_fixes_for_test(npatch);
    f.rules.general.fix_original_bugs = fix;
    let weap = f
        .sim
        .spawn_object("WEAP", "AIHouse", 8, 8, 0, &f.rules)
        .unwrap();
    f.sim
        .substrate
        .entities
        .get_mut(weap)
        .unwrap()
        .building_body_mut_for_test()
        .unwrap()
        .set_state_for_test(0);
    let tank = f
        .sim
        .spawn_object("TANK", "AIHouse", 15, 12, 0, &f.rules)
        .unwrap();
    f.sim
        .substrate
        .entities
        .status_mut_for_test(tank)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    let exit = crate::sim::production::production_queue::exit_produced_object(
        &mut f.sim,
        &f.rules,
        weap,
        tank,
        (0, 0),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        exit,
        crate::sim::ai_base_building::BuildingExit::TryLater,
        "an unfinished war factory holds its finished vehicle"
    );
    assert!(
        f.sim.substrate.entities.in_limbo(tank),
        "the vehicle stays held for a later exit"
    );
}

#[test]
fn npatch_exit_holds_a_constructing_war_factory() {
    npatch_exit_holds_a_constructing_war_factory_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_exit_holds_a_constructing_war_factory() {
    npatch_exit_holds_a_constructing_war_factory_with(false, true);
}

fn war_factory_rules() -> String {
    AI_LIMIT_RULES_TAIL
        .replace("{TAIL}", "")
        .replace("[WEAP]", "[WEAP]\nWeaponsFactory=yes\nExitCoord=512,0,0")
}

fn set_mission(f: &mut Fixture, id: u64, mission: crate::sim::mission::MissionType, state: u32) {
    f.sim
        .substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
        .set_current_for_test(crate::sim::mission::MissionId::from_known(mission), state);
}

/// A finished vehicle at a War Factory that is still going up: Phobos hands
/// it to an idle one of its type, or holds it until there is one. gamemd puts
/// it into the unfinished factory.
#[test]
fn a_war_factory_going_up_hands_its_vehicle_on_with_phobos_on() {
    use crate::sim::ai_base_building::BuildingExit;
    use crate::sim::mission::MissionType::{Construction, Guard, Unload};
    for (phobos, first, second, result, receiver) in [
        (true, Construction, Guard, BuildingExit::Placed, Some(1)),
        (
            true,
            Construction,
            Construction,
            BuildingExit::TryLater,
            None,
        ),
        (true, Construction, Unload, BuildingExit::TryLater, None),
        (true, Guard, Guard, BuildingExit::Placed, Some(0)),
        (false, Construction, Guard, BuildingExit::Placed, Some(0)),
        (false, Unload, Guard, BuildingExit::Placed, Some(1)),
    ] {
        let context = format!("Phobos {phobos}, {first:?}, {second:?}");
        let (mut f, a, b) = two_war_factories(fixture_with(&war_factory_rules()));
        f.rules.set_phobos_for_test(phobos);
        set_mission(&mut f, a, first, 0);
        set_mission(&mut f, b, second, 0);
        let tank = f
            .sim
            .construct_object_limbo_at_height(
                "TANK",
                "AIHouse",
                0,
                0,
                0,
                0,
                &f.rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let exit = super::super::production_queue::exit_produced_object(
            &mut f.sim,
            &f.rules,
            a,
            tank,
            (0, 0),
            None,
            &mut FrameEffects::default(),
        );
        assert_eq!(exit, result, "{context}");
        assert_eq!(
            f.sim.substrate.entities.in_limbo(tank),
            receiver.is_none(),
            "{context}"
        );
        for (index, factory) in [a, b].into_iter().enumerate() {
            assert_eq!(
                f.sim
                    .substrate
                    .entities
                    .get(factory)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .contains(tank),
                receiver == Some(index),
                "{context}, factory {index}"
            );
        }
    }
}

/// A War Factory at (8, 12) with idle own tanks on its exit cell and the cell
/// east of it, on a frame Phobos visits.
fn stuck_fixture() -> (Fixture, u64, u64, u64) {
    let (mut f, _, factory) = two_war_factories(fixture_with(&war_factory_rules()));
    f.rules.set_phobos_for_test(true);
    let tanks = [10, 11].map(|x| {
        f.sim
            .spawn_object("TANK", "AIHouse", x, 12, 0, &f.rules)
            .unwrap()
    });
    for id in [tanks[0], tanks[1], factory] {
        f.sim
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .radio_contacts
            .set_capacity(3);
    }
    set_mission(&mut f, factory, crate::sim::mission::MissionType::Guard, 0);
    f.sim.session.set_binary_frame_for_test(15);
    (f, factory, tanks[0], tanks[1])
}

/// The factory's first contact, and whether it queues Unload.
fn release_result(f: &Fixture, factory: u64) -> (Option<u64>, bool) {
    let entities = &f.sim.substrate.entities;
    (
        entities.get(factory).unwrap().seldom.radio_contacts.slot(0),
        entities.mission(factory).unwrap().queued().known()
            == Some(crate::sim::mission::MissionType::Unload),
    )
}

#[test]
fn a_stuck_vehicle_is_linked_for_another_unload_only_when_phobos_visits() {
    use crate::sim::mission::MissionType::{Construction, Guard, Unload};
    // Which tank is linked: 1 on the exit cell, 2 east of it, 0 neither.
    for (phobos, frame, mission, state, height, linked) in [
        (true, 15, Guard, 0, 0, 1),
        (true, 30, Guard, 0, 104, 1),
        (true, 15, Guard, 0, 105, 2),
        (true, 15, Guard, 0, -1, 2),
        (true, 15, Unload, 1, 0, 1),
        (true, 15, Unload, 0, 0, 0),
        (true, 15, Unload, 2, 0, 0),
        (true, 15, Construction, 0, 0, 0),
        (true, 14, Guard, 0, 0, 0),
        (false, 15, Guard, 0, 0, 0),
    ] {
        let (mut f, factory, exit, east) = stuck_fixture();
        f.rules.set_phobos_for_test(phobos);
        f.sim.session.set_binary_frame_for_test(frame);
        set_mission(&mut f, factory, mission, state);
        f.sim
            .substrate
            .entities
            .get_mut(exit)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(height));
        ai_limit_visit(&mut f, factory);
        let expected = [None, Some(exit), Some(east)][linked];
        assert_eq!(
            release_result(&f, factory),
            (expected, linked != 0),
            "Phobos {phobos}, frame {frame}, {mission:?} {state}, height {height}"
        );
    }
}

#[test]
fn a_stuck_vehicle_scan_leaves_out_other_factories_and_vehicles() {
    use crate::sim::mission::{MissionId, MissionType};
    for case in [
        "queued unload",
        "limbo",
        "naval",
        "no war factory",
        "other owner",
        "tethered",
    ] {
        let (mut f, factory, exit, east) = stuck_fixture();
        let enemy = f.sim.interner.intern("Enemy");
        let entities = &mut f.sim.substrate.entities;
        let mut linked = None;
        match case {
            "queued unload" => entities
                .mission_mut_for_test(factory)
                .unwrap()
                .write_queue_and_clear_b8(MissionId::from_known(MissionType::Unload)),
            "limbo" => entities
                .status_mut_for_test(factory)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(true),
            "naval" => f.rules.object_mut_for_test("WEAP").unwrap().naval = true,
            "no war factory" => {
                f.rules.object_mut_for_test("WEAP").unwrap().weapons_factory = false;
            }
            "other owner" => {
                entities.get_mut(exit).unwrap().set_owner_for_test(enemy);
                linked = Some(east);
            }
            _ => {
                entities.get_mut(exit).unwrap().attach_tether(factory);
                linked = Some(east);
            }
        }
        ai_limit_visit(&mut f, factory);
        assert_eq!(release_result(&f, factory).0, linked, "{case}");
    }
}

/// The factory's first contact goes first: standing still and untethered it
/// is let go to Guard. Any other contact stays, and the scan runs.
#[test]
fn a_stopped_contact_is_let_go_before_the_exit_cells_are_read() {
    use crate::sim::mission::MissionType;
    for case in ["stopped", "moving", "tethered"] {
        let (mut f, factory, exit, east) = stuck_fixture();
        set_mission(&mut f, east, MissionType::Move, 0);
        let entities = &mut f.sim.substrate.entities;
        for (from, to) in [(factory, east), (east, factory)] {
            entities
                .get_mut(from)
                .unwrap()
                .seldom
                .radio_contacts
                .set_slot(0, to);
        }
        let unit = entities.get_mut(east).unwrap();
        match case {
            "moving" => unit
                .foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ONE),
            "tethered" => unit.attach_tether(factory),
            _ => {}
        }
        ai_limit_visit(&mut f, factory);
        let entities = &f.sim.substrate.entities;
        let contacts = &entities.get(factory).unwrap().seldom.radio_contacts;
        let stopped = case == "stopped";
        assert_eq!(contacts.contains(east), !stopped, "{case}");
        assert_eq!(contacts.contains(exit), !stopped, "{case}");
        assert_eq!(
            entities.mission(east).unwrap().queued().known() == Some(MissionType::Guard),
            stopped,
            "{case}"
        );
    }
}
