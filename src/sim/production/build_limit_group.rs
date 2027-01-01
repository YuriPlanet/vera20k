//! Phobos `BuildLimitGroup.*` runtime limit queries and queue enforcement.
//!
//! Source: Phobos `Ext/House/Body.cpp` `HouseExt::ReachedBuildLimit`,
//! `BuildLimitGroupUpgradeCheck`, `QueuedNum`, and `RemoveProduction`, with
//! the documented TechnoType semantics. Unlike upstream, the query never
//! removes production or resets an active factory: querying a limit is a pure
//! read, and queue trimming only drops waiting queue entries, preserving the
//! active product's progress and timer.

use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::production::ProductionCategory;
use crate::sim::production::ProductionState;
use crate::sim::production::factory::FactoryHolder;

use super::can_build::matching_installed_upgrades;

/// Whether one more `obj` for `owner` is blocked by an authored
/// `BuildLimitGroup.*` block. Queued orders count only when
/// `BuildLimitGroup.NotBuildableIfQueueMatch` resolves true.
pub(crate) fn build_limit_group_reached(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
    if !rules.phobos() || !obj.build_limit_group.is_configured() {
        return false;
    }
    let include_queued = queue_match_enabled(rules, obj);
    let target_capacity = i64::from(obj.build_limit_group.factor.max(1));
    reached_with_extra(
        entities,
        interner,
        production,
        houses,
        rules,
        owner,
        obj,
        include_queued,
        None,
        target_capacity,
    )
}

/// Drop waiting orders blocked by a build limit group for all of `owner`'s
/// production categories, ordered by each order's enqueue stamp so the shared
/// capacity is decided once across categories. Active factory products, their
/// progress and their timers stay untouched. Returns whether any waiting
/// entry was removed.
pub(crate) fn trim_build_limit_group_queues(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    _category: ProductionCategory,
) -> bool {
    if !rules.phobos() {
        return false;
    }

    struct WaitingOrder {
        enqueue_order: u64,
        type_id: InternedId,
        category: ProductionCategory,
        source: WaitingSource,
    }
    enum WaitingSource {
        Factory(FactoryHolder, usize),
        Demand(usize),
    }

    let mut orders: Vec<WaitingOrder> = Vec::new();
    for (holder, factory) in production.factories().holders_insertion_ordered() {
        if factory.owner() != owner {
            continue;
        }
        for (index, entry) in factory.queue().iter().enumerate() {
            orders.push(WaitingOrder {
                enqueue_order: entry.enqueue_order,
                type_id: entry.type_id,
                category: factory.category(),
                source: WaitingSource::Factory(holder, index),
            });
        }
    }
    for (index, demand) in production.demands().iter().enumerate() {
        if demand.owner() != owner {
            continue;
        }
        orders.push(WaitingOrder {
            enqueue_order: demand.enqueue_order(),
            type_id: demand.type_id(),
            category: demand.category(),
            source: WaitingSource::Demand(index),
        });
    }
    orders.sort_by_key(|order| order.enqueue_order);

    let mut kept_extra: BTreeMap<InternedId, i64> = BTreeMap::new();
    let mut remove_factory: Vec<(FactoryHolder, usize)> = Vec::new();
    let mut remove_demands: Vec<usize> = Vec::new();
    for order in &orders {
        let Some(obj) = interner.object_type_in_category(
            order.type_id,
            order.category.object_category(),
            rules,
        ) else {
            continue;
        };
        if obj.build_limit_group.is_configured() {
            let include_queued = queue_match_enabled(rules, obj);
            let target_capacity = if include_queued {
                i64::from(obj.build_limit_group.factor.max(1))
            } else {
                // With queue matching off, waiting orders are only dropped once
                // owned units alone reach the cap; they do not consume the
                // remaining capacity while owned is still below it.
                1
            };
            let blocked = if include_queued {
                reached_with_extra(
                    entities,
                    interner,
                    production,
                    houses,
                    rules,
                    owner,
                    obj,
                    false,
                    Some(&kept_extra),
                    target_capacity,
                )
            } else {
                reached_with_extra(
                    entities,
                    interner,
                    production,
                    houses,
                    rules,
                    owner,
                    obj,
                    false,
                    None,
                    target_capacity,
                )
            };
            if blocked {
                match order.source {
                    WaitingSource::Factory(holder, index) => {
                        remove_factory.push((holder, index));
                    }
                    WaitingSource::Demand(index) => remove_demands.push(index),
                }
                continue;
            }
        }
        let count = kept_extra.entry(order.type_id).or_insert(0);
        *count = count.saturating_add(1);
    }

    let mut removed = false;
    remove_factory.sort_by(|a, b| b.1.cmp(&a.1));
    for (holder, index) in remove_factory {
        production.edit_factories().remove_queued_at(holder, index);
        removed = true;
    }
    remove_demands.sort_unstable_by(|a, b| b.cmp(a));
    for index in remove_demands {
        production.demand_mut().remove(index);
        removed = true;
    }

    removed
}

fn queue_match_enabled(rules: &RuleSet, obj: &ObjectType) -> bool {
    obj.build_limit_group
        .not_buildable_if_queue_match
        .unwrap_or(
            rules
                .phobos_globals
                .build_limit_group_not_buildable_if_queue_match,
        )
}

fn content_any_enabled(rules: &RuleSet, obj: &ObjectType) -> bool {
    obj.build_limit_group
        .content_if_any_match
        .unwrap_or(rules.phobos_globals.build_limit_group_content_if_any_match)
}

#[allow(clippy::too_many_arguments)]
fn reached_with_extra(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    target: &ObjectType,
    include_queued: bool,
    extra: Option<&BTreeMap<InternedId, i64>>,
    target_capacity: i64,
) -> bool {
    let cfg = &target.build_limit_group;
    if !cfg.is_configured() {
        return false;
    }
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let mut limits: Vec<i64> = cfg
        .nums
        .iter()
        .map(|&limit| i64::from(limit.max(0)))
        .collect();

    // ExtraLimit: each owned extra type raises every limit by its paired
    // amount, capped by MaxCount per extra type and MaxNum per limit.
    for (index, extra_name) in cfg.extra_limit_types.iter().enumerate() {
        let extra_num = cfg.extra_limit_nums.get(index).copied().unwrap_or(0);
        if extra_num <= 0 {
            continue;
        }
        let Some(extra_obj) = rules.object(extra_name) else {
            continue;
        };
        let mut count = owned_now(entities, interner, rules, house, extra_obj);
        if let Some(&max_count) = cfg.extra_limit_max_count.get(index)
            && max_count > 0
        {
            count = count.min(i64::from(max_count));
        }
        if count <= 0 {
            continue;
        }
        for limit in &mut limits {
            *limit = limit.saturating_add(count.saturating_mul(i64::from(extra_num)));
            if cfg.extra_limit_max_num > 0 {
                *limit = (*limit).min(i64::from(cfg.extra_limit_max_num));
            }
        }
    }

    let mut contributions: Vec<(bool, i64)> = Vec::with_capacity(cfg.types.len());
    for type_name in &cfg.types {
        let Some(member) = rules.object(type_name) else {
            continue;
        };
        let member_factor = i64::from(member.build_limit_group.factor.max(1));
        let owned = owned_for_group_member(entities, interner, rules, house, member);
        let queued = if include_queued {
            let Some(type_id) = interner.get(&member.id) else {
                continue;
            };
            queued_count(production, owner, type_id)
        } else if let Some(extra) = extra
            && let Some(type_id) = interner.get(&member.id)
        {
            extra.get(&type_id).copied().unwrap_or(0)
        } else {
            0
        };
        let contribution = owned.saturating_add(queued).saturating_mul(member_factor);
        let is_target =
            member.category == target.category && member.id.eq_ignore_ascii_case(&target.id);
        contributions.push((is_target, contribution));
    }

    if limits.len() == 1 {
        let mut sum = 0_i64;
        for &(_, contribution) in &contributions {
            sum = sum.saturating_add(contribution);
        }
        return sum.saturating_add(target_capacity) > limits[0];
    }

    let size = limits.len().min(contributions.len());
    if size == 0 {
        return false;
    }
    let reached = |index: usize, is_target: bool, contribution: i64| {
        if is_target {
            contribution.saturating_add(target_capacity) > limits[index]
        } else {
            contribution >= limits[index]
        }
    };
    if content_any_enabled(rules, target) {
        return contributions
            .iter()
            .take(size)
            .enumerate()
            .any(|(index, &(is_target, contribution))| reached(index, is_target, contribution));
    }
    contributions
        .iter()
        .take(size)
        .enumerate()
        .all(|(index, &(is_target, contribution))| reached(index, is_target, contribution))
}

/// Owned count for a `BuildLimitGroup.Types` member: installed upgrades for
/// a building upgrade type, otherwise `CountOwnedIncludeDeploy` (owned plus
/// `DeploysInto`/`UndeploysInto` partner).
fn owned_for_group_member(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    obj: &ObjectType,
) -> i64 {
    if is_upgrade_building(obj) {
        return installed_upgrade_count(entities, interner, rules, house, obj);
    }
    let tracked = |member: &ObjectType| -> i64 {
        interner.get(&member.id).map_or(0, |type_id| {
            i64::from(
                house
                    .tracking()
                    .owned_count(EntityCategory::from(member.category), type_id),
            )
        })
    };
    let mut total = tracked(obj);
    for partner in [&obj.deploys_into, &obj.undeploys_into]
        .into_iter()
        .flatten()
    {
        if let Some(member) = rules.object(partner) {
            total = total.saturating_add(tracked(member));
        }
    }
    total
}

/// `CountOwnedNow` for `ExtraLimit.Types`: owned only (no deploy partner),
/// installed upgrades for a building upgrade type.
fn owned_now(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    obj: &ObjectType,
) -> i64 {
    if is_upgrade_building(obj) {
        return installed_upgrade_count(entities, interner, rules, house, obj);
    }
    interner.get(&obj.id).map_or(0, |type_id| {
        i64::from(
            house
                .tracking()
                .owned_count(EntityCategory::from(obj.category), type_id),
        )
    })
}

fn is_upgrade_building(obj: &ObjectType) -> bool {
    obj.category == ObjectCategory::Building && obj.building_upgrade().host().is_some()
}

fn installed_upgrade_count(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    obj: &ObjectType,
) -> i64 {
    let Some(host_name) = obj.building_upgrade().host() else {
        return 0;
    };
    let Some(host) = rules.object_in_category(ObjectCategory::Building, host_name) else {
        return 0;
    };
    let (Some(host_id), Some(upgrade_id)) = (interner.get(&host.id), interner.get(&obj.id)) else {
        return 0;
    };
    matching_installed_upgrades(entities, house, host_id, upgrade_id).count() as i64
}

/// Waiting orders for one TechnoType across all of `owner`'s factories plus
/// per-factory demand lines; active factory products are already owned.
fn queued_count(production: &ProductionState, owner: InternedId, type_id: InternedId) -> i64 {
    let mut total = 0_i64;
    for (_, factory) in production.factories().holders_insertion_ordered() {
        if factory.owner() == owner {
            total = total.saturating_add(
                factory
                    .queue()
                    .iter()
                    .filter(|entry| entry.type_id == type_id)
                    .count() as i64,
            );
        }
    }
    total = total.saturating_add(
        production
            .demands()
            .iter()
            .filter(|demand| demand.owner() == owner && demand.type_id() == type_id)
            .count() as i64,
    );
    total
}
