//! Team-script tests moved from `sim/world/lifecycle_tests/teardown_tests.rs`.

use crate::rules::rule_policy::RulePolicy;
use crate::sim::house_state::HouseState;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;
use crate::sim::world::sim_construction::intern_rule_type_ids;

#[test]
fn constructor_complete_foot_destructors_match_native_team_gate_and_rng() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::team_ai_ini::TeamAiIniRegistry;
    use crate::sim::rng::SimRng;

    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/team_creation.json",
    ))
    .unwrap();
    let rows: Vec<_> = corpus
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["case_kind"] == "scalar_cleanup")
        .collect();
    assert_eq!(rows.len(), 12);
    for row in rows {
        let input = &row["input"];
        let typ = input["type"].as_str().unwrap();
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_grid(
            128,
            128,
            |x, y| {
                let mut cell = crate::map::resolved_terrain::test_flat_cell(x, y);
                cell.level = 4;
                cell
            },
        ));
        sim.session_mut_for_test().set_binary_frame_for_test(1);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        if input["scenario_started_byte"].as_i64().unwrap() != 0 {
            sim.session_mut_for_test().publish_started();
        }
        let owner = sim.interner_mut_for_test().intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, Some(owner), true, 0, 10));
        let definitions = IniFile::from_str(&format!(
            "[TeamTypes]\n0=TT\n[TT]\nHouse=Americans\nScript=S\nTaskForce=F\nWaypoint=E\nMax=-1\n[ScriptTypes]\n0=S\n[S]\n0=3,4\n[TaskForces]\n0=F\n[F]\n0=1,{typ}\n"
        ));
        let registry = TeamAiIniRegistry::from_sources(
            &definitions,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        sim.install_team_ai_registry(&registry, &rules);
        let team_type = sim.interner().get("TT").unwrap();
        let team = sim
            .with_object_placement_scope(|sim| sim.create_team(team_type, Some(owner), &rules))
            .unwrap();
        let member = sim
            .with_object_placement_scope(|sim| {
                sim.construct_object_limbo_at_height(
                    typ,
                    "Americans",
                    0,
                    0,
                    0,
                    0,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
            })
            .unwrap();
        assert!(sim.with_object_placement_scope(|sim| {
            sim.team_add_member(team, member, false, &rules)
        }));
        let actor_status = sim.entities().status(member).unwrap();
        assert!(actor_status.is_object_alive() && actor_status.in_limbo());
        assert_eq!(row["prior"]["alive"], 1);
        assert_eq!(row["prior"]["limbo"], 1);
        assert_eq!(row["prior"]["type_present"], true);
        let counts = |field: &str| {
            row[field]["taskforce_counts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| i32::try_from(value.as_i64().unwrap()).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            sim.team_script_vm()
                .vm()
                .team(team)
                .unwrap()
                .taskforce_counts_for_test()
                .as_slice(),
            counts("prior"),
            "{input}"
        );
        // The native prior is observed at genuine action7's first scalar
        // entry, not an invented dead/queue-ready object. This comparison
        // starts its RNG there; the action7 test separately covers constructor
        // draws and native identities. No process-Started inference is made.
        *sim.scenario_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
        *sim.main_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
        *sim.mapgen_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
        sim.finalize_and_remove_common_for_test(
            member,
            crate::sim::world::UninitContext::new(&rules),
            i32::try_from(input["game_active_byte"].as_i64().unwrap()).unwrap(),
        );
        assert!(!sim.entities().contains(member), "{input}");
        let state = sim.team_script_vm().vm().team(team).unwrap();
        assert_eq!(
            state.taskforce_counts_for_test().as_slice(),
            counts("after_dtor"),
            "{input}"
        );
        assert_eq!(
            state.members().next().is_some(),
            row["after_dtor"]["head_present"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.scenario_rng().native_state_hex(),
            row["rng_after"]["scenario"].as_str().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.main_rng().native_state_hex(),
            row["rng_after"]["main"].as_str().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.mapgen_rng().native_state_hex(),
            row["rng_after"]["mapgen"].as_str().unwrap(),
            "{input}"
        );
        // Native inactive teardown retains +48/+4C bookkeeping although its
        // linked head is NULL. Team.members models that head/list; its length
        // is not a claim about these separate native retired-state counters.
    }
}
