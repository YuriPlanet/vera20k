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

use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_base_building::BuildingExit;
use crate::sim::command::CommandRefusal;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::production::ProductionState;
use crate::sim::world::{
    CallFollowUps, FrameEffects, SimSoundEvent, Simulation, cost_of, entity_object_type,
    owner_is_human,
};

fn is_entity_selling(entity: &GameEntity) -> bool {
    let selling = MissionId::from_known(MissionType::Selling);
    entity.mission.effective() == selling || entity.mission.queued() == selling
}

use super::CancelOutcome;
use super::can_build::{available_factories, check_build_limit};
use super::factory::{
    EnqueueOutcome, FactoryHolder, PRODUCTION_STEPS, held_time_to_build_with_speed,
};
use super::factory_lifecycle::{
    BuiltObject, abandon_production, record_last_built, settle_abandoned, start_active_production,
};
use super::production_queue::exit_produced_object;
use super::production_tech::{factory_category_for_building, production_category_for_object};
use super::production_types::ProductionCategory;

/// Read-only projection of one player factory building's queue slot for the
/// client's bottom production bar.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerFactorySlotView {
    pub building_id: u64,
    pub type_id: InternedId,
    pub display_name: String,
    /// Native factory category of the building (`Building`, `Infantry`, `Vehicle`, `Aircraft`, `Ship`).
    pub factory_category: ProductionCategory,
    /// Queue slot category: identical to `factory_category`, except each
    /// Construction Yard emits both a `Building` slot and a `Defense` slot.
    pub queue_category: ProductionCategory,
    pub is_primary: bool,
    pub active_type_id: Option<InternedId>,
    pub active_display_name: Option<String>,
    pub progress: f32,
    pub is_ready: bool,
    pub is_on_hold: bool,
    /// The product in this slot (if any) plus the waiting orders bound to
    /// this factory (its scope includes it).
    pub queued_count: usize,
    /// The types of the waiting orders bound to this factory, oldest first.
    pub bound_types: Vec<InternedId>,
    /// How many of them are bound to this factory alone (a group's orders
    /// belong to the group).
    pub own_waiting: usize,
    pub world_cell: (u16, u16),
    /// The building is online: not EMPed, powered off or cut from its
    /// `PoweredBy=` source, so it takes orders.
    pub online: bool,
    /// Frames left on a running build: the steps left times the current step
    /// rate. None when idle, held or finished.
    pub eta_frames: Option<u32>,
}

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
        let Some(entity) = sim.substrate.entities.get(building_id) else {
            continue;
        };
        if entity.category() != EntityCategory::Structure
            || entity.owner() != owner_id
            || entity.lifecycle.in_limbo()
            || !entity.lifecycle.object_alive()
            || is_entity_selling(entity)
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
                v.object.is_some() && !v.is_running() && v.complete_object().is_none()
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
                .filter(|v| v.is_running() && v.complete_object().is_none())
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
                online: entity.building_online(),
                eta_frames,
            });
        }
    }
    slots
}

/// One per-factory order waiting for a factory
/// (docs/en/multi-factory-production.md). `scope` lists the factories
/// it is bound to, sorted and without repeats; empty means any factory (ALL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Demand {
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
    scope: Vec<u64>,
    enqueue_order: u64,
}

impl Demand {
    pub fn owner(&self) -> InternedId {
        self.owner
    }

    pub fn category(&self) -> ProductionCategory {
        self.category
    }

    pub fn type_id(&self) -> InternedId {
        self.type_id
    }

    /// The factories this order is bound to; empty for any factory (ALL).
    pub fn scope(&self) -> &[u64] {
        &self.scope
    }

    /// The enqueue stamp it took when accepted.
    pub fn enqueue_order(&self) -> u64 {
        self.enqueue_order
    }

    /// Whether a view of `selection` (sorted; empty for ALL) shows this
    /// order: ALL shows every order, a selection the orders bound to any of
    /// its factories.
    pub fn visible_in(&self, selection: &[u64]) -> bool {
        selection.is_empty()
            || self
                .scope
                .iter()
                .any(|id| selection.binary_search(id).is_ok())
    }
}

/// The per-factory orders waiting for a factory, oldest first. Its owner is
/// `ProductionState`; only this module changes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DemandQueue(Vec<Demand>);

impl DemandQueue {
    pub(super) fn entries(&self) -> &[Demand] {
        &self.0
    }

    /// The waiting orders of `owner` for `type_id`, which BuildLimit counts.
    pub(super) fn count(&self, owner: InternedId, type_id: InternedId) -> i32 {
        self.0
            .iter()
            .filter(|demand| demand.owner == owner && demand.type_id == type_id)
            .count() as i32
    }

    /// Folds nothing while empty, so stock play keeps its hash.
    pub(super) fn hash_state(&self, hasher: &mut impl Hasher) {
        if self.0.is_empty() {
            return;
        }
        b"per-factory-demand-v1".hash(hasher);
        (self.0.len() as u64).hash(hasher);
        for demand in &self.0 {
            demand.owner.hash(hasher);
            demand.category.hash(hasher);
            demand.type_id.hash(hasher);
            (demand.scope.len() as u64).hash(hasher);
            for id in &demand.scope {
                id.hash(hasher);
            }
            demand.enqueue_order.hash(hasher);
        }
    }
}

/// Sorted and without repeats, as a `Demand`'s scope keeps it.
fn normalized(scope: &[u64]) -> Vec<u64> {
    let mut scope = scope.to_vec();
    scope.sort_unstable();
    scope.dedup();
    scope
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
    let scope = normalized(scope);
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
        .demands()
        .iter()
        .filter(|demand| demand.owner == owner_id && demand.category == category)
        .count();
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
    sim.production.demand_mut().0.push(Demand {
        owner: owner_id,
        category,
        type_id: type_interned,
        scope,
        enqueue_order,
    });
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
    if !any_idle_factory(sim, rules, owner, category) {
        return;
    }
    let mut index = 0;
    while index < sim.production.demands().len() {
        let demand = &sim.production.demands()[index];
        if demand.owner != owner || demand.category != category {
            index += 1;
            continue;
        }
        let Some(obj) =
            sim.interner
                .object_type_in_category(demand.type_id, category.object_category(), rules)
        else {
            sim.production.demand_mut().0.remove(index);
            continue;
        };
        let mut demand = sim.production.demand_mut().0.remove(index);
        demand.scope.retain(|&id| {
            sim.substrate.entities.get(id).is_some_and(|entity| {
                entity.category() == EntityCategory::Structure
                    && entity.owner() == owner
                    && !entity.lifecycle.in_limbo()
                    && entity.lifecycle.object_alive()
            })
        });
        let chosen = idle_taker(
            sim,
            available_for(sim, rules, owner, obj),
            &demand.scope,
            category,
        );
        let started =
            chosen.is_some_and(|id| start_at(sim, rules, owner, obj, demand.type_id, id, effects));
        if !started {
            sim.production.demand_mut().0.insert(index, demand);
            index += 1;
        }
    }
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
        sim.substrate.entities.get(id).is_some_and(|entity| {
            entity.owner() == owner
                && entity.lifecycle.object_alive()
                && !entity.lifecycle.in_limbo()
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

/// The lowest-id factory of `available` in `scope` (any of them when empty)
/// whose `category` slot holds nothing: where [`pull`] starts an order.
fn idle_taker(
    sim: &Simulation,
    available: Vec<u64>,
    scope: &[u64],
    category: ProductionCategory,
) -> Option<u64> {
    available
        .into_iter()
        .filter(|id| scope.is_empty() || scope.binary_search(id).is_ok())
        .filter(|&id| factory_idle(sim, id, category))
        .min()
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
    type_id: &str,
) -> Vec<u64> {
    let (Some(owner), Some(obj)) = (sim.interner.get(owner), rules.object(type_id)) else {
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
    let lines: std::collections::BTreeSet<(InternedId, ProductionCategory)> = sim
        .production
        .demands()
        .iter()
        .map(|demand| (demand.owner, demand.category))
        .collect();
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
    let category = production_category_for_object(obj);
    let Some(owner_id) = sim.interner.key_id(owner.into()) else {
        return false;
    };
    let type_interned = sim.interner.intern(&obj.id);
    let scope = normalized(scope);
    let shown = |demand: &Demand| {
        demand.owner == owner_id && demand.type_id == type_interned && demand.visible_in(&scope)
    };
    let mut cancelled = false;
    if all {
        let before = sim.production.demands().len();
        sim.production
            .demand_mut()
            .0
            .retain(|demand| !shown(demand));
        cancelled = sim.production.demands().len() != before;
    } else if let Some(index) = sim.production.demands().iter().rposition(shown) {
        sim.production.demand_mut().0.remove(index);
        return true;
    }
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
    let building_queue = rules.general.building_production_queue;
    for (_, building) in builds {
        let holder = FactoryHolder::PlayerBuilding(building, category);
        let outcome = sim.production.edit_factories().cancel_one_holder(
            holder,
            Some(type_interned),
            all,
            build_cat,
            building_queue,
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
    let still_alive = sim.substrate.entities.get(building_id).is_some_and(|e| {
        e.category() == EntityCategory::Structure
            && e.owner() == owner_id
            && !e.lifecycle.in_limbo()
            && e.lifecycle.object_alive()
            && !is_entity_selling(e)
    });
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
    let ready: Vec<(
        FactoryHolder,
        InternedId,
        ProductionCategory,
        InternedId,
        Option<u64>,
    )> = sim
        .production
        .factories()
        .holders_insertion_ordered()
        .filter_map(|(holder, f)| {
            let FactoryHolder::PlayerBuilding(_, category) = holder else {
                return None;
            };
            if !matches!(
                category,
                ProductionCategory::Building | ProductionCategory::Defense
            ) {
                return None;
            }
            if f.progress() < PRODUCTION_STEPS {
                return None;
            }
            let obj = f.object()?;
            if obj.completion_accounted {
                return None;
            }
            Some((holder, f.owner(), category, obj.type_id, obj.entity_id))
        })
        .collect();

    for (holder, owner_id, category, type_id, entity_id) in ready {
        if !sim
            .production
            .edit_factories()
            .account_completed_holder_once(holder)
        {
            continue;
        }
        if sim
            .interner
            .object_type_in_category(type_id, category.object_category(), rules)
            .is_some_and(|obj| obj.category == ObjectCategory::Building)
        {
            sim.sound_events.emit(SimSoundEvent::BuildingComplete {
                owner: owner_id,
                type_id,
            });
        }
        if let Some(stable_id) = entity_id
            && sim
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|e| e.category() == EntityCategory::Structure)
        {
            sim.lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::ProductionBuildingReady {
                    owner: owner_id,
                    category,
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
    let ready: Vec<(
        FactoryHolder,
        u64,
        InternedId,
        ProductionCategory,
        InternedId,
        u64,
    )> = sim
        .production
        .factories()
        .holders_insertion_ordered()
        .filter_map(|(holder, f)| {
            let FactoryHolder::PlayerBuilding(building_id, category) = holder else {
                return None;
            };
            if matches!(
                category,
                ProductionCategory::Building | ProductionCategory::Defense
            ) {
                return None;
            }
            if f.progress() < PRODUCTION_STEPS {
                return None;
            }
            let obj = f.object()?;
            let entity_id = obj.entity_id?;
            Some((
                holder,
                building_id,
                f.owner(),
                category,
                obj.type_id,
                entity_id,
            ))
        })
        .collect();

    for (holder, building_id, owner_id, category, product_type_id, entity_id) in ready {
        let building_ok = sim.substrate.entities.get(building_id).is_some_and(|e| {
            e.category() == EntityCategory::Structure
                && e.owner() == owner_id
                && !e.lifecycle.in_limbo()
                && e.lifecycle.object_alive()
                && !is_entity_selling(e)
        });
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
        let mut exit = exit_produced_object(
            sim,
            rules,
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
                let alt_exit = exit_produced_object(
                    sim,
                    rules,
                    alt_id,
                    entity_id,
                    (0, 0),
                    overlay_registry,
                    effects,
                );
                if alt_exit == BuildingExit::Placed {
                    exit = alt_exit;
                    delivery_building_id = alt_id;
                    break;
                }
            }
        }
        if exit == BuildingExit::Placed {
            if owner_is_human(&sim.session, &sim.houses, owner_id)
                && let Some(factory_entity) = sim.substrate.entities.get(delivery_building_id)
            {
                let coords = crate::sim::movement::ground_pose::object_get_coords(
                    factory_entity,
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
            sim.raise_module_event(
                rules,
                effects,
                ModuleEvent::birth(entity_id, Some(delivery_building_id)),
            );
            promote_or_remove_holder(sim, rules, owner_id, holder, effects);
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
            factories_able_to_take(&sim, &rules, "Americans", "MTNK"),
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
        let abandons = super::super::factory_lifecycle::recalculate_strips(&sim, &rules, owner);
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
        use std::collections::hash_map::DefaultHasher;
        let digest = |queue: &DemandQueue| {
            let mut hasher = DefaultHasher::new();
            queue.hash_state(&mut hasher);
            hasher.finish()
        };
        let mut queue = DemandQueue::default();
        assert_eq!(digest(&queue), DefaultHasher::new().finish());
        let (mut sim, _, owner) = setup_sim();
        queue.0.push(Demand {
            owner,
            category: ProductionCategory::Vehicle,
            type_id: sim.intern("MTNK"),
            scope: vec![2, 3],
            enqueue_order: 7,
        });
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
        crate::sim::production::validate_restored_factory_state(
            &restored.substrate.entities,
            &restored.substrate.slave_managers,
            &restored.interner,
            &restored.production,
            &rules,
        )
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
            .ids_of_categories(|c| c == EntityCategory::Unit)
            .into_iter()
            .filter_map(|id| sim.substrate.entities.get(id))
            .filter(|e| {
                e.type_ref() == mtnk_id
                    && e.owner() == owner
                    && !e.lifecycle.in_limbo()
                    && e.lifecycle.object_alive()
            })
            .map(|e| (e.position.rx(), e.position.ry()))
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
            .ids_of_categories(|c| c == EntityCategory::Structure)
            .into_iter()
            .filter_map(|id| sim.substrate.entities.get(id))
            .filter(|e| {
                e.type_ref() == powr_id
                    && e.owner() == owner
                    && !e.lifecycle.in_limbo()
                    && e.lifecycle.object_alive()
            })
            .count();
        assert_eq!(
            live_power_plants, 2,
            "both placed power plants must exist live on map"
        );
    }
}
