//! Idle infantry into its own Bio Reactors for power (`FillBioReactors=`,
//! docs/en/vera-ai.md, "VERA AI keeps spare power").
//!
//! A Bio Reactor (`InfantryAbsorb=`, `ExtraPower=`) gives `ExtraPower=` more
//! for each infantryman inside, scaled by its health as the rest of its
//! output is. When the commander wants a power plant for its spare power
//! ([`super::super::power_margin`]), idle infantry at home goes into the
//! free seats of its reactors first, the cheapest first, and the plant is
//! wanted only while they do not cover the need. Affordable recruits may cover
//! the remaining seats. Only infantry costing no more than the power it adds would cost as
//! a new reactor goes in: 100 power of a $600 reactor giving 150 is worth
//! $400, so an Initiate or a GI does, a Brute or a Yuri does not.
//!
//! One on its way counts toward the power and stays out of the army until
//! it is inside, or for `FILL_FRAMES`; then the army takes it back, and it
//! goes in again only after another order. Read from its last order and the
//! world each think: no save fields.

use super::{
    ATTACK_MOVE, ArmyState, ENTER, GUARD_AREA, MOVE, Orders, Own, decode_cell_key, reach_of,
    reaches,
};
use crate::rules::mission_data::MissionType;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::vera_commander::model::{Kind, Profiles, distance_sq, isqrt};
use crate::sim::vera_commander::power_margin::Need;
use crate::sim::vera_commander::view::View;
use crate::sim::world::Simulation;

/// Frames infantry sent into a reactor has to get in.
pub(crate) const FILL_FRAMES: u32 = 900;
/// Infantry with an enemy that fights this close, in cells, is not idle.
const BUSY_CELLS: i32 = 10;

/// One of its Bio Reactors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reactor {
    pub id: u64,
    type_id: InternedId,
    pub cell: (u16, u16),
    /// Its seats nobody sits in.
    pub free: i32,
    /// The power one more infantryman inside adds, at its health.
    pub per_seat: i32,
    /// The most an infantryman that goes in may cost: what the power it
    /// adds would cost as a new reactor of this type.
    pub worth: i32,
}

impl Reactor {
    /// Check the receiver's passenger rules before counting the seat as power.
    fn accepts(&self, interner: &StringInterner, rules: &RuleSet, unit: &ObjectType) -> bool {
        let Some(building) = interner.object_type(self.type_id, rules) else {
            return false;
        };
        !unit.balloon_hover
            && (unit.naval == building.naval
                || unit.movement_zone == crate::rules::locomotor_type::MovementZone::Amphibious)
            && crate::sim::passenger::PassengerCargo::size_within_limit(unit.size, building.size_limit)
            && (!rules.ares_form()
                || building.techno_combat().movement().passenger_allowed(unit.category, &unit.id))
    }
}

/// Its reactors that take infantry now: its own buildings that absorb
/// infantry for `ExtraPower=`, built, online and not being sold.
pub(crate) fn reactors(sim: &Simulation, rules: &RuleSet, view: &View) -> Vec<Reactor> {
    view.own
        .iter()
        .filter(|object| object.kind.building())
        .filter(|object| {
            !matches!(
                object.mission,
                Some(MissionType::Construction | MissionType::Selling)
            )
        })
        .filter_map(|object| {
            let building = sim.entities().get(object.id)?;
            let kind = sim.interner().object_type(building.type_ref(), rules)?;
            let extra = kind.extra_power.output();
            if !kind.infantry_absorb
                || kind.grinding
                || extra <= 0
                || kind.strength <= 0
                || building.in_construction_bstate()
                || !building.building_online()
            {
                return None;
            }
            let inside = building
                .passenger_role()
                .cargo()
                .map_or(0, |cargo| cargo.count());
            let free = kind.passengers.saturating_sub(inside as i32).max(0);
            let per_seat = i32::try_from(
                i64::from(extra) * i64::from(object.hp.max(0)) / i64::from(kind.strength),
            )
            .unwrap_or(extra);
            if per_seat <= 0 {
                return None;
            }
            let price = sim.cost_of(view.owner, kind, rules);
            let worth = if kind.power > 0 {
                i32::try_from(i64::from(price) * i64::from(per_seat) / i64::from(kind.power))
                    .unwrap_or(i32::MAX)
            } else {
                price
            };
            Some(Reactor {
                id: object.id,
                type_id: object.type_id,
                cell: object.cell,
                free,
                per_seat,
                worth,
            })
        })
        .collect()
}

/// Its units on their way into one of `reactors`: last ordered into it less
/// than [`FILL_FRAMES`] ago. Each with the reactor's index.
fn coming(view: &View, state: &ArmyState, reactors: &[Reactor]) -> Vec<(u64, usize)> {
    view.own
        .iter()
        .filter_map(|unit| {
            let order = state.orders.get(&unit.id)?;
            if order.kind != ENTER || view.frame.saturating_sub(order.frame) >= FILL_FRAMES {
                return None;
            }
            let index = reactors
                .iter()
                .position(|reactor| reactor.id == order.target)?;
            Some((unit.id, index))
        })
        .collect()
}

/// Its infantry on its way into its reactors (`FillBioReactors=`), which
/// the army leaves alone.
pub(crate) fn on_the_way(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
) -> Vec<u64> {
    if !state.orders.values().any(|order| order.kind == ENTER) {
        return Vec::new();
    }
    let reactors = reactors(sim, rules, view);
    coming(view, state, &reactors)
        .into_iter()
        .map(|(unit, _)| unit)
        .collect()
}

/// Whether `unit` stands idle at home: standing (not on its way, not
/// fighting), its last order none or one that keeps it within `home_radius`
/// of the base center, and no enemy that fights near it.
pub(super) fn idle_at_home(view: &View, state: &ArmyState, unit: &Own, home_radius: i32) -> bool {
    let home = |cell: (u16, u16)| distance_sq(cell, view.base_center) <= home_radius * home_radius;
    home(unit.cell)
        && !unit.deployed
        && !unit.docked
        && matches!(
            unit.mission,
            None | Some(
                MissionType::Guard
                    | MissionType::AreaGuard
                    | MissionType::Sleep
                    | MissionType::Stop
                    | MissionType::None
            )
        )
        && state.orders.get(&unit.id).is_none_or(|order| {
            matches!(order.kind, MOVE | ATTACK_MOVE | GUARD_AREA)
                && home(decode_cell_key(order.target))
        })
        && Some(unit.id) != state.scout
        && !state.guard.contains(&unit.id)
        && !state.boarding.contains_key(&unit.id)
        && !state.raiders.contains_key(&unit.id)
        && !state.pickets.iter().any(|&(picket, _)| picket == unit.id)
        && !state
            .drops
            .iter()
            .any(|drop| drop.passengers.contains(&unit.id))
        && !state
            .trips
            .iter()
            .any(|trip| trip.passengers.contains(&unit.id))
        && !view.contacts().any(|enemy| {
            enemy.kind.fights() && distance_sq(enemy.cell, unit.cell) <= BUSY_CELLS * BUSY_CELLS
        })
}

/// Idle infantry at home goes into its reactors' free seats, the cheapest
/// first, until the power they add covers `power`, the spare power it
/// wants (`PowerMargin=`; none, and nothing goes in, without it). Those on
/// their way count first. The need that is left: none once they cover it,
/// else `power` as it was, for a power plant.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(crate) fn fill_bio_reactors(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    power: Option<Need>,
    log: &mut Vec<String>,
) -> Option<Need> {
    let need = power?;
    let mut reactors = reactors(sim, rules, view);
    if reactors.is_empty() {
        return power;
    }
    let mut short = need
        .drain
        .saturating_add(need.reserve)
        .saturating_sub(need.output);
    for (_, index) in coming(view, state, &reactors) {
        let reactor = &mut reactors[index];
        short -= reactor.per_seat;
        reactor.free -= 1;
    }
    if short <= 0 {
        return None;
    }
    if reactors.iter().all(|reactor| reactor.free <= 0) {
        return power;
    }
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let mut idle: Vec<_> = view
        .army()
        .filter(|unit| unit.kind == Kind::Infantry)
        .filter(|unit| idle_at_home(view, state, unit, home_radius))
        .filter_map(|unit| {
            let profile = profiles.get(unit.type_id)?;
            (!profile.spy && !profile.c4 && !profile.can_c4 && !profile.detect_disguise
                && !profile.flies && !profile.no_manual_enter)
                .then_some(())?;
            let ty = sim.interner().object_type(unit.type_id, rules)?;
            Some((unit, ty, sim.cost_of(view.owner, ty, rules)))
        })
        .collect();
    idle.sort_by_key(|&(unit, _, cost)| (cost, unit.id));
    let mut sent = Vec::new();
    for (unit, ty, cost) in idle {
        if short <= 0 {
            break;
        }
        let reach = reach_of(sim, profiles, unit);
        let Some(index) = reactors
            .iter()
            .enumerate()
            .filter(|(_, reactor)| reactor.free > 0 && cost <= reactor.worth)
            .filter(|(_, reactor)| reactor.accepts(sim.interner(), rules, ty))
            .filter(|(_, reactor)| reach.is_none_or(|reach| reaches(sim, reach, reactor.cell, 2)))
            .min_by_key(|(_, reactor)| (distance_sq(reactor.cell, unit.cell), reactor.id))
            .map(|(index, _)| index)
        else {
            continue;
        };
        let reactor = &mut reactors[index];
        reactor.free -= 1;
        short -= reactor.per_seat;
        orders.enter(state, &[unit], reactor.id);
        sent.push((unit.id, reactor.cell));
    }
    if !sent.is_empty() {
        log.push(format!(
            "power: output {} drain {} wants {} spare: {} infantry go into its Bio Reactors at {:?}",
            need.output,
            need.drain,
            need.reserve,
            sent.len(),
            sent.iter().map(|&(_, cell)| cell).collect::<Vec<_>>(),
        ));
    }
    if short <= 0 { None } else { power }
}

/// One paid batch at a time. A working vat can fill a second free seat.
/// Defer a plant only when that batch covers the remaining margin.
pub(crate) fn train_for_power<'r>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
    need: Need,
    candidates: impl Iterator<Item = (usize, &'r ObjectType)>,
) -> Option<(usize, &'r ObjectType, bool)> {
    let mut seats = reactors(sim, rules, view);
    let mut short = need
        .drain
        .saturating_add(need.reserve)
        .saturating_sub(need.output);
    for (_, i) in coming(view, state, &seats) {
        short -= seats[i].per_seat;
        seats[i].free -= 1;
    }
    let vat = view.own.iter().any(|u| {
        u.kind.building()
            && sim
                .interner()
                .object_type(u.type_id, rules)
                .is_some_and(|t| t.cloning)
            && sim
                .entities()
                .get(u.id)
                .is_some_and(|e| e.building_online() && !e.in_construction_bstate())
    });
    seats.retain(|s| super::ground_connected(sim, view.base_center, s.cell));
    if seats.is_empty() || short <= 0 {
        return None;
    }
    candidates
        .filter_map(|(index, ty)| {
            let cost = sim.cost_of(view.owner, ty, rules);
            let accepted = seats.iter().filter(|seat| seat.accepts(sim.interner(), rules, ty));
            let enough = batch(accepted, short, cost, vat)?;
            Some((cost, index, ty, enough))
        })
        .min_by_key(|&(cost, index, _, _)| (cost, index))
        .map(|(_, index, ty, enough)| (index, ty, enough))
}

fn batch<'a>(
    seats: impl IntoIterator<Item = &'a Reactor>,
    short: i32,
    cost: i32,
    vat: bool,
) -> Option<bool> {
    if short <= 0 {
        return None;
    }
    let mut power: Vec<_> = seats
        .into_iter()
        .filter(|s| s.worth >= cost && s.free > 0)
        .flat_map(|s| std::iter::repeat_n(s.per_seat, s.free.min(2) as usize))
        .collect();
    power.sort_unstable_by(|a, b| b.cmp(a));
    if power.is_empty() {
        return None;
    }
    Some(power.into_iter().take(if vat { 2 } else { 1 }).sum::<i32>() >= short)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_clone_counts_only_when_a_second_seat_is_available() {
    let mut seat = Reactor {
        id: 1,
        type_id: InternedId::from_index(0),
        cell: (5, 5),
        free: 2,
        per_seat: 100,
        worth: 400,
    };
    assert_eq!(batch(&[seat], 150, 200, false), Some(false));
    assert_eq!(batch(&[seat], 150, 200, true), Some(true));
    seat.free = 1;
    assert_eq!(batch(&[seat], 150, 200, true), Some(false));
    assert_eq!(batch(&[seat], 50, 500, true), None);
    seat.free = 0;
    assert_eq!(batch(&[seat], 50, 200, true), None);
}

#[cfg(all(test, tests_sim_commander))]
#[path = "bio_reactors_tests.rs"]
mod tests;
