//! Demand counts units before they can receive orders. A production order
//! and the object appearing at the exit represent the same commitment.
//! Never put an order or an occupied unit into a tactical force.
use super::{
    InternedId, Simulation,
    model::Profiles,
    view::{Own, View},
};
use crate::sim::production::ProductionCategory;

pub(super) fn orders(
    sim: &Simulation,
    owner: InternedId,
) -> impl Iterator<Item = (InternedId, Option<u64>)> + '_ {
    sim.production()
        .factories()
        .holders_insertion_ordered()
        .filter(move |(_, f)| {
            f.owner() == owner
                && !matches!(
                    f.category(),
                    ProductionCategory::Building | ProductionCategory::Defense
                )
        })
        .flat_map(|(_, f)| {
            f.object()
                .map(|o| (o.type_id, o.entity_id))
                .into_iter()
                .chain(f.queue().iter().map(|o| (o.type_id, None)))
        })
}

pub(super) fn pending<'a>(
    sim: &'a Simulation,
    view: &'a View,
) -> impl Iterator<Item = InternedId> + 'a {
    orders(sim, view.owner).filter_map(move |(id, entity)| {
        entity
            .is_none_or(|key| view.unit(key).is_none())
            .then_some(id)
    })
}

/// Only include craft that can actually cross the shore to pick up troops.
pub(super) fn pending_ferries<'a>(
    sim: &'a Simulation,
    view: &'a View,
    profiles: &'a Profiles,
) -> impl Iterator<Item = InternedId> + 'a {
    pending(sim, view).filter(|&id| {
        profiles.get(id).is_some_and(|p| {
            p.kind == super::model::Kind::Transport
                && !p.flies
                && super::army::tech_rides::crosses(p)
        })
    })
}

pub(super) fn producer_matches(
    factory: &super::model::Profile,
    category: crate::map::entities::EntityCategory,
) -> bool {
    use crate::map::entities::EntityCategory;
    use crate::rules::object_type::FactoryType;
    // exit_naval places a ship directly on the water. A link to a
    // naval yard can instead mean that the ship is under repair.
    !factory.naval_factory
        && matches!(
            (factory.factory, category),
            (Some(FactoryType::InfantryType), EntityCategory::Infantry)
                | (Some(FactoryType::UnitType), EntityCategory::Unit)
        )
}

/// Differentiate the factory handoff from an occupied repair bay, a
/// refinery, a transport or another radio link. No guessed frame timeout.
pub(super) fn leaving(sim: &Simulation, view: &View, profiles: &Profiles, u: &Own) -> bool {
    if !u.docked || u.in_team || u.hp <= 0 || u.kind.building() {
        return false;
    }
    let Some(e) = sim.entities().get(u.id) else {
        return false;
    };
    let link = e
        .seldom
        .tether
        .partner()
        .or_else(|| e.seldom.radio_contacts.slot(0));
    link.and_then(|id| view.unit(id))
        .filter(|b| b.kind.building())
        .and_then(|b| profiles.get(b.type_id))
        .is_some_and(|factory| producer_matches(factory, u.category))
}

/// Count an unassigned recruit while leaving a producer, but never use
/// this predicate for movement, boarding, combat or queue advancement.
pub(super) fn for_demand(sim: &Simulation, view: &View, profiles: &Profiles, u: &Own) -> bool {
    !u.in_team && u.hp > 0 && (!u.docked || leaving(sim, view, profiles, u))
}

pub(super) fn supplied<'a>(
    sim: &'a Simulation,
    view: &'a View,
    profiles: &'a Profiles,
    accepts: impl Fn(&Own) -> bool + 'a,
) -> impl Iterator<Item = InternedId> + 'a {
    view.own
        .iter()
        .filter(move |u| for_demand(sim, view, profiles, u) && accepts(u))
        .map(|u| u.type_id)
        .chain(pending(sim, view))
}
