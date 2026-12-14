//! The anti-aircraft units VERA AI's commander keeps home while it
//! remembers enemy aircraft that came at its base (`AirGuardPercent=`,
//! docs/en/vera-ai.md, "Guards its base").

use super::{
    ArmyState, GUARD_MOST_PERCENT, Orders, fighting_profile, force_of, out_with_attack,
    unit_reaches,
};
use crate::rules::vera_ai::BrainTuning;
use crate::sim::vera_commander::model::{Force, Profile, Profiles, distance_sq};
use crate::sim::vera_commander::view::{Memory, Own, View};
use crate::sim::world::Simulation;

/// How far from its post, in cells, an anti-aircraft guard may stand.
const AIR_GUARD_STAND: i32 = 5;
/// How far from its own buildings, in cells, it last saw an enemy aircraft
/// that its air guard counts: one that came at its base.
const AIR_GUARD_REACH: i32 = 20;

/// The enemy aircraft it remembers last seeing within `AIR_GUARD_REACH`
/// of `base_buildings`: their worth, their profiles and those cells. A jet
/// that struck and flew off counts too (its sighting is `lost` once its
/// own objects see the cell empty), until `MemoryFrames=` pass.
fn remembered_fliers<'a>(
    view: &View,
    memory: &Memory,
    profiles: &'a Profiles,
    base_buildings: &[(u64, (u16, u16))],
) -> (Force, Vec<&'a Profile>, Vec<(u16, u16)>) {
    let mut force = Force::default();
    let mut kinds: Vec<&Profile> = Vec::new();
    let mut cells = Vec::new();
    for object in memory.objects.values() {
        if object.building || !view.enemies.contains(&object.owner) {
            continue;
        }
        if !base_buildings.iter().any(|&(_, cell)| {
            distance_sq(cell, object.cell) <= AIR_GUARD_REACH * AIR_GUARD_REACH
        }) {
            continue;
        }
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if !profile.flies || !profile.kind.fights() {
            continue;
        }
        force.add(object.type_id, profile, object.hp);
        if !kinds.iter().any(|kind| std::ptr::eq(*kind, profile)) {
            kinds.push(profile);
        }
        cells.push(object.cell);
    }
    (force, kinds, cells)
}

/// Whether `id` is already committed to a flank wing, a raid behind enemy
/// lines, or a transport/air-drop trip.
fn busy_with_task(state: &ArmyState, id: u64) -> bool {
    out_with_attack(state, id)
        || state.hunt.as_ref().is_some_and(|hunt| hunt.units.contains(&id))
        || state.raiders.contains_key(&id)
        || state
            .trips
            .iter()
            .any(|trip| trip.passengers.contains(&id))
        || state
            .drops
            .iter()
            .any(|drop| drop.passengers.contains(&id))
}

/// With `AirGuardPercent=`, while it remembers enemy aircraft that came at
/// its base, it keeps anti-aircraft units there worth that share of them,
/// at most `GUARD_MOST_PERCENT` of its army: those nearest the building
/// nearest where it last saw one, not out with an attack, which keep to
/// it. A Harrier that strikes and flies home before anyone sent after it
/// arrives meets them there next time. Returns them; the army goes on
/// without them.
#[allow(
    clippy::too_many_arguments,
    reason = "the commander's inputs, kept explicit"
)]
pub(super) fn post_air_guard(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    land: &[&Own],
    defenders: &[&Own],
    log: &mut Vec<String>,
) -> Vec<u64> {
    if tuning.air_guard_percent <= 0 || tuning.turtle {
        return Vec::new();
    }
    let home = tuning.rally_distance + tuning.base_radius;
    let base_buildings: Vec<(u64, (u16, u16))> = view
        .own
        .iter()
        .filter(|object| {
            object.kind.building()
                && profiles.get(object.type_id).is_some_and(|p| !p.naval)
                && distance_sq(object.cell, view.base_center) <= home * home
        })
        .map(|object| (object.id, object.cell))
        .collect();
    if base_buildings.is_empty() {
        return Vec::new();
    }
    let (fliers, kinds, cells) = remembered_fliers(view, memory, profiles, &base_buildings);
    if fliers.is_empty() {
        return Vec::new();
    }
    let Some(post) = base_buildings
        .iter()
        .min_by_key(|&&(id, bcell)| {
            let near = cells
                .iter()
                .map(|&cell| distance_sq(cell, bcell))
                .min()
                .unwrap_or(i32::MAX);
            (near, id)
        })
        .map(|&(_, cell)| cell)
    else {
        return Vec::new();
    };
    let most = force_of(land, profiles).value * GUARD_MOST_PERCENT / 100;
    let want = (fliers.value.saturating_mul(i64::from(tuning.air_guard_percent)) / 100).min(most);
    let mut candidates: Vec<&Own> = land
        .iter()
        .copied()
        .filter(|unit| !defenders.iter().any(|defender| defender.id == unit.id))
        .filter(|unit| Some(unit.id) != state.scout)
        // Attacks, flank wings, raiders and boarding passengers keep their AA.
        .filter(|unit| !busy_with_task(state, unit.id))
        .filter(|unit| {
            fighting_profile(profiles, unit)
                .is_some_and(|p| kinds.iter().any(|kind| p.rate_vs(kind) > 0))
        })
        .filter(|unit| unit_reaches(sim, profiles, unit, post, 4))
        .collect();
    candidates.sort_by_key(|unit| (distance_sq(unit.cell, post), unit.id));
    let mut kept: Vec<&Own> = Vec::new();
    let mut value = 0;
    for unit in candidates {
        if value >= want {
            break;
        }
        // Never past `GUARD_MOST_PERCENT` of the army.
        let worth = force_of(&[unit], profiles).value;
        if value + worth > most {
            continue;
        }
        value += worth;
        kept.push(unit);
    }
    let away: Vec<&Own> = kept
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, post) > AIR_GUARD_STAND * AIR_GUARD_STAND)
        .collect();
    orders.attack_move(state, &away, post);
    if !kept.is_empty() && view.frame % 900 < tuning.think_frames.max(1) as u32 {
        log.push(format!(
            "{} anti-aircraft units worth {} guard its base at {:?} against {} remembered enemy aircraft worth {}",
            kept.len(),
            value,
            post,
            cells.len(),
            fliers.value
        ));
    }
    kept.into_iter().map(|unit| unit.id).collect()
}

#[cfg(all(test, tests_sim_commander))]
#[path = "home_guard_tests.rs"]
mod tests;
