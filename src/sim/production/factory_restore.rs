// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A factory can hold a product in limbo across a save. Verify the
//! loaded owners, queue and product against the same object registry.

use super::production_tech::production_category_for_object;
use super::{Factory, FactoryHolder, ProductionState};
use crate::map::entities::EntityCategory;
use crate::rules::{object_type::ObjectCategory, ruleset::RuleSet};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::world::{ObjectSubstrate, Simulation};
use std::collections::BTreeSet;

/// A saved relationship that the live factory operations cannot publish.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("factory state for owner {owner}: {reason}")]
pub struct FactoryRestoreError {
    pub(crate) owner: InternedId,
    pub(crate) reason: &'static str,
}

fn error(owner: InternedId, reason: &'static str) -> FactoryRestoreError {
    FactoryRestoreError { owner, reason }
}

impl Simulation {
    /// Check factory relationships after restoring object references and turn order.
    pub fn validate_restored_factory_state(
        &self,
        rules: &RuleSet,
    ) -> Result<(), FactoryRestoreError> {
        validate_restored_factory_state(&self.substrate, &self.interner, &self.production, rules)
    }
}

fn validate_holder(
    entities: &EntityStore,
    holder: FactoryHolder,
    factory: &Factory,
) -> Result<(), FactoryRestoreError> {
    let owner = factory.owner();
    let fail = |reason| error(owner, reason);
    let owns = |building| {
        entities.get(building).is_some_and(|entity| {
            entity.category().is_structure() && entity.owner() == owner
        })
    };
    match holder {
        FactoryHolder::House(house, category) => {
            if owner != house || category != factory.category() {
                return Err(fail("registry key disagrees with factory identity"));
            }
        }
        FactoryHolder::Building(building) => {
            if !owns(building) {
                return Err(fail("factory's building is absent or another house's"));
            }
            if !factory.queue().is_empty() {
                return Err(fail("building factory has a queued tail"));
            }
            if factory
                .object()
                .is_some_and(|object| object.completion_accounted)
            {
                return Err(fail("building factory accounted a completion"));
            }
        }
        FactoryHolder::PlayerBuilding(building, category) => {
            if category != factory.category() {
                return Err(fail("registry key disagrees with factory category"));
            }
            if !owns(building) {
                return Err(fail("player building factory is absent or another house's"));
            }
        }
    }
    Ok(())
}

fn validate_restored_factory_state(
    objects: &ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
) -> Result<(), FactoryRestoreError> {
    let mut roots = BTreeSet::new();
    for (&holder, factory) in production.factories().keyed_factories() {
        let (owner, category) = (factory.owner(), factory.category());
        let fail = |reason| error(owner, reason);
        validate_holder(&objects.entities, holder, factory)?;
        if interner.try_resolve(owner).is_none() {
            return Err(fail("factory owner is absent from the interner"));
        }
        // A vehicle can use either naval lane. Only buildings split
        // their factory category further after looking up the type.
        let product = |id, missing, mismatch| {
            let object = interner
                .try_resolve(id)
                .and_then(|name| rules.object_in_category(category.object_category(), name))
                .ok_or_else(|| fail(missing))?;
            if object.category == ObjectCategory::Building
                && production_category_for_object(object) != category
            {
                return Err(fail(mismatch));
            }
            Ok(EntityCategory::from(object.category))
        };
        for queued in factory.queue() {
            product(
                queued.type_id,
                "queued type is absent from bound rules",
                "queued type disagrees with factory category",
            )?;
        }
        // The queue can outlive a refused start while the factory sells.
        let Some(held) = factory.object() else {
            continue;
        };
        let expected_category = product(
            held.type_id,
            "active type is absent from bound rules",
            "active type disagrees with factory category",
        )?;
        let entity_id = held
            .entity_id
            .ok_or_else(|| fail("active object has no constructed identity"))?;
        if !roots.insert(entity_id) {
            return Err(fail("constructed identity belongs to multiple factories"));
        }
        let (entity, status) = objects
            .entities
            .get_with_status(entity_id)
            .ok_or_else(|| fail("constructed identity is absent from the entity store"))?;
        if interner.try_resolve(entity.owner()).is_none() {
            return Err(fail("constructed identity owner is not interned"));
        }
        // A transfer can change the product owner independently of the factory.
        if entity.type_ref() != held.type_id {
            return Err(fail("constructed identity disagrees with factory type"));
        }
        if entity.category() != expected_category {
            return Err(fail("constructed identity has the wrong concrete category"));
        }
        if objects.entities.spawn_owner_id(entity_id).owner().is_some()
            || entity.seldom.slave.owner().is_some()
        {
            return Err(fail("factory root is itself a manager child"));
        }
        if !status.in_limbo() || status.cell_marked() || objects.logic.contains(entity_id) {
            return Err(fail("factory object is already admitted to the world"));
        }
        if held.completion_accounted && factory.progress() < super::PRODUCTION_STEPS {
            return Err(fail("completion accounting precedes completed progress"));
        }
    }

    // Restrict only factory roots: native manager pointers elsewhere can alias
    // without implying reciprocal ownership, and ordinary limbo is not a root.
    for (_, factory) in production.factories().keyed_factories() {
        let owner = factory.owner();
        let Some(parent) = factory.object().and_then(|object| object.entity_id) else {
            continue;
        };
        let spawn_alias = objects.spawn_managers.get(parent).is_some_and(|manager| {
            manager
                .slots()
                .iter()
                .filter_map(|slot| slot.spawn())
                .any(|id| roots.contains(&id))
        });
        let slave_alias = objects
            .slave_managers
            .get(parent)
            .is_some_and(|manager| manager.slaves().any(|id| roots.contains(&id)));
        if spawn_alias || slave_alias {
            return Err(error(
                owner,
                "factory root aliases a held constructor child",
            ));
        }
    }
    // VERA `PerFactoryQueues=yes`: each waiting order's owner and type. Its
    // scope may name a factory gone since; the next pull drops it.
    for demand in production.demands() {
        let owner = demand.owner();
        if interner.try_resolve(owner).is_none() {
            return Err(error(
                owner,
                "waiting order's owner is absent from the interner",
            ));
        }
        interner
            .try_resolve(demand.type_id())
            .and_then(|name| rules.object_in_category(demand.category().object_category(), name))
            .ok_or_else(|| error(owner, "waiting order's type is absent from bound rules"))?;
    }
    Ok(())
}
