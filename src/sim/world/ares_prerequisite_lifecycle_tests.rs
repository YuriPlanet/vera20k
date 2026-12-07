//! Ares3.0 alternate refresh hooks, joined to the existing lifecycle owners.
//! Saved hook controls pin only the Ares contribution. Ordinary Building
//! ChangeOwner retains its independent unconditional native recheck tail.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::world::lifecycle::discovery::record_techno_discovery;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::world_spawn::construct_object_limbo_at_height;

fn fixture(category: &str, declared: bool) -> (Simulation, RuleSet, InternedId, InternedId, u64) {
    let registry = match category {
        "building" => "[VehicleTypes]\n0=OTHER\n[BuildingTypes]\n0=ALT\n",
        "unit" => "[VehicleTypes]\n0=OTHER\n1=ALT\n",
        "infantry" => "[VehicleTypes]\n0=OTHER\n[InfantryTypes]\n0=ALT\n",
        "aircraft" => "[VehicleTypes]\n0=OTHER\n[AircraftTypes]\n0=ALT\n",
        other => panic!("unsupported fixture category {other}"),
    };
    let alternate = if declared { "ALT" } else { "OTHER" };
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[Countries]\n0=C0\n[C0]\nSide=GDI\n\
             {registry}\
             [GenericPrerequisites]\ncustom=,,,\n\
             [General]\nPrerequisiteCustomAlternate={alternate}\n\
             [ALT]\nStrength=100\nTechLevel=1\nBuildLimit=100000\nOwner=C0\n",
        )),
        &IniFile::empty(),
    )
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let country = sim.interner.intern("C0");
    let owner = sim.interner.intern("H0");
    let other = sim.interner.intern("H1");
    for id in [owner, other] {
        let mut house = HouseState::new(id, 0, Some(country), true, 1000, 10);
        house.take_tech_recheck();
        sim.houses.register(house);
    }
    sim.session.set_current_house_for_test(Some(other));
    let id = construct_object_limbo_at_height(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.houses,
        &mut sim.planning,
        "ALT",
        "H0",
        10,
        10,
        0,
        0,
        &rules,
        &mut FrameEffects::default(),
    )
    .unwrap_or_else(|| panic!("ALT constructor for category={category}, declared={declared}"));
    assert!(
        !sim.houses[&owner].tech_recheck_pending(),
        "construction has no Ares refresh hook"
    );
    (sim, rules, owner, other, id)
}

#[test]
fn reached_alternate_events_match_executed_hook_controls() {
    let corpus = crate::test_fixture::json("tools/rules_oracle/ares_prerequisites.json");
    for row in corpus["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row.get("refresh_hook").is_some())
    {
        let class = row["object_category"].as_str().unwrap();
        let (mut sim, rules, owner, other, id) =
            fixture(class, row["registered_alternate"].as_bool().unwrap());
        let hook = row["refresh_hook"].as_str().unwrap();
        match hook {
            "put" => {
                // Suppress the independent discovery hook so this compares
                // the reached FootPut contribution by itself.
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .seldom
                    .discovery
                    .set_discovered_by_other_house_for_test(true);
                assert!(matches!(
                    sim.reveal_entity_with_rules(id, &rules),
                    RevealOutcome::Revealed { .. }
                ));
            }
            "unit_dtor" | "infantry_dtor" | "aircraft_dtor" => {
                assert!(sim.discard_constructed_limbo(id, &rules, &mut FrameEffects::default()));
            }
            "change_owner" => {
                sim.change_owner_with_rules(id, other, &rules, None, &mut FrameEffects::default());
            }
            "discovered" => {
                // Use the common Techno body directly: Building's separate
                //44D61A tail requests its own refresh after this body returns.
                assert_ne!(
                    record_techno_discovery(
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate.entities,
                        &sim.interner,
                        &sim.session,
                        &mut sim.houses,
                        &mut sim.power_states,
                        &sim.trigger_runtime,
                        id,
                        other,
                        &rules,
                        0
                    ),
                    super::discovery::DiscoveryOutcome::Known
                );
            }
            other => panic!("unhandled native refresh hook {other}"),
        }
        let vanilla_building_capture = hook == "change_owner" && class == "building";
        for (house, field) in [(owner, "old_house_recheck"), (other, "new_house_recheck")] {
            assert_eq!(
                sim.houses[&house].tech_recheck_pending(),
                vanilla_building_capture || (rules.ares() && row[field].as_bool().unwrap()),
                "{} {field}",
                row["name"],
            );
        }
    }
}
