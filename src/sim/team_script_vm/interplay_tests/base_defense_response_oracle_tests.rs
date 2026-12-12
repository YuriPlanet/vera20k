//! Team-script tests moved from `sim/combat/base_defense_response_oracle_tests.rs`.

use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::game_entity::GameEntity;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;
use serde_json::Value;

fn install_supplied_base_defense_team(sim: &mut Simulation, member: u64) {
    use crate::rules::object_type::ObjectCategory;
    use crate::rules::team_ai_ini::TeamAiDefinitionSource;
    use crate::sim::team_script_vm::{
        TeamMemberTypeIdentity, TeamScriptDefinition, TeamScriptMember, TeamTaskForceDefinition,
        TeamTaskForceEntry, TeamTypeDefinition,
    };
    let entity = sim.entities().get(member).unwrap();
    let owner = entity.owner();
    let member_type = TeamMemberTypeIdentity {
        category: ObjectCategory::Vehicle,
        id: entity.type_ref(),
    };
    let name = sim
        .interner_mut_for_test()
        .intern(&format!("CORPUS_TEAM_{member}"));
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: name,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: Vec::new(),
        });
    sim.team_script_vm_mut()
        .vm_mut()
        .register_task_force(TeamTaskForceDefinition {
            id: name,
            source: TeamAiDefinitionSource::FixedAimd,
            group: -1,
            entries: vec![TeamTaskForceEntry {
                member_type,
                count: 1,
            }],
        });
    sim.team_script_vm_mut()
        .vm_mut()
        .register_team_type(TeamTypeDefinition {
            id: name,
            script_id: name,
            task_force_id: name,
            priority: 0,
            is_base_defense: true,
            suicide: false,
            aggressive: false,
            combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
            base_zone_relation_enforced: false,
            transport_crossing_required: false,
        });
    sim.team_script_vm_mut().vm_mut().create_team_from_type(
        owner,
        name,
        &[TeamScriptMember {
            entity_id: member,
            member_type,
        }],
        0,
    );
}

/// Supplied selected-list seam into the actual production transaction. This
/// deliberately excludes the native stack's nonzero initial accumulator and
/// a non-Foot attacker flag: full708080 initializes the former to0 and this
/// caller's attacker is Infantry/Unit. It also excludes the timer's stale
/// auxiliary stack word, which Rust's timer does not consume.
#[test]
fn native_base_response_dispatch_matches_14_represented_original_tails() {
    use crate::sim::combat::Health;
    use crate::sim::rng::{SimRng, trace_draws};
    use crate::sim::timer::CdTimer;
    let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
    else {
        return;
    };
    let base_delay = rules.general.base_defense_delay_minutes;
    let native = corpus();
    let mut compared = 0;
    for row in native["dispatch"].as_array().unwrap() {
        let input = &row["input"];
        if input.get("initial_assigned").is_some() || input.get("attacker_flags").is_some() {
            continue;
        }
        let name = input["name"].as_str().unwrap();
        rules.general.base_defense_delay_minutes = base_delay;
        if let Some(bits) = input["delay_bits"].as_str() {
            rules.general.base_defense_delay_minutes =
                f64::from_bits(u64::from_str_radix(bits, 16).unwrap());
        }
        let mut sim = Simulation::new();
        crate::sim::team_script_vm::attach(&mut sim);
        sim.session_mut_for_test().set_binary_frame_for_test(41);
        let owner = sim.interner_mut_for_test().intern("Receiver");
        let enemy = sim.interner_mut_for_test().intern("Enemy");
        let mut ids = std::collections::BTreeMap::new();
        let mut actors = vec![("victim", "HARV", owner), ("attacker", "HTNK", enemy)];
        for object in input["objects"].as_array().unwrap() {
            actors.push((
                object[0].as_str().unwrap(),
                object[1].as_str().unwrap(),
                owner,
            ));
            assert_eq!(
                rules
                    .object(object[1].as_str().unwrap())
                    .unwrap()
                    .threat_posed,
                signed(&object[2]),
                "physical type threat: {name}"
            );
        }
        for (index, (label, type_name, house)) in actors.into_iter().enumerate() {
            let id = index as u64 + 1;
            ids.insert(label, id);
            let type_id = sim.interner_mut_for_test().intern(type_name);
            let category = if type_name == "E1" {
                EntityCategory::Infantry
            } else {
                EntityCategory::Unit
            };
            let (mut actor, hot) = GameEntity::new_at_frame_zero_for_test(
                id,
                5,
                5,
                0,
                0,
                house,
                Health::new(100),
                type_id,
                category,
                0,
                0,
                category != EntityCategory::Infantry,
            );
            if category == EntityCategory::Infantry {
                actor.mission_leaf.set_infantry_doing_verified(-1).unwrap();
            }
            let actor_id = actor.stable_id();
            sim.entities_mut_for_test().insert_pair((actor, hot));
            sim.entities_mut_for_test()
                .passive_scan_mut_for_test(actor_id)
                .unwrap()
                .set_passively_acquired_target_for_test(true);
        }
        for label in input["base_defense_team"].as_array().into_iter().flatten() {
            install_supplied_base_defense_team(&mut sim, ids[label.as_str().unwrap()]);
        }
        *sim.scenario_rng_mut_for_test() = SimRng::new(input["seed"].as_u64().unwrap());
        assert_eq!(
            sim.scenario_rng().native_state_hex(),
            row["rng_before"],
            "{name}"
        );
        let responders = input["selected"]
            .as_array()
            .unwrap()
            .iter()
            .zip(input["scores"].as_array().unwrap())
            .map(|(label, score)| (ids[label.as_str().unwrap()], signed(score)))
            .collect();
        let (assigned, draws) = trace_draws(|| {
            let assigned = sim.dispatch_base_defense_responders_for_test(
                &rules,
                signed(&input["budget"]),
                responders,
                ids["victim"],
                ids["attacker"],
            );
            sim.apply_call_follow_ups_for_test(&rules);
            assigned
        });
        assert_eq!(assigned, signed(&row["assigned"]), "{name}");
        assert_eq!(
            sim.scenario_rng().native_state_hex(),
            row["rng_after"],
            "{name}"
        );
        let native_draws: Vec<_> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event.get("raw_draw").is_some())
            .collect();
        assert_eq!(draws.len(), native_draws.len(), "{name}");
        for (draw, native) in draws.iter().zip(native_draws) {
            assert_eq!(draw["value"], native["raw_draw"], "{name}");
            assert_eq!(draw["before_indices"], native["indices"], "{name}");
        }
        let cooldown = &row["cooldown"];
        assert_eq!(
            sim.entities()
                .get(ids["attacker"])
                .unwrap()
                .base_defense_cooldown_for_test(),
            CdTimer::from_raw(signed(&cooldown[0]), signed(&cooldown[2])),
            "{name}"
        );
        for (label, state) in row["final"].as_object().unwrap() {
            let (actor, actor_hot) = sim.entities().get_with_hot(ids[label.as_str()]).unwrap();
            assert_eq!(
                actor_hot.mission().queued().raw(),
                signed(&state["queue"]),
                "{name}:{label}"
            );
            let target = |value: &Value| {
                (value != "null").then(|| TargetKind::Entity(ids[value.as_str().unwrap()]))
            };
            assert_eq!(
                actor.archive_target(),
                target(&state["archive"]),
                "{name}:{label}"
            );
            assert_eq!(
                sim.entities().attack_target_of(actor.stable_id()),
                target(&state["target"]),
                "{name}:{label}"
            );
            assert_eq!(
                sim.entities()
                    .passive_scan(actor.stable_id())
                    .unwrap()
                    .acquired(),
                state["passive"] != 0,
                "{name}:{label}"
            );
            if let Some(doing) = state["doing"].as_i64() {
                assert_eq!(
                    i64::from(actor.mission_leaf.as_infantry().unwrap().doing()),
                    doing,
                    "{name}:{label}"
                );
            }
        }
        compared += 1;
    }
    assert_eq!(compared, 14);
}

fn corpus() -> &'static Value {
    let rows = crate::test_fixture::json("tools/spatial_oracle/base_defense_response.json");
    assert_eq!(rows["schema_version"], 1);
    rows
}

fn signed(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}
