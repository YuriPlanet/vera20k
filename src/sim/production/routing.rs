// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Production category routing between object types, producer buildings, and
//! production slots.

use crate::rules::object_type::{BuildCategory, FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;

use super::production_types::ProductionCategory;

/// Map an object type to the production category whose queue builds it.
///
/// Naval vehicles route to the ship queue, land vehicles to the vehicle queue,
/// combat-category buildings to defenses, and all other buildings to structures.
pub fn production_category_for_object(obj: &ObjectType) -> ProductionCategory {
    match obj.category {
        ObjectCategory::Infantry => ProductionCategory::Infantry,
        ObjectCategory::Vehicle if obj.naval => ProductionCategory::Ship,
        ObjectCategory::Vehicle => ProductionCategory::Vehicle,
        ObjectCategory::Aircraft => ProductionCategory::Aircraft,
        ObjectCategory::Building => match obj.build_cat {
            Some(BuildCategory::Combat) => ProductionCategory::Defense,
            _ => ProductionCategory::Building,
        },
    }
}

/// Public alias for [`production_category_for_object`]: one single routing
/// source for sidebar queues, commands, and factory slot lookups.
pub fn category_for_object(obj: &ObjectType) -> ProductionCategory {
    production_category_for_object(obj)
}

/// Map a producer building's `Factory=` type and `Naval=` flag to the primary
/// production category it produces. A construction yard returns `Building`;
/// defenses are handled as a sibling slot on yards.
pub fn factory_category_for_building(object: &ObjectType) -> Option<ProductionCategory> {
    Some(match object.factory_type()? {
        FactoryType::BuildingType => ProductionCategory::Building,
        FactoryType::InfantryType => ProductionCategory::Infantry,
        FactoryType::UnitType if object.naval => ProductionCategory::Ship,
        FactoryType::UnitType => ProductionCategory::Vehicle,
        FactoryType::AircraftType => ProductionCategory::Aircraft,
    })
}

/// Whether `structure_id` in `rules` is a production factory for `category`.
pub fn is_production_factory(
    rules: &RuleSet,
    structure_id: &str,
    category: ProductionCategory,
) -> bool {
    let Some(factory_category) = rules
        .object(structure_id)
        .and_then(factory_category_for_building)
    else {
        return false;
    };
    factory_category == category
        || (category == ProductionCategory::Defense
            && factory_category == ProductionCategory::Building)
}
