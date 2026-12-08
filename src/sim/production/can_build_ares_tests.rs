//! Ares3.0 HouseOwnsAll/Any10008110/100081E0 controls and live ownership.
//! The corpus compares the prerequisite components; the production checks
//! below cover their connection to VERA's existing CanBuild gate order.

use super::*;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::sim::world::intern_rule_type_ids;

const PRODUCTION_FACTORY: &str = "ARES_PREREQ_FACTORY";

/// Keep the component's original Building ordinals and prerequisite inputs;
/// append an independent actual factory through the production Rules reader.
fn prerequisite_rules_with_factory(ini: IniFile) -> RuleSet {
    let mut layers = RulesLayerStack::new(ini);
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[Countries]\n0=C0\n1=C1\n\
         [BuildingTypes]\n0=ARES_PREREQ_FACTORY\n\
         [ARES_PREREQ_FACTORY]\nStrength=100\nFactory=UnitType\nOwner=C0,C1\n\
         [Q]\nOwner=C0,C1\n[DIRECT]\nOwner=C0,C1\n[GROUP]\nOwner=C0,C1\n",
        ),
    );
    RuleSet::from_rules_layers(&layers).unwrap()
}

fn spawn_prerequisite_factory(sim: &mut Simulation, rules: &RuleSet) {
    // Explicit IDs1/2 in the upgrade fixtures and subsequent lifecycle objects
    // remain distinct. This type is absent from all tested prerequisite lists.
    crate::sim::production::tests::spawn_structure(
        sim,
        rules,
        10_000,
        "H0",
        PRODUCTION_FACTORY,
        30,
        30,
    );
}

#[test]
fn house_prerequisites_match_executed_controls() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let data = crate::test_fixture::json("tools/rules_oracle/ares_prerequisites.json");
    let entry = |code: i64| match code {
        code if code >= 0 => Prerequisite::Building(code as i32),
        -6..=-1 => Prerequisite::Group(PrerequisiteGroup::ALL[(-code - 1) as usize]),
        code => Prerequisite::GenericGroup((-code - 1) as u32),
    };
    for row in data["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row.get("building_counts").is_some())
    {
        let members = row["generic_custom_members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|code| ["A", "B", "COLLIDE"][code.as_u64().unwrap() as usize])
            .collect::<Vec<_>>();
        let alternate = names(&row["alternate_names"]);
        let upgrade = row["powers_up_host"]
            .as_str()
            .map_or_else(String::new, |host| {
                format!("[B]\nPowersUpBuilding={host}\n")
            });
        let rules = prerequisite_rules_with_factory(IniFile::from_str(&format!(
            "[Countries]\n0=C0\n\
             [BuildingTypes]\n0=A\n1=B\n2=COLLIDE\n\
             [VehicleTypes]\n0=TANK\n1=Q\n[InfantryTypes]\n0=INF\n\
             [GenericPrerequisites]\ncustom={}\n\
             [General]\nPrerequisiteCustomAlternate={}\n[Q]\nTechLevel=1\n{upgrade}",
            if members.is_empty() {
                ",,,".to_owned()
            } else {
                members.join(",")
            },
            alternate.join(",")
        )));
        let mut sim = Simulation::new();
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("H0");
        let country = sim.interner.intern("C0");
        sim.houses
            .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
        for (index, building) in row["installed_buildings"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let id = index as u64 + 1;
            let name = ["A", "B", "COLLIDE"][int(&building["type_index"]) as usize];
            crate::sim::production::tests::spawn_structure(
                &mut sim,
                &rules,
                id,
                "H0",
                name,
                10 + index as u16 * 4,
                10,
            );
            let slots = std::array::from_fn(|slot| {
                building["upgrade_slots"][slot].as_u64().map(|index| {
                    sim.interner
                        .get(["A", "B", "COLLIDE"][index as usize])
                        .unwrap()
                })
            });
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_building_upgrades_for_test(
                    building["upgrade_count"].as_i64().unwrap_or(0) as i8,
                    slots,
                );
        }
        let mut tracking = HouseTracking::default();
        for (index, count) in row["building_counts"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let id = sim.interner.get(["A", "B", "COLLIDE"][index]).unwrap();
            tracking.set_active_for_test(EntityCategory::Structure, id, int(count));
        }
        for (id, count) in row["alternate_counts"].as_object().unwrap() {
            let ty = rules.object(id).unwrap();
            tracking.set_owned_for_test(
                EntityCategory::from(ty.category),
                sim.interner.get(id).unwrap(),
                int(count),
            );
        }
        for (id, count) in row["alternate_active_counts"]
            .as_object()
            .into_iter()
            .flatten()
        {
            let ty = rules.object(id).unwrap();
            tracking.set_active_for_test(
                EntityCategory::from(ty.category),
                sim.interner.get(id).unwrap(),
                int(count),
            );
        }
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_tracking_for_test(tracking);
        let entries = row["requirements"]
            .as_array()
            .unwrap()
            .iter()
            .map(|code| entry(code.as_i64().unwrap()))
            .collect::<Vec<_>>();
        let owns = |&entry| {
            prerequisite_on_map(
                &sim.substrate.entities,
                &sim.interner,
                &rules,
                &sim.houses[&owner],
                entry,
            )
        };
        let any = row["name"]
            .as_str()
            .unwrap()
            .split('_')
            .any(|part| part == "any");
        let result = if any {
            entries.iter().any(owns)
        } else {
            entries.iter().all(owns)
        };
        assert_eq!(result, row["result"].as_bool().unwrap(), "{}", row["name"]);
        spawn_prerequisite_factory(&mut sim, &rules);
        let mut query = rules.object("Q").unwrap().clone();
        if any {
            query.prerequisite_override = entries;
            sim.set_object_type_tech_level("Q", -1, &rules);
        } else {
            query.prerequisite = entries;
        }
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
                &query,
                false,
                false
            ) == CanBuild::Yes,
            result,
            "{} production",
            row["name"]
        );
    }
}
