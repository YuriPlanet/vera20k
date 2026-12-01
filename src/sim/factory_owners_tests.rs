//! Retained state/lifecycle regression coverage. Synthetic rules are read through
//!the production processor. Native qualification controls are bounded separately;
//!these checks do not claim joined DLL construction/capture/save parity.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::intern::InternedId;
use crate::sim::world::FrameEffects;
use crate::sim::world::intern_rule_type_ids;

fn construct(sim: &mut Simulation, rules: &RuleSet, ty: &str) -> u64 {
    sim.construct_object_limbo_at_height(
        ty,
        "HUMAN",
        8,
        8,
        0,
        0,
        rules,
        &mut FrameEffects::default(),
    )
    .unwrap()
}

fn list(sim: &mut Simulation, owner: InternedId, ids: Vec<u64>) {
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(ids);
}

#[test]
fn factory_qualification_matches_executed_ares_suffix_controls() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let data = crate::test_fixture::json("tools/rules_oracle/ares_factory_owners.json");
    for row in data["rows"].as_array().unwrap() {
        let input = &row["input"];
        let tokens = |key: &str| {
            input[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(",")
        };
        let factory = match input["factory_rtti"].as_u64().unwrap_or(0) {
            0 => "none",
            7 => "BuildingType",
            16 => "InfantryType",
            other => panic!("uncovered native Factory RTTI {other}"),
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=CountryA\n1=CountryB\n\
             [BuildingTypes]\n0=TARGET\n1=FACTORY\n\
             [TARGET]\nStrength=100\nTechLevel=1\n\
             FactoryOwners={}\nFactoryOwners.Forbidden={}\n\
             [FACTORY]\nStrength=100\nFactory={}\nFactoryOwners.HasAllPlans={}\n",
            tokens("allowed"),
            tokens("forbidden"),
            factory,
            input["has_all_plans"].as_bool().unwrap_or(false)
        )))
        .unwrap();
        let mut sim = Simulation::new();
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("HUMAN");
        let country = sim.interner.intern("CountryA");
        sim.houses
            .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
        // These are declared retained-list/current-membership priors in the
        //native slice; neither side claims to execute their producers here.
        for plan in input["plans"].as_array().unwrap() {
            let plan = rules.country_index(plan.as_str().unwrap());
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .read_scenario_factory_plan(plan);
        }
        let mut ids = Vec::new();
        for country in input["factories"].as_array().unwrap() {
            let id = construct(&mut sim, &rules, "FACTORY");
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .initialize_factory_country(
                    country.as_str().and_then(|name| rules.country_index(name)),
                );
            ids.push(id);
        }
        list(&mut sim, owner, ids);
        let native_status = row["qualification_status"].as_u64().unwrap();
        assert!(matches!(native_status, 2 | 3));
        assert_eq!(
            qualifies(
                &sim.substrate.entities,
                &sim.interner,
                &rules,
                &sim.houses[&owner],
                rules.object("TARGET").unwrap()
            ),
            native_status == 3,
            "{} (qualification suffix only, not final CanBuild)",
            input["name"]
        );
    }
}
