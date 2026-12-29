//! Production owns the global enqueue order and the factories it orders.
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use super::super::demand::{Demand, DemandQueue};
use super::super::live_rules::{LiveProductionRules, LiveWrite};
#[cfg(debug_assertions)]
use super::PRODUCTION_STEPS;
use super::{
    EnqueueOutcome, FactoryEdit, FactoryHolder, FactoryRegistry, ProductionCategory,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;

/// Player production state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductionState {
    // Primary building bit per retained building. Peers are grouped by raw
    // Factory type and Naval, not by sidebar queue, and only matching non-limbo
    // peers clear on reassignment, so a limbo peer can keep its flag beside the
    // chosen on-map factory. This is the sole primary-state owner; the House
    // factory queue slots remain in `factories`.
    primary_factories: BTreeSet<u64>,
    /// The monotonic temporal stamp the next accepted enqueue takes.
    next_enqueue_order: u64,
    /// House queues and factories attached to individual buildings. Each
    /// factory retains its active product and ordered queue; the global
    /// factory update charges the owning House before the House update.
    factories: FactoryRegistry,
    /// Rules a Wasm module changed during the match (`live_rules`).
    #[serde(default)]
    live_rules: LiveProductionRules,
    /// VERA (`PerFactoryQueues=yes`): the orders waiting for a factory,
    /// oldest first (`demand`). Empty in stock play.
    #[serde(default)]
    demand: DemandQueue,
}

impl ProductionState {
    /// The next global production order, retained across House and building factories.
    pub fn next_enqueue_order(&self) -> u64 {
        self.next_enqueue_order
    }

    pub fn factories(&self) -> &FactoryRegistry {
        &self.factories
    }

    /// VERA (`PerFactoryQueues=yes`): every order waiting for a factory,
    /// oldest first.
    pub fn demands(&self) -> &[Demand] {
        self.demand.entries()
    }

    pub fn demand_mut(&mut self) -> &mut DemandQueue {
        &mut self.demand
    }

    /// The enqueue stamp a per-factory order takes when it is accepted.
    pub fn take_enqueue_order(&mut self) -> u64 {
        let order = self.next_enqueue_order;
        self.next_enqueue_order = order.saturating_add(1);
        order
    }

    /// What BuildLimit counts as in production (`FactoryRegistry::count_total`),
    /// plus the per-factory orders still waiting for a factory.
    pub fn count_total(
        &self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
    ) -> i32 {
        self.factories
            .count_total(owner, category, type_id)
            .wrapping_add(self.demand.count(owner, category, type_id))
    }

    /// The waiting per-factory orders; nothing while there are none.
    pub fn hash_demands(&self, hasher: &mut impl Hasher) {
        self.demand.hash_state(hasher);
    }

    /// The production rules in force over the reader output.
    pub fn live_rules(&self) -> &LiveProductionRules {
        &self.live_rules
    }

    /// Write one allowlisted in-match production rule value.
    pub fn write_live_rule(
        &mut self,
        rules: &RuleSet,
        section: &str,
        key: &str,
        value: &str,
    ) -> LiveWrite {
        self.live_rules.write(rules, section, key, value)
    }

    pub fn edit_factories(&mut self) -> FactoryEdit<'_> {
        self.factories.edit()
    }

    /// Remove `holder`'s factory after abandonment or when left with nothing to build.
    pub fn delete_factory(&mut self, holder: FactoryHolder) {
        self.edit_factories().remove_factory(holder);
    }

    /// The end of `HouseClass::Update_FactoriesQueues`
    /// (`0x0050928C..0x005092A0`): delete `owner`'s House factory of `category`
    /// when it holds nothing and nothing waits.
    pub fn delete_empty_factory(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        category: ProductionCategory,
    ) {
        if !rules.keeps_empty_production_lines()
            && self
                .factories()
                .view(owner, category)
                .is_some_and(|factory| factory.object.is_none() && factory.queue.is_empty())
        {
            self.delete_factory(FactoryHolder::House(owner, category));
        }
    }

    /// Clear `holder`'s held object reference after its destructor completes.
    pub fn finish_abandon(&mut self, holder: FactoryHolder) {
        self.edit_factories().finish_abandon(holder);
    }

    /// Begin production in `(owner, category)`'s House slot, or queue behind
    /// the active build. An accepted request consumes one enqueue stamp even
    /// when it re-arms an idle factory whose original construction order stays.
    pub fn enqueue(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        cost: i32,
        max_queued: i32,
        at_build_limit: bool,
        force: bool,
    ) -> EnqueueOutcome {
        self.enqueue_at(
            FactoryHolder::House(owner, category),
            owner,
            category,
            type_id,
            cost,
            max_queued,
            at_build_limit,
            force,
        )
    }

    pub fn enqueue_at(
        &mut self,
        holder: FactoryHolder,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        cost: i32,
        max_queued: i32,
        at_build_limit: bool,
        force: bool,
    ) -> EnqueueOutcome {
        let outcome = self.factories.enqueue_at(
            holder,
            owner,
            category,
            type_id,
            self.next_enqueue_order,
            cost,
            max_queued,
            at_build_limit,
            force,
        );
        if outcome != EnqueueOutcome::AppendRefused {
            self.next_enqueue_order = self.next_enqueue_order.saturating_add(1);
        }
        outcome
    }

    /// Register a building-owned AI factory before starting its product.
    pub fn create_building_factory(
        &mut self,
        building: u64,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        cost: i32,
    ) {
        let order = self.next_enqueue_order;
        self.next_enqueue_order = order.saturating_add(1);
        self.factories
            .create_building_factory(building, owner, category, type_id, order, cost);
    }

    /// Drop a matching held product pointer when its entity expires.
    pub fn factory_product_expired(&mut self, id: u64) -> bool {
        self.factories.pointer_expired(id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn factories_mut(&mut self) -> &mut FactoryRegistry {
        self.factories_mut_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_next_enqueue_order_for_test(&mut self, value: u64) {
        self.next_enqueue_order = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn factories_mut_for_test(&mut self) -> &mut FactoryRegistry {
        &mut self.factories
    }

    /// Mark `id` as a primary factory. Callers clear matching peers first.
    pub fn mark_primary_factory(&mut self, id: u64) {
        self.primary_factories.insert(id);
    }

    /// Clear `id`'s primary flag without selecting a replacement.
    pub fn clear_primary_factory(&mut self, id: u64) {
        self.primary_factories.remove(&id);
    }

    /// Whether this retained building has its primary factory flag set.
    pub fn is_primary_factory(&self, id: u64) -> bool {
        self.primary_factories.contains(&id)
    }

    /// A primary flag follows its building through limbo, until removal.
    pub fn retain_primary_factory_links(&mut self, present: impl Fn(u64) -> bool) {
        self.primary_factories.retain(|&id| present(id));
    }

    /// Fold every retained primary flag in ID order; no flag folds nothing.
    pub fn hash_primary_factories(&self, hasher: &mut impl Hasher) {
        for id in &self.primary_factories {
            id.hash(hasher);
        }
    }

    /// Fold all authoritative production state in deterministic lockstep order
    /// (primary flags, enqueue cursor, construction-ordered factories, live
    /// rules when present, and per-factory waiting demands when present).
    pub fn hash_state(&self, hasher: &mut impl Hasher) {
        self.hash_primary_factories(hasher);
        self.next_enqueue_order.hash(hasher);
        for (holder, factory) in self.factories.holders_insertion_ordered() {
            if let FactoryHolder::Building(building) = holder {
                b"building-factory-v1".hash(hasher);
                building.hash(hasher);
            }
            if let FactoryHolder::PlayerBuilding(building, category) = holder {
                b"player-building-factory-v1".hash(hasher);
                building.hash(hasher);
                category.hash(hasher);
            }
            factory.hash_state(hasher);
        }
        if !self.live_rules.is_empty() {
            b"live-production-rules-v1".hash(hasher);
            self.live_rules.hash(hasher);
        }
        self.demand.hash_state(hasher);
    }

    /// Debug-only invariants on the authoritative factory registry: strictly
    /// increasing construction order, monotonic queue tail stamps, bounded
    /// progress, and non-negative remaining balance.
    #[cfg(debug_assertions)]
    pub fn debug_assert_invariants(&self, tick: u64) {
        let ordered = self.factories.iter_insertion_ordered();
        let mut prev_seq: Option<u64> = None;
        for f in &ordered {
            if let Some(p) = prev_seq {
                debug_assert!(
                    f.insertion_seq() > p,
                    "tick {}: insertion_seq must be strictly increasing across the sweep ({} after {})",
                    tick,
                    f.insertion_seq(),
                    p,
                );
            }
            prev_seq = Some(f.insertion_seq());
            let mut tail_prev = f.insertion_seq();
            for e in f.queue() {
                debug_assert!(
                    e.enqueue_order > tail_prev,
                    "tick {} {:?}/{:?}: tail enqueue_order must strictly exceed active + prior tail ({} after {})",
                    tick,
                    f.owner(),
                    f.category(),
                    e.enqueue_order,
                    tail_prev,
                );
                tail_prev = e.enqueue_order;
            }
            debug_assert!(
                f.progress() <= PRODUCTION_STEPS,
                "tick {} {:?}/{:?}: progress {} exceeds {}",
                tick,
                f.owner(),
                f.category(),
                f.progress(),
                PRODUCTION_STEPS,
            );
            debug_assert!(
                f.balance() >= 0,
                "tick {} {:?}/{:?}: balance {} is negative",
                tick,
                f.owner(),
                f.category(),
                f.balance(),
            );
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_primary_factory_for_test(&mut self, id: u64) {
        self.mark_primary_factory(id);
    }
}

impl Default for ProductionState {
    fn default() -> Self {
        Self {
            primary_factories: BTreeSet::new(),
            next_enqueue_order: 1,
            factories: FactoryRegistry::default(),
            live_rules: Default::default(),
            demand: DemandQueue::default(),
        }
    }
}
