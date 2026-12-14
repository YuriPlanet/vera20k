//! Own units on their way to the fate the game chose when the house
//! captured them (`KeepCaptureFate=`).
//!
//! A computer house's mind-controlled unit gets a fate by roll
//! (`CaptureManagerClass::DecideUnitFate`, `[General] AICapture*=`): join the
//! controller's team, hunt, walk into the house's Grinder (mission Eaten),
//! or into its Bio Reactor (mission Enter). The commander reads the unit as
//! one of its own the next think. One entering a Bio Reactor is usually in
//! radio contact with it already and so left alone, but one bound for a
//! Grinder is not: without the key the commander gives it an order of its own
//! and the unit is never ground.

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
    let Some((unit, hot)) = entities.get_with_hot(id) else {
        return false;
    };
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
    let mission = hot.mission();
    let mission = if mission.queued() == MissionId::NONE {
        mission.current()
    } else {
        mission.queued()
    };
    match mission.known() {
        Some(MissionType::Eaten) => kind.grinding,
        Some(MissionType::Enter) if unit.category() == EntityCategory::Infantry => {
            kind.infantry_absorb
        }
        Some(MissionType::Enter) => kind.unit_absorb,
        _ => false,
    }
}

/// Leaves `owner`'s units bound for their fate out of the commander's
/// hands for this think, as it leaves a team's members.
pub(super) fn leave_to_fate(view: &mut View, sim: &Simulation, rules: &RuleSet, owner: InternedId) {
    for unit in view.own.iter_mut() {
        if !unit.in_team && bound_for_fate(sim, rules, owner, unit.id) {
            unit.in_team = true;
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "capture_fate_tests.rs"]
mod tests;
