//! A computer house uses its `[General] AICapture*=` settings to decide whether
//! a mind-controlled unit joins a team, hunts, or enters its own Grinder or
//! Bio Reactor. With `KeepCaptureFate=` enabled, the commander lets an entry
//! order finish even before the building has made radio contact.

use std::collections::BTreeMap;

use super::view::View;
use crate::map::entities::EntityCategory;
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionId;
use crate::sim::world::Simulation;

/// Whether `owner`'s unit `id` is on its way into one of `owner`'s own
/// Grinders (mission Eaten, headed for a `Grinding=` building) or absorbers
/// (mission Enter, headed for an `InfantryAbsorb=` building as infantry or a
/// `UnitAbsorb=` one as a vehicle). The unit's own mission (the queued one
/// when it has one, as the fate leaves it until the unit's next frame) and
/// destination say so; once it lost either, it is the commander's again.
pub(crate) fn bound_for_fate(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    id: u64,
) -> bool {
    let entities = sim.entities();
    let Some((unit, _, mission)) = entities.get_with_core_and_mission(id) else {
        return false;
    };
    let mission = if mission.queued() == MissionId::NONE {
        mission.current()
    } else {
        mission.queued()
    };
    let mission = mission.known();
    if !matches!(mission, Some(MissionType::Eaten | MissionType::Enter)) {
        return false;
    }
    let Some(NavTargetRef::Object { id: target }) = unit.navigation.nav_com() else {
        return false;
    };
    let Some(building) = entities.get(target) else {
        return false;
    };
    if building.owner() != owner {
        return false;
    }
    let Some(kind) = sim.interner().object_type(building.type_ref(), rules) else {
        return false;
    };
    match mission {
        Some(MissionType::Eaten) => kind.grinding || (rules.ra2() && kind.cloning && unit.category()==EntityCategory::Infantry),
        Some(MissionType::Enter) if unit.category() == EntityCategory::Infantry => {
            kind.infantry_absorb
        }
        Some(MissionType::Enter) => kind.unit_absorb,
        _ => false,
    }
}

/// Reserve the unit for this decision. A raid can outlive a brief change
/// of owner and issue orders by ID even to a unit outside the free army.
pub(super) fn leave_to_fate(
    view: &mut View,
    sim: &Simulation,
    rules: &RuleSet,
    raiders: &mut BTreeMap<u64, u64>,
) {
    for unit in &mut view.own {
        if bound_for_fate(sim, rules, view.owner, unit.id) {
            unit.in_team = true;
            raiders.remove(&unit.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "capture_fate_tests.rs"]
mod tests;
