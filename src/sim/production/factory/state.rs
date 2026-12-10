//! Production owns the global enqueue order and the factories it orders.
use super::super::per_factory::{Demand, DemandQueue};
use super::{EnqueueOutcome, FactoryEdit, FactoryHolder, FactoryRegistry, ProductionCategory};
use crate::sim::intern::InternedId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Player production state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductionState {
    // Building+3D3, one byte per retained building. Building448070/448160
    // group peers by the raw Factory value and Naval, not by sidebar queue,
    // and clear only matching non-limbo peers, so a limbo peer can keep its
    // flag beside the chosen on-map factory. This is the sole primary-state
    // owner; the House FactoryClass queue slots remain in `factories`.
    primary_factories: BTreeSet<u64>,
    /// The monotonic temporal stamp the next accepted enqueue takes.
    next_enqueue_order: u64,
    /// House queues and factories attached to individual buildings. Each
    /// factory retains its active product and ordered queue; the global
    /// factory update charges the owning House before the House update.
    factories: FactoryRegistry,
    /// Rules a Wasm module changed during the match (`live_rules`).
    #[serde(default)]
    live_rules: crate::sim::production::LiveProductionRules,
    /// VERA (`PerFactoryQueues=yes`): the orders waiting for a factory,
    /// oldest first (`per_factory`). Empty in stock play.
    #[serde(default)]
    demand: DemandQueue,
}

impl crate::sim::world::Simulation {
    /// The live rules' one writer, a Wasm module's `rules_set` during a
    /// match: `value` (INI text) to an allowlisted production `key` of
    /// `section` ([`crate::sim::production::LiveProductionRules::write`]).
    /// Every house's builds take the new rate at the end of the module
    /// phase, once however many writes there were.
    pub fn write_live_rule(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        section: &str,
        key: &str,
        value: &str,
    ) -> crate::sim::production::LiveWrite {
        let written = self.production.live_rules.write(rules, section, key, value);
        if matches!(written, crate::sim::production::LiveWrite::Written) {
            self.ext_modules.note_live_rule_write();
        }
        written
    }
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

    pub(in crate::sim::production) fn demand_mut(&mut self) -> &mut DemandQueue {
        &mut self.demand
    }

    /// The enqueue stamp a per-factory order takes when it is accepted.
    pub(in crate::sim::production) fn take_enqueue_order(&mut self) -> u64 {
        let order = self.next_enqueue_order;
        self.next_enqueue_order = order.saturating_add(1);
        order
    }

    /// What BuildLimit counts as in production (`FactoryRegistry::count_total`,
    /// `FactoryClass::CountTotal @ 0x004CA670`), plus the per-factory orders
    /// still waiting for a factory.
    pub(crate) fn count_total(
        &self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
    ) -> i32 {
        self.factories
            .count_total(owner, category, type_id)
            .wrapping_add(self.demand.count(owner, type_id))
    }

    /// The waiting per-factory orders; nothing while there are none.
    pub(crate) fn hash_demands(&self, hasher: &mut impl std::hash::Hasher) {
        self.demand.hash_state(hasher);
    }

    /// The production rules in force over the reader output.
    pub fn live_rules(&self) -> &crate::sim::production::LiveProductionRules {
        &self.live_rules
    }

    pub(in crate::sim::production) fn edit_factories(&mut self) -> FactoryEdit<'_> {
        self.factories.edit()
    }

    /// The delete (`vt+0x20`) of `holder`'s factory: after
    /// `FactoryClass::AbandonProduction @ 0x004C9FF0`
    /// ([`crate::sim::world::CallFollowUp::DeleteFactory`]), or a House
    /// factory's left with nothing to build (HouseAbandon `0x004FAC2D`,
    /// `0x00509140`'s empty check).
    pub(crate) fn delete_factory(&mut self, holder: FactoryHolder) {
        self.edit_factories().remove_factory(holder);
    }

    /// AbandonProduction's held=NULL (`0x004CA0FF`) of `holder`'s factory,
    /// after the held object's destructor
    /// ([`crate::sim::world::CallFollowUp::AbandonTail`]).
    pub(crate) fn finish_abandon(&mut self, holder: FactoryHolder) {
        self.edit_factories().finish_abandon(holder);
    }

    /// House Begin_Production (0x004FA350) and forced StartNext (0x004CA60A).
    /// An accepted request spends one order even when it re-arms an idle
    /// factory and its original construction order stays in place.
    pub(in crate::sim::production) fn enqueue(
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

    pub(in crate::sim::production) fn enqueue_at(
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

    /// Building Factory_AI publishes the Factory (0x00450387) before
    /// starting its product (0x0045039A). A failed start still spent its order.
    pub(in crate::sim::production) fn create_building_factory(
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

    /// FactoryClass::PointerExpired (0x004CA580) only drops a matching product.
    pub(in crate::sim) fn factory_product_expired(&mut self, id: u64) -> bool {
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

    /// Set the native primary byte. Building448070/448160 own which peers
    /// clear first; this store keeps no group of its own.
    pub(in crate::sim::production) fn set_primary_factory(&mut self, id: u64) {
        self.primary_factories.insert(id);
    }
    /// Clear the native primary byte without choosing a replacement. Unlimbo
    /// and ChangeOwner write it; destruction removes its retained identity.
    /// Limbo preserves the byte, while FindFactory filters the limbo object.
    pub(crate) fn clear_primary_factory(&mut self, id: u64) {
        self.primary_factories.remove(&id);
    }
    /// Whether this retained building has its native primary flag
    /// (`TechnoClass+0x3D3`). Limbo preserves that flag; production eligibility
    /// and display admission remain with their respective consumers.
    pub fn is_primary_factory(&self, id: u64) -> bool {
        self.primary_factories.contains(&id)
    }
    pub(crate) fn retain_primary_factory_links(&mut self, live: &BTreeSet<u64>) {
        self.primary_factories.retain(|id| live.contains(id));
    }
    /// Every retained primary flag, in id order; no flag folds nothing.
    pub(crate) fn hash_primary_factories(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        for id in &self.primary_factories {
            id.hash(hasher);
        }
    }
    /// Fixtures outside this module set one byte; they clear any other
    /// flag they placed themselves.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_primary_factory_for_test(&mut self, id: u64) {
        self.set_primary_factory(id);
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
