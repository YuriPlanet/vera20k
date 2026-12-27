//! Fix Original Gameplay Bugs: a computer house short of power plans its
//! advanced plant (`NodAdvancedPower=`) once it owns that plant's
//! prerequisites. Natively the helper `0x00505360` gets the house's building
//! objects where it compares building types, so a Soviet computer never
//! plans a Nuclear Reactor.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::vera_ai::AiProfile;
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell};
use crate::sim::house_state::{HouseDifficulty, HouseState};

/// A Soviet tech tree in retail form: NANRCT (TechLevel 9) needs NATECH
/// (TechLevel 7) and NACNST, and RADAR drains power.
fn reactor_rules(fix: bool, ra2: bool) -> RuleSet {
    reactor_rules_with_nanrct(fix, ra2, "Owner=Russians\nPower=2000\n")
}

fn reactor_rules_with_nanrct(fix: bool, ra2: bool, nanrct_extra: &str) -> RuleSet {
    let ini = format!(
        "[General]\nNodRegularPower=NAPOWR\nNodAdvancedPower=NANRCT\nGDIPowerPlant=GAPOWR\n\
         [AI]\nBuildConst=NACNST\nBuildPower=NAPOWR,NANRCT\nBuildTech=NATECH\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nSide=Nod\n[Americans]\nSide=GDI\n\
         [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n\
         [BuildingTypes]\n0=NACNST\n1=NAPOWR\n2=NANRCT\n3=NATECH\n4=RADAR\n5=GAPOWR\n\
         [NACNST]\nStrength=1000\nConstructionYard=yes\nFactory=BuildingType\nOwner=Russians\nTechLevel=1\n\
         [NAPOWR]\nStrength=750\nPower=100\nOwner=Russians\nPrerequisite=NACNST\nTechLevel=1\n\
         [NANRCT]\nStrength=1000\nPrerequisite=NATECH,NACNST\nTechLevel=9\n{nanrct_extra}\
         [NATECH]\nStrength=500\nPower=-100\nOwner=Russians\nTechLevel=7\n\
         [RADAR]\nStrength=1000\nPower=-50\nOwner=Russians\nTechLevel=3\n\
         [GAPOWR]\nStrength=750\nPower=200\nOwner=Russians,Americans\nTechLevel=1\n"
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&ini),
        &IniFile::from_str(
            "[NACNST]\nFoundation=2x2\n[NAPOWR]\nFoundation=2x2\n[NANRCT]\nFoundation=2x2\n\
             [NATECH]\nFoundation=2x2\n[RADAR]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n",
        ),
    )
    .unwrap();
    rules.general.fix_original_bugs = fix;
    rules.set_ra2_for_test(ra2);
    rules
}

/// A Hard skirmish computer house of `side` that plays `profile` and owns
/// `owned`, each standing in a row from (10, 10).
fn soviet_house(
    rules: &RuleSet,
    side: i32,
    profile: AiProfile,
    owned: &[&str],
) -> (Simulation, InternedId) {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Russians");
    let mut house = HouseState::new(owner, side, Some(country), false, 10_000, 10);
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(profile, rules, 0, 0);
    sim.houses.register(house);
    for (i, name) in owned.iter().enumerate() {
        sim.spawn_object(name, "AIHouse", 10 + 3 * i as u16, 10, 0, rules)
            .unwrap();
    }
    (sim, owner)
}

/// The plant the house splices before RADAR, short of power.
fn spliced(rules: &RuleSet, side: i32, owned: &[&str]) -> Option<&'static str> {
    let (mut sim, owner) = soviet_house(rules, side, AiProfile::Original, owned);
    power_plant_to_splice(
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
        rules,
        owner,
        rules.object("RADAR").unwrap(),
    )
    .map(
        |index| match rules.building_type_at(index).unwrap().id.as_str() {
            "NAPOWR" => "NAPOWR",
            "NANRCT" => "NANRCT",
            "GAPOWR" => "GAPOWR",
            other => panic!("unexpected plant {other}"),
        },
    )
}

/// The splice's choice: with the switch, the advanced plant once the house
/// owns its every prerequisite, else the regular one; without it, the
/// regular one whatever the house owns. RA2 Mode, whose helper `0x004EF740`
/// gets the same building objects, and its side 2 house, which takes the
/// Nod branch there, play the same fix.
#[test]
fn the_advanced_plant_follows_its_prerequisites_under_fix_original_bugs() {
    let all: &[&str] = &["NACNST", "NATECH"];
    for ra2 in [false, true] {
        let fixed = reactor_rules(true, ra2);
        let original = reactor_rules(false, ra2);
        assert_eq!(spliced(&fixed, 1, all), Some("NANRCT"), "ra2 {ra2}");
        assert_eq!(
            spliced(&fixed, 1, &["NACNST"]),
            Some("NAPOWR"),
            "ra2 {ra2}: no tech"
        );
        assert_eq!(
            spliced(&fixed, 1, &["NATECH"]),
            Some("NAPOWR"),
            "ra2 {ra2}: no yard"
        );
        assert_eq!(
            spliced(&fixed, 1, &[]),
            Some("NAPOWR"),
            "ra2 {ra2}: nothing"
        );
        assert_eq!(
            spliced(&original, 1, all),
            Some("NAPOWR"),
            "ra2 {ra2}: switch off"
        );
        // Side 0 keeps `GDIPowerPlant=`.
        assert_eq!(spliced(&fixed, 0, all), Some("GAPOWR"), "ra2 {ra2}: side 0");
    }
    assert_eq!(
        spliced(&reactor_rules(true, true), 2, &["NACNST", "NATECH"]),
        Some("NANRCT")
    );
}

/// The base plan's step: a Hard Soviet computer short of power, with a yard
/// and a battle lab standing and RADAR next in its plan, puts a Nuclear
/// Reactor before it with PowerMargin or the original bug fix. Both
/// need a battle lab.
#[test]
fn a_soviet_computer_short_of_power_plans_a_nuclear_reactor_under_fix_original_bugs() {
    for profile in [AiProfile::Original, AiProfile::Adaptive] {
        for (fix, lab) in [(false, false), (false, true), (true, true), (true, false)] {
            let rules = reactor_rules(fix, false);
            let owned: &[&str] = if lab {
                &["NACNST", "NATECH"]
            } else {
                &["NACNST"]
            };
            let (mut sim, owner) = soviet_house(&rules, 1, profile, owned);
            let index = |name| rules.building_type_index(name).unwrap();
            let node = |name, cell: Option<(i32, i32)>| BasePlanNode {
                type_or_control: index(name),
                packed_cell: cell.map_or(0, |(x, y)| pack_base_plan_cell(x, y)),
                filled: cell.is_some(),
                retry_count: 0,
            };
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .base_plan_mut()
                .set_nodes_for_test(
                    [
                        node("NACNST", Some((10, 10))),
                        node("NATECH", Some((13, 10))),
                        node("RADAR", None),
                    ]
                    .into_iter()
                    .filter(|node| lab || node.type_or_control != index("NATECH"))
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
            let plan: Vec<i32> = sim.houses[&owner]
                .base_plan()
                .nodes()
                .iter()
                .map(|node| node.type_or_control)
                .collect();
            let plant = index(if (fix || profile == AiProfile::Adaptive) && lab {
                "NANRCT"
            } else {
                "NAPOWR"
            });
            let mut expected = vec![index("NACNST"), plant, index("RADAR")];
            if lab {
                expected.insert(1, index("NATECH"));
            }
            assert_eq!(plan, expected, "{profile:?}, fix {fix}, lab {lab}");
        }
    }
}

/// Retail TechLevel=7/8 unlocks the Battle Lab (`NATECH`, TL 7) before the
/// Nuclear Reactor (`NANRCT`, TL 9). Under `FixOriginalBugs=yes`, both legacy
/// AI and a Brutal VERA Commander (with `player_rules == true`) fall back to
/// `NAPOWR` instead of splicing a tech-locked `NANRCT` or stalling power.
#[test]
fn tech_locked_advanced_power_falls_back_to_regular_plant_without_deadlock() {
    use crate::rules::rule_policy::RulePolicy;
    use crate::sim::scenario_session::ScenarioGameMode;

    let rules = reactor_rules(true, false);
    for (profile, policy) in [
        (AiProfile::Original, RulePolicy::default()),
        (AiProfile::Vera, RulePolicy::stock_multiplayer()),
    ] {
        for tech_level in [7, 8, 9] {
            let (mut sim, owner) = soviet_house(&rules, 1, profile, &["NACNST", "NATECH"]);
            sim.session
                .install_admission(ScenarioGameMode::Skirmish, None, policy);
            assert_eq!(
                sim.houses[&owner].commander_uses_player_rules(sim.session.rule_policy()),
                profile == AiProfile::Vera,
                "profile={profile:?}"
            );
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .set_tech_level_for_test(tech_level);
            let index = |name| rules.building_type_index(name).unwrap();
            let node = |name, cell: Option<(i32, i32)>| BasePlanNode {
                type_or_control: index(name),
                packed_cell: cell.map_or(0, |(x, y)| pack_base_plan_cell(x, y)),
                filled: cell.is_some(),
                retry_count: 0,
            };
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .base_plan_mut()
                .set_nodes_for_test(vec![
                    node("NACNST", Some((10, 10))),
                    node("NATECH", Some((13, 10))),
                    node("RADAR", None),
                ]);
            // Tick 1 splices the chosen power plant; tick 2 picks it as
            // `building_choice` without rejecting and stalling the plan.
            for _ in 0..2 {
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
            }
            let expected_plant = index(if tech_level >= 9 { "NANRCT" } else { "NAPOWR" });
            assert_eq!(
                sim.houses[&owner].ai_production().building_choice,
                expected_plant,
                "profile={profile:?} tech_level={tech_level}"
            );
        }
    }
}

/// If `NodAdvancedPower=` is disallowed by `Owner=` or capped by `BuildLimit=`,
/// the fixed splice falls back to `NodRegularPower=` instead of selecting an
/// unbuildable plant.
#[test]
fn owner_and_build_limit_gates_fall_back_to_regular_plant() {
    let owner_blocked = reactor_rules_with_nanrct(true, false, "Owner=Americans\nPower=2000\n");
    assert_eq!(
        spliced(&owner_blocked, 1, &["NACNST", "NATECH"]),
        Some("NAPOWR"),
        "Owner= mismatch falls back to NAPOWR"
    );

    // Already owns one NANRCT (Power=10 so power stays short with NATECH + RADAR).
    let limit_reached =
        reactor_rules_with_nanrct(true, false, "Owner=Russians\nPower=10\nBuildLimit=1\n");
    assert_eq!(
        spliced(&limit_reached, 1, &["NACNST", "NATECH", "NANRCT"]),
        Some("NAPOWR"),
        "BuildLimit=1 already met falls back to NAPOWR"
    );
}

#[test]
fn an_advanced_plant_without_room_does_not_block_power_recovery() {
    let mut rules = reactor_rules(false, false);
    let reactor = rules.building_type_index("NANRCT").unwrap();
    let (mut sim, owner) = soviet_house(&rules, 1, AiProfile::Adaptive, &["NACNST", "NATECH"]);
    let limit = crate::sim::commander_state::FAILED_SITES;
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .ai_production_mut()
        .forbid_naval();
    for (retry_count, side, naval, expected) in [
        (limit - 1, 1, false, "NANRCT"),
        (limit, 1, false, "NAPOWR"),
        (0, 1, false, "NANRCT"),
        (0, 0, false, "NAPOWR"),
        (0, 1, true, "NAPOWR"),
    ] {
        let plant = rules.object_mut_for_test("NANRCT").unwrap();
        plant.ai_base_planning_side = side;
        plant.naval = naval;
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .base_plan_mut()
            .set_nodes_for_test(vec![BasePlanNode {
                type_or_control: reactor,
                packed_cell: 0,
                filled: false,
                retry_count,
            }]);
        let chosen = power_plant_to_splice(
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
            rules.object("RADAR").unwrap(),
        );
        assert_eq!(chosen, rules.building_type_index(expected));
    }
}
