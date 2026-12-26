//! Read-only match queries for the offline cheat RPC endpoint.
//!
//! Every function here takes `&Simulation` (or `&RuleSet`) from the game
//! thread. Nothing in this module mutates authoritative state, and it uses
//! only the simulation's public read accessors (no telemetry feature gate).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::app::cheat_rpc::protocol::{INVALID_PARAMS, RpcError};
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

const DEFAULT_ENTITY_LIMIT: usize = 200;
const MAX_ENTITY_LIMIT: usize = 500;
const MAX_ROSTER_TYPES: usize = 32;

fn category_name(category: EntityCategory) -> &'static str {
    match category {
        EntityCategory::Unit => "unit",
        EntityCategory::Infantry => "infantry",
        EntityCategory::Structure => "structure",
        EntityCategory::Aircraft => "aircraft",
    }
}

fn parse_category(value: &str) -> Option<EntityCategory> {
    Some(match value {
        "unit" => EntityCategory::Unit,
        "infantry" => EntityCategory::Infantry,
        "structure" => EntityCategory::Structure,
        "aircraft" => EntityCategory::Aircraft,
        _ => return None,
    })
}

fn house_rows(sim: &Simulation) -> Vec<Value> {
    let mut counts: BTreeMap<crate::sim::intern::InternedId, [u32; 4]> = BTreeMap::new();
    let mut rosters: BTreeMap<crate::sim::intern::InternedId, BTreeMap<String, u32>> =
        BTreeMap::new();
    for entity in sim.entities().values() {
        let entry = counts.entry(entity.owner()).or_default();
        let bucket = match entity.category() {
            EntityCategory::Unit => 0,
            EntityCategory::Infantry => 1,
            EntityCategory::Structure => 2,
            EntityCategory::Aircraft => 3,
        };
        entry[bucket] = entry[bucket].saturating_add(1);
        *rosters
            .entry(entity.owner())
            .or_default()
            .entry(sim.resolve(entity.type_ref()).to_owned())
            .or_default() += 1;
    }
    sim.houses()
        .iter()
        .map(|(owner, house)| {
            let count = counts.get(owner).copied().unwrap_or_default();
            let power = sim.power_states().get(owner);
            let mut roster: Vec<(&String, &u32)> = rosters
                .get(owner)
                .map(|rows| rows.iter().collect())
                .unwrap_or_default();
            roster.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            roster.truncate(MAX_ROSTER_TYPES);
            roster.sort_by(|a, b| a.0.cmp(b.0));
            let roster: Vec<Value> = roster
                .into_iter()
                .map(|(type_id, count)| json!({ "type_id": type_id, "count": count }))
                .collect();
            json!({
                "name": sim.house_display_name(*owner),
                "side_index": house.side_index(),
                "difficulty": match house.difficulty() {
                    crate::sim::house_state::HouseDifficulty::Hard => "hard",
                    crate::sim::house_state::HouseDifficulty::Normal => "normal",
                    crate::sim::house_state::HouseDifficulty::Easy => "easy",
                },
                "is_human": house.is_human(),
                "credits": house.economy().credits(),
                "spent": house.economy().spent_credits(),
                "score": house.economy().score(),
                "defeated": house.is_defeated(),
                "power_output": power.map_or(0, |p| p.total_output()),
                "power_drain": power.map_or(0, |p| p.total_drain()),
                "low_power": power.is_some_and(|p| p.is_low_power()),
                "counts": {
                    "unit": count[0],
                    "infantry": count[1],
                    "structure": count[2],
                    "aircraft": count[3],
                },
                "roster": roster,
            })
        })
        .collect()
}

pub fn match_state(sim: &Simulation) -> Value {
    let local = sim.session().current_house();
    let selected: Vec<Value> = local
        .map(|owner| {
            sim.entities()
                .selected_ids()
                .filter_map(|id| sim.entities().get_with_status(id))
                .filter(|(entity, status)| {
                    entity.owner() == owner
                        && status.is_object_alive()
                        && !status.is_dying()
                        && entity.category() != EntityCategory::Structure
                })
                .map(|(entity, _)| {
                    json!({
                        "type_id": sim.resolve(entity.type_ref()),
                        "x": entity.position.rx(),
                        "y": entity.position.ry(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "tick": sim.session().tick(),
        "map_width": sim.session().map_width(),
        "map_height": sim.session().map_height(),
        "entities_total": sim.entities().len(),
        "local_player": local.map(|owner| sim.house_display_name(owner)),
        "houses": house_rows(sim),
        "selected": selected,
    })
}

pub fn match_houses(sim: &Simulation) -> Value {
    json!({ "houses": house_rows(sim) })
}

pub fn match_entities(sim: &Simulation, params: &Value) -> Result<Value, RpcError> {
    let owner = match params.get("owner") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) if name.eq_ignore_ascii_case("me") => {
            sim.session()
                .current_house()
                .map(|id| sim.house_display_name(id).to_owned())
        }
        Some(Value::String(name)) if !name.is_empty() => Some(name.clone()),
        _ => {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "owner must be a non-empty string or me",
            ));
        }
    };
    let category = match params.get("category") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(parse_category(name).ok_or_else(|| {
            RpcError::new(INVALID_PARAMS, "category must be unit|infantry|structure|aircraft")
        })?),
        _ => {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "category must be a string",
            ));
        }
    };
    let type_id = match params.get("type_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) if !name.is_empty() => Some(name.to_ascii_uppercase()),
        _ => {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "type_id must be a non-empty string",
            ));
        }
    };
    let limit = match params.get("limit") {
        None | Some(Value::Null) => DEFAULT_ENTITY_LIMIT,
        Some(value) => value
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .filter(|value| *value > 0 && *value <= MAX_ENTITY_LIMIT)
            .ok_or_else(|| {
                RpcError::new(
                    INVALID_PARAMS,
                    format!("limit must be 1..={MAX_ENTITY_LIMIT}"),
                )
            })?,
    };
    let mut entities = Vec::new();
    for entity in sim.entities().values() {
        if entities.len() == limit {
            break;
        }
        let name = sim.house_display_name(entity.owner());
        if owner
            .as_deref()
            .is_some_and(|wanted| !wanted.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let entity_category = entity.category();
        if category.is_some_and(|wanted| wanted != entity_category) {
            continue;
        }
        let resolved = sim.resolve(entity.type_ref());
        if type_id
            .as_deref()
            .is_some_and(|wanted| wanted != resolved.to_ascii_uppercase())
        {
            continue;
        }
        entities.push(json!({
            "type_id": resolved,
            "category": category_name(entity_category),
            "owner": name,
            "x": entity.position.rx(),
            "y": entity.position.ry(),
            "z": entity.position.z(),
        }));
    }
    Ok(json!({ "entities": entities, "returned": entities.len(), "limit": limit }))
}

pub fn match_catalog(rules: &RuleSet, params: &Value) -> Result<Value, RpcError> {
    let wanted = match params.get("category") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.to_ascii_lowercase()),
        _ => {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "category must be a string",
            ));
        }
    };
    let mut entries = Vec::new();
    for category in [
        ObjectCategory::Vehicle,
        ObjectCategory::Infantry,
        ObjectCategory::Aircraft,
        ObjectCategory::Building,
    ] {
        let group = match category {
            ObjectCategory::Vehicle => "vehicle",
            ObjectCategory::Infantry => "infantry",
            ObjectCategory::Aircraft => "aircraft",
            ObjectCategory::Building => "building",
        };
        if wanted.as_deref().is_some_and(|wanted| wanted != group)
            && !(wanted.as_deref() == Some("ship") && group == "vehicle")
        {
            continue;
        }
        for id in rules.type_array_ids(category) {
            let Some(object) = rules.object_in_category(category, id) else {
                continue;
            };
            if object.strength <= 0 {
                continue;
            }
            let group = if group == "vehicle"
                && (object.naval || matches!(object.speed_type, SpeedType::Float))
            {
                "ship"
            } else {
                group
            };
            if wanted.as_deref().is_some_and(|wanted| wanted != group) {
                continue;
            }
            entries.push(json!({
                "type_id": object.id,
                "category": group,
                "name": object.name,
            }));
        }
    }
    Ok(json!({ "catalog": entries, "count": entries.len() }))
}
