// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Waiting orders for per-factory queues (`[General] PerFactoryQueues=yes`).
//!
//! Each waiting order is stored in oldest-first enqueue order, bound either to
//! a sorted, deduplicated list of factory building IDs or to an empty scope
//! meaning any eligible factory of that house.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::sim::intern::InternedId;

use super::production_types::ProductionCategory;

/// One per-factory order waiting for an idle factory. `scope` lists the
/// factories it is bound to, sorted and without repeats; empty means any
/// eligible factory (ALL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Demand {
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
    scope: Vec<u64>,
    enqueue_order: u64,
}

impl Demand {
    /// Construct a new demand whose scope is sorted and deduplicated.
    pub fn new(
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        scope: &[u64],
        enqueue_order: u64,
    ) -> Self {
        Self {
            owner,
            category,
            type_id,
            scope: normalize_scope(scope),
            enqueue_order,
        }
    }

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

    /// Keep only factory IDs approved by `predicate`; if none remain, the
    /// scope becomes empty (ALL) so the order falls back to any eligible factory.
    pub fn retain_scope(&mut self, predicate: impl FnMut(&u64) -> bool) {
        self.scope.retain(predicate);
    }

    /// The enqueue stamp it took when accepted.
    pub fn enqueue_order(&self) -> u64 {
        self.enqueue_order
    }

    /// Whether a view of `selection` (sorted; empty for ALL) shows this order:
    /// ALL shows every order, a selection shows orders bound to any selected
    /// factory.
    pub fn visible_in(&self, selection: &[u64]) -> bool {
        selection.is_empty()
            || self
                .scope
                .iter()
                .any(|id| selection.binary_search(id).is_ok())
    }
}

/// Normalize a factory selection scope to sorted, unique building IDs.
pub fn normalize_scope(scope: &[u64]) -> Vec<u64> {
    let mut scope = scope.to_vec();
    scope.sort_unstable();
    scope.dedup();
    scope
}

/// The per-factory orders waiting for a factory, oldest first. Owned by
/// `ProductionState`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DemandQueue(Vec<Demand>);

impl DemandQueue {
    pub fn entries(&self) -> &[Demand] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn push(&mut self, demand: Demand) {
        self.0.push(demand);
    }

    pub fn remove(&mut self, index: usize) -> Demand {
        self.0.remove(index)
    }

    pub fn insert(&mut self, index: usize, demand: Demand) {
        self.0.insert(index, demand);
    }

    /// Number of waiting orders for `owner` and `category`.
    pub fn count_category(&self, owner: InternedId, category: ProductionCategory) -> usize {
        self.0
            .iter()
            .filter(|demand| demand.owner == owner && demand.category == category)
            .count()
    }

    /// Waiting orders count toward the limit of their own object type.
    pub fn count(
        &self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
    ) -> i32 {
        self.0
            .iter()
            .filter(|demand| {
                demand.owner == owner
                    && demand.category.object_category() == category.object_category()
                    && demand.type_id == type_id
            })
            .count() as i32
    }

    /// Distinct `(owner, category)` lines currently holding at least one waiting order,
    /// in deterministic sorted order.
    pub fn pending_lines(&self) -> BTreeSet<(InternedId, ProductionCategory)> {
        self.0
            .iter()
            .map(|demand| (demand.owner, demand.category))
            .collect()
    }

    /// Cancel waiting orders for `(owner, type_id)` visible in normalized `scope`.
    /// When `all` is true, drops every matching order and returns how many were removed;
    /// when `all` is false, drops only the newest matching order (returning 1 or 0).
    pub fn cancel_matching(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        normalized_scope: &[u64],
        all: bool,
    ) -> usize {
        let shown = |demand: &Demand| {
            demand.owner == owner
                && demand.type_id == type_id
                && demand.category == category
                && demand.visible_in(normalized_scope)
        };
        if all {
            let before = self.0.len();
            self.0.retain(|demand| !shown(demand));
            before.saturating_sub(self.0.len())
        } else if let Some(index) = self.0.iter().rposition(shown) {
            self.0.remove(index);
            1
        } else {
            0
        }
    }

    /// Folds nothing while empty so stock play keeps its lockstep hash.
    pub fn hash_state(&self, hasher: &mut impl Hasher) {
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
