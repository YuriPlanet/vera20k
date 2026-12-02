//! Shared production integration checks. Native suffix goldens are replayed in
//!sim::factory_owners; these tests exercise the necessary downstream distinction.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::world::intern_rule_type_ids;

fn fixture(
    factory_fields: &str,
    target_fields: &str,
    tech_level: i32,
) -> (Simulation, RuleSet, InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=SOURCE\n1=BUYER\n[BuildingTypes]\n0=YARD\n1=OTHER\n2=TARGET\n\
         [YARD]\nStrength=100\nFactory=BuildingType\nOwner=SOURCE,BUYER\n{factory_fields}\n\
         [OTHER]\nStrength=100\nFactory=BuildingType\nOwner=SOURCE,BUYER\n\
         [TARGET]\nStrength=100\nTechLevel={tech_level}\nOwner=SOURCE,BUYER\n{target_fields}\n"
    )))
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("HUMAN");
    let country = sim.interner.intern("BUYER");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
    (sim, rules, owner)
}

fn factory(sim: &mut Simulation, rules: &RuleSet, id: u64, ty: &str) {
    crate::sim::production::tests::spawn_structure(sim, rules, id, "HUMAN", ty, id as u16 * 4, 8);
    // Explicit retained-country input, as in the native qualification controls;
    //initialization and conversion are exercised through their common owner tests.
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .initialize_factory_country(rules.country_index("SOURCE"));
}

#[test]
fn negative_one_tech_level_is_human_only_in_installed_ares_qualification() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let data = crate::test_fixture::json("tools/rules_oracle/ares_factory_owners.json");
    for row in data["human_tech_level_rows"].as_array().unwrap() {
        let input = &row["input"];
        let level = input["tech_level"].as_i64().unwrap();
        let (mut sim, rules, owner) = fixture("", "", i32::try_from(level).unwrap());
        let target = rules.object("TARGET").unwrap();
        assert_eq!(i64::from(sim.object_tech_level(target)), level);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                input["session_mode"].as_u64().unwrap() != 0,
            ),
        );
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_is_human_for_test(input["human"].as_bool().unwrap());
        house.set_player_control_for_test(input["player_control"].as_bool().unwrap());
        factory(&mut sim, &rules, 1, "YARD");
        let expected = if row["admitted"].as_bool().unwrap() {
            CanBuild::Yes
        } else {
            CanBuild::No
        };
        assert_eq!(
            can_build(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                &sim.ext_modules,
                &rules,
                owner,
                target,
                false,
                true
            ),
            expected,
            "{}",
            input["name"]
        );
        if expected == CanBuild::Yes {
            // Passing the native prefix still needs the shared online factory.
            sim.substrate
                .entities
                .get_mut(1)
                .unwrap()
                .set_building_online_for_test(false);
            assert_eq!(
                can_build(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.production,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    &sim.trigger_runtime,
                    &sim.ext_modules,
                    &rules,
                    owner,
                    target,
                    false,
                    true
                ),
                CanBuild::AtLimit
            );
        }
    }
}

#[test]
fn ares_build_limit_matches_executed_signed_capacity_and_held_object_controls() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let data = crate::test_fixture::json("tools/rules_oracle/ares_factory_owners.json");
    for row in data["build_limit_rows"].as_array().unwrap() {
        let input = &row["input"];
        assert_eq!(input["family"], "infantry");
        let limit = input["limit"].as_i64().unwrap();
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=COUNTRY\n[InfantryTypes]\n0=TARGET\n1=OTHER\n\
             [TARGET]\nStrength=100\nBuildLimit={limit}\n[OTHER]\nStrength=100\n"
        )))
        .unwrap();
        let mut sim = Simulation::new();
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let owner = sim.interner.intern("HUMAN");
        let country = sim.interner.intern("COUNTRY");
        sim.houses
            .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
        let target = rules.object("TARGET").unwrap();
        let target_id = sim.interner.get("TARGET").unwrap();
        if input["held"].as_bool().unwrap() {
            let held = if input["wrong_held_type"].as_bool().unwrap_or(false) {
                "OTHER"
            } else {
                "TARGET"
            };
            let type_id = sim.interner.get(held).unwrap();
            let category = crate::sim::production::ProductionCategory::Infantry;
            assert!(
                sim.production
                    .factories_mut()
                    .test_enqueue_kernel(owner, category, type_id, 0, 0)
            );
            crate::sim::production::construct_active_factory_fixture(
                &mut sim, &rules, owner, category, type_id,
            )
            .unwrap();
        }
        // The original arithmetic/control slices receive these exact counter
        //priors. Factory/production history generation is not this corpus's claim.
        let mut tracking = HouseTracking::default();
        tracking.set_owned_for_test(
            EntityCategory::Infantry,
            target_id,
            i32::try_from(input["owned"].as_i64().unwrap()).unwrap(),
        );
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_tracking_for_test(tracking);
        house.set_produced_count_for_test(
            ObjectCategory::Infantry,
            0,
            i32::try_from(input["produced"].as_i64().unwrap()).unwrap(),
        );
        let expected = match row["can_build"].as_i64().unwrap() {
            -1 => CanBuild::AtLimit,
            0 => CanBuild::No,
            1 => CanBuild::Yes,
            other => panic!("unexpected native CanBuild {other}"),
        };
        assert_eq!(
            can_build(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                &sim.ext_modules,
                &rules,
                owner,
                target,
                true,
                input["include_queued"].as_bool().unwrap()
            ),
            expected,
            "{}",
            input["name"]
        );
    }
}

#[test]
fn ares_owned_count_matches_executed_conversion_and_installed_slot_controls() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let data = crate::test_fixture::json("tools/rules_oracle/ares_factory_owners.json");
    let rows = data["owned_count_rows"].as_array().unwrap();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=COUNTRY\n[BuildingTypes]\n0=BASE\n1=HOST_A\n2=UPGRADE\n\
         [VehicleTypes]\n0=MCV\n[BASE]\nStrength=100\nUndeploysInto=MCV\n\
         [MCV]\nStrength=100\nDeploysInto=BASE\n\
         [HOST_A]\nStrength=100\nUpgrades=3\n[UPGRADE]\nStrength=100\nPowersUpBuilding=HOST_A\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("HUMAN");
    let country = sim.interner.intern("COUNTRY");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
    for row in rows {
        let input = &row["input"];
        let mut tracking = HouseTracking::default();
        let target = match row["name"].as_str().unwrap() {
            "building_undeploy_counter_wrap" => {
                tracking.set_owned_for_test(
                    EntityCategory::Structure,
                    sim.interner.get("BASE").unwrap(),
                    i32::try_from(input["building_tracked"].as_i64().unwrap()).unwrap(),
                );
                tracking.set_owned_for_test(
                    EntityCategory::Unit,
                    sim.interner.get("MCV").unwrap(),
                    i32::try_from(input["unit_tracked"].as_i64().unwrap()).unwrap(),
                );
                "BASE"
            }
            "upgrade_counts_all_matching_host_slots" => {
                for (index, slots) in input["slots"].as_array().unwrap().iter().enumerate() {
                    let id = index as u64 + 1;
                    factory(&mut sim, &rules, id, "HOST_A");
                    let slots = std::array::from_fn(|slot| {
                        slots[slot].as_str().and_then(|name| sim.interner.get(name))
                    });
                    sim.substrate
                        .entities
                        .get_mut(id)
                        .unwrap()
                        .set_building_upgrades_for_test(0, slots);
                }
                tracking.set_owned_for_test(
                    EntityCategory::Structure,
                    sim.interner.get("UPGRADE").unwrap(),
                    i32::try_from(input["upgrade_tracked_same_index"].as_i64().unwrap()).unwrap(),
                );
                "UPGRADE"
            }
            name => panic!("uncovered native CountOwned control {name}"),
        };
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_tracking_for_test(tracking);
        assert_eq!(
            i64::from(ares_owned_build_limit_count(
                &sim.substrate.entities,
                &sim.interner,
                &rules,
                &sim.houses[&owner],
                rules.object(target).unwrap()
            )),
            row["count_owned"].as_i64().unwrap(),
            "{}",
            row["name"]
        );
    }
}
