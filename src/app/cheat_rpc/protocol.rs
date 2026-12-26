//! JSON-RPC 2.0 request parsing and method dispatch metadata.
//!
//! This module is pure: it maps bytes to a known method plus parameters, or to
//! a standard error. It never reads `Simulation` or touches the network.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use serde_json::{Value, json};

use crate::app::cheat_panel::CheatPanelAction;
use crate::app::cheat_panel::CheatToggle;
use crate::sim::skirmish_cheats::MAX_SPAWN_COUNT;

/// JSON-RPC 2.0 error codes used by this endpoint.
pub const PARSE_ERROR: i32 = -32700;
pub const INVALID_REQUEST: i32 = -32600;
pub const METHOD_NOT_FOUND: i32 = -32601;
pub const INVALID_PARAMS: i32 = -32602;
pub const SERVER_ERROR: i32 = -32000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcId {
    Number(i64),
    String(String),
    Null,
}

impl RpcId {
    fn from_value(value: &Value) -> Result<Self, RpcError> {
        match value {
            Value::Number(number) => number
                .as_i64()
                .map(Self::Number)
                .ok_or_else(|| RpcError::new(INVALID_REQUEST, "id must be an integer, string or null")),
            Value::String(text) => Ok(Self::String(text.clone())),
            Value::Null => Ok(Self::Null),
            _ => Err(RpcError::new(
                INVALID_REQUEST,
                "id must be an integer, string or null",
            )),
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Number(number) => json!(number),
            Self::String(text) => json!(text),
            Self::Null => Value::Null,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn to_value(&self) -> Value {
        json!({ "code": self.code, "message": self.message })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpcMethod {
    Capabilities,
    MatchGetState,
    MatchGetHouses,
    MatchGetEntities,
    MatchGetCatalog,
    CheatAddCredits,
    CheatSetCredits,
    CheatSpawn,
    CheatSetFlag,
    CheatTrainerAction,
}

impl RpcMethod {
    pub fn name(self) -> &'static str {
        match self {
            Self::Capabilities => "rpc.capabilities",
            Self::MatchGetState => "match.get_state",
            Self::MatchGetHouses => "match.get_houses",
            Self::MatchGetEntities => "match.get_entities",
            Self::MatchGetCatalog => "match.get_catalog",
            Self::CheatAddCredits => "cheat.add_credits",
            Self::CheatSetCredits => "cheat.set_credits",
            Self::CheatSpawn => "cheat.spawn",
            Self::CheatSetFlag => "cheat.set_flag",
            Self::CheatTrainerAction => "cheat.trainer_action",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "rpc.capabilities" => Self::Capabilities,
            "match.get_state" => Self::MatchGetState,
            "match.get_houses" => Self::MatchGetHouses,
            "match.get_entities" => Self::MatchGetEntities,
            "match.get_catalog" => Self::MatchGetCatalog,
            "cheat.add_credits" => Self::CheatAddCredits,
            "cheat.set_credits" => Self::CheatSetCredits,
            "cheat.spawn" => Self::CheatSpawn,
            "cheat.set_flag" => Self::CheatSetFlag,
            "cheat.trainer_action" => Self::CheatTrainerAction,
            _ => return None,
        })
    }

    /// Human- and LLM-readable method list with parameter shapes.
    pub fn capabilities() -> Value {
        let count_range = format!("1..={MAX_SPAWN_COUNT}");
        json!({
            "protocol": "jsonrpc-2.0",
            "methods": [
                { "name": "rpc.capabilities", "params": {} },
                { "name": "match.get_state", "params": {} },
                { "name": "match.get_houses", "params": {} },
                { "name": "match.get_entities", "params": { "owner": "optional house name or me", "category": "optional unit|infantry|aircraft|structure", "type_id": "optional", "limit": "optional 1..=500" } },
                { "name": "match.get_catalog", "params": { "category": "optional building|infantry|vehicle|ship|aircraft" } },
                { "name": "cheat.add_credits", "params": { "amount": "integer" } },
                { "name": "cheat.set_credits", "params": { "amount": "integer" } },
                { "name": "cheat.spawn", "params": { "type_id": "rules ID", "count": count_range, "x": "optional cell", "y": "optional cell", "house": "optional house name" } },
                { "name": "cheat.set_flag", "params": { "toggle": "toggle name", "on": "optional bool", "money_target": "optional integer" } },
                { "name": "cheat.trainer_action", "params": { "action": "heal_all|veteran_all|promote_selected|superweapons_ready|reveal_map_once" } }
            ]
        })
    }
}

/// A parsed call awaiting game-thread execution. The network thread only
/// constructs this value; it never dereferences `Simulation`.
pub struct RpcCall {
    pub id: RpcId,
    pub method: RpcMethod,
    pub params: Value,
    pub reply: mpsc::SyncSender<String>,
    /// Set by the worker thread when its reply deadline expires; the game
    /// thread skips cancelled calls instead of applying a stale write.
    pub cancelled: Arc<AtomicBool>,
}

impl RpcCall {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// Parse a request while preserving the caller's `id` for error responses.
/// Unparseable JSON or an invalid `id` yields [`RpcId::Null`].
pub fn parse_request_with_id(bytes: &[u8]) -> (RpcId, Result<(RpcMethod, Value), RpcError>) {
    let request: Value = match serde_json::from_slice(bytes) {
        Ok(request) => request,
        Err(_) => return (RpcId::Null, Err(RpcError::new(PARSE_ERROR, "parse error"))),
    };
    let Value::Object(map) = request else {
        return (
            RpcId::Null,
            Err(RpcError::new(INVALID_REQUEST, "request must be an object")),
        );
    };
    let id = match map.get("id") {
        Some(value) => match RpcId::from_value(value) {
            Ok(id) => id,
            Err(error) => return (RpcId::Null, Err(error)),
        },
        None => RpcId::Null,
    };
    let parsed = (|| {
        if map.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(RpcError::new(INVALID_REQUEST, "jsonrpc must be 2.0"));
        }
        if !map.contains_key("id") {
            return Err(RpcError::new(INVALID_REQUEST, "id is required"));
        }
        let method = map
            .get("method")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::new(INVALID_REQUEST, "method must be a string"))?;
        let method = RpcMethod::from_name(method)
            .ok_or_else(|| RpcError::new(METHOD_NOT_FOUND, format!("unknown method: {method}")))?;
        let params = map.get("params").cloned().unwrap_or_else(|| json!({}));
        if !params.is_object() {
            return Err(RpcError::new(INVALID_PARAMS, "params must be an object"));
        }
        Ok((method, params))
    })();
    (id, parsed)
}

pub fn parse_request(bytes: &[u8]) -> Result<(RpcId, RpcMethod, Value), RpcError> {
    let (id, parsed) = parse_request_with_id(bytes);
    parsed.map(|(method, params)| (id, method, params))
}

pub fn format_response(id: &RpcId, result: Result<Value, RpcError>) -> String {
    let body = match result {
        Ok(value) => json!({ "jsonrpc": "2.0", "id": id.to_value(), "result": value }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id.to_value(), "error": error.to_value() }),
    };
    body.to_string()
}

fn required_string(params: &Value, key: &str) -> Result<String, RpcError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("{key} must be a non-empty string")))
}

fn optional_string(params: &Value, key: &str) -> Result<Option<String>, RpcError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if !text.is_empty() => Ok(Some(text.clone())),
        _ => Err(RpcError::new(
            INVALID_PARAMS,
            format!("{key} must be a non-empty string"),
        )),
    }
}

fn required_i32(params: &Value, key: &str) -> Result<i32, RpcError> {
    params
        .get(key)
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("{key} must be an i32")))
}

fn required_count(params: &Value) -> Result<u16, RpcError> {
    match params.get("count") {
        None | Some(Value::Null) => Ok(1),
        Some(value) => value
            .as_u64()
            .and_then(|value| u16::try_from(value).ok())
            .filter(|count| (1..=MAX_SPAWN_COUNT).contains(count))
            .ok_or_else(|| {
                RpcError::new(
                    INVALID_PARAMS,
                    format!("count must be 1..={MAX_SPAWN_COUNT}"),
                )
            }),
    }
}

/// `cheat.spawn` coordinates, when present, dispatch to the recorded
/// `SkirmishCheat::SpawnAt` path instead of an immediate At Base trainer spawn.
pub fn spawn_cell(params: &Value) -> Result<Option<(u16, u16)>, RpcError> {
    let x = params.get("x");
    let y = params.get("y");
    match (x, y) {
        (None | Some(Value::Null), None | Some(Value::Null)) => Ok(None),
        (Some(x), Some(y)) => {
            let cell = (
                x.as_u64()
                    .and_then(|value| u16::try_from(value).ok())
                    .ok_or_else(|| RpcError::new(INVALID_PARAMS, "x must be a u16"))?,
                y.as_u64()
                    .and_then(|value| u16::try_from(value).ok())
                    .ok_or_else(|| RpcError::new(INVALID_PARAMS, "y must be a u16"))?,
            );
            Ok(Some(cell))
        }
        _ => Err(RpcError::new(
            INVALID_PARAMS,
            "x and y must be supplied together",
        )),
    }
}

pub fn cheat_toggle(name: &str) -> Option<CheatToggle> {
    Some(match name {
        "infinite_money" => CheatToggle::InfiniteMoney,
        "infinite_power" => CheatToggle::InfinitePower,
        "instant_build" => CheatToggle::InstantBuild,
        "build_anywhere" => CheatToggle::BuildAnywhere,
        "tech_all" => CheatToggle::TechAll,
        "tech_boost" => CheatToggle::TechBoost,
        "reveal_map" => CheatToggle::RevealMap,
        "invincible" => CheatToggle::Invincible,
        "instant_superweapons" => CheatToggle::InstantSuperweapons,
        _ => return None,
    })
}

pub fn trainer_action_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "heal_all" => "heal_all",
        "veteran_all" => "veteran_all",
        "promote_selected" => "promote_selected",
        "superweapons_ready" => "superweapons_ready",
        "reveal_map_once" => "reveal_map_once",
        _ => return None,
    })
}

/// Translate a write RPC into the exact same `CheatPanelAction` the local
/// panel emits, so both paths share one authority and one admission gate.
pub fn translate_action(method: RpcMethod, params: &Value) -> Result<CheatPanelAction, RpcError> {
    match method {
        RpcMethod::CheatAddCredits => {
            let amount = required_i32(params, "amount")?;
            if amount == 0 {
                return Err(RpcError::new(INVALID_PARAMS, "amount must be non-zero"));
            }
            Ok(CheatPanelAction::AddCredits(amount))
        }
        RpcMethod::CheatSetCredits => Ok(CheatPanelAction::SetCredits(required_i32(
            params, "amount",
        )?)),
        RpcMethod::CheatSpawn => {
            let type_id = required_string(params, "type_id")?;
            let count = required_count(params)?;
            let house = optional_string(params, "house")?;
            if spawn_cell(params)?.is_some() {
                // Handled by the recorded SpawnAt path in cheat_panel_runtime.
                return Err(RpcError::new(
                    INVALID_REQUEST,
                    "SpawnAtCell is executed directly",
                ));
            }
            Ok(CheatPanelAction::SpawnAtBase {
                type_id,
                count,
                target_house: house.clone(),
                target_label: house,
            })
        }
        RpcMethod::CheatSetFlag => {
            let name = required_string(params, "toggle")?;
            let toggle = cheat_toggle(&name)
                .ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("unknown toggle: {name}")))?;
            if let Some(on) = params.get("on")
                && !on.is_null()
                && !on.is_boolean()
            {
                return Err(RpcError::new(INVALID_PARAMS, "on must be a bool"));
            }
            let money_target = match params.get("money_target") {
                None | Some(Value::Null) => 50_000,
                Some(value) => value
                    .as_i64()
                    .and_then(|value| i32::try_from(value).ok())
                    .filter(|value| (0..=1_000_000_000).contains(value))
                    .ok_or_else(|| RpcError::new(INVALID_PARAMS, "money_target out of range"))?,
            };
            Ok(CheatPanelAction::ToggleFlag {
                toggle,
                money_target,
            })
        }
        RpcMethod::CheatTrainerAction => {
            let name = required_string(params, "action")?;
            let action = match trainer_action_name(&name) {
                Some("heal_all") => crate::sim::cheats::TrainerAction::HealAll,
                Some("veteran_all") => crate::sim::cheats::TrainerAction::VeteranAll,
                Some("promote_selected") => crate::sim::cheats::TrainerAction::PromoteSelected,
                Some("superweapons_ready") => crate::sim::cheats::TrainerAction::SuperweaponsReady,
                Some("reveal_map_once") => crate::sim::cheats::TrainerAction::RevealMapOnce,
                _ => {
                    return Err(RpcError::new(
                        INVALID_PARAMS,
                        format!("unknown trainer action: {name}"),
                    ));
                }
            };
            Ok(CheatPanelAction::Action(action))
        }
        _ => Err(RpcError::new(
            METHOD_NOT_FOUND,
            "method is not a cheat action",
        )),
    }
}
