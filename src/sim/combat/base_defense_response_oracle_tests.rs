//! Original executable values, replayed through the shared production owners.
//! Scope/provenance: tools/spatial_oracle/base_defense_response.md.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;
use serde_json::Value;

fn corpus() -> &'static Value {
    let rows = crate::test_fixture::json("tools/spatial_oracle/base_defense_response.json");
    assert_eq!(rows["schema_version"], 1);
    rows
}

fn signed(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn coord(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| signed(&value[axis]))
}

fn responder_id(value: &Value) -> u64 {
    value
        .as_u64()
        .unwrap_or_else(|| value.as_str().unwrap().parse().unwrap())
}

fn supplied_ini(input: &Value) -> IniFile {
    let mut text = String::new();
    for (section, keys) in input.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, raw) in keys.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", raw.as_str().unwrap()));
        }
    }
    IniFile::from_str(&text)
}

fn assert_response_rules(rules: &RuleSet, native: &Value) {
    let general = &rules.general;
    assert_eq!(
        general.computer_base_defense_response,
        signed(&native["computer_base_defense_response"])
    );
    assert_eq!(
        general.threat_per_occupant,
        signed(&native["threat_per_occupant"])
    );
    assert_eq!(
        general.suspend_priority,
        signed(&native["suspend_priority"])
    );
    assert_eq!(
        format!("{:016X}", general.base_defense_delay_minutes.to_bits()),
        native["base_defense_delay_bits"].as_str().unwrap()
    );
    assert_eq!(
        format!("{:016X}", general.suspend_delay_minutes.to_bits()),
        native["suspend_delay_bits"].as_str().unwrap()
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn native_base_response_retail_and_sequential_readers_match_original_fields() {
    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let native = corpus();
    let mut layers = RulesLayerStack::new(ini);
    let rules = RuleSet::from_rules_layers(&layers).unwrap();
    let physical = &native["physical"]["layers"][0]["output"];
    assert_response_rules(&rules, &physical["rules"]);
    for (name, output) in physical["types"].as_object().unwrap() {
        let object = rules.object(name).unwrap();
        assert_eq!(object.threat_posed, signed(&output["threat"]), "{name}");
        assert_eq!(
            ra2_speed_to_leptons_per_frame(object.speed),
            signed(&output["speed"]),
            "{name}"
        );
    }
    // The shared native fixture applies the type controls first, then the
    // AI/General controls. Each output retains all earlier live fields.
    for row in native["type_reader_controls"]
        .as_array()
        .unwrap()
        .iter()
        .chain(native["reader_controls"].as_array().unwrap())
    {
        layers.push(RulesLayerKind::Scenario, supplied_ini(&row["input"]));
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_response_rules(&rules, &row["output"]["rules"]);
        for (name, output) in row["output"]["types"].as_object().unwrap() {
            let object = rules.object(name).unwrap();
            assert_eq!(
                object.threat_posed,
                signed(&output["threat"]),
                "{}:{name}",
                row["layer"]
            );
            assert_eq!(
                ra2_speed_to_leptons_per_frame(object.speed),
                signed(&output["speed"]),
                "{}:{name}",
                row["layer"]
            );
            if let Some(bunker) = output["bunker"].as_i64() {
                assert_eq!(object.bunker, bunker != 0, "{}:{name}", row["layer"]);
            }
        }
    }
}

#[test]
fn native_base_response_speed_history_matches_original_type_speed() {
    let native = corpus();
    let rows = native["speed_history"].as_array().unwrap();
    assert_eq!(rows.len(), 27);
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=100\nSpeed=7\n",
    ));
    let mut compared = 0;
    for row in rows {
        let raw = row["raw"].as_str();
        // Native's scalar cache can contain an empty value. Both lexical
        // loaders omit it; that scalar-only control is outside this replay.
        if raw == Some("") {
            continue;
        }
        let text = raw.map_or_else(
            || "[MTNK]\nOther=1\n".to_owned(),
            |raw| format!("[MTNK]\nSpeed={raw}\n"),
        );
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(&text));
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(
            ra2_speed_to_leptons_per_frame(rules.object("MTNK").unwrap().speed),
            signed(&row["output"]["types"]["MTNK"]["speed"]),
            "{raw:?}"
        );
        compared += 1;
    }
    assert_eq!(compared, 26);
}

#[test]
fn native_base_response_scorer_matches_all_original_23_rows() {
    let native = corpus();
    let rows = native["scoring"].as_array().unwrap();
    assert_eq!(rows.len(), 23);
    for row in rows {
        let input = &row["input"];
        let facts = ThreatFacts {
            threat_posed: signed(&input["threat"]),
            speed_leptons_per_frame: signed(&input["speed"]),
            current_coord: coord(&input["current"]),
            attacker_coord: (!input["null_attacker"].as_bool().unwrap_or(false))
                .then(|| coord(&input["attacker"])),
            primary_range_leptons: signed(&input["range"]),
            existing_target: if input["target"] == "attacker" {
                ExistingTargetDisposition::RequestedAttacker
            } else {
                ExistingTargetDisposition::NoneOrUnarmed
            },
            in_non_base_defense_team: input["team_base_defense"].as_bool() == Some(false),
            mission_is_harvest: input["harvest"].as_bool().unwrap_or(false),
        };
        assert_eq!(
            evaluate_target_threat(facts),
            signed(&row["output"]),
            "{input}"
        );
    }
}

#[test]
fn native_base_response_recruitment_matches_original_intermediate_slots() {
    let native = corpus();
    let rows = native["selection"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let input = &row["input"];
        let mut selection = ResponseSelection::new(signed(&input["budget"]));
        for (entry, output) in input["entries"]
            .as_array()
            .unwrap()
            .iter()
            .zip(row["output"].as_array().unwrap())
        {
            let class = match entry[2].as_str().unwrap() {
                "infantry" => ResponderClass::Infantry,
                "unit" => ResponderClass::Unit,
                other => panic!("class {other}"),
            };
            selection.consider(
                entry[0].as_u64().unwrap(),
                signed(&entry[1]),
                class,
                input["victim_is_self_anchor"].as_bool().unwrap(),
            );
            assert_eq!(
                selection.remaining_budget,
                signed(&output["remaining"]),
                "{input}:{entry}"
            );
            assert_eq!(
                selection.minimum_score,
                signed(&output["minimum"]),
                "{input}:{entry}"
            );
            assert_eq!(
                selection
                    .responders
                    .iter()
                    .map(|entry| entry.entity_id)
                    .collect::<Vec<_>>(),
                output["ids"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(responder_id)
                    .collect::<Vec<_>>(),
                "{input}:{entry}"
            );
            assert_eq!(
                selection
                    .responders
                    .iter()
                    .map(|entry| entry.score)
                    .collect::<Vec<_>>(),
                output["scores"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(signed)
                    .collect::<Vec<_>>(),
                "{input}:{entry}"
            );
        }
    }
}

#[test]
fn native_base_response_sort_matches_original_pairwise_exchanges() {
    let native = corpus();
    let rows = native["sort"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let responders = row["input"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, score)| RankedResponder {
                entity_id: index as u64 + 1,
                score: signed(score),
            })
            .collect();
        let (_, ranked) = ResponseSelection {
            remaining_budget: 1,
            minimum_score: 0,
            responders,
        }
        .into_ranked();
        assert_eq!(
            ranked
                .iter()
                .map(|entry| entry.entity_id)
                .collect::<Vec<_>>(),
            row["ids"]
                .as_array()
                .unwrap()
                .iter()
                .map(responder_id)
                .collect::<Vec<_>>(),
            "{}",
            row["input"]
        );
        assert_eq!(
            ranked.iter().map(|entry| entry.score).collect::<Vec<_>>(),
            row["scores"]
                .as_array()
                .unwrap()
                .iter()
                .map(signed)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn native_base_response_live_threat_matches_representable_original_rows() {
    let native = corpus();
    let mut compared = 0;
    for row in native["threat_posed"].as_array().unwrap() {
        let input = &row["input"];
        let count = input["garrison_count"].as_i64().unwrap_or(0);
        // The corrupt/supplied i32MAX count is not a Rust occupant vector.
        // The native two-occupant/max-multiplier control covers wrapping.
        if count == i64::from(i32::MAX) {
            continue;
        }
        let structure = input["type"] == "NATBNK";
        let header = if structure {
            "[BuildingTypes]\n0=OWNER\n[VehicleTypes]\n0=LINK\n"
        } else {
            "[VehicleTypes]\n0=OWNER\n1=LINK\n"
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!("[General]\nThreatPerOccupant={}\n{header}[OWNER]\nStrength=100\nThreatPosed={}\n[LINK]\nStrength=100\nThreatPosed={}\n", input["threat_per_occupant"].as_i64().unwrap_or(5), signed(&input["own_threat"]), input["linked_threat"].as_i64().unwrap_or(0)))).unwrap();
        let mut owner = GameEntity::test_default(1, "OWNER", "House", 5, 5);
        owner.set_category_for_test(if structure {
            EntityCategory::Structure
        } else {
            EntityCategory::Unit
        });
        if count > 0 {
            for id in (0..count as u64).rev() {
                owner
                    .passenger_role_mut_for_test()
                    .occupants_mut()
                    .add_for_test(id + 10);
            }
        }
        let mut entities = EntityStore::new();
        if input["linked_threat"].is_number() {
            let mut links: crate::util::sparse::Sparse<vera20k_sim_world::sim::docking::bunker_link_state::BunkerLinks> =
                crate::util::sparse::Sparse::EMPTY;
            links.set_bunker_occupant_for_test(Some(2));
            entities.insert_with_bunker_for_test(owner, links);
        } else {
            entities.insert(owner);
        }
        entities.insert(GameEntity::test_default(2, "LINK", "House", 5, 5));
        let object = if input["null_type"].as_bool().unwrap_or(false) {
            None
        } else {
            rules.object("OWNER")
        };
        assert_eq!(
            live_threat_posed(entities.get(1).unwrap(), object, &entities, &rules, &test_interner()),
            signed(&row["output"]),
            "{input}"
        );
        compared += 1;
    }
    assert_eq!(compared, 10);
}
