//! VERA AI's commander keeps spare power (`PowerMargin=`, docs/en/vera-ai.md,
//! "Keeps spare power").
//!
//! The base plan adds a power plant only when the next building would drain
//! more than the plants give, so the base runs at the edge of low power: one
//! plant lost, or one more defense, and its defenses and radar go dark and
//! its factories slow down. The commander wants a power plant ahead of the
//! plan's next building ([`super::move_building_ahead`]) when the spare
//! power falls short of a reserve:
//! - none before it has a war factory and its second refinery (one for
//!   Yuri's Slave Miners), so the reserve never delays them;
//! - then the output of its biggest plant of `[AI] BuildPower=` (a Nuclear
//!   Reactor is not on that list, and one is too much to cover), the
//!   output of two once it has a battle lab or its defenses drain more than
//!   `DEFENSE_SHARE_PERCENT` of its power;
//! - but no more than `DRAIN_RESERVE_PERCENT` of its drain, so the reserve
//!   grows with the base: a small base does not build plants ahead of its
//!   refineries;
//! - and at least `DEFENSE_RESERVE_PERCENT` of what its defenses drain.
//!
//! While it is on low power the plant comes before everything else, so a
//! base defense of the plan waits for it. A plant on the way (being built
//! or placed, or the plan's chosen building) is enough: it wants no second.

use super::model::{Kind, Profiles};
use super::view::View;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::commander_bridge::PlayerBuildRoster;
use crate::sim::mission::MissionType;
use crate::sim::world::Simulation;

/// The plants' reserve is at most this share of its drain.
const DRAIN_RESERVE_PERCENT: i64 = 25;
/// The reserve covers at least this share of its defenses' drain.
const DEFENSE_RESERVE_PERCENT: i64 = 25;
/// Defenses draining more than this share of its power want two plants
/// in reserve.
const DEFENSE_SHARE_PERCENT: i64 = 30;

/// What the commander wants of its power this think.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Need {
    /// On low power now: drain above output.
    pub low: bool,
    pub output: i32,
    pub drain: i32,
    pub reserve: i32,
}

/// Its power need, or `None` while its spare power covers the reserve, a
/// plant is on the way, or the key is off.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn need(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    tuning: &BrainTuning,
    war_factories: i32,
    refineries: u32,
    slave_miners: bool,
) -> Option<Need> {
    let roster = PlayerBuildRoster::of(sim, rules, view.owner);
    need_inner(
        sim,
        rules,
        view,
        None,
        Some(&roster),
        tuning,
        war_factories,
        refineries,
        slave_miners,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "reuses cached profiles and PlayerBuildRoster from the commander think"
)]
pub(crate) fn need_with_context(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    roster: Option<&PlayerBuildRoster<'_>>,
    tuning: &BrainTuning,
    war_factories: i32,
    refineries: u32,
    slave_miners: bool,
) -> Option<Need> {
    need_inner(
        sim,
        rules,
        view,
        Some(profiles),
        roster,
        tuning,
        war_factories,
        refineries,
        slave_miners,
    )
}

#[allow(clippy::too_many_arguments)]
fn need_inner(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: Option<&Profiles>,
    roster: Option<&PlayerBuildRoster<'_>>,
    tuning: &BrainTuning,
    war_factories: i32,
    refineries: u32,
    slave_miners: bool,
) -> Option<Need> {
    if !tuning.power_margin {
        return None;
    }
    let owner = view.owner;
    let state = sim.power_states().get(&owner)?;
    // A blackout (a spy in a plant) or a drained plant (a Floating Disc)
    // zeroes the output for a while: a new plant would not help.
    if state.blackout_remaining(sim.session().binary_frame()) > 0
        || state.has_drained_power_source()
    {
        return None;
    }
    let (output, drain) = state.effective_totals();
    let ty = |type_id| sim.interner().object_type(type_id, rules);
    let mut biggest = 0;
    let mut defense_drain = 0_i64;
    let mut lab = false;
    let mut coming = false;
    for object in &view.own {
        if !object.kind.building() {
            continue;
        }
        if let Some(profile) = profiles.and_then(|p| p.get(object.type_id)) {
            if profile.power > 0 {
                if object.mission == Some(MissionType::Construction) {
                    coming = true;
                }
                if profile.is_power_plant {
                    biggest = biggest.max(profile.power);
                }
            }
            if object.kind == Kind::Defense {
                defense_drain += (-i64::from(profile.power)).max(0);
            }
            lab |= profile.is_tech_building;
        } else {
            let Some(object_type) = ty(object.type_id) else {
                continue;
            };
            if object_type.power > 0 {
                if object.mission == Some(MissionType::Construction) {
                    coming = true;
                }
                if rules
                    .build_power_types
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&object_type.id))
                {
                    biggest = biggest.max(object_type.power);
                }
            }
            if object.kind == Kind::Defense {
                defense_drain += (-i64::from(object_type.power)).max(0);
            }
            lab |= rules
                .build_tech_types
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&object_type.id));
        }
    }
    if biggest == 0
        && let Some(index) =
            super::wanted_from_roster(sim, rules, view, roster, &rules.build_power_types)
        && let Some(plant) = rules.building_type_at(index)
    {
        biggest = plant.power.max(0);
    }
    let low = output < drain && drain != 0;
    let first_refineries = if slave_miners { 1 } else { 2 };
    let reserve = if war_factories == 0 || refineries < first_refineries {
        0
    } else {
        reserve_power(drain, defense_drain, biggest, lab)
    };
    if !low && i64::from(output) - i64::from(drain) >= i64::from(reserve) {
        return None;
    }
    // A plant on the way: placed, in its factory, or the plan's next pick.
    let plant_type = |index: i32| {
        rules
            .building_type_at(index)
            .is_some_and(|object| object.power > 0)
    };
    coming |= sim
        .production()
        .factories()
        .iter_insertion_ordered()
        .into_iter()
        .filter(|factory| {
            factory.owner() == owner
                && factory.category() == crate::sim::production::ProductionCategory::Building
        })
        .any(|factory| {
            factory
                .object()
                .and_then(|object| ty(object.type_id))
                .is_some_and(|object| object.power > 0)
        });
    coming |= sim
        .houses()
        .get(&owner)
        .is_some_and(|house| plant_type(house.ai_production().building_choice()));
    (!coming).then_some(Need {
        low,
        output,
        drain,
        reserve,
    })
}

// Modded power values can fit in the house totals but overflow when scaled.
fn reserve_power(drain: i32, defense_drain: i64, biggest: i32, lab: bool) -> i32 {
    let drain = i64::from(drain);
    let plants = if lab || defense_drain * 100 > drain * DEFENSE_SHARE_PERCENT {
        2
    } else {
        1
    };
    let reserve = (plants * i64::from(biggest))
        .min(drain * DRAIN_RESERVE_PERCENT / 100)
        .max(defense_drain * DEFENSE_RESERVE_PERCENT / 100);
    i32::try_from(reserve).unwrap_or(i32::MAX)
}

#[cfg(all(test, tests_sim_commander))]
#[path = "power_margin_tests.rs"]
mod tests;
