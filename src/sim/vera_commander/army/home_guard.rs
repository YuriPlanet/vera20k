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
/// of its buildings: their worth, their profiles and those cells. A jet
/// that struck and flew off counts too (its sighting is `lost` once its
/// own objects see the cell empty), until `MemoryFrames=` pass.
fn remembered_fliers<'a>(
    view: &View,
    memory: &Memory,
    profiles: &'a Profiles,
) -> (Force, Vec<&'a Profile>, Vec<(u16, u16)>) {
    let mut force = Force::default();
    let mut kinds: Vec<&Profile> = Vec::new();
    let mut cells = Vec::new();
    for object in memory.objects.values() {
        if object.building || !view.enemies.contains(&object.owner) {
            continue;
        }
        if !view.own.iter().any(|own| {
            own.kind.building()
                && distance_sq(own.cell, object.cell) <= AIR_GUARD_REACH * AIR_GUARD_REACH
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
    let (fliers, kinds, cells) = remembered_fliers(view, memory, profiles);
    if fliers.is_empty() {
        return Vec::new();
    }
    let Some(post) = view
        .own
        .iter()
        .filter(|object| object.kind.building())
        .min_by_key(|object| {
            let near = cells
                .iter()
                .map(|&cell| distance_sq(cell, object.cell))
                .min()
                .unwrap_or(i32::MAX);
            (near, object.id)
        })
        .map(|object| object.cell)
    else {
        return Vec::new();
    };
    let most = force_of(land, profiles).value * GUARD_MOST_PERCENT / 100;
    let want = (fliers.value * i64::from(tuning.air_guard_percent) / 100).min(most);
    let mut candidates: Vec<&Own> = land
        .iter()
        .copied()
        .filter(|unit| !defenders.iter().any(|defender| defender.id == unit.id))
        .filter(|unit| Some(unit.id) != state.scout)
        // An attack under way keeps its anti-aircraft.
        .filter(|unit| !out_with_attack(state, unit.id))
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
