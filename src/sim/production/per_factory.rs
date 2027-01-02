//! Independent per-building production queues (`[General] PerFactoryQueues=yes`).
//!
//! When enabled in a match's ruleset:
//! - Every production building owns its own independent queue via
//!   `FactoryHolder::PlayerBuilding(building_id, category)`.
//! - Construction Yards follow the YR / C&C 3 dual-queue rule: each Construction
//!   Yard has an independent `Building` queue AND an independent `Defense` queue.
//! - Each independent factory builds at single-factory speed (`factory_count = 1`)
//!   so building multiple factories scales parallelism linearly without stacking
//!   `MultipleFactory=` speed multipliers.
//! - Each factory slot holds only the product it is building; orders wait in
//!   one demand queue (`Demand`, owned by `ProductionState`), bound to the
//!   factories selected when they were given or to any (ALL), and an idle
//!   factory takes the oldest one it can build
//!   (docs/en/multi-factory-production.md).
//! - Completed mobile units exit directly from the specific factory building
//!   that built them.
//! - Destroying, selling, or capturing a factory building abandons and refunds
//!   only that building's product; its waiting orders go back to ALL.
//!
//! ## Dependency rules
//! - Part of `sim/` — NEVER depends on `render/`, `ui/`, `audio/`, or `net/`.

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_base_building::BuildingExit;
use crate::sim::command::CommandRefusal;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::production::ProductionState;
use crate::sim::world::{
    CallFollowUps, FrameEffects, SimSoundEvent, Simulation, cost_of, entity_object_type,
    house_is_human_player,
};

fn is_entity_selling(mission: crate::sim::mission::MissionCom) -> bool {
    let selling = MissionId::from_known(MissionType::Selling);
    mission.effective() == selling || mission.queued() == selling
}

/// Whether `building_id` is still a live owned structure that may hold and
/// serve its independent player factory slot. Selling, limbo, dead and
/// foreign-held buildings no longer own their factory products: a completed
/// product they still name is not placeable or deliverable through them.
pub(crate) fn player_factory_holder_admits(
    entities: &crate::sim::entity_store::EntityStore,
    building_id: u64,
    owner_id: InternedId,
) -> bool {
    entities
        .get_with_hot(building_id)
        .is_some_and(|(entity, hot)| {
            entity.category().is_structure()
                && entity.owner() == owner_id
                && !hot.status().in_limbo()
                && hot.status().is_object_alive()
                && !is_entity_selling(hot.mission())
        })
}

use super::CancelOutcome;
use super::can_build::{available_factories, check_build_limit};
use super::demand::{Demand, normalize_scope};
use super::factory::{EnqueueOutcome, FactoryHolder, held_time_to_build_with_speed};
use super::factory_lifecycle::{
    BuiltObject, abandon_production, record_last_built, settle_abandoned, start_active_production,
};
use super::production_queue::{exit_paid_product, finish_match_clone};
use super::production_tech::{factory_category_for_building, production_category_for_object};
use super::production_types::{PRODUCTION_STEPS, PlayerFactorySlotView, ProductionCategory};

/// All live owned factory slots for `owner`, in deterministic house building
/// order. Each Construction Yard emits both a `Building` slot and a `Defense`
/// slot (YR / C&C 3 dual-queue rule).
pub fn player_factory_slots_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
) -> Vec<PlayerFactorySlotView> {
    let Some(owner_id) = sim.interner.get(owner) else {
        return Vec::new();
    };
    let Some(house) = sim.houses.get(&owner_id) else {
        return Vec::new();
    };
    let mut slots = Vec::new();
    for &building_id in house.base_projection().buildings() {
        let Some((entity, hot)) = sim.substrate.entities.get_with_hot(building_id) else {
            continue;
        };
        if !entity.category().is_structure()
            || entity.owner() != owner_id
            || hot.status().in_limbo()
            || !hot.status().is_object_alive()
            || is_entity_selling(hot.mission())
        {
            continue;
        }
        let Some(object) = entity_object_type(&sim.interner, entity, rules) else {
            continue;
        };
        let Some(factory_category) = factory_category_for_building(object) else {
            continue;
        };
        let display_name = object
            .name
            .clone()
            .unwrap_or_else(|| sim.interner.resolve(entity.type_ref()).to_owned());
        let is_primary = sim.production.is_primary_factory(building_id);
        let frozen = rules.fixes_original_bugs() && entity.temporal().is_warped();
        let world_cell = (entity.position.rx(), entity.position.ry());
        let categories: &[ProductionCategory] = if factory_category == ProductionCategory::Building
        {
            &[ProductionCategory::Building, ProductionCategory::Defense]
        } else {
            std::slice::from_ref(&factory_category)
        };
        for &queue_category in categories {
            let view = sim
                .production
                .factories()
                .player_building_view(building_id, queue_category);
            let active_type_id = view.as_ref().and_then(|v| v.object.map(|o| o.type_id));
            let active_display_name = active_type_id.map(|tid| {
                let name = sim.interner.resolve(tid);
                rules
                    .object(name)
                    .and_then(|o| o.name.clone())
                    .unwrap_or_else(|| name.to_owned())
            });
            let progress = view.as_ref().map_or(0.0, |v| {
                (f32::from(v.progress.min(PRODUCTION_STEPS)) / f32::from(PRODUCTION_STEPS))
                    .clamp(0.0, 1.0)
            });
            let is_ready = view.as_ref().is_some_and(|v| v.complete_object().is_some());
            let is_on_hold = view.as_ref().is_some_and(|v| {
                v.object.is_some() && (frozen || !v.is_running()) && v.complete_object().is_none()
            });
            let bound_types: Vec<InternedId> = sim
                .production
                .demands()
                .iter()
                .filter(|demand| {
                    demand.owner() == owner_id
                        && demand.category() == queue_category
                        && demand.scope().binary_search(&building_id).is_ok()
                })
                .map(Demand::type_id)
                .collect();
            let own_waiting = sim
                .production
                .demands()
                .iter()
                .filter(|demand| {
                    demand.owner() == owner_id
                        && demand.category() == queue_category
                        && demand.scope() == [building_id]
                })
                .count();
            let queued_count =
                usize::from(view.as_ref().is_some_and(|v| v.object.is_some())) + bound_types.len();
            let eta_frames = view
                .as_ref()
                .filter(|v| !frozen && v.is_running() && v.complete_object().is_none())
                .map(|v| {
                    u32::from(PRODUCTION_STEPS.saturating_sub(v.progress))
                        * u32::from(v.step_rate_frames())
                });
            slots.push(PlayerFactorySlotView {
                building_id,
                type_id: entity.type_ref(),
                display_name: display_name.clone(),
                factory_category,
                queue_category,
                is_primary,
                active_type_id,
                active_display_name,
                progress,
                is_ready,
                is_on_hold,
                queued_count,
                bound_types,
                own_waiting,
                world_cell,
                online: entity.building_online() && !frozen,
                eta_frames,
            });
        }
    }
    slots
}

/// Every factory of `owner` that may take `obj` now: the shared factory scan
/// (`available_factories`) with a free dock required, offline factories
/// (EMP, TogglePower, PoweredBy) left out and CanBuild asked.
fn available_for(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> Vec<u64> {
    available_factories(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        owner,
        obj,
        false,
        true,
        true,
    )
}

fn at_build_limit(sim: &Simulation, rules: &RuleSet, owner: InternedId, obj: &ObjectType) -> bool {
    check_build_limit(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        owner,
        obj,
    )
}

/// Whether `building`'s `category` slot holds nothing.
fn factory_idle(sim: &Simulation, building: u64, category: ProductionCategory) -> bool {
    sim.production
        .factories()
        .factory(FactoryHolder::PlayerBuilding(building, category))
        .is_none_or(|factory| factory.object().is_none())
}

/// Arm `type_id` in `building`'s idle `category` slot at single-factory speed
///. False when BuildLimit refuses it.
fn start_at(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    type_id: InternedId,
    building: u64,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let category = production_category_for_object(obj);
    let holder = FactoryHolder::PlayerBuilding(building, category);
    let cost = cost_of(&sim.interner, &sim.houses, owner, obj, rules);
    let limit = at_build_limit(sim, rules, owner, obj);
    // `force`: an empty slot takes it whatever its rate, never as a tail.
    let outcome = sim.production.enqueue_at(
        holder,
        owner,
        category,
        type_id,
        cost,
        rules.general.maximum_queued_objects,
        limit,
        true,
    );
    if outcome != EnqueueOutcome::Started {
        return false;
    }
    start_active_production(sim, rules, holder, type_id, effects, false)
        .expect("validated per-factory StartProduction type must construct one Techno");
    true
}

/// Resume the first of `candidates` whose `category` slot holds `type_id` on
/// hold (a click on a held cameo resumes it rather than ordering
/// another).
fn resume_held(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
    candidates: &[u64],
) -> bool {
    let Some((holder, time_to_build)) = candidates.iter().find_map(|&building| {
        let holder = FactoryHolder::PlayerBuilding(building, category);
        let factory = sim.production.factories().factory(holder)?;
        let held = factory.object()?;
        (factory.suspended() && factory.progress() < PRODUCTION_STEPS && held.type_id == type_id)
            .then(|| {
                let time = held_time_to_build_with_speed(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    &sim.power_states,
                    sim.production.live_rules(),
                    rules,
                    held,
                    true,
                );
                (holder, time)
            })
    }) else {
        return false;
    };
    let frame = sim.session.binary_frame();
    let money = crate::sim::credit_income::available_money(&sim.houses, owner);
    sim.production
        .edit_factories()
        .resume(holder, time_to_build, frame, false, money)
}

/// The QUEUE order of `PerFactoryQueues=yes`: resume a held copy
/// in `scope`, else start `type_id` at an idle factory or leave it waiting in
/// the demand queue. `scope` lists the selected factories; empty means ALL.
/// A `repeat` order (Ctrl+click build repeat topping up) is refused quietly.
pub fn queue_demand<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    type_id: impl Into<InternKey<'k>>,
    scope: &[u64],
    repeat: bool,
    effects: &mut FrameEffects<'_>,
) -> Result<(), CommandRefusal> {
    let Some(obj) = sim.interner.key_object_type(type_id.into(), rules) else {
        return Err(CommandRefusal::Other);
    };
    queue_object_demand(sim, rules, owner, obj, scope, repeat, effects)
}

pub(crate) fn queue_object_demand<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    obj: &ObjectType,
    scope: &[u64],
    repeat: bool,
    effects: &mut FrameEffects<'_>,
) -> Result<(), CommandRefusal> {
    let category = production_category_for_object(obj);
    let owner_id = sim.interner.intern_key(owner.into());
    let type_interned = sim.interner.intern(&obj.id);
    if sim.session.current_house() == Some(owner_id) {
        sim.lifecycle_outputs.emit(
            crate::sim::world::LifecycleOutput::ProductionBeginAttempted {
                owner: owner_id,
                category,
                naval: obj.naval,
            },
        );
    }
    let refuse = |sim: &mut Simulation, why: CommandRefusal| {
        if !repeat {
            sim.sound_events
                .emit(SimSoundEvent::ProductionRefused { owner: owner_id });
        }
        Err(why)
    };
    let scope = normalize_scope(scope);
    let available = available_for(sim, rules, owner_id, obj);
    // No fallback: a selection none of which can build it refuses.
    let candidates: Vec<u64> = available
        .iter()
        .copied()
        .filter(|id| scope.is_empty() || scope.binary_search(id).is_ok())
        .collect();
    if candidates.is_empty() {
        return refuse(sim, CommandRefusal::Prerequisite);
    }
    if resume_held(sim, rules, owner_id, category, type_interned, &candidates) {
        return Ok(());
    }
    // A Wasm module's `ProductionQueued` decision, as the stock PRODUCE asks
    // it (`factory_lifecycle::enqueue_selected`).
    if crate::sim::ext_modules::production_queued_ask(
        &sim.trigger_runtime,
        &sim.houses,
        rules,
        owner_id,
        obj,
    )
    .is_some_and(|ask| sim.decide(rules, ask).refuses())
    {
        return Err(CommandRefusal::Vetoed);
    }
    // Without `[General] BuildingProductionQueue=yes` a yard builds without a
    // queue: start now at an idle one in scope, or refuse.
    if matches!(
        category,
        ProductionCategory::Building | ProductionCategory::Defense
    ) && !rules.general.building_production_queue
    {
        let started = candidates
            .iter()
            .copied()
            .find(|&id| factory_idle(sim, id, category))
            .is_some_and(|id| start_at(sim, rules, owner_id, obj, type_interned, id, effects));
        return if started {
            Ok(())
        } else {
            refuse(sim, CommandRefusal::QueueFull)
        };
    }
    let waiting = sim
        .production
        .demand_mut()
        .count_category(owner_id, category);
    let capacity = usize::try_from(rules.general.maximum_queued_objects.max(0))
        .unwrap_or(0)
        .saturating_mul(available.len().max(1));
    // An idle factory in scope starts it now whatever the queue holds, as a
    // stock factory starts with any `MaximumQueuedObjects=`; only an order
    // that waits counts against the queue.
    let starts_now = candidates.iter().any(|&id| factory_idle(sim, id, category));
    if (!starts_now && waiting >= capacity) || at_build_limit(sim, rules, owner_id, obj) {
        return refuse(sim, CommandRefusal::QueueFull);
    }
    let enqueue_order = sim.production.take_enqueue_order();
    sim.production.demand_mut().push(Demand::new(
        owner_id,
        category,
        type_interned,
        &scope,
        enqueue_order,
    ));
    pull(sim, rules, owner_id, category, effects);
    Ok(())
}

/// Idle factories take waiting orders: each order of `owner`'s
/// `category`, oldest first, goes to the lowest-id idle factory in its scope
/// that can build it. The order leaves the queue before BuildLimit and
/// CanBuild are asked, so it does not count against itself, and goes back to
/// its place when no factory takes it. Scope factories that are no longer
/// `owner`'s live buildings drop out; an order left with none becomes ALL.
fn pull(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    effects: &mut FrameEffects<'_>,
) {
    super::trim_build_limit_group_queues(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.production,
        &sim.houses,
        rules,
        owner,
        category,
    );
    if !any_idle_factory(sim, rules, owner, category) {
        return;
    }
    let mut index = 0;
    while index < sim.production.demands().len() {
        let demand = &sim.production.demands()[index];
        if demand.owner() != owner || demand.category() != category {
            index += 1;
            continue;
        }
        let Some(obj) = sim.interner.object_type_in_category(
            demand.type_id(),
            category.object_category(),
            rules,
        ) else {
            sim.production.demand_mut().remove(index);
            continue;
        };
        let mut demand = sim.production.demand_mut().remove(index);
        demand.retain_scope(|&id| {
            sim.substrate
                .entities
                .get_with_status(id)
                .is_some_and(|(entity, status)| {
                    entity.category().is_structure()
                        && entity.owner() == owner
                        && !status.in_limbo()
                        && status.is_object_alive()
                })
        });
        let chosen = idle_taker(
            sim,
            available_for(sim, rules, owner, obj),
            demand.scope(),
            category,
        );
        let started = chosen
            .is_some_and(|id| start_at(sim, rules, owner, obj, demand.type_id(), id, effects));
        if !started {
            sim.production.demand_mut().insert(index, demand);
            index += 1;
        }
    }
    super::trim_build_limit_group_queues(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.production,
        &sim.houses,
        rules,
        owner,
        category,
    );
}

/// Whether any live factory of `owner` has its `category` slot free: [`pull`]
/// asks before it scans each waiting order's factories.
fn any_idle_factory(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
) -> bool {
    let Some(house) = sim.houses.get(&owner) else {
        return false;
    };
    house.base_projection().buildings().iter().any(|&id| {
        sim.substrate
            .entities
            .get_with_status(id)
            .is_some_and(|(entity, status)| {
                entity.owner() == owner
                    && status.is_object_alive()
                    && !status.in_limbo()
                    && entity_object_type(&sim.interner, entity, rules)
                        .and_then(factory_category_for_building)
                        .is_some_and(|kind| {
                            kind == category
                                || (kind == ProductionCategory::Building
                                    && category == ProductionCategory::Defense)
                        })
                    && factory_idle(sim, id, category)
            })
    })
}

/// The lowest-id factory of `available` in `scope` (sorted; empty is ALL)
/// whose `category` slot holds nothing: where [`pull`] starts an order.
pub fn next_taker_from_available(
    production: &super::ProductionState,
    available: &[u64],
    scope: &[u64],
    category: ProductionCategory,
) -> Option<u64> {
    debug_assert!(scope.is_sorted(), "per-factory scope must be sorted");
    available
        .iter()
        .copied()
        .filter(|id| scope.is_empty() || scope.binary_search(id).is_ok())
        .filter(|&id| {
            production
                .factories()
                .factory(FactoryHolder::PlayerBuilding(id, category))
                .is_none_or(|factory| factory.object().is_none())
        })
        .min()
}

/// The lowest-id factory of `available` in `scope` (any of them when empty)
/// whose `category` slot holds nothing: where [`pull`] starts an order.
fn idle_taker(
    sim: &Simulation,
    available: Vec<u64>,
    scope: &[u64],
    category: ProductionCategory,
) -> Option<u64> {
    next_taker_from_available(&sim.production, &available, scope, category)
}

/// The factory an order of `type_id` for `scope` (sorted; empty is ALL)
/// would start at now: [`pull`]'s pick, nothing started. None when no idle
/// factory in scope can take it. The bottom bar's next-order marker (spec
/// 2.1).
pub fn next_taker(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    scope: &[u64],
) -> Option<u64> {
    let owner = sim.interner.get(owner)?;
    let obj = rules.object(type_id)?;
    idle_taker(
        sim,
        available_for(sim, rules, owner, obj),
        scope,
        production_category_for_object(obj),
    )
}

/// Every factory of `owner` that may take `type_id` now, sorted:
/// the bottom bar asks whether a whole group can build a waiting order.
pub fn factories_able_to_take(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: super::BuildTypeId,
) -> Vec<u64> {
    let (Some(owner), Some(obj)) = (
        sim.interner.get(owner),
        sim.interner
            .object_type_in_category(type_id.id, type_id.category, rules),
    ) else {
        return Vec::new();
    };
    let mut ids = available_for(sim, rules, owner, obj);
    ids.sort_unstable();
    ids
}

/// Every tick after the factory sweep and the deliveries: each House and
/// category with waiting orders runs [`pull`], so a new, repowered or
/// reactivated factory, a placed building or a cancelled build is taken up
/// within the tick.
pub(crate) fn pull_waiting_demands(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if !rules.general.per_factory_queues || sim.production.demands().is_empty() {
        return;
    }
    let lines = sim.production.demand_mut().pending_lines();
    for (owner, category) in lines {
        pull(sim, rules, owner, category, effects);
    }
}

/// Hold the running builds of `category` (of `type_id` when given) at the
/// factories in `scope`, or at all of `owner`'s when it is empty.
pub(crate) fn suspend_at_factory<'k>(
    sim: &mut Simulation,
    owner: impl Into<InternKey<'k>>,
    category: ProductionCategory,
    scope: &[u64],
    type_id: Option<InternedId>,
) -> bool {
    let Some(owner_id) = sim.interner.key_id(owner.into()) else {
        return false;
    };
    let frame = sim.session.binary_frame();
    let holders: Vec<FactoryHolder> = sim
        .production
        .factories()
        .player_building_factories(owner_id, category)
        .filter(|(building, factory)| {
            (scope.is_empty() || scope.contains(building))
                && factory.view().is_running()
                && type_id.is_none_or(|tid| factory.object().is_some_and(|o| o.type_id == tid))
        })
        .map(|(building, _)| FactoryHolder::PlayerBuilding(building, category))
        .collect();
    let mut changed = false;
    for holder in holders {
        changed |= sim
            .production
            .edit_factories()
            .suspend_holder(holder, frame, true);
    }
    changed
}

/// The cancel order of `PerFactoryQueues=yes`: the newest waiting
/// order of `type_id` that `scope` shows goes first, at no cost; with none,
/// the build of `type_id` with the least progress at a factory in `scope`
/// (lowest id on a tie), refunded as stock refunds it. `all` cancels every
/// waiting order and build of `type_id` in `scope`.
pub fn cancel_demand<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    type_id: impl Into<InternKey<'k>>,
    scope: &[u64],
    all: bool,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(obj) = sim.interner.key_object_type(type_id.into(), rules) else {
        return false;
    };
    cancel_object_demand(sim, rules, owner, obj, scope, all, effects)
}

pub(crate) fn cancel_object_demand<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    obj: &ObjectType,
    scope: &[u64],
    all: bool,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let category = production_category_for_object(obj);
    let Some(owner_id) = sim.interner.key_id(owner.into()) else {
        return false;
    };
    let type_interned = sim.interner.intern(&obj.id);
    let scope = normalize_scope(scope);
    let removed =
        sim.production
            .demand_mut()
            .cancel_matching(owner_id, category, type_interned, &scope, all);
    if !all && removed > 0 {
        return true;
    }
    let mut cancelled = removed > 0;
    let mut builds: Vec<(u16, u64)> = sim
        .production
        .factories()
        .player_building_factories(owner_id, category)
        .filter(|(building, factory)| {
            (scope.is_empty() || scope.binary_search(building).is_ok())
                && factory.object().is_some_and(|o| o.type_id == type_interned)
        })
        .map(|(building, factory)| (factory.progress(), building))
        .collect();
    builds.sort_unstable();
    if !all {
        builds.truncate(1);
    }
    let build_cat = obj
        .build_cat
        .filter(|_| obj.category == ObjectCategory::Building);
    let structure_abandon = rules.phobos() || rules.general.building_production_queue;
    for (_, building) in builds {
        let holder = FactoryHolder::PlayerBuilding(building, category);
        let outcome = sim.production.edit_factories().cancel_one_holder(
            holder,
            Some(type_interned),
            all,
            build_cat,
            structure_abandon,
        );
        match outcome {
            CancelOutcome::NoMatch => {}
            CancelOutcome::QueuedRemoved => cancelled = true,
            CancelOutcome::AdmittedEmpty | CancelOutcome::AbandonedActive(_) => {
                cancelled = true;
                if let CancelOutcome::AbandonedActive(abandoned) = outcome {
                    settle_abandoned(
                        &sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.interner,
                        &mut sim.production,
                        &sim.session,
                        &mut sim.houses,
                        rules,
                        owner_id,
                        holder,
                        abandoned,
                    );
                    sim.apply_call_follow_ups(rules, effects);
                }
                promote_or_remove_holder(sim, rules, owner_id, holder, effects);
            }
        }
    }
    cancelled
}

/// After a slot's product left (delivered, placed or cancelled): drop the
/// slot when its building is gone or the slot is empty, then let the idle
/// factories take waiting orders at once.
pub(super) fn promote_or_remove_holder(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_id: InternedId,
    holder: FactoryHolder,
    effects: &mut FrameEffects<'_>,
) {
    let FactoryHolder::PlayerBuilding(building_id, category) = holder else {
        return;
    };
    let still_alive = player_factory_holder_admits(&sim.substrate.entities, building_id, owner_id);
    if !still_alive
        || sim
            .production
            .factories()
            .factory(holder)
            .is_some_and(|f| f.object().is_none() && f.queue().is_empty())
    {
        sim.production.edit_factories().remove_factory(holder);
    }
    pull(sim, rules, owner_id, category, effects);
}

/// Publish completion notifications (`EVA_ConstructionComplete` + ready-tab
/// building reference) once per completed structure held in an independent
/// `FactoryHolder::PlayerBuilding` queue.
pub(crate) fn publish_completed_per_factory_buildings(sim: &mut Simulation, rules: &RuleSet) {
    if !rules.general.per_factory_queues {
        return;
    }
    for item in sim.production.take_completed_per_factory_buildings() {
        if sim
            .interner
            .object_type_in_category(item.type_id, item.category.object_category(), rules)
            .is_some_and(|obj| obj.category == ObjectCategory::Building)
        {
            sim.sound_events.emit(SimSoundEvent::BuildingComplete {
                owner: item.owner,
                type_id: item.type_id,
            });
        }
        if let Some(stable_id) = item.entity_id
            && sim
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|e| e.category().is_structure())
        {
            sim.lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::ProductionBuildingReady {
                    owner: item.owner,
                    category: item.category,
                    stable_id,
                },
            );
        }
    }
}

/// Deliver every completed mobile unit from `FactoryHolder::PlayerBuilding`
/// directly through its own factory building's exit, then promote that
/// building's next queued unit. Called deterministically after `step_factories`.
pub(crate) fn deliver_completed_per_factory_mobiles(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    if !rules.general.per_factory_queues {
        return;
    }
    let ready = sim.production.completed_per_factory_mobiles();

    for item in ready {
        let (holder, building_id, owner_id, category, product_type_id, entity_id) = (
            item.holder,
            item.building_id,
            item.owner,
            item.category,
            item.type_id,
            item.entity_id,
        );
        let building_ok =
            player_factory_holder_admits(&sim.substrate.entities, building_id, owner_id);
        if !building_ok {
            abandon_production(
                &mut sim.substrate.call_follow_ups,
                &sim.production,
                holder,
                owner_id,
            );
            sim.apply_call_follow_ups(rules, effects);
            continue;
        }
        let mut delivery_building_id = building_id;
        let (mut exit, mut clone_ticket, mut receiver) = exit_paid_product(
            sim,
            rules,
            holder,
            building_id,
            entity_id,
            (0, 0),
            overlay_registry,
            effects,
        );
        // If an airfield's dock pads filled up while an aircraft was building,
        // fall back to another eligible online airfield with a free pad.
        if exit != BuildingExit::Placed
            && category == ProductionCategory::Aircraft
            && let Some(obj) = sim.interner.object_type_in_category(
                product_type_id,
                category.object_category(),
                rules,
            )
        {
            // The built aircraft needs a factory that may hold it, not
            // CanBuild; each candidate's free dock is tested below.
            let alts = available_factories(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                &sim.trigger_runtime,
                &sim.ext_modules,
                rules,
                owner_id,
                obj,
                true,
                true,
                false,
            );
            for alt_id in alts {
                if alt_id == building_id {
                    continue;
                }
                let has_pad = sim
                    .substrate
                    .entities
                    .get(alt_id)
                    .is_some_and(|e| e.seldom.radio_contacts.has_free_or(entity_id));
                if !has_pad {
                    continue;
                }
                let (alt_exit, alt_ticket, alt_receiver) = exit_paid_product(
                    sim,
                    rules,
                    holder,
                    alt_id,
                    entity_id,
                    (0, 0),
                    overlay_registry,
                    effects,
                );
                if alt_exit == BuildingExit::Placed {
                    exit = alt_exit;
                    clone_ticket = alt_ticket;
                    receiver = alt_receiver;
                    delivery_building_id = alt_id;
                    break;
                }
            }
        }
        if exit == BuildingExit::Placed {
            if house_is_human_player(&sim.session, &sim.houses, owner_id)
                && let Some((factory_entity, factory_status)) =
                    sim.substrate.entities.get_with_status(delivery_building_id)
            {
                let coords = crate::sim::movement::ground_pose::object_get_coords(
                    factory_entity,
                    factory_status.on_bridge(),
                    sim.map.resolved_terrain.as_ref(),
                );
                sim.sound_events.emit(SimSoundEvent::UnitComplete {
                    owner: owner_id,
                    type_id: product_type_id,
                    radar: crate::sim::radar::RadarEventRequest::new(
                        crate::sim::radar::RadarEventType::UnitReady,
                        crate::util::lepton::lepton_to_cell_packed(coords.x) as u16,
                        crate::util::lepton::lepton_to_cell_packed(coords.y) as u16,
                    ),
                });
            }
            super::production_placement::emit_voice_created(sim, rules, owner_id, entity_id);
            sim.production
                .edit_factories()
                .complete_production_holder(holder, sim.session.binary_frame());
            let built = BuiltObject::capture(&sim.substrate.entities, entity_id);
            record_last_built(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                rules,
                owner_id,
                built,
            );
            sim.raise_module_event(rules, effects, ModuleEvent::birth(entity_id, receiver));
            promote_or_remove_holder(sim, rules, owner_id, holder, effects);
            finish_match_clone(sim, rules, clone_ticket, overlay_registry, effects);
        } else if exit == BuildingExit::Failed {
            // A terminal exit failure, as stock's PLACE tail treats one
            // (`production_placement`): the product is abandoned and refunded.
            abandon_production(
                &mut sim.substrate.call_follow_ups,
                &sim.production,
                holder,
                owner_id,
            );
            sim.apply_call_follow_ups(rules, effects);
            promote_or_remove_holder(sim, rules, owner_id, holder, effects);
        }
    }
}

/// `BuildingClass::Detach_All`'s factory arm for the player factory slots
/// of `building_id` ([`super::factory_ai::detach_all`]): when the building is
/// destroyed, sold, or captured, only its own products are abandoned and
/// refunded, as the caller's last acts. The waiting orders bound to it drop
/// it from their scope at the next [`pull`], and one left without a factory
/// goes back to ALL.
pub(super) fn detach_building(
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    building_id: u64,
) {
    let holders: Vec<(FactoryHolder, InternedId)> = production
        .factories()
        .holders_insertion_ordered()
        .filter_map(|(holder, factory)| match holder {
            FactoryHolder::PlayerBuilding(bid, _) if bid == building_id => {
                Some((holder, factory.owner()))
            }
            _ => None,
        })
        .collect();
    for (holder, owner_id) in holders {
        abandon_production(call_follow_ups, production, holder, owner_id);
    }
}

#[cfg(all(test, tests_sim_production))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::Simulation;

    const PER_FACTORY_RULES: &str = "\
        [General]\n\
        PerFactoryQueues=yes\n\
        BuildSpeed=0.5\n\
        MultipleFactory=0.5\n\
        MaximumQueuedObjects=10\n\
        [Countries]\n0=Americans\n\
        [Americans]\nName=Americans\nSide=GDI\n\
        [Sides]\nGDI=Americans\n\
        [BuildingTypes]\n0=GACNST\n1=GAWEAP\n2=GAPOWR\n3=GAPILL\n4=GATECH\n\
        [VehicleTypes]\n0=MTNK\n1=HERO\n2=PTNK\n\
        [GACNST]\nName=ConYard\nOwner=Americans\nFactory=BuildingType\nBaseNormal=yes\nCost=3000\nStrength=1000\nTechLevel=1\nAdjacent=8\n\
        [GAWEAP]\nName=WarFactory\nOwner=Americans\nFactory=UnitType\nWeaponsFactory=yes\nCost=2000\nStrength=1000\nTechLevel=1\nPrerequisite=GACNST\n\
        [GAPOWR]\nName=PowerPlant\nOwner=Americans\nBuildCat=Power\nCost=800\nStrength=750\nTechLevel=1\nPrerequisite=GACNST\nAdjacent=8\nPower=200\n\
        [GAPILL]\nName=Pillbox\nOwner=Americans\nBuildCat=Combat\nCost=500\nStrength=400\nTechLevel=1\nPrerequisite=GACNST\nAdjacent=8\n\
        [MTNK]\nName=Grizzly\nOwner=Americans\nCost=700\nStrength=300\nTechLevel=1\nPrerequisite=GAWEAP\nSpeed=6\n\
        [HERO]\nName=Hero\nOwner=Americans\nCost=700\nStrength=300\nTechLevel=1\nPrerequisite=GAWEAP\nSpeed=6\nBuildLimit=1\n\
        [GATECH]\nName=BattleLab\nOwner=Americans\nCost=2000\nStrength=500\nTechLevel=1\nPrerequisite=GACNST\nAdjacent=8\n\
        [PTNK]\nName=Prism\nOwner=Americans\nCost=1200\nStrength=150\nTechLevel=1\nPrerequisite=GAWEAP,GATECH\nSpeed=6\n\
        [Clear]\nBuildable=yes\n";

    fn setup_sim() -> (Simulation, RuleSet, InternedId) {
        setup_with(PER_FACTORY_RULES, true)
    }

    fn setup_with(rules: &str, human: bool) -> (Simulation, RuleSet, InternedId) {
        let rules = RuleSet::from_ini(&IniFile::from_str(rules)).expect("rules");
        let mut sim = Simulation::with_seed(0x5046_5100);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, human, 50_000, 10,
            ));
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        (sim, rules, owner)
    }

    fn place_building(
        sim: &mut Simulation,
        rules: &RuleSet,
        id: u64,
        kind: &str,
        cell: (u16, u16),
    ) -> u64 {
        super::super::tests::spawn_structure(sim, rules, id, "Americans", kind, cell.0, cell.1);
        id
    }

    /// The product in `building`'s `category` slot.
    fn active(sim: &Simulation, building: u64, category: ProductionCategory) -> Option<InternedId> {
        sim.production
            .factories()
            .player_building_view(building, category)
            .and_then(|view| view.object.map(|object| object.type_id))
    }

    fn order(
        sim: &mut Simulation,
        rules: &RuleSet,
        owner: InternedId,
        kind: &str,
        scope: &[u64],
    ) -> Result<(), CommandRefusal> {
        queue_demand(
            sim,
            rules,
            owner,
            kind,
            scope,
            false,
            &mut FrameEffects::default(),
        )
    }

    #[test]
    fn idle_factories_take_orders_by_id_and_a_freed_one_takes_the_next() {
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf1 = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let wf2 = place_building(&mut sim, &rules, 3, "GAWEAP", (16, 10));
        let mtnk = sim.intern("MTNK");
        for _ in 0..3 {
            order(&mut sim, &rules, owner, "MTNK", &[]).expect("order a tank");
        }
        assert_eq!(active(&sim, wf1, ProductionCategory::Vehicle), Some(mtnk));
        assert_eq!(active(&sim, wf2, ProductionCategory::Vehicle), Some(mtnk));
        assert_eq!(sim.production.demands().len(), 1, "the third waits");

        // Each factory builds at single-factory speed: MultipleFactory=0.5
        // must not stack across independent factories.
        let single = super::super::factory::object_time_to_build_with_speed(
            &sim.interner,
            &sim.houses,
            &sim.power_states,
            sim.production.live_rules(),
            &rules,
            owner,
            rules.object("MTNK").unwrap(),
            true,
        );
        let rate = sim
            .production
            .factories()
            .factory(FactoryHolder::PlayerBuilding(
                wf1,
                ProductionCategory::Vehicle,
            ))
            .unwrap()
            .step_rate_frames();
        assert_eq!(
            rate,
            (single / i32::from(PRODUCTION_STEPS)).clamp(1, 255) as u16
        );

        // Cancelling the first factory's tank frees it, and it takes the
        // waiting order at once.
        assert!(cancel_demand(
            &mut sim,
            &rules,
            owner,
            "MTNK",
            &[wf1],
            false,
            &mut FrameEffects::default()
        ));
        assert_eq!(active(&sim, wf1, ProductionCategory::Vehicle), Some(mtnk));
        assert!(sim.production.demands().is_empty());
    }

    #[test]
    fn the_next_order_marker_names_the_factory_the_pull_starts_at() {
        let (mut sim, rules, owner) = setup_sim();
        let yard = place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf1 = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let wf2 = place_building(&mut sim, &rules, 3, "GAWEAP", (16, 10));
        assert_eq!(
            next_taker(&sim, &rules, "Americans", "MTNK", &[]),
            Some(wf1)
        );
        assert_eq!(
            next_taker(&sim, &rules, "Americans", "MTNK", &[wf2]),
            Some(wf2)
        );
        assert_eq!(next_taker(&sim, &rules, "Americans", "MTNK", &[yard]), None);
        order(&mut sim, &rules, owner, "MTNK", &[]).expect("order a tank");
        let mtnk = sim.intern("MTNK");
        assert_eq!(active(&sim, wf1, ProductionCategory::Vehicle), Some(mtnk));
        assert_eq!(
            next_taker(&sim, &rules, "Americans", "MTNK", &[]),
            Some(wf2)
        );

        // A factory that cannot take it now is neither the marker nor part
        // of the group a waiting order can go to.
        sim.substrate
            .entities
            .get_mut(wf2)
            .unwrap()
            .set_building_online_for_test(false);
        assert_eq!(next_taker(&sim, &rules, "Americans", "MTNK", &[]), None);
        assert_eq!(
            factories_able_to_take(
                &sim,
                &rules,
                "Americans",
                ProductionCategory::Vehicle.build_type(sim.interner.get("MTNK").unwrap())
            ),
            vec![wf1]
        );
    }

    #[test]
    fn an_order_bound_to_a_lost_factory_goes_back_to_all() {
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let spare = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let bound = place_building(&mut sim, &rules, 3, "GAWEAP", (16, 10));
        let mtnk = sim.intern("MTNK");
        order(&mut sim, &rules, owner, "MTNK", &[bound]).expect("first tank");
        order(&mut sim, &rules, owner, "MTNK", &[bound]).expect("second tank waits");
        assert_eq!(active(&sim, spare, ProductionCategory::Vehicle), None);

        // Its Detach_All abandons its build; the next pull frees the order.
        sim.techno_limbo_with_rules(bound, &rules);
        assert_eq!(active(&sim, bound, ProductionCategory::Vehicle), None);
        pull_waiting_demands(&mut sim, &rules, &mut FrameEffects::default());
        assert_eq!(active(&sim, spare, ProductionCategory::Vehicle), Some(mtnk));
        assert!(sim.production.demands().is_empty());
    }

    #[test]
    fn a_selection_that_cannot_build_it_refuses_without_falling_back() {
        let (mut sim, rules, owner) = setup_sim();
        let yard = place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        assert!(matches!(
            order(&mut sim, &rules, owner, "MTNK", &[yard]),
            Err(CommandRefusal::Prerequisite)
        ));
        assert_eq!(active(&sim, wf, ProductionCategory::Vehicle), None);
        assert!(sim.production.demands().is_empty());
    }

    #[test]
    fn an_offline_factory_takes_no_order_until_it_is_back_online() {
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let off = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let on = place_building(&mut sim, &rules, 3, "GAWEAP", (16, 10));
        let mtnk = sim.intern("MTNK");
        sim.substrate
            .entities
            .get_mut(off)
            .unwrap()
            .set_building_online_for_test(false);
        order(&mut sim, &rules, owner, "MTNK", &[]).expect("first tank");
        order(&mut sim, &rules, owner, "MTNK", &[]).expect("second tank waits");
        assert_eq!(active(&sim, on, ProductionCategory::Vehicle), Some(mtnk));
        assert_eq!(active(&sim, off, ProductionCategory::Vehicle), None);

        sim.substrate
            .entities
            .get_mut(off)
            .unwrap()
            .set_building_online_for_test(true);
        pull_waiting_demands(&mut sim, &rules, &mut FrameEffects::default());
        assert_eq!(active(&sim, off, ProductionCategory::Vehicle), Some(mtnk));
    }

    #[test]
    fn production_queue_limit_includes_the_active_order_in_both_factory_modes() {
        use crate::sim::command::{Command, ProductionEvent};
        for independent in [false, true] {
            for (name, category) in [
                ("MTNK", ProductionCategory::Vehicle),
                ("GAPOWR", ProductionCategory::Building),
            ] {
                for total in [30, 50, 1000] {
                    let per_factory = if independent { "yes" } else { "no" };
                    let source = PER_FACTORY_RULES
                        .replace(
                            "PerFactoryQueues=yes",
                            &format!("PerFactoryQueues={per_factory}"),
                        )
                        .replace(
                            "MaximumQueuedObjects=10",
                            &format!(
                                "MaximumQueuedObjects={}\nBuildingProductionQueue=yes",
                                total - 1
                            ),
                        );
                    let (mut sim, rules, owner) = setup_with(&source, true);
                    place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
                    place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
                    let item = sim.intern(name);
                    let command = |event| Command::SynchronizedRecord {
                        record: crate::sim::world::encode_production_record(
                            &sim.interner,
                            &sim.session,
                            &sim.houses,
                            owner,
                            event,
                            item,
                            &rules,
                        )
                        .unwrap(),
                    };
                    let produce = command(ProductionEvent::Produce);
                    let cancel = command(ProductionEvent::Abandon);
                    let clear = command(ProductionEvent::AbandonAll);
                    let count = |sim: &Simulation| {
                        sim.production
                            .factories()
                            .count_total(owner, category, item)
                            + sim.production.demands().len() as i32
                    };
                    for _ in 0..total {
                        assert!(sim.apply_command("carrier", &produce, Some(&rules)));
                    }
                    assert_eq!(count(&sim), total, "{independent} {name} {total}");
                    assert!(!sim.apply_command("carrier", &produce, Some(&rules)));
                    assert_eq!(count(&sim), total, "{independent} {name} exceeded {total}");
                    assert!(sim.apply_command("carrier", &cancel, Some(&rules)));
                    assert_eq!(count(&sim), total - 1);
                    assert!(sim.apply_command("carrier", &produce, Some(&rules)));
                    assert_eq!(count(&sim), total);
                    assert!(sim.apply_command("carrier", &clear, Some(&rules)));
                    assert_eq!(count(&sim), 0);
                }
            }
        }
    }

    /// A native PRODUCE, SUSPEND or ABANDON event (a stock sidebar's, a
    /// replay's) orders for any factory, as a per-factory order with nothing
    /// selected does; the house keeps no stock factory beside the slots.
    #[test]
    fn native_production_events_order_for_any_factory() {
        use crate::sim::command::{Command, ProductionEvent};
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let mtnk = sim.intern("MTNK");
        let event = |sim: &mut Simulation, kind| {
            let record = crate::sim::world::encode_production_record(
                &sim.interner,
                &sim.session,
                &sim.houses,
                owner,
                kind,
                mtnk,
                &rules,
            )
            .expect("a production record");
            sim.apply_command(
                "carrier",
                &Command::SynchronizedRecord { record },
                Some(&rules),
            )
        };
        assert!(event(&mut sim, ProductionEvent::Produce));
        assert!(event(&mut sim, ProductionEvent::Produce));
        assert_eq!(active(&sim, wf, ProductionCategory::Vehicle), Some(mtnk));
        assert_eq!(sim.production.demands().len(), 1, "the second waits");
        assert!(
            sim.production
                .factories()
                .view(owner, ProductionCategory::Vehicle)
                .is_none()
        );
        assert!(event(&mut sim, ProductionEvent::Suspend));
        assert!(
            sim.production
                .factories()
                .player_building_view(wf, ProductionCategory::Vehicle)
                .is_some_and(|view| !view.is_running())
        );
        assert!(event(&mut sim, ProductionEvent::AbandonAll));
        assert_eq!(active(&sim, wf, ProductionCategory::Vehicle), None);
        assert!(sim.production.demands().is_empty());
    }

    /// Losing a prerequisite cancels the factory slots' builds and the
    /// waiting orders of what can no longer be built, as stock's strip
    /// recheck abandons a House factory's.
    #[test]
    fn a_lost_prerequisite_cancels_builds_and_waiting_orders() {
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let lab = place_building(&mut sim, &rules, 3, "GATECH", (16, 6));
        order(&mut sim, &rules, owner, "PTNK", &[]).expect("the war factory starts it");
        order(&mut sim, &rules, owner, "PTNK", &[]).expect("the second waits");
        assert_eq!(sim.production.demands().len(), 1);
        sim.uninit_with_rules(lab, &rules);
        let abandons =
            super::super::factory_lifecycle::recalculate_strips(&sim, &rules, owner, None);
        assert!(!abandons.is_empty(), "the recheck abandons the prism tanks");
        for envelope in abandons {
            sim.apply_command("carrier", &envelope.payload, Some(&rules));
        }
        assert_eq!(active(&sim, wf, ProductionCategory::Vehicle), None);
        assert!(sim.production.demands().is_empty());
    }

    /// A computer house's order (a Wasm module's, a bot seat's) keeps stock
    /// production while the switch is on.
    #[test]
    fn a_computer_house_keeps_stock_production() {
        use crate::sim::command::Command;
        let (mut sim, rules, owner) = setup_with(PER_FACTORY_RULES, false);
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let mtnk = sim.intern("MTNK");
        assert!(sim.apply_command(
            owner,
            &Command::QueueProduction { type_id: mtnk },
            Some(&rules)
        ));
        assert_eq!(active(&sim, wf, ProductionCategory::Vehicle), None);
        assert!(sim.production.demands().is_empty());
        assert!(
            sim.production
                .factories()
                .owner_view(owner, ProductionCategory::Vehicle)
                .is_some_and(|view| view.object.is_some_and(|held| held.type_id == mtnk))
        );
    }

    /// An idle factory starts an order whatever `MaximumQueuedObjects=` is,
    /// as a stock factory does; only an order that would wait is refused.
    #[test]
    fn an_idle_factory_starts_an_order_whatever_the_queue_size() {
        let rules = PER_FACTORY_RULES.replace("MaximumQueuedObjects=10", "MaximumQueuedObjects=0");
        let (mut sim, rules, owner) = setup_with(&rules, true);
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        order(&mut sim, &rules, owner, "MTNK", &[]).expect("the idle war factory starts it");
        assert_eq!(
            active(&sim, wf, ProductionCategory::Vehicle),
            Some(sim.intern("MTNK"))
        );
        assert!(matches!(
            order(&mut sim, &rules, owner, "MTNK", &[]),
            Err(CommandRefusal::QueueFull)
        ));
    }

    #[test]
    fn without_a_building_queue_each_yard_builds_one_structure() {
        let (mut sim, rules, owner) = setup_sim();
        let cy1 = place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let cy2 = place_building(&mut sim, &rules, 2, "GACNST", (14, 6));
        let powr = sim.intern("GAPOWR");
        let pill = sim.intern("GAPILL");
        order(&mut sim, &rules, owner, "GAPOWR", &[]).expect("yard 1");
        order(&mut sim, &rules, owner, "GAPOWR", &[]).expect("yard 2");
        assert!(matches!(
            order(&mut sim, &rules, owner, "GAPOWR", &[]),
            Err(CommandRefusal::QueueFull)
        ));
        assert!(sim.production.demands().is_empty(), "no structure waits");
        assert_eq!(active(&sim, cy1, ProductionCategory::Building), Some(powr));
        assert_eq!(active(&sim, cy2, ProductionCategory::Building), Some(powr));
        // Each yard's Defense slot still builds beside its Building slot.
        order(&mut sim, &rules, owner, "GAPILL", &[]).expect("defense");
        assert_eq!(active(&sim, cy1, ProductionCategory::Defense), Some(pill));
    }

    #[test]
    fn a_build_limit_one_order_does_not_block_itself() {
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let hero = sim.intern("HERO");
        order(&mut sim, &rules, owner, "MTNK", &[]).expect("tank");
        order(&mut sim, &rules, owner, "HERO", &[]).expect("hero waits");
        assert!(
            order(&mut sim, &rules, owner, "HERO", &[]).is_err(),
            "the waiting hero counts against BuildLimit=1"
        );
        assert!(cancel_demand(
            &mut sim,
            &rules,
            owner,
            "MTNK",
            &[wf],
            false,
            &mut FrameEffects::default()
        ));
        assert_eq!(active(&sim, wf, ProductionCategory::Vehicle), Some(hero));
    }

    #[test]
    fn a_held_build_resumes_instead_of_ordering_another() {
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let wf = place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
        let mtnk = sim.intern("MTNK");
        order(&mut sim, &rules, owner, "MTNK", &[wf]).expect("tank");
        assert!(suspend_at_factory(
            &mut sim,
            owner,
            ProductionCategory::Vehicle,
            &[wf],
            Some(mtnk)
        ));
        order(&mut sim, &rules, owner, "MTNK", &[wf]).expect("resume");
        let factory = sim
            .production
            .factories()
            .factory(FactoryHolder::PlayerBuilding(
                wf,
                ProductionCategory::Vehicle,
            ))
            .unwrap();
        assert!(!factory.suspended());
        assert!(sim.production.demands().is_empty());
    }

    #[test]
    fn waiting_orders_hash_only_when_present_and_survive_a_save() {
        use super::super::demand::DemandQueue;
        use std::collections::hash_map::DefaultHasher;
        use std::hash::Hasher;
        let digest = |queue: &DemandQueue| {
            let mut hasher = DefaultHasher::new();
            queue.hash_state(&mut hasher);
            hasher.finish()
        };
        let mut queue = DemandQueue::default();
        assert_eq!(digest(&queue), DefaultHasher::new().finish());
        let (mut sim, _, owner) = setup_sim();
        queue.push(Demand::new(
            owner,
            ProductionCategory::Vehicle,
            sim.intern("MTNK"),
            &[2, 3],
            7,
        ));
        assert_ne!(digest(&queue), DefaultHasher::new().finish());
        let saved = serde_json::to_string(&queue).unwrap();
        assert_eq!(serde_json::from_str::<DemandQueue>(&saved).unwrap(), queue);
    }

    fn advance(sim: &mut Simulation, rules: &RuleSet, frames: usize) {
        for _ in 0..frames {
            let _ = sim.advance_master_frame(
                &[],
                rules,
                None,
                16,
                crate::sim::world::TickLane::Ordinary,
                false,
                &mut FrameEffects::default(),
            );
        }
    }

    /// The same orders play the same world, and the production state saved
    /// through the save codec mid-build, slots and waiting orders included,
    /// goes on exactly as the live one does.
    #[test]
    fn a_saved_production_state_goes_on_as_the_live_one() {
        let start = || {
            let (mut sim, rules, owner) = setup_sim();
            place_building(&mut sim, &rules, 1, "GACNST", (4, 4));
            place_building(&mut sim, &rules, 2, "GAWEAP", (8, 8));
            let east = place_building(&mut sim, &rules, 3, "GAWEAP", (24, 24));
            for scope in [&[][..], &[], &[], &[east]] {
                order(&mut sim, &rules, owner, "MTNK", scope).expect("a tank order");
            }
            advance(&mut sim, &rules, 50);
            (sim, rules)
        };
        let (mut live, rules) = start();
        let (mut restored, _) = start();
        assert_eq!(live.production.demands().len(), 2, "two orders still wait");
        assert_eq!(restored.state_hash(), live.state_hash());

        let saved = crate::util::save_codec::serialize(&restored.production).unwrap();
        restored.production = crate::util::save_codec::deserialize(&saved).unwrap();
        restored
            .validate_restored_factory_state(&rules)
            .expect("the saved slots and orders restore");
        assert_eq!(restored.state_hash(), live.state_hash());

        advance(&mut live, &rules, 900);
        advance(&mut restored, &rules, 900);
        assert!(
            live.production.demands().is_empty(),
            "every order was taken"
        );
        assert_eq!(restored.state_hash(), live.state_hash());
    }

    #[test]
    fn two_war_factories_deliver_mobiles_from_own_doors_independently() {
        let (mut sim, rules, owner) = setup_sim();
        let _cy = place_building(&mut sim, &rules, 1, "GACNST", (4, 4));
        let wf_west = place_building(&mut sim, &rules, 2, "GAWEAP", (8, 8));
        let wf_east = place_building(&mut sim, &rules, 3, "GAWEAP", (24, 24));
        order(&mut sim, &rules, owner, "MTNK", &[wf_west]).expect("west wf tank");
        order(&mut sim, &rules, owner, "MTNK", &[wf_east]).expect("east wf tank");

        // Advance full master frames until both tanks finish and roll out of their own factories.
        let mtnk_id = sim.intern("MTNK");
        for _ in 0..800 {
            let mut step_effects = FrameEffects::default();
            let _ = sim.advance_master_frame(
                &[],
                &rules,
                None,
                16,
                crate::sim::world::TickLane::Ordinary,
                false,
                &mut step_effects,
            );
        }

        let live_tanks: Vec<(u16, u16)> = sim
            .substrate
            .entities
            .ids_of_categories(|c| c.is_unit())
            .into_iter()
            .filter_map(|id| sim.substrate.entities.get_with_status(id))
            .filter(|(e, status)| {
                e.type_ref() == mtnk_id
                    && e.owner() == owner
                    && !status.in_limbo()
                    && status.is_object_alive()
            })
            .map(|(e, _)| (e.position.rx(), e.position.ry()))
            .collect();
        assert_eq!(live_tanks.len(), 2, "both factories must deliver a tank");
        assert!(
            live_tanks
                .iter()
                .any(|&(x, y)| x.abs_diff(8) <= 6 && y.abs_diff(8) <= 6),
            "expected one tank near west factory (8,8), got {live_tanks:?}"
        );
        assert!(
            live_tanks
                .iter()
                .any(|&(x, y)| x.abs_diff(24) <= 6 && y.abs_diff(24) <= 6),
            "expected one tank near east factory (24,24), got {live_tanks:?}"
        );
    }

    #[test]
    fn per_factory_buildings_complete_announce_and_place_via_place_record() {
        let (mut sim, rules, owner) = setup_sim();
        let cy1 = place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let cy2 = place_building(&mut sim, &rules, 2, "GACNST", (14, 6));
        order(&mut sim, &rules, owner, "GAPOWR", &[cy1]).expect("cy1 power plant");
        order(&mut sim, &rules, owner, "GAPOWR", &[cy2]).expect("cy2 power plant");

        // Advance full master frames until both buildings finish constructing.
        for _ in 0..800 {
            let mut step_effects = FrameEffects::default();
            let _ = sim.advance_master_frame(
                &[],
                &rules,
                None,
                16,
                crate::sim::world::TickLane::Ordinary,
                false,
                &mut step_effects,
            );
        }

        let ready_before = super::super::ready_buildings_for_owner(
            &sim.interner,
            &sim.production,
            &rules,
            "Americans",
        );
        assert!(
            !ready_before.is_empty(),
            "ready_buildings_for_owner must report completed per-factory buildings"
        );

        let powr_id = sim.intern("GAPOWR");
        let powr_obj = rules.object("GAPOWR").expect("GAPOWR rule");
        let sel = super::super::ProductionSelection::for_type(&rules, powr_obj)
            .expect("selection for GAPOWR");
        let mut place_effects = FrameEffects::default();
        for cell in [(6, 12), (14, 12)] {
            super::super::place_production_with_overlays(
                &mut sim,
                &rules,
                owner,
                super::super::ProductionPlacement::Selected {
                    selection: sel,
                    cell,
                },
                None,
                &mut place_effects,
            )
            .expect("each per-factory building must place cleanly");
        }

        let live_power_plants = sim
            .substrate
            .entities
            .ids_of_categories(|c| c.is_structure())
            .into_iter()
            .filter_map(|id| sim.substrate.entities.get_with_status(id))
            .filter(|(e, status)| {
                e.type_ref() == powr_id
                    && e.owner() == owner
                    && !status.in_limbo()
                    && status.is_object_alive()
            })
            .count();
        assert_eq!(
            live_power_plants, 2,
            "both placed power plants must exist live on map"
        );
    }

    #[test]
    fn per_factory_abandonment_emits_facts_for_player_building_holder() {
        use crate::sim::production::lifecycle_events_tests::{begin_capture, captured, listen_for};
        use vera20k_wasm_ext_abi::triggers::{
            EVENT_FACTORY_PRODUCT_ABANDONED, EVENT_PRODUCTION_CANCELLED,
        };
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (4, 4));
        let wf = place_building(&mut sim, &rules, 2, "GAWEAP", (8, 8));
        order(&mut sim, &rules, owner, "MTNK", &[wf]).expect("tank order");
        advance(&mut sim, &rules, 25);
        let holder = FactoryHolder::PlayerBuilding(wf, ProductionCategory::Vehicle);
        let factory = sim
            .production
            .factories()
            .factory(holder)
            .expect("independent holder");
        let raw = factory
            .object()
            .and_then(|object| object.entity_id)
            .expect("held limbo product");
        let balance = factory.balance();
        assert!(
            balance > 0 && balance < 700,
            "partial build balance={balance}"
        );
        listen_for(
            &mut sim,
            &[EVENT_FACTORY_PRODUCT_ABANDONED, EVENT_PRODUCTION_CANCELLED],
        );
        begin_capture();
        let owner_index = sim.houses().index_of(owner).unwrap() as u32;
        let before = sim.houses()[&owner].economy().credits();
        sim.detach_all(wf, true, crate::sim::world::UninitContext::new(&rules));
        let after = sim.houses()[&owner].economy().credits();
        let events = captured();
        let abandoned = events
            .iter()
            .find(|c| c.event.kind == EVENT_FACTORY_PRODUCT_ABANDONED)
            .expect("PlayerBuilding abandonment fact");
        assert_eq!(
            (abandoned.event.subject, abandoned.event.house),
            (raw, Some(owner_index))
        );
        let cancel = events
            .iter()
            .find(|c| c.event.kind == EVENT_PRODUCTION_CANCELLED)
            .expect("refunded cancellation fact");
        assert_eq!(cancel.event.subject, raw);
        assert_eq!(cancel.event.house, Some(owner_index));
        assert_eq!(cancel.event.value, i64::from(after - before));
        assert_eq!(cancel.event.value2, i64::from(balance));
        assert_eq!(cancel.event.other, 0);
        assert!(
            sim.production.factories().factory(holder).is_none(),
            "abandoned holder is removed"
        );
    }

    #[test]
    fn selling_holding_yard_cannot_offer_or_witness_its_completed_building() {
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        order(&mut sim, &rules, owner, "GAPOWR", &[]).expect("power plant");
        advance(&mut sim, &rules, 800);
        let powr = sim.intern("GAPOWR");
        let held = super::super::ready_building_entity_for_owner(&sim, &rules, owner, powr)
            .expect("completed building in independent yard");
        assert_eq!(
            sim.module_held_product(owner, ProductionCategory::Building, Some(powr), true),
            Some(held),
            "module product witness names the PlayerBuilding-held building"
        );
        sim.substrate
            .mission_assign_exact(1, MissionId::from_known(MissionType::Selling), 0)
            .unwrap();
        assert!(
            super::super::ready_building_entity_for_owner(&sim, &rules, owner, powr).is_none(),
            "a selling yard no longer offers its held building"
        );
        assert_eq!(
            sim.module_held_product(owner, ProductionCategory::Building, Some(powr), true),
            None
        );
        let powr_obj = rules.object("GAPOWR").unwrap();
        let sel = super::super::ProductionSelection::for_type(&rules, powr_obj)
            .expect("GAPOWR selection");
        assert!(matches!(
            super::super::place_production_with_overlays(
                &mut sim,
                &rules,
                owner,
                super::super::ProductionPlacement::Selected {
                    selection: sel,
                    cell: (6, 12),
                },
                None,
                &mut FrameEffects::default(),
            ),
            Err(CommandRefusal::NotReady)
        ));
        assert_eq!(
            sim.entities().status(held).map(|status| status.in_limbo()),
            Some(true),
            "the completed product stays held by its slot"
        );
    }

    #[test]
    fn module_held_product_completed_house_building_survives_nonempty_queue() {
        use crate::sim::command::Command;
        let rules_text = PER_FACTORY_RULES
            .replace("PerFactoryQueues=yes", "PerFactoryQueues=no")
            .replace("[General]\n", "[General]\nBuildingProductionQueue=yes\n");
        let (mut sim, rules, owner) = setup_with(&rules_text, false);
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        let powr = sim.intern("GAPOWR");
        let command = Command::QueueProduction { type_id: powr };
        assert!(sim.apply_command(owner, &command, Some(&rules)));
        assert!(sim.apply_command(owner, &command, Some(&rules)));
        assert!(
            sim.production
                .factories_mut()
                .test_arm_ready(owner, ProductionCategory::Building)
        );
        let factory = sim
            .production
            .factories()
            .factory(FactoryHolder::House(owner, ProductionCategory::Building))
            .expect("shared building factory");
        assert!(!factory.queue().is_empty(), "the second copy stays queued");
        let id = factory
            .view()
            .complete_object()
            .and_then(|object| object.entity_id)
            .expect("completed product entity");
        assert_eq!(
            sim.module_held_product(owner, ProductionCategory::Building, Some(powr), true),
            Some(id),
            "a non-empty queue behind a ready building does not hide the product"
        );
        assert_eq!(
            sim.module_held_product(owner, ProductionCategory::Building, Some(powr), false),
            None,
            "an in-progress witness still requires an empty queue"
        );
    }

    #[test]
    fn per_factory_place_record_reports_a_spawn() {
        use crate::sim::command::CommandEnvelope;
        let (mut sim, rules, owner) = setup_sim();
        place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
        order(&mut sim, &rules, owner, "GAPOWR", &[]).expect("power plant");
        advance(&mut sim, &rules, 800);
        let powr = sim.intern("GAPOWR");
        let held = super::super::ready_building_entity_for_owner(&sim, &rules, owner, powr)
            .expect("ready per-factory building");
        let record = sim
            .encode_place_building_record(owner, powr, (6, 12), &rules)
            .expect("place record");
        let envelope = CommandEnvelope::synchronized(record, u64::MAX);
        let (executed, spawned) =
            sim.apply_due_commands(&[envelope], &rules, 1, &mut FrameEffects::default());
        assert_eq!(
            (executed, spawned),
            (1, true),
            "a per-factory PlaceRecord must report the placed building as a spawn"
        );
        let (placed, status) = sim
            .entities()
            .get_with_status(held)
            .expect("placed building");
        assert!(!status.in_limbo());
        assert_eq!((placed.position.rx(), placed.position.ry()), (6, 12));
        assert_eq!(placed.owner(), owner);
    }

    /// Phobos `Ext/House/Hooks.UnitFromFactory.cpp:15-23`: the per-factory
    /// delivery path announces a produced object's `VoiceCreated=` under the
    /// owner's human-player gate, queueing it on the object when
    /// `[AudioVisual] IsVoiceCreatedGlobal=yes` and playing it positionally
    /// otherwise.
    #[test]
    fn per_factory_delivery_speaks_voice_created_for_a_human_owner_only() {
        let deliver = |is_global: bool, human: bool, voice: Option<&str>| {
            let (mut sim, mut rules, owner) = setup_with(PER_FACTORY_RULES, human);
            rules.set_phobos_for_test(true);
            rules.phobos_globals.is_voice_created_global = is_global;
            rules
                .object_mut_for_test("MTNK")
                .expect("fixture MTNK")
                .phobos_techno_extras
                .voice_created = voice.map(|name| Some(name.to_owned()));
            place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
            place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
            order(&mut sim, &rules, owner, "MTNK", &[]).expect("tank order");
            sim.sound_events.take_for_test();
            advance(&mut sim, &rules, 800);
            let mtnk = sim.intern("MTNK");
            let created: Vec<u64> =
                sim.substrate
                    .entities
                    .ids_of_categories(|category| category.is_unit())
                    .into_iter()
                    .filter(|&id| {
                        sim.substrate.entities.get(id).is_some_and(|entity| {
                            entity.owner() == owner && entity.type_ref() == mtnk
                        })
                    })
                    .collect();
            assert!(!created.is_empty(), "the factory delivered a tank");
            let events = sim.sound_events.take_for_test();
            (events, rules, owner, created)
        };

        let (events, rules, _, created) = deliver(true, true, Some("VoiceUnitCreated"));
        let cue = rules.sound_name("VoiceUnitCreated");
        assert!(
            events.iter().any(|event| matches!(
                event,
                SimSoundEvent::UnitVoiceRequested { owner, sound_id }
                    if created.contains(owner) && *sound_id == cue
            )),
            "global switch latches the created voice on the delivered tank"
        );

        let (events, rules, owner, _) = deliver(false, true, Some("VoiceUnitCreated"));
        let cue = rules.sound_name("VoiceUnitCreated");
        assert!(
            events.iter().any(|event| matches!(
                event,
                SimSoundEvent::VocAt {
                    sound_id,
                    audible_to: Some([a, b]),
                    ..
                } if *sound_id == cue && *a == owner && *b == owner
            )),
            "positional arm plays the created cue for its owner"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, SimSoundEvent::UnitVoiceRequested { .. }))
        );

        let (events, rules, _, _) = deliver(true, false, Some("VoiceUnitCreated"));
        let cue = rules.sound_name("VoiceUnitCreated");
        assert!(
            !events.iter().any(|event| match event {
                SimSoundEvent::UnitVoiceRequested { sound_id, .. }
                | SimSoundEvent::VocAt { sound_id, .. } => *sound_id == cue,
                _ => false,
            }),
            "a computer owner gets no created voice"
        );

        let (events, _, _, _) = deliver(true, true, None);
        assert!(
            !events.iter().any(|event| matches!(
                event,
                SimSoundEvent::UnitVoiceRequested { .. } | SimSoundEvent::VocAt { .. }
            )),
            "an unset VoiceCreated adds no voice event"
        );
    }

    /// `HouseClass::IsHumanPlayer @ 0x0050B6F0` gates both `EVA_UnitReady`
    /// (`SimSoundEvent::UnitComplete`) and the Phobos `VoiceCreated` arm.
    /// In a skirmish only the current player's house qualifies, so another
    /// human house's per-factory delivery must not emit `UnitComplete`.
    #[test]
    fn per_factory_unit_complete_uses_the_current_player_gate() {
        let deliver = |current_is_owner: bool| {
            let (mut sim, rules, owner) = setup_with(PER_FACTORY_RULES, true);
            let other = sim.intern("Russians");
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    other, 1, None, true, 50_000, 10,
                ));
            // A live base keeps the other human house from being defeated the
            // moment the skirmish frame updates its house.
            super::super::tests::spawn_structure(&mut sim, &rules, 3, "Russians", "GACNST", 16, 16);
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            sim.session
                .set_current_house_for_test(Some(if current_is_owner { owner } else { other }));
            place_building(&mut sim, &rules, 1, "GACNST", (6, 6));
            place_building(&mut sim, &rules, 2, "GAWEAP", (10, 10));
            order(&mut sim, &rules, owner, "MTNK", &[]).expect("tank order");
            sim.sound_events.take_for_test();
            advance(&mut sim, &rules, 800);
            sim.sound_events
                .take_for_test()
                .into_iter()
                .filter(|event| {
                    matches!(
                        event,
                        SimSoundEvent::UnitComplete { owner: event_owner, .. }
                            if *event_owner == owner
                    )
                })
                .count()
        };
        assert_eq!(
            deliver(false),
            0,
            "a human house that is not the current player stays silent in skirmish"
        );
        assert_eq!(
            deliver(true),
            1,
            "the current player hears EVA_UnitReady for the delivered tank"
        );
    }
}
