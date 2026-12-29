//! Where VERA AI's commander drops its paratroopers (`ParaDrops=`,
//! docs/en/vera-ai.md, "Drops its paratroopers").
//!
//! The paratroopers are free: a drop it holds back wastes the recharge that
//! would have run meanwhile. So the commander drops them at its first look
//! after the drop is ready, and only chooses where. Without it, the
//! original AI's House AI drops them at the start of the enemy's base
//! (`AI_GroundRallyPoint`, `superweapon::ai_fire`), at its strategy timer.
//!
//! Where, in this order:
//! - a clear chance in the enemy's base: the target of an attack under way
//!   whose army stands within `SUPPORT_CELLS` of it, or an enemy refinery it
//!   knows (also exposed production, power and tech for NextGen), with no base defense it knows of in reach and less than
//!   `ESCORT_WORTH` of enemy ground units it knows of near; either with no
//!   anti-aircraft it knows of within `CLEAR_CELLS`. The paratroopers that
//!   land there go for the enemy building nearest them, then for the
//!   buildings near (the raiders an air drop or a Chronosphere warp sets
//!   down), and rejoin the army once none is left. Only with `MultiTactics=`
//!   or `AirDrops=`, which lead such raiders;
//! - else at home: by the own building nearest an enemy raiding its base,
//!   else where its army gathers. Those join the units at home.
//!
//! It keeps no record of a drop: paratroopers of a computer house land
//! hunting (`InfantryClass::SpawnParachuted`), so its infantry that hunts,
//! never had an order from the army, and stands by an enemy building it
//! knows is taken for paratroopers that landed there.

use super::army::{ArmyState, Mode, Orders};
use super::model::{Kind, Profiles, distance_sq, is_refinery};
use super::view::{Memory, View};
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::commander_bridge::{commander_drops_paradrops, commander_takes_paradrop};
use crate::sim::ext_modules::ExtModules;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::superweapon::SuperWeaponInstance;
use std::collections::BTreeMap;

/// How near the target of an attack under way its army must stand for a
/// drop on that target.
const SUPPORT_CELLS: i32 = 20;
/// How far from its target no enemy anti-aircraft may stand that it knows
/// of.
const CLEAR_CELLS: i32 = 10;
/// The most enemy ground units, by worth, it may know of within
/// `ESCORT_CELLS` of such a target.
const ESCORT_WORTH: i64 = 1000;
const ESCORT_CELLS: i32 = 8;
/// How near an enemy building its landed paratroopers go for it.
const LANDING_CELLS: i32 = 8;

/// The paradrop of `owner`'s that is ready and that its commander drops
/// itself (`ParaDrops=`), if any; the House AI then leaves it
/// (`superweapon::ai_fire`).
pub(crate) fn ready_drop(
    interner: &StringInterner,
    houses: &Houses,
    ext_modules: &ExtModules,
    super_weapons: &BTreeMap<InternedId, BTreeMap<InternedId, SuperWeaponInstance>>,
    rules: &RuleSet,
    tuning: &BrainTuning,
    owner: InternedId,
) -> Option<InternedId> {
    if !tuning.para_drops || !commander_drops_paradrops(houses, ext_modules, rules, owner) {
        return None;
    }
    let supers = super_weapons.get(&owner)?;
    rules.super_weapon_order.iter().find_map(|name| {
        if !commander_takes_paradrop(rules, name) {
            return None;
        }
        let id = interner.get(name)?;
        supers
            .get(&id)
            .is_some_and(|inst| inst.is_active() && inst.is_ready() && !inst.is_suspended())
            .then_some(id)
    })
}

/// Raiders are led only with MultiTactics= or AirDrops=, and not by a
/// test opponent that never attacks (`Turtle=`); else the paratroopers
/// would rejoin the army, so it drops none on the enemy.
fn leads_raiders(tuning: &BrainTuning) -> bool {
    (tuning.multi_tactics || tuning.air_drops) && !tuning.turtle
}

/// Hands its paratroopers that landed in the enemy's base to the raiders,
/// each for the enemy building it knows nearest it, before the army's
/// think gives them any order.
pub(crate) fn land(
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    army: &mut ArmyState,
) {
    if !tuning.para_drops || !leads_raiders(tuning) {
        return;
    }
    for unit in &view.own {
        if unit.kind != Kind::Infantry
            || unit.mission != Some(MissionType::Hunt)
            || unit.in_team
            || army.raiders.contains_key(&unit.id)
            // A paratrooper has had no order yet; infantry the army sent
            // has.
            || army.orders.contains_key(&unit.id)
            || army.wave.contains(&unit.id)
        {
            continue;
        }
        let Some(unit_profile) = profiles.get(unit.type_id) else {
            continue;
        };
        let target = memory
            .objects
            .iter()
            .filter(|(_, object)| {
                object.building
                    && !object.lost
                    && view.enemies.contains(&object.owner)
                    && distance_sq(object.cell, unit.cell) <= LANDING_CELLS * LANDING_CELLS
                    && profiles
                        .get(object.type_id)
                        .is_some_and(|b| !b.naval && unit_profile.rate_vs(b) > 0)
            })
            .min_by_key(|(id, object)| (distance_sq(object.cell, unit.cell), **id))
            .map(|(&id, _)| id);
        if let Some(target) = target {
            army.raiders.insert(unit.id, target);
        }
    }
}

/// Drops the ready paradrop `sw` where the module doc says.
#[allow(
    clippy::too_many_arguments,
    reason = "commander pass inputs, kept explicit"
)]
pub(crate) fn drop(
    interner: &StringInterner,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    army: &ArmyState,
    sw: InternedId,
    orders: &mut Orders,
    log: &mut Vec<String>,
) {
    let target = if leads_raiders(tuning) {
        enemy_target(interner, rules, view, memory, profiles, army, tuning.next_gen)
    } else {
        None
    };
    let (cell, why) = if let Some((cell, why)) = target {
        (cell, why)
    } else if let Some(cell) = raid_site(view, profiles, tuning) {
        (cell, "by the raid on its base")
    } else {
        (army.rally, "where its army gathers")
    };
    log.push(format!("paradrop at {cell:?}: {why}"));
    orders.launch_super_weapon(sw, cell);
}

/// A clear chance in the enemy's base: its cell and why.
fn enemy_target(
    interner: &StringInterner,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    army: &ArmyState,
    openings: bool,
) -> Option<((u16, u16), &'static str)> {
    let known = || {
        memory
            .objects
            .iter()
            .filter(|(_, object)| !object.lost && view.enemies.contains(&object.owner))
    };
    let exposed = |cell| {
        let mut escort = 0_i64;
        for (_, other) in known() {
            let Some(profile) = profiles.get(other.type_id) else {
                continue;
            };
            let d = distance_sq(other.cell, cell);
            if profile.hits_air() && (d <= CLEAR_CELLS * CLEAR_CELLS
                || openings && d <= profile.air_range.clamp(0, 64).pow(2)) {
                return None;
            }
            if openings && profile.occupy_fire && !other.cargo.is_empty()
                && d <= CLEAR_CELLS * CLEAR_CELLS
            {
                return None;
            }
            if other.building
                && (profile.kind == Kind::Defense || openings && profile.hits_ground())
                && i64::from(d)
                    <= i64::from(profile.ground_range.max(0))
                        .saturating_add(1)
                        .saturating_pow(2)
            {
                return None;
            }
            if !other.building
                && matches!(profile.kind, Kind::Infantry | Kind::Vehicle)
                && d <= ESCORT_CELLS * ESCORT_CELLS
            {
                escort += i64::from(profile.cost);
            }
        }
        if escort >= ESCORT_WORTH {
            return None;
        }
        Some(escort)
    };
    // Behind the enemy's lines, beside its attack.
    if army.mode == Mode::Advance
        && let Some(target) = army.target
        && let Some(object) = memory.objects.get(&target)
        && object.building
        && !object.lost
    {
        let near = view.own.iter().any(|unit| {
            army.wave.contains(&unit.id)
                && distance_sq(unit.cell, object.cell) <= SUPPORT_CELLS * SUPPORT_CELLS
        });
        let air_clear = !known().any(|(_, other)| {
            distance_sq(other.cell, object.cell) <= CLEAR_CELLS * CLEAR_CELLS
                && profiles
                    .get(other.type_id)
                    .is_some_and(|profile| profile.hits_air())
        });
        if near && air_clear && (!openings || (view.enemies.contains(&object.owner)
            && profiles.get(object.type_id).is_some_and(|p| !p.naval)
            && exposed(object.cell).is_some()))
        {
            return Some((object.cell, "behind the enemy lines its attack hits"));
        }
    }
    // Compare exposed buildings across the whole enemy base. Mobile
    // targets can be gone before the paratroopers reach the ground.
    known()
        .filter(|(_, object)| {
            object.building && if openings {
                profiles.get(object.type_id).is_some_and(|p| {
                    !p.naval && (p.refinery || p.construction_yard || p.is_tech_building
                        || p.factory.is_some() || p.power > 0)
                })
            } else {
                interner.object_type(object.type_id, rules).is_some_and(|ty| is_refinery(rules, ty))
            }
        })
        .filter_map(|(&id, target)| {
            let escort = exposed(target.cell)?;
            let value = if openings {
                let p = profiles.get(target.type_id)?;
                i64::from(p.cost.max(1)) + if p.construction_yard { 1000 } else { 0 }
            } else { 0 };
            let risk = if openings { escort * 2 } else { 0 };
            Some(((risk - value, distance_sq(target.cell, view.base_center), id), target.cell))
        })
        .min_by_key(|&(rank, _)| rank)
        .map(|(_, cell)| (cell, "an exposed enemy building"))
}

/// The own building nearest the enemy ground unit nearest its base's
/// middle, among those within `BaseRadius=` of its buildings on land near
/// its base's middle.
fn raid_site(view: &View, profiles: &Profiles, tuning: &BrainTuning) -> Option<(u16, u16)> {
    let radius = tuning.base_radius * tuning.base_radius;
    // Its buildings on land as near its base's middle as the army counts
    // units at home (`RallyDistance=` plus `BaseRadius=`).
    let home = tuning.rally_distance + tuning.base_radius;
    let buildings: Vec<(u16, u16)> = view
        .own
        .iter()
        .filter(|object| {
            object.kind.building()
                && profiles.get(object.type_id).is_some_and(|p| !p.naval)
                && distance_sq(object.cell, view.base_center) <= home * home
        })
        .map(|object| object.cell)
        .collect();
    let raider = view
        .seen
        .iter()
        .filter(|enemy| {
            matches!(enemy.kind, Kind::Infantry | Kind::Vehicle)
                && profiles.get(enemy.type_id).is_some_and(|p| !p.flies)
                && buildings
                    .iter()
                    .any(|&cell| distance_sq(cell, enemy.cell) <= radius)
        })
        .min_by_key(|enemy| (distance_sq(enemy.cell, view.base_center), enemy.id))?;
    buildings
        .into_iter()
        .min_by_key(|&cell| (distance_sq(cell, raider.cell), cell))
}

#[cfg(all(test, tests_sim_commander))]
#[path = "paradrop_tests.rs"]
mod tests;
