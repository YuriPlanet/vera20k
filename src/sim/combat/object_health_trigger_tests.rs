//! Original Object5F5390 controls at explicitly supplied Tag/virtual sinks.
//! These compare the shared body, not complete Tag actions or a death world.

use super::*;

fn damage_corpus() -> &'static Value {
    let native = crate::test_fixture::json("tools/spatial_oracle/trigger_damage_events.json");
    assert_eq!(native["receiver_rng"]["unchanged"], true);
    assert_eq!(
        native["receiver_rng"]["full_seed31"],
        native["receiver_rng"]["full_after"]
    );
    native
}

fn live(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    strength: &Cell<i32>,
    tag: &Cell<bool>,
) -> Value {
    json!({
        "health": entity.health.current(),
        "alive": u8::from(status.is_object_alive()),
        "strength": strength.get(),
        "attached_tag": tag.get(),
    })
}

fn virtual_slot(callback: HealthCallback) -> &'static str {
    match callback {
        HealthCallback::Changed => "148",
        HealthCallback::Kill => "0E0",
        HealthCallback::Destroy => "0DC",
        HealthCallback::Tag { .. } => unreachable!(),
    }
}

// Native pointers and Rust fixture identities share presence/target roles;
// their numeric addresses are not a gameplay value this scalar host exposes.
fn normalized_virtuals(output: &Value) -> Value {
    let mut calls = output["callbacks"].clone();
    for call in calls.as_array_mut().unwrap() {
        if call["slot"] == "0E0" {
            call["argument"] = json!(i64::from(call["argument"].as_u64().unwrap() != 0));
        }
    }
    calls
}

fn normalized_tags(output: &Value) -> Value {
    json!(
        output["tag_calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|call| json!({
                "kind": call["kind"], "source": call["source"].as_u64().unwrap() != 0,
                "health": call["health"], "alive": call["alive"],
            }))
            .collect::<Vec<_>>()
    )
}

#[test]
fn techno_post_object_anger_delta_matches_original_executed_fragment() {
    let native = damage_corpus();
    let rows = native["techno_anger_controls"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let input = &row["input"];
        //Original701DFD..701E68 stops at the actual House504790 entry.
        //Its PC53/chop intermediate is significant (51/100*700 gives356).
        //The House node update itself retains its separate existing owner.
        let actual = super::super::super::receiver_anger_delta(
            input["damage_packet"].as_i64().unwrap() as i32,
            input["strength"].as_i64().unwrap() as i32,
            input["cost"].as_i64().unwrap() as i32,
        );
        assert_eq!(
            actual,
            row["output"]["delta"].as_i64().unwrap() as i32,
            "{}",
            row["name"]
        );
    }
}

// Stock gamemd's tag tail; Ares replaces it (hook 0x5F57B5,
// trigger_runtime_ares_tests).
#[test]
fn object_threshold_and_first_damage_order_matches_original_eighteen_controls() {
    let native = damage_corpus();
    let rows = native["receiver_controls"].as_array().unwrap();
    assert_eq!(rows.len(), 18);
    for row in rows {
        let input = &row["input"];
        let output = &row["output"];
        // Stock rows pin native; the NPatch boundary is covered by
        // `npatch_exact_yellow_hit_crosses_once`.
        let mut entity = GameEntity::test_default(1, "X", "Owner", 2, 2);
        entity
            .health
            .set_for_test(input["current"].as_i64().unwrap() as i32);
        let mut status = crate::sim::entity_store::HotStatus::default();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(input["alive"] == 1);
        let strength = Cell::new(input["strength"].as_i64().unwrap() as i32);
        let attached = input["tag_context"]["tag"].as_bool().unwrap();
        let source = input["tag_context"]["source"].as_bool().unwrap();
        let mut virtuals = Vec::new();
        let mut tags = Vec::new();
        let callback = |entity: &mut GameEntity,
                        status: &mut crate::sim::entity_store::HotStatus,
                        callback: HealthCallback| {
            if let HealthCallback::Tag { kind, with_source } = callback {
                if attached {
                    tags.push(json!({"kind":kind, "source":with_source,
                        "health":entity.health.current(), "alive":u8::from(status.is_object_alive())}));
                }
            } else {
                observe_virtual(
                    entity,
                    status,
                    callback,
                    input["callback"].as_str().unwrap(),
                    i64::from(source),
                    &mut virtuals,
                );
            }
        };
        let mut host = LocalHealthHost {
            entity: &mut entity,
            status: &mut status,
            strength: &strength,
            npatch: false,
            callback,
        };
        let mut packet = input["damage"].as_i64().unwrap() as i32;
        let admitted = packet != 0;
        let (result, draws) = crate::sim::rng::trace_draws(|| {
            commit(
                &mut host,
                &mut packet,
                strength.get(),
                admitted,
                input["kind"] == "building" && input["can_c4"] == false,
                0.25,
                source,
                false,
            )
        });
        drop(host);
        assert_eq!(
            entity.health.current(),
            output["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
        // Object::receive_damage never touches EntityStore's EstimatedHealth column.
        assert_eq!(output["estimated"].as_i64().unwrap() as i32, -987654321);
        assert_eq!(packet, output["damage_packet"].as_i64().unwrap() as i32);
        assert_eq!(
            result as i32,
            output["result"].as_i64().unwrap() as i32,
            "{}",
            row["name"]
        );
        assert_eq!(
            u8::from(status.is_object_alive()),
            output["alive"].as_u64().unwrap() as u8
        );
        assert_eq!(json!(tags), normalized_tags(output), "{}", row["name"]);
        assert_eq!(
            json!(virtuals),
            normalized_virtuals(output),
            "{}",
            row["name"]
        );
        assert_eq!(row["observed_rng_detach_entries"], json!([]));
        assert!(draws.is_empty(), "the supplied callback sinks spend no RNG");
    }
}

// Stock gamemd's tag tail; Ares replaces it (hook 0x5F57B5,
// trigger_runtime_ares_tests).
#[test]
fn object_live_reads_and_callback_returns_match_original_twenty_three_mutations() {
    let native = damage_corpus();
    let rows = native["mutation_controls"].as_array().unwrap();
    assert_eq!(rows.len(), 23);
    for row in rows {
        let input = &row["native_receiver"]["input"];
        let output = &row["native_receiver"]["output"];
        let controlled = &row["controlled_input"];
        let mut entity = GameEntity::test_default(1, "X", "Owner", 2, 2);
        entity
            .health
            .set_for_test(input["current"].as_i64().unwrap() as i32);
        let mut status = crate::sim::entity_store::HotStatus::default();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(input["alive"] == 1);
        let strength = Cell::new(input["strength"].as_i64().unwrap() as i32);
        let attached = Cell::new(input["tag_context"]["tag"].as_bool().unwrap());
        let source = input["tag_context"]["source"].as_bool().unwrap();
        let mode = controlled["callback"].as_str().unwrap();
        let mutation = row["mutations_applied"].as_array().unwrap().first();
        let mut mutated = false;
        let mut virtuals = Vec::new();
        let mut tags = Vec::new();
        let mut returns = Vec::new();
        let callback = |entity: &mut GameEntity,
                        status: &mut crate::sim::entity_store::HotStatus,
                        callback: HealthCallback| {
            let identity = if let HealthCallback::Tag { kind, with_source } = callback {
                if !attached.get() {
                    return;
                }
                tags.push(json!({"kind":kind, "source":with_source,
                    "health":entity.health.current(), "alive":u8::from(status.is_object_alive())}));
                json!({"family":"tag", "kind":kind, "source":with_source})
            } else {
                observe_virtual(entity, status, callback, mode, i64::from(source), &mut virtuals);
                json!({"family":"virtual", "slot":virtual_slot(callback)})
            };
            let mut returned = identity.clone();
            returned["live"] = live(entity, *status, &strength, &attached);
            returns.push(returned);
            //Map the declared native return PC to its recorded callee identity.
            //Expected event order never drives the Rust function's dispatch.
            if let Some(mutation) = mutation
                && !mutated
            {
                let at = &mutation["after_return"];
                let matches = identity["family"] == at["family"]
                    && if identity["family"] == "tag" {
                        identity["kind"] == at["kind"]
                            && identity["source"].as_bool().unwrap()
                                == (at["source"].as_u64().unwrap() != 0)
                    } else {
                        identity["slot"] == at["slot"]
                    };
                if matches {
                    let writes = &mutation["requested_writes"];
                    if let Some(hp) = writes["health"].as_i64() {
                        entity.health.set_for_test(hp as i32);
                    }
                    if let Some(value) = writes["alive"].as_bool() {
                        status.lifecycle_mut_for_test().set_object_alive_for_test(value);
                    }
                    if let Some(value) = writes["strength"].as_i64() {
                        strength.set(value as i32);
                    }
                    if let Some(value) = writes["attached_tag"].as_bool() {
                        attached.set(value);
                    }
                    mutated = true;
                }
            }
        };
        let mut host = LocalHealthHost {
            entity: &mut entity,
            status: &mut status,
            strength: &strength,
            npatch: false,
            callback,
        };
        let mut packet = input["damage"].as_i64().unwrap() as i32;
        let (result, draws) = crate::sim::rng::trace_draws(|| {
            commit(
                &mut host,
                &mut packet,
                strength.get(),
                true,
                false,
                0.25,
                source,
                false,
            )
        });
        drop(host);
        let expected_returns = row["ordered_returns"].as_array().unwrap().iter().map(|ret| {
            let mut value = if ret["family"] == "tag" {
                json!({"family":"tag", "kind":ret["kind"], "source":ret["source"].as_u64().unwrap() != 0})
            } else { json!({"family":"virtual", "slot":ret["slot"]}) };
            value["live"] = ret["live"].clone();
            value
        }).collect::<Vec<_>>();
        assert_eq!(json!(returns), json!(expected_returns), "{}", row["name"]);
        assert_eq!(mutated, mutation.is_some(), "{}", row["name"]);
        assert_eq!(
            live(&entity, status, &strength, &attached),
            row["final_live"],
            "{}",
            row["name"]
        );
        assert_eq!(
            result as i32,
            output["result"].as_i64().unwrap() as i32,
            "{}",
            row["name"]
        );
        assert_eq!(packet, output["damage_packet"].as_i64().unwrap() as i32);
        assert_eq!(output["estimated"].as_i64().unwrap() as i32, -987654321);
        assert_eq!(json!(tags), normalized_tags(output), "{}", row["name"]);
        assert_eq!(
            json!(virtuals),
            normalized_virtuals(output),
            "{}",
            row["name"]
        );
        assert_eq!(row["rng_detach_calls"], json!([]));
        assert!(draws.is_empty());
    }
}
