//! Capability supply audit. Reuse the exact census coverage contribution,
//! then project it through the existing readiness and squad owners.
//! Held products and proposals are evidence, never credited as live supply.
use serde_json::{Value, json};
use crate::rules::ruleset::RuleSet;
use crate::rules::object_type::ObjectType;
use crate::rules::unit_role::{ROLES, ROLE_FLOOR, RoleTable};
use crate::sim::control::{brain::Outbox, intent::Intent, observation::Observation};
use crate::sim::production::{ProductionCategory, category_for_object};
use super::{AssistBrain, census::{Slot, Unit}, squads::Role as SquadRole};

type Coverage = [u32; ROLES.len()];

fn add_mask(counts: &mut Coverage, mask: u8) {
    for role in ROLES {
        if mask & (1u8 << role.index()) != 0 {
            counts[role.index()] = counts[role.index()].saturating_add(1);
        }
    }
}

fn mobile(category: ProductionCategory) -> bool {
    matches!(category, ProductionCategory::Infantry | ProductionCategory::Vehicle
        | ProductionCategory::Aircraft | ProductionCategory::Ship)
}

/// Static profile, not a forecast of readiness or actual gunner loadout.
fn potential(roles: &RoleTable, rules: &RuleSet, ty: &ObjectType) -> Value {
    if !super::orders::is_combat_unit(rules, ty) {
        return json!({"status": "not_combat", "mask": null});
    }
    if ty.gunner {
        return json!({"status": "dynamic_gunner", "mask": null});
    }
    let Some(profile) = roles.profile(&ty.id) else {
        return json!({"status": "no_profile", "mask": null});
    };
    let mut mask = 0u8;
    for role in ROLES {
        if profile.weights.get(role) >= ROLE_FLOOR {
            mask |= 1u8 << role.index();
        }
    }
    json!({"status": "static_profile", "mask": mask})
}

fn eligible(brain: &AssistBrain, role: SquadRole, unit: &Unit) -> bool {
    let census = &brain.census;
    match role {
        // Current roster eligibility, not a new spatial recruitment pass.
        SquadRole::Defend => census.available(unit) && !census.detached.contains(&unit.entity_id),
        SquadRole::Scout => census.available(unit) && !census.detached.contains(&unit.entity_id)
            && unit.traits.scout && !census.elites.contains(&unit.entity_id),
        SquadRole::Harass => census.main_available(unit)
            && matches!(unit.slot, Slot::Infantry | Slot::Vehicle),
        SquadRole::Attack => census.main_available(unit),
    }
}

pub(super) fn sample(brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>) {
    let (Some(roles), Some(records)) = (brain.roles.as_ref(), brain.census.role_sample.as_ref())
        else { return; };
    let census = &brain.census;
    let mut sampled = [0u32; ROLES.len()];
    let mut available = [0u32; ROLES.len()];
    let mut main = [0u32; ROLES.len()];
    let squads = brain.squads.all();
    let mut roster_counts = vec![0usize; squads.len()];
    let mut squad_coverage = vec![[0u32; ROLES.len()]; squads.len()];
    let mut missing_actors = 0usize;
    // Iterate the actual contribution records, never recompute their weapon
    // masks (in particular IFV and active-gunner exceptions).
    for &(actor, mask) in records {
        add_mask(&mut sampled, mask);
        let Some(unit) = census.unit(actor) else { missing_actors += 1; continue; };
        if census.available(unit) { add_mask(&mut available, mask); }
        if census.main_available(unit) { add_mask(&mut main, mask); }
        for (i, squad) in squads.iter().enumerate() {
            if squad.members.contains(&actor) && eligible(brain, squad.role, unit) {
                roster_counts[i] += 1;
                add_mask(&mut squad_coverage[i], mask);
            }
        }
    }
    let teams: Vec<_> = squads.iter().enumerate().map(|(i, squad)| json!({
        "role": format!("{:?}", squad.role), "state": format!("{:?}", squad.state),
        "want": squad.want, "members": squad.members.len(),
        "eligible_members": roster_counts[i], "coverage": squad_coverage[i],
    })).collect();
    let mut lines = Vec::new();
    for category in [ProductionCategory::Infantry, ProductionCategory::Vehicle,
                     ProductionCategory::Aircraft, ProductionCategory::Ship] {
        let Some(line) = obs.factory_line(category) else {
            lines.push(json!({"category": format!("{category:?}"), "present": false}));
            continue;
        };
        let product = line.product;
        let profile = product.map(|id| obs.object_type(rules, id).map_or(
            json!({"status":"unknown_type","mask":null}), |ty| potential(roles,rules,ty)));
        // A held object might already occur in the entity store. Never add it
        // again to coverage; report identity overlap explicitly.
        let in_sample = line.product_entity.is_some_and(|id| records.iter().any(|(actor,_)| *actor==id));
        lines.push(json!({
            "category": format!("{category:?}"), "present": true,
            "product_type_id": product.map(|id| id.index()),
            "product_entity": line.product_entity, "ready_type_id": obs.finished_product(category).map(|id| id.index()),
            "suspended": line.suspended, "queued": line.queued,
            "product_in_coverage_sample": in_sample, "potential": profile,
        }));
    }
    log::info!("auto play: ap020_capability_receipt {}", json!({
        "schema": 1, "event": "sample", "tick": obs.tick(), "house_id": obs.house().index(),
        "honest": brain.honest, "forces_enabled": obs.forces_enabled(),
        "production_enabled": obs.production_enabled(),
        "threat": census.threat, "able": census.able,
        "policy_shortfall": census.shortfall().unwrap_or([0; ROLES.len()]),
        "sampled_able": sampled, "available_coverage": available, "main_coverage": main,
        "coverage_records": records.len(), "missing_actors": missing_actors,
        "squads": teams, "lines": lines,
    }));
}

/// The final L3 Outbox is not L2 admission and not factory delivery.
/// Do not attribute a proposal to the generic shortfall scorer: other
/// producers (emergency, specialist, recovery) use this same intent.
pub(super) fn proposals(brain: &AssistBrain, rules: &RuleSet, obs: &Observation<'_>, out: &Outbox) {
    let Some(roles) = brain.roles.as_ref() else { return; };
    for intent in &out.intents {
        let Intent::QueueProduction { type_id } = intent else { continue; };
        let Some(ty) = obs.object_type(rules, *type_id) else { continue; };
        let category = category_for_object(ty);
        if !mobile(category) { continue; }
        log::info!("auto play: ap020_capability_receipt {}", json!({
            "schema": 1, "event": "proposal", "tick": obs.tick(), "house_id": obs.house().index(),
            "type_id": type_id.index(), "type": ty.id, "category": format!("{category:?}"),
            "quote": obs.cost_of(rules,ty), "potential": potential(roles,rules,ty),
            "policy_shortfall": brain.census.shortfall().unwrap_or([0; ROLES.len()]),
        }));
    }
}
