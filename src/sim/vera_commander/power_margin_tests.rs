use super::super::{CommanderState, Dice, model, think};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::{AiProfile, BrainTuning};
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

fn rules() -> RuleSet {
    rules_with_country_plants("")
}

fn rules_with_country_plants(override_list: &str) -> RuleSet {
    RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nNodAdvancedPower=NANRCT\n[AI]\nBuildPower=NAPOWR\nBuildRefinery=NAREFN\nBuildWeapons=NAWEAP\nBuildTech=NATECH\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n{override_list}\n\
         [BuildingTypes]\n0=NACNST\n1=NAREFN\n2=NAWEAP\n3=NAPOWR\n4=NATECH\n5=NANRCT\n\
         [NACNST]\nStrength=1000\nCost=2500\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [NAREFN]\nStrength=900\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\nPower=-50\n\
         [NAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\nPower=-25\n\
         [NAPOWR]\nStrength=750\nCost=600\nOwner=Americans,Russians\nPrerequisite=NACNST\nAIBuildThis=yes\nTechLevel=1\nPower=200\n\
         [NATECH]\nStrength=500\nCost=2000\nOwner=Americans,Russians\nPrerequisite=NACNST\nAIBuildThis=yes\nTechLevel=1\nPower=-100\n\
         [NANRCT]\nStrength=1000\nCost=1000\nOwner=Americans,Russians\nPrerequisite=NACNST,NATECH\nAIBuildThis=yes\nTechLevel=1\nPower=2000\n",
    )))
    .unwrap()
}

/// A Brutal VERA house with a yard, `refineries` refineries, a war factory
/// when `factory`, and the given extra buildings, on `output`/`drain` power.
fn base(
    rules: &RuleSet,
    refineries: u16,
    factory: bool,
    extra: &[&str],
    output: i32,
    drain: i32,
) -> (Simulation, InternedId) {
    let mut sim = rival_arena(rules, 23);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_side_index_for_test(2);
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
        house.economy_mut().add_credits(20_000);
    }
    sim.spawn_object("NACNST", "Russians", 6, 6, 0, rules)
        .unwrap();
    for i in 0..refineries {
        sim.spawn_object("NAREFN", "Russians", 10 + 4 * i, 6, 0, rules)
            .unwrap();
    }
    if factory {
        sim.spawn_object("NAWEAP", "Russians", 6, 11, 0, rules)
            .unwrap();
    }
    for (i, name) in extra.iter().enumerate() {
        sim.spawn_object(*name, "Russians", 12 + 4 * i as u16, 12, 0, rules)
            .unwrap();
    }
    let mut power = crate::sim::power_system::PowerState::default();
    power.set_total_output_for_test(output);
    power.set_total_drain_for_test(drain);
    power.set_is_low_power_for_test(output < drain);
    sim.power_states_mut_for_test().insert(owner, power);
    (sim, owner)
}

fn wanted(sim: &Simulation, rules: &RuleSet, owner: InternedId, power_margin: bool) -> Option<i32> {
    let profiles = model::Profiles::new(sim.interner(), rules);
    let tuning = BrainTuning {
        smart_macro: true,
        power_margin,
        ..BrainTuning::default()
    };
    let mut state = CommanderState::default();
    think(
        sim,
        rules,
        &profiles,
        &tuning,
        owner,
        &mut state,
        Dice::new(1),
        true,
    );
    state.wanted_building
}

fn plant(rules: &RuleSet) -> Option<i32> {
    Some(rules.object("NAPOWR").unwrap().base_plan_type_index)
}

#[test]
fn low_power_puts_a_plant_first() {
    let rules = rules();
    // Before its war factory, which the base would otherwise want first.
    let (sim, owner) = base(&rules, 1, false, &["NAPOWR"], 200, 260);
    assert_eq!(
        wanted(&sim, &rules, owner, true),
        plant(&rules),
        "low power: a plant first"
    );
    assert_ne!(
        wanted(&sim, &rules, owner, false),
        plant(&rules),
        "key off: the war factory first"
    );
}

#[test]
fn no_reserve_before_the_war_factory_and_second_refinery() {
    let rules = rules();
    let (sim, owner) = base(&rules, 1, true, &["NAPOWR"], 200, 190);
    assert_ne!(
        wanted(&sim, &rules, owner, true),
        plant(&rules),
        "one refinery: no reserve yet"
    );
    let (sim, owner) = base(&rules, 2, false, &["NAPOWR"], 200, 190);
    assert_ne!(
        wanted(&sim, &rules, owner, true),
        plant(&rules),
        "no war factory: no reserve yet"
    );
}

#[test]
fn a_short_margin_wants_one_plant_of_reserve() {
    let rules = rules();
    // 75 spare of a 200 plant: short.
    let (sim, owner) = base(&rules, 2, true, &["NAPOWR", "NAPOWR"], 400, 325);
    assert_eq!(wanted(&sim, &rules, owner, true), plant(&rules));
    assert_ne!(
        wanted(&sim, &rules, owner, false),
        plant(&rules),
        "key off: no reserve"
    );
    // 200 spare covers one plant.
    let (sim, owner) = base(&rules, 2, true, &["NAPOWR", "NAPOWR"], 400, 200);
    assert_ne!(wanted(&sim, &rules, owner, true), plant(&rules));
}

#[test]
fn a_battle_lab_wants_two_plants_of_reserve() {
    let rules = rules();
    // 200 spare of a 1600 drain: one plant's worth, short of two.
    let (sim, owner) = base(
        &rules,
        2,
        true,
        &["NAPOWR", "NAPOWR", "NAPOWR", "NATECH"],
        1800,
        1600,
    );
    let reactor = rules.building_type_index("NANRCT");
    assert_eq!(wanted(&sim, &rules, owner, true), reactor);
    assert_ne!(wanted(&sim, &rules, owner, false), reactor);
    // 400 spare covers two.
    let (sim, owner) = base(
        &rules,
        2,
        true,
        &["NAPOWR", "NAPOWR", "NAPOWR", "NATECH"],
        2000,
        1600,
    );
    assert_ne!(wanted(&sim, &rules, owner, true), reactor);
}

#[test]
fn the_reserve_grows_with_the_drain() {
    let rules = rules();
    // 100 spare of a 300 drain: short of a 200 plant, but covers a quarter
    // of the drain, so a small base builds no plant ahead of the rest.
    let (sim, owner) = base(&rules, 2, true, &["NAPOWR", "NAPOWR"], 400, 300);
    assert_ne!(
        wanted(&sim, &rules, owner, true),
        plant(&rules),
        "small drain: a quarter of it is enough"
    );
    // 150 spare of an 850 drain: a quarter of it is over the plant's 200,
    // so the reserve is the whole plant.
    let (sim, owner) = base(&rules, 2, true, &["NAPOWR"; 5], 1000, 850);
    assert_eq!(
        wanted(&sim, &rules, owner, true),
        plant(&rules),
        "big drain: one plant of reserve"
    );
}

#[test]
fn the_plant_reserve_is_capped_at_a_quarter_of_the_drain() {
    let rules = rules();
    let (sim, owner) = base(&rules, 2, true, &["NAPOWR", "NAPOWR"], 400, 330);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = super::super::view::View::read(&sim, &rules, &profiles, owner, false, false);
    let tuning = BrainTuning {
        power_margin: true,
        ..BrainTuning::default()
    };
    assert_eq!(
        view.and_then(|view| super::need(&sim, &rules, &view, &tuning, 1, 2, false)),
        Some(super::Need {
            low: false,
            output: 400,
            drain: 330,
            reserve: 82,
        }),
        "a 200 plant capped at 330 / 4"
    );
}

#[test]
fn a_reactor_is_not_the_plant_to_cover() {
    let rules = rules();
    // A Nuclear Reactor (not on BuildPower=) and one plant: the reserve is
    // that plant's 200, not the reactor's 2000.
    let (sim, owner) = base(&rules, 2, true, &["NAPOWR", "NANRCT"], 2200, 1950);
    assert_ne!(wanted(&sim, &rules, owner, true), plant(&rules));
    // Running on a Nuclear Reactor alone still keeps one regular plant's
    // output (200) in reserve when spare power falls below it.
    let (sim, owner) = base(&rules, 2, true, &["NANRCT"], 2000, 1900);
    assert_eq!(wanted(&sim, &rules, owner, true), plant(&rules));
}

#[test]
fn a_plant_on_the_way_is_enough() {
    let rules = rules();
    let (mut sim, owner) = base(&rules, 2, true, &["NAPOWR", "NAPOWR"], 400, 325);
    let napowr = sim.interner().get("NAPOWR").unwrap();
    sim.production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(
            owner,
            crate::sim::production::ProductionCategory::Building,
            napowr,
            1,
            600,
        );
    let (output, drain) = sim.power_states().get(&owner).unwrap().effective_totals();
    assert_eq!((output, drain), (400, 325));
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = super::super::view::View::read(&sim, &rules, &profiles, owner, false, false);
    let tuning = BrainTuning {
        power_margin: true,
        ..BrainTuning::default()
    };
    assert_eq!(
        view.map(|view| super::need(&sim, &rules, &view, &tuning, 1, 2, false)),
        Some(None),
        "a plant in its factory: no second"
    );
}

#[test]
fn no_plant_while_a_blackout_or_a_drained_plant_cuts_its_output() {
    let rules = rules();
    // Low power, before its war factory: otherwise a plant first.
    let (mut sim, owner) = base(&rules, 1, false, &["NAPOWR"], 200, 260);
    crate::sim::commander_bridge::fixtures::start_blackout(&mut sim, owner, 900);
    assert_ne!(
        wanted(&sim, &rules, owner, true),
        plant(&rules),
        "blackout: no plant"
    );
    let (mut sim, owner) = base(&rules, 1, false, &["NAPOWR"], 200, 260);
    let power = sim.power_states_mut_for_test().get_mut(&owner).unwrap();
    power.set_has_drained_power_source_for_test(true);
    assert_ne!(
        wanted(&sim, &rules, owner, true),
        plant(&rules),
        "drained plant: no plant"
    );
}

#[test]
fn its_plants_that_found_no_site_are_forgiven_with_the_key() {
    let rules = rules();
    for (power_margin, retries) in [(true, 0), (false, super::super::FAILED_SITES)] {
        let (mut sim, owner) = base(&rules, 2, true, &[], 400, 200);
        let node = crate::sim::base_plan::BasePlanNode {
            type_or_control: plant(&rules).unwrap(),
            packed_cell: 0,
            filled: false,
            retry_count: super::super::FAILED_SITES,
        };
        crate::sim::commander_bridge::fixtures::insert_base_plan_node(
            sim.houses_mut_for_test().get_mut(&owner).unwrap(),
            0,
            node,
        );
        super::super::forgive_failed_sites(
            &mut sim,
            &rules,
            owner,
            true,
            false,
            false,
            power_margin,
        );
        let house = sim.houses().get(&owner).unwrap();
        assert_eq!(
            house.base_plan().nodes()[0].retry_count,
            retries,
            "key {power_margin}"
        );
    }
}

#[test]
fn large_power_totals_keep_the_plant_cap_and_defense_floor() {
    let rules = rules();
    let (sim, owner) = base(&rules, 2, true, &["NAPOWR"], 200, 100_000_000);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view =
        super::super::view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let tuning = BrainTuning {
        power_margin: true,
        ..BrainTuning::default()
    };
    let need = super::need(&sim, &rules, &view, &tuning, 1, 2, false).unwrap();
    assert_eq!(need.reserve, 200);

    use super::reserve_power;
    // Exactly 30% still wants one plant. Just above it wants two.
    assert_eq!(
        reserve_power(100_000_000, 30_000_000, 10_000_000, false),
        10_000_000
    );
    assert_eq!(
        reserve_power(100_000_000, 30_000_001, 10_000_000, false),
        20_000_000
    );
    assert_eq!(reserve_power(100_000_000, 0, i32::MAX, true), 25_000_000);
    assert_eq!(
        reserve_power(100_000_000, 80_000_000, 200, false),
        20_000_000
    );
    assert_eq!(
        reserve_power(i32::MAX, 10_000_000_000, 200, false),
        i32::MAX
    );
}

#[test]
fn a_failed_reactor_site_uses_the_regular_plant_until_a_retry() {
    for listed_first in [false, true] {
        let mut rules = rules();
        if listed_first {
            rules.build_power_types.insert(0, "NANRCT".to_owned());
        }
        let (limited, owner) = base(&rules, 2, true, &["NAPOWR"], 200, 600);
        assert_eq!(wanted(&limited, &rules, owner, true), plant(&rules));
        let (mut sim, owner) = base(&rules, 2, true, &["NAPOWR", "NATECH"], 200, 600);
        let reactor = rules.building_type_index("NANRCT").unwrap();
        crate::sim::commander_bridge::fixtures::insert_base_plan_node(
            sim.houses_mut_for_test().get_mut(&owner).unwrap(),
            0,
            crate::sim::base_plan::BasePlanNode {
                type_or_control: reactor,
                packed_cell: 0,
                filled: false,
                retry_count: super::super::FAILED_SITES,
            },
        );
        assert_eq!(wanted(&sim, &rules, owner, true), plant(&rules));
        super::super::forgive_failed_sites(&mut sim, &rules, owner, true, false, false, true);
        assert_eq!(wanted(&sim, &rules, owner, true), Some(reactor));
    }
}

#[test]
fn a_reactor_must_be_plannable_on_the_current_side_and_country_list() {
    let mut plain = rules();
    plain
        .object_mut_for_test("NANRCT")
        .unwrap()
        .ai_base_planning_side = 1;
    let (sim, owner) = base(&plain, 2, true, &["NAPOWR", "NATECH"], 200, 600);
    assert_eq!(wanted(&sim, &plain, owner, true), plant(&plain));
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (allowed, expected) in [("NAPOWR", "NAPOWR"), ("NAPOWR,NANRCT", "NANRCT")] {
        let mut country = rules_with_country_plants(&format!("AI.PowerPlants={allowed}"));
        assert!(country.ares_form());
        country.build_power_types.insert(0, "NANRCT".to_owned());
        let (sim, owner) = base(&country, 2, true, &["NAPOWR", "NATECH"], 200, 600);
        assert_eq!(
            wanted(&sim, &country, owner, true),
            country.building_type_index(expected),
            "{allowed}"
        );
    }
}

#[test]
fn reserve_skips_a_locked_plant_when_no_listed_plant_stands() {
    let mut rules = rules();
    rules.build_power_types.insert(0, "NANRCT".to_owned());
    let (sim, owner) = base(&rules, 2, true, &[], 400, 325);
    assert_eq!(wanted(&sim, &rules, owner, true), plant(&rules));
}

#[test]
fn a_custom_side_opens_with_its_country_plant_or_its_normal_build_list() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for country in ["", "AI.PowerPlants=NAPOWR"] {
        let mut rules = rules_with_country_plants(country);
        assert!(rules.ares_form());
        if country.is_empty() {
            assert!(rules.ares_power_plants("Russians", 2).is_empty());
        } else {
            rules.build_power_types = vec!["NANRCT".to_owned()];
        }
        let (sim, owner) = base(&rules, 0, false, &[], 0, 0);
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let tuning = BrainTuning {
            next_gen: true,
            smart_macro: true,
            power_margin: true,
            ..Default::default()
        };
        let mut state = CommanderState::default();
        think(
            &sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        assert_eq!(state.wanted_building, plant(&rules), "{country}");
        let (powered, owner) = base(&rules, 0, false, &["NAPOWR"], 200, 0);
        let profiles = model::Profiles::new(powered.interner(), &rules);
        think(
            &powered,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        assert_eq!(
            state.wanted_building,
            rules.building_type_index("NAREFN"),
            "{country}"
        );

        // Keep spare power later in the game, even if our only ordinary
        // plant comes from the country list.
        for built in [&[][..], &["NAPOWR"][..]] {
            let (low, owner) = base(&rules, 2, true, built, 400, 325);
            assert_eq!(
                wanted(&low, &rules, owner, true),
                plant(&rules),
                "{country} {built:?}"
            );
        }
    }
}
