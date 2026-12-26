//! The power system compiles in `vera20k-sim-world`; this module re-exports it
//! at its old path with the unit power totals, which read a House's unit counts.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
pub use vera20k_sim_world::sim::power_system::*;

/// Phobos `HouseExt::UpdateUnitPower`: sum each present InfantryType,
/// UnitType and AircraftType's `Power=` by the native on-map counter
/// (`HouseClass::CountOwnedAndPresent`, `0x0049FAE0`). Positive values add
/// output, negative values add drain; the count can be negative after repeated
/// removal, as the native counter can. Buildings and their health scaling stay
/// in [`recalculate_power_for_owner`].
///
/// This count-only form is used by fixtures that have no live unit instances,
/// and as the base of [`unit_power_totals_for_owner`]. Phobos keeps the unit
/// subtotal in `i64` and clamps the combined building+unit total once, so this
/// returns `i64` too.
pub(crate) fn unit_power_totals_for_house(
    house: &HouseState,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> (i64, i64) {
    if !unit_power_enabled(rules) {
        return (0, 0);
    }
    let mut produced = 0i64;
    let mut drained = 0i64;
    for category in UNIT_POWER_CATEGORIES {
        for (type_id, count) in house.tracking().active_type_counts(category) {
            if count == 0 {
                continue;
            }
            let Some(object) = interner.object_type(type_id, rules) else {
                continue;
            };
            let power = i64::from(object.power);
            let amount = power.saturating_mul(i64::from(count));
            if power > 0 {
                produced = produced.saturating_add(amount);
            } else {
                // Phobos' `addPower` subtracts a non-positive value, so a
                // negative count reduces the drain instead of adding output.
                drained = drained.saturating_sub(amount);
            }
        }
    }
    (produced, drained)
}

/// Phobos `HouseExt::UpdateUnitPower` with live unit instances: for every
/// type named by an active `PowerPlantEnhancer.AffectTypes`, replace the
/// counted base contribution of each live instance with `GetUnitPower`.
///
/// Phobos enhances only the positive supply; a unit's drain remains its base
/// `|Power|`. Ranges are measured from the unit to the enhancer, and
/// `PowerPlantEnhancer.MaxCount` limits each enhancer type per unit. The
/// instance filter matches `CountOwnedAndPresent`: alive and not in limbo;
/// infantry additionally skip `Technician` and `DontScore`.
///
/// Each named type walks its category from the start until the counter is
/// reached, as Phobos walks `InfantryClass::Array` and the other global arrays,
/// so a range enhancer naming a unit type costs one category scan per house
/// per tick on a 20,000-unit map.
pub(crate) fn unit_power_totals_for_owner(
    house: &HouseState,
    owner: InternedId,
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> (i64, i64) {
    let (mut produced, mut drained) = unit_power_totals_for_house(house, rules, interner);
    if !unit_power_enabled(rules) {
        return (produced, drained);
    }
    let enhancers = active_power_plant_enhancers(entities, building_order, rules, interner);
    if enhancers.is_empty() {
        return (produced, drained);
    }

    for category in UNIT_POWER_CATEGORIES {
        for (type_id, count) in house.tracking().active_type_counts(category) {
            if count <= 0 {
                continue;
            }
            let Some(object) = interner.object_type(type_id, rules) else {
                continue;
            };
            if !enhancers
                .iter()
                .any(|(_, enhancer)| enhancer.power_plant_enhancer_enhances(&object.id))
            {
                continue;
            }
            let mut remaining = count;
            for entity in entities.values_of_category(category) {
                if remaining == 0 {
                    break;
                }
                if entity.owner() != owner
                    || entity.type_ref() != type_id
                    || !entities.is_alive(entity.stable_id())
                    || entities.in_limbo(entity.stable_id())
                    || (category == EntityCategory::Infantry
                        && (entity.is_nominal_survivor() || entity.tracking_facts().dont_score()))
                {
                    continue;
                }
                let base_power = i64::from(object.power);
                let (power, extra) =
                    enhanced_unit_power(object, base_power.max(0), entity, &enhancers);
                let output = power.saturating_add(extra).max(0);
                let drain = (-base_power).max(0);
                if base_power > 0 {
                    produced = produced.saturating_sub(base_power);
                } else {
                    drained = drained.saturating_sub(drain);
                }
                produced = produced.saturating_add(output);
                drained = drained.saturating_add(drain);
                remaining -= 1;
            }
        }
    }
    (produced, drained)
}
