//! Opt-in production boundary diagnostics. Never modifies the simulation,
//! the command queue, the policy, or any saved/hashed state.
use std::sync::OnceLock;
use serde_json::{Value, json};
use crate::sim::{command::{Command, CommandRefusal}, intern::InternedId, world::Simulation};
use super::ProductionCategory;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(||
        std::env::var("AUTOPLAY_P1_PRODUCTION_TRACE").ok().as_deref() == Some("1"))
}

pub(super) fn holder(sim: &Simulation, owner: InternedId, category: ProductionCategory) -> Value {
    let Some(f) = sim.production().factories().view(owner, category) else {
        return Value::Null;
    };
    json!({
        "product": f.object.map(|o| json!({
            "type_id": o.type_id.index(),
            "type": sim.interner().try_resolve(o.type_id),
            "entity": o.entity_id,
        })),
        "progress": f.progress, "queued": f.queue.len(), "balance": f.balance(),
        "suspended": f.suspended, "on_hold": f.on_hold, "complete": f.complete_object().is_some(),
    })
}

fn house(sim: &Simulation, owner: InternedId) -> Option<&str> {
    sim.interner().try_resolve(owner)
}

/// Board-side events deliberately do not imply native execution. The source
/// of a gate receipt can be an intent, a direct command, or automatic take.
pub(crate) fn board(sim: &Simulation, owner: InternedId, cmd: &Command, stage: &str) {
    let (action, requested_type, category) = match cmd {
        Command::QueueProduction { type_id } => ("begin", Some(type_id.index()), None),
        Command::PlaceReadyBuilding { type_id, .. } =>
            ("place", Some(type_id.index()), None),
        Command::PlaceProducedMobile { category } =>
            ("place", None, Some(*category)),
        _ => return,
    };
    if !enabled() { return; }
    log::info!("auto play: ap020_production_trace {}", json!({
        "schema": 1, "source": "board", "house": house(sim, owner),
        "tick": sim.session().tick(), "action": action, "stage": stage,
        "requested_type_id": requested_type, "category": category.map(|c| format!("{c:?}")),
    }));
}

/// Receipts from the real House begin/place owners, after their return.
/// `force` identifies the begin owner's forced path (including queue reissue),
/// not a fresh AutoPlay command. Before/after are actual held-object snapshots.
pub(super) fn native(
    sim: &Simulation, owner: InternedId, action: &str,
    requested_type: Option<&str>, category: Option<ProductionCategory>,
    force: bool, before: Value, outcome: &Result<(), CommandRefusal>,
) {
    let after = category.map_or(Value::Null, |c| holder(sim, owner, c));
    let refusal = outcome.as_ref().err().map(|reason| format!("{reason:?}"));
    log::info!("auto play: ap020_production_trace {}", json!({
        "schema": 1, "source": "native", "house": house(sim, owner),
        "tick": sim.session().tick(), "action": action,
        "stage": if outcome.is_ok() {"returned_ok"} else {"returned_err"},
        "requested_type": requested_type, "category": category.map(|c| format!("{c:?}")),
        "force": force, "refusal": refusal, "before": before, "after": after,
    }));
}
