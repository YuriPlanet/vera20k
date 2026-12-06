//! Optional headless economy samples. Never feeds back into AutoPlay or replay.
use vera20k_core::rules::ruleset::RuleSet;
use vera20k_core::sim::control::observation::Observation;
use vera20k_core::sim::intern::InternedId;
use vera20k_core::sim::production::{
    ProductionCategory, producer_candidates_for_owner_category,
};
use vera20k_core::sim::world::Simulation;
use serde_json::{Value, json};

pub(super) fn start(sim: &Simulation, local: InternedId, progress: u64, ticks: u64) {
    println!("autoplay-match: economy_receipt {}", json!({
        "schema": 1, "house": sim.interner().resolve(local),
        "progress": progress, "requested_ticks": ticks,
    }));
}

pub(super) fn sample(sim: &Simulation, rules: &RuleSet, local: InternedId, tick: u64) {
    let obs = Observation::new(sim, local);
    let owner = sim.interner().resolve(local);
    let spent = sim.houses().get(&local).map_or(0, |h| h.economy().spent_credits());
    use ProductionCategory::*;
    // The native producer-focus list counts structures, not independent
    // production queues and not type-specific online/CanBuild admission.
    // Building and Defense share the same focus candidates.
    let yards = producer_candidates_for_owner_category(
        sim.entities(), rules, owner, Building, true, sim.interner()).len();
    let lines: Vec<Value> = [Building, Defense, Infantry, Vehicle, Aircraft, Ship]
        .into_iter().map(|category| {
            let focus = if matches!(category, Building | Defense) { yards } else {
                producer_candidates_for_owner_category(
                    sim.entities(), rules, owner, category, true, sim.interner()).len()
            };
            let holder = sim.production().factories().view(local, category).map(|f| {
                let product = f.object.map(|o| json!({
                    "type": sim.interner().resolve(o.type_id), "entity": o.entity_id,
                }));
                json!({
                    "product": product, "progress": f.progress, "balance": f.balance(),
                    "queued": f.queue.len(), "on_hold": f.on_hold, "suspended": f.suspended,
                    "running": f.is_running(), "complete": f.complete_object().is_some(),
                })
            });
            json!({
                "category": format!("{category:?}"),
                "focus_candidates": focus, "holder": holder,
            })
        }).collect();
    println!("autoplay-match: economy_sample {}", json!({
        "tick": tick, "credits": obs.credits(), "spent": spent, "earned": obs.earned(),
        "power_output": obs.power_output(), "power_drain": obs.power_drain(),
        "power_balance": obs.power_balance(), "lines": lines,
    }));
}
