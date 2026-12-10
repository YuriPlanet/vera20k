//! Team-script tests moved from `sim/trigger_runtime_native_tests.rs`.

use crate::sim::team_script_vm::passes::SimTeamMembership;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::trigger_runtime::*;

use crate::rules::rule_policy::RulePolicy;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::util::save_codec;
use serde_json::{Value, json};

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

#[test]
#[ignore = "slow; CI runs it"]
fn team_member_tag_admission_and_removal_match_original_controls() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;
    use crate::rules::team_ai_ini::TeamAiIniRegistry;
    use crate::sim::house_state::HouseState;
    use crate::sim::rng::SimRng;
    use crate::sim::team_script_vm::TeamScriptVm;

    let corpus: Vec<Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/team_creation.json",
    ))
    .unwrap();
    let controls: Vec<_> = corpus
        .iter()
        .filter(|row| row["case_kind"] == "member_tag")
        .collect();
    assert_eq!(controls.len(), 8);
    let Some((retail, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    for control in controls {
        let input = &control["input"];
        let mut layers = RulesLayerStack::new(retail.clone());
        // The original matrix explicitly supplies Type+5E0=0/1 on a genuine
        // E1. This is an admission control, not a retail CARRIER cargo proof.
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(&format!(
                "[E1]\nPassengers={}\n",
                integer(&input["passengers"])
            )),
        );
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner_mut_for_test().intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, Some(owner), false, 0, 10));
        let definitions = IniFile::from_str(&format!(
            "[TeamTypes]\n0=TT\n[TT]\nHouse=Americans\nScript=S\nTaskForce=F\nOnTransOnly={}\n\
             [ScriptTypes]\n0=S\n[S]\n0=5,0\n[TaskForces]\n0=F\n[F]\n0=1,E1\n",
            if input["on_trans_only"].as_bool().unwrap() {
                "yes"
            } else {
                "no"
            }
        ));
        let registry = TeamAiIniRegistry::from_sources(
            &definitions,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );
        sim.install_team_ai_registry(&registry, &rules);
        let author_type = sim
            .trigger_runtime_mut_for_test()
            .tag_type_for_test("author")
            .unwrap();
        let team_type = sim
            .trigger_runtime_mut_for_test()
            .tag_type_for_test("team")
            .unwrap();
        sim.trigger_runtime_mut_for_test().set_team_types_for_test(
            vec!["TT".into()],
            vec![
                input["nonnull_team_tag"]
                    .as_bool()
                    .unwrap()
                    .then_some(team_type),
            ],
        );
        let typ = sim.interner().get("TT").unwrap();
        let team = sim.create_team(typ, Some(owner), &rules).unwrap();
        let member = sim
            .with_object_placement_scope(|sim| {
                sim.construct_object_limbo_at_height(
                    "E1",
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
        let author_tag = sim.construct_trigger_tag_for_test(author_type);
        // Supplied anchor attachments retain refs2/1 throughout the original
        // control. Zero-ref destruction and deferred drain are excluded here.
        sim.trigger_runtime_mut_for_test()
            .replace_trigger_tag_attachment_for_test(
                TagAttachment::Object(u64::MAX),
                Some(author_tag),
            );
        sim.trigger_runtime_mut_for_test()
            .replace_trigger_tag_attachment_for_test(
                TagAttachment::Object(member),
                Some(author_tag),
            );
        let team_tag = sim
            .trigger_runtime()
            .attachments_for_test()
            .get(&TagAttachment::Team(team))
            .copied();
        if let Some(tag) = team_tag {
            sim.trigger_runtime_mut_for_test()
                .replace_trigger_tag_attachment_for_test(
                    TagAttachment::Object(u64::MAX - 1),
                    Some(tag),
                );
        }
        let state = |sim: &Simulation| {
            let attached = sim
                .trigger_runtime()
                .attachments_for_test()
                .get(&TagAttachment::Object(member))
                .copied();
            json!({
                "object_tag": attached.map(|tag| if tag == author_tag { "author" } else if Some(tag) == team_tag { "team" } else { "other" }),
                "author_refs": sim.trigger_runtime().tag(author_tag).unwrap().refs_for_test(),
                "team_refs": team_tag.map(|tag| sim.trigger_runtime().tag(tag).unwrap().refs_for_test()),
                "has_team": sim.team_script_vm().team_for_member(member).is_some(),
                "team_count": sim.team_script_vm().vm().team(team).unwrap().taskforce_counts_for_test()[0],
            })
        };
        let native_state = |value: &Value| {
            json!({
                "object_tag": value["object_tag"], "author_refs": value["author_refs"],
                "team_refs": value["team_refs"], "has_team": value["foot_team"] != "0x0",
                "team_count": value["team_count"],
            })
        };
        let prior = state(&sim);
        // Import the native mutation boundary after genuine constructors;
        // concrete constructor RNG is separately covered by reinforcement rows.
        let rng_before = &control["member_rng_before"];
        *sim.scenario_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(rng_before["scenario"].as_str().unwrap());
        *sim.main_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(rng_before["main"].as_str().unwrap());
        *sim.mapgen_rng_mut_for_test() =
            SimRng::from_native_state_hex_for_test(rng_before["mapgen"].as_str().unwrap());
        let (added, add_draws) = crate::sim::rng::trace_draws(|| {
            sim.with_object_placement_scope(|sim| sim.team_add_member(team, member, false, &rules))
        });
        assert_eq!(i32::from(added), integer(&control["added_al"]), "{input}");
        let after_add = state(&sim);
        *sim.trigger_runtime_mut_for_test() =
            save_codec::deserialize(&save_codec::serialize(sim.trigger_runtime()).unwrap())
                .unwrap();
        *sim.team_script_vm_mut().vm_mut() = save_codec::deserialize::<TeamScriptVm>(
            &save_codec::serialize(sim.team_script_vm().vm()).unwrap(),
        )
        .unwrap();
        assert_eq!(
            state(&sim),
            after_add,
            "{input}: retained attachments/membership through save"
        );
        let (_, remove_draws) = crate::sim::rng::trace_draws(|| {
            sim.team_remove_member_for_test(team, member, false, &rules);
        });
        assert!(add_draws.is_empty() && remove_draws.is_empty(), "{input}");
        let rng_after = &control["member_rng_after"];
        assert_eq!(
            sim.scenario_rng().native_state_hex(),
            rng_after["scenario"].as_str().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.main_rng().native_state_hex(),
            rng_after["main"].as_str().unwrap(),
            "{input}"
        );
        assert_eq!(
            sim.mapgen_rng().native_state_hex(),
            rng_after["mapgen"].as_str().unwrap(),
            "{input}"
        );
        actual.push(json!({"name":input["name"], "prior":prior, "after_add":after_add, "after_remove":state(&sim)}));
        expected.push(json!({"name":input["name"], "prior":native_state(&control["prior"]), "after_add":native_state(&control["after_add"]), "after_remove":native_state(&control["after_remove"])}));
        assert!(
            sim.pending_delete().is_empty(),
            "{input}: anchors prevent destructor admission"
        );
    }
    assert_eq!(
        actual, expected,
        "original AddMember6EA500 / RemoveMember6EA870 Tag histories"
    );
}
