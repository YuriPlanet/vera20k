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

/// The country list also controls which existing plants satisfy the opening.
fn country_plants(sim: &Simulation, rules: &RuleSet, view: &View) -> Option<Vec<i32>> {
    if !rules.ares_form() {
        return None;
    }
    let house = sim.houses().get(&view.owner)?;
    Some(rules.ares_power_plants(
        sim.interner().resolve(house.house_type_id()),
        house.side_index(),
    ))
}

/// A plant chosen outside BuildPower must also finish the opening.
pub(super) fn owns_plant(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    tuning: &BrainTuning,
) -> bool {
    let country = country_plants(sim, rules, view);
    view.own.iter().any(|unit| {
        let Some(profile) = profiles.get(unit.type_id) else {
            return false;
        };
        if profile.is_power_plant {
            return true;
        }
        if !tuning.power_margin || !unit.kind.building() || profile.power <= 0 {
            return false;
        }
        let name = sim.interner().resolve(unit.type_id);
        rules
            .general
            .building_types
            .nod_advanced_power
            .as_deref()
            .is_some_and(|advanced| advanced.eq_ignore_ascii_case(name))
            || country.as_ref().is_some_and(|types| {
                rules
                    .building_type_index(name)
                    .is_some_and(|index| types.contains(&index))
            })
    })
}

/// BuildPower sets the reserve even when a larger plant can be built.
/// For construction, try the advanced plant first if the AI can plan it.
/// Keep looking after a missing prerequisite or a failed site.
pub(super) fn available_plant(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    roster: &PlayerBuildRoster<'_>,
    prefer_advanced: bool,
) -> Option<i32> {
    use crate::sim::ai_buildable::{CountryBuildMasks, candidate_allowed};
    let house = sim.houses().get(&view.owner)?;
    let country = sim.interner().resolve(house.house_type_id());
    rules.country_index(country)?;
    let masks = CountryBuildMasks::for_country(rules, country);
    let side = house.side_index();
    let plants = country_plants(sim, rules, view);
    let advanced = rules
        .general
        .building_types
        .nod_advanced_power
        .as_deref()
        .and_then(|name| rules.building_type_index(name));
    let may_build = |index: &i32| {
        rules.building_type_at(*index).is_some_and(|plant| {
            plant.power > 0
                && !super::site_failed(house, *index)
                && (!plant.naval || house.ai_production().naval_allowed())
                && candidate_allowed(
                    plant,
                    masks,
                    side,
                    sim.session().game_options().super_weapons,
                    rules,
                )
                && roster.can_build(sim, rules, plant)
        })
    };
    let permitted = |index: &i32| plants.as_ref().is_none_or(|list| list.contains(index));
    if prefer_advanced && let Some(index) = advanced.filter(permitted).filter(may_build) {
        return Some(index);
    }
    let regular = rules
        .build_power_types
        .iter()
        .filter_map(|name| rules.building_type_index(name))
        // A mod can define an extra side with no default power list.
        // Keep its ordinary BuildPower choices in that case.
        .filter(|index| plants.as_ref().is_some_and(Vec::is_empty) || permitted(index))
        .find(may_build);
    // Country plants can be absent from BuildPower. Do not size the
    // reserve against a reactor unless BuildPower itself names one.
    regular.or_else(|| {
        plants?
            .into_iter()
            .filter(|index| Some(*index) != advanced)
            .find(may_build)
    })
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
    let country = country_plants(sim, rules, view);
    let country_plant = |name: &str| {
        country.as_ref().is_some_and(|types| {
            rules
                .building_type_index(name)
                .is_some_and(|index| types.contains(&index))
                && !rules
                    .general
                    .building_types
                    .nod_advanced_power
                    .as_deref()
                    .is_some_and(|advanced| advanced.eq_ignore_ascii_case(name))
        })
    };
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
                if profile.is_power_plant
                    || (country.is_some() && country_plant(sim.interner().resolve(object.type_id)))
                {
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
                    || country_plant(&object_type.id)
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
        && let Some(roster) = roster
        && let Some(index) = available_plant(sim, rules, view, roster, false)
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
