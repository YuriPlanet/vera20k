//! What infantry adds aboard a carrier it fires from (`FillCarriers=`); with
//! `CrewPlan=`, weighed alike where it boards and where the factories plan
//! it.
//!
//! Infantry boards a carrier where that adds to the army's edge over the
//! enemy it knows. Without `CrewPlan=` the army with it aboard is weighed
//! against the army with it walking beside the carrier firing its own
//! weapon: an IFV's missiles hit tanks and aircraft, which a Sniper's rifle
//! from inside does not, so against tanks and aircraft a Sniper often
//! stays out of an IFV the factories built for it.
//!
//! With `CrewPlan=yes` ([`aboard`]) a `Gunner=` carrier beside the walking
//! infantry counts as a hull that fires nothing ([`Part::Hull`]): what a
//! gunner gives up of the carrier's own weapon is the army's mix to answer
//! (its anti-aircraft and the units it builds), not a reason to keep the
//! gunner out. And walking infantry counts only by its speed's share of the
//! carrier's: it keeps up with a vehicle army that much, and walking in
//! front of tanks it is run over (the crushing every crusher deals in the
//! fight, [`super::model::Profile::rate_vs`]) and splashed, which aboard it
//! is not; this share holds for a Battle Fortress (`OpenTopped=`) too.
//!
//! Most infantry has no place in an IFV's seat: empty, the IFV keeps its
//! missiles against tanks and aircraft. Only a Sniper, a Navy SEAL, Tanya or
//! a Shock Trooper ([`GUNNER_CREW`]) mans one by this test, and an engineer
//! as a repairer; a GI or a Guardian GI never does, it holds ground dug in.
//! With more than ten `Gunner=` carriers, more than half of them stay empty
//! ([`may_crew`]). The factories plan a carrier with a crew and build
//! infantry for a free seat only where that same test boards it
//! ([`would_board`]), so the infantry they plan for a seat boards it once it
//! is near, unless another type near the seat adds more there. Production
//! weighs its whole army (aircraft
//! too), boarding its land army as it stands: only a seat that adds next to
//! nothing either way may be weighed differently.

use super::model::{Force, Part, Profiles, carried_hp, edge};
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::sim::intern::InternedId;
use crate::sim::world::{Simulation, cost_of};

/// The least a passenger adds to the army's edge over the enemy, in
/// thousandths of that edge.
const BOARD_GAIN: i128 = 1;

/// Infantry the house may build many of, and its cost, for the carriers
/// that fire with it aboard.
const CREW_BUILD_LIMIT: i32 = 50;

/// The infantry that mans a `Gunner=` carrier with `CrewPlan=`
/// ([`super::model::Profile::gunner_crew`]), by its rules name, the same in
/// Red Alert 2 and Yuri's Revenge: a Sniper, a Navy SEAL and Tanya against
/// infantry, a Shock Trooper against vehicles. A SEAL or Tanya with a charge
/// to plant stays out.
pub(crate) const GUNNER_CREW: [&str; 4] = ["SNIPE", "GHOST", "TANY", "SHK"];

/// With more `Gunner=` carriers than this, more than half of them stay
/// empty.
const GUNNERS_UNCAPPED: i64 = 10;

/// Whether one more of `carriers` `Gunner=` carriers may take a gunner
/// while `crewed` of them have one (`CrewPlan=`): past ten, more than half
/// stay empty.
pub(crate) fn may_crew(carriers: i64, crewed: i64) -> bool {
    carriers <= GUNNERS_UNCAPPED || (crewed + 1) * 2 < carriers
}

/// Whether a passenger raising the army's edge by `gain` over `current`
/// boards.
pub(crate) fn gains(gain: i128, current: i128) -> bool {
    gain * 1000 > current.max(1) * BOARD_GAIN
}

/// `army` with a unit of `unit` (of `unit_hp` health) aboard a carrier of
/// `carrier` (of `carrier_hp`): as its gunner or firing out of it; false
/// where it does neither.
pub(crate) fn board(
    army: &mut Force,
    profiles: &Profiles,
    unit: InternedId,
    unit_hp: i32,
    carrier: InternedId,
    carrier_hp: i32,
) -> bool {
    let (Some(walking), Some(carrying)) = (profiles.get(unit), profiles.get(carrier)) else {
        return false;
    };
    if carrying.no_manual_enter || walking.size > carrying.size_limit.max(1) {
        return false;
    }
    if carrying.gunner {
        let gunner = Part::Gunner(carrier, unit);
        let Some(armed) = profiles.part(gunner) else {
            return false;
        };
        army.remove(Part::Plain(unit), walking, unit_hp);
        army.remove(Part::Plain(carrier), carrying, carrier_hp);
        army.add_part(gunner, armed, carried_hp(armed, carrying, carrier_hp), 100);
        true
    } else if carrying.open_topped {
        let rider = Part::Rider(carrier, unit);
        let Some(riding) = profiles.part(rider) else {
            return false;
        };
        army.remove(Part::Plain(unit), walking, unit_hp);
        army.add_part(rider, riding, carried_hp(riding, carrying, carrier_hp), 100);
        true
    } else {
        false
    }
}

/// A unit of `unit` boarding a carrier of `carrier`, both walking and empty
/// in `army` (`CrewPlan=yes`): the edge over `enemy` it adds aboard, the
/// edge with it beside that this is weighed against, and the army with it
/// aboard. Beside, a `Gunner=` carrier counts as a hull and the infantry by
/// its speed's share of the carrier's. None where it does not board, and
/// for infantry outside [`GUNNER_CREW`] as a `Gunner=` carrier's gunner.
#[allow(
    clippy::too_many_arguments,
    reason = "the two units and their health, kept explicit"
)]
pub(crate) fn aboard(
    army: &Force,
    enemy: &Force,
    profiles: &Profiles,
    unit: InternedId,
    unit_hp: i32,
    carrier: InternedId,
    carrier_hp: i32,
) -> Option<(i128, i128, Force)> {
    let (walking, carrying) = (profiles.get(unit)?, profiles.get(carrier)?);
    if carrying.gunner && !walking.gunner_crew {
        return None;
    }
    let mut with = army.clone();
    if !board(&mut with, profiles, unit, unit_hp, carrier, carrier_hp) {
        return None;
    }
    let mut beside = army.clone();
    if carrying.gunner {
        let armed = profiles.part(Part::Gunner(carrier, unit))?;
        // A gunner that hurts nothing in `enemy` must not board purely for
        // hull health (e.g. a ground-only gunner disarming an AA IFV against
        // aircraft). When a ground-only gunner replaces an anti-aircraft
        // carrier's turret, keep the carrier's anti-aircraft fire beside so
        // air-heavy fights do not lose needed anti-aircraft carriers.
        if !enemy.hit_by(armed, profiles) {
            return None;
        }
        let hull_part = if carrying.hits_air() && !armed.hits_air() {
            Part::AirHull(carrier)
        } else {
            Part::Hull(carrier)
        };
        let hull = profiles.part(hull_part)?;
        beside.remove(Part::Plain(carrier), carrying, carrier_hp);
        beside.add_part(hull_part, hull, carrier_hp, 100);
    }
    let share = i64::from(walking.speed.max(0)) * 100 / i64::from(carrying.speed.max(1));
    if share < 100 {
        beside.remove(Part::Plain(unit), walking, unit_hp);
        beside.add_part(Part::Plain(unit), walking, unit_hp, share);
    }
    let current = edge(&beside, enemy, profiles);
    Some((edge(&with, enemy, profiles) - current, current, with))
}

/// Whether a new `member` would board a carrier of `carrier` that `army`
/// holds with a seat free, against `enemy` ([`aboard`]).
pub(crate) fn would_board(
    army: &Force,
    enemy: &Force,
    profiles: &Profiles,
    carrier: InternedId,
    member: InternedId,
) -> bool {
    let (Some(walking), Some(carrying)) = (profiles.get(member), profiles.get(carrier)) else {
        return false;
    };
    if enemy.is_empty() {
        return false;
    }
    let mut beside = army.clone();
    beside.add(member, walking, walking.hp);
    aboard(
        &beside,
        enemy,
        profiles,
        member,
        walking.hp,
        carrier,
        carrying.hp,
    )
    .is_some_and(|(gain, current, _)| gains(gain, current))
}

/// Of `crew`, those that would board a new carrier of `carrier` added to
/// `army` ([`would_board`]).
pub(crate) fn boarding_crew(
    army: &Force,
    enemy: &Force,
    profiles: &Profiles,
    carrier: InternedId,
    crew: &[(InternedId, i32)],
) -> Vec<(InternedId, i32)> {
    if crew.is_empty() || enemy.is_empty() {
        return Vec::new();
    }
    let Some(carrying) = profiles.get(carrier) else {
        return Vec::new();
    };
    let mut with = army.clone();
    with.add(carrier, carrying, carrying.hp);
    crew.iter()
        .copied()
        .filter(|&(member, _)| would_board(&with, enemy, profiles, carrier, member))
        .collect()
}

/// Infantry the barracks of `owner` may build for the carriers that fire
/// with it aboard, and what each costs: what it may build many of.
pub(crate) fn crew_types_with_roster(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    profiles: &Profiles,
    roster: &PlayerBuildRoster<'_>,
) -> Vec<(InternedId, i32)> {
    rules
        .type_array_ids(ObjectCategory::Infantry)
        .iter()
        .filter_map(|id| {
            let object = rules.object_in_category(ObjectCategory::Infantry, id)?;
            let type_id = sim.interner().get(&object.id)?;
            (profiles.get(type_id)?.kind == super::model::Kind::Infantry
                && object.build_limit > CREW_BUILD_LIMIT
                && roster.can_build(sim, rules, object))
            .then(|| {
                (
                    type_id,
                    cost_of(sim.interner(), sim.houses(), owner, object, rules),
                )
            })
        })
        .collect()
}

#[cfg(all(test, tests_sim_commander))]
#[path = "crew_plan_tests.rs"]
pub(in crate::sim::vera_commander) mod tests;
