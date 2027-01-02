//! Self-defense during temporal raids. All shots and jumps are ordinary orders.
use super::*;

fn weapon_against<'a>(
    sim: &Simulation,
    rules: &'a RuleSet,
    from: u64,
    to: u64,
) -> Option<&'a crate::rules::weapon_type::WeaponType> {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let unit = sim.entities().get(from)?;
    let ty = sim.interner().object_type(unit.type_ref(), rules)?;
    let facts = combat_weapon::attacker_facts(unit, sim.entities().mission(from)?, ty);
    let (_, gun) = combat_weapon::select_weapon_against_in_query(
        rules,
        unit,
        ty,
        &facts,
        Some(&TargetKind::Entity(to)),
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        sim.resolved_terrain()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
        Some(sim.house_alliances()),
    )?;
    Some(gun?.weapon)
}

pub(super) enum Defense<'a> {
    Continue,
    Wait,
    Finish,
    Freeze(&'a Seen),
}

// A successful first shot immediately disables the victim. Only a
// different attacker can interrupt the erasure after that point.
#[allow(
    clippy::too_many_arguments,
    reason = "compare the active beam, the actual weapon and local fire"
)]
pub(super) fn defend_beam<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &'a View,
    profiles: &Profiles,
    u: &Own,
    p: &Profile,
    beam: Option<u64>,
    near: &[Threat],
    gun: &crate::rules::weapon_type::WeaponType,
) -> Defense<'a> {
    use crate::sim::combat::{TargetKind, fire_error::FireError};
    use Defense::*;
    let remaining = |id| {
        sim.entities().rearm_timer(id).map_or(0, |t| {
            t.remaining(sim.session().binary_frame() as i32).max(0) as u32
        })
    };
    // Keep the active beam (including a mobile victim) when none of
    // the other weapons can interrupt it before the victim disappears.
    if let Some(id) = beam
        && let Some(left) = sim.entities().get(id)
            .and_then(|e| e.temporal().chain_head())
            .and_then(|head| sim.entities().get(head)?.temporal().warp_remaining())
    {
        let frames = (left.max(0) as u32).div_ceil(gun.damage.max(1) as u32);
        if near.iter().all(|g| {
            let d = distance_sq(u.cell, g.at);
            d > g.reach.pow(2) && (g.pursuit_speed == 0
                || !closes_during_jump(d, g.reach, g.pursuit_speed, frames))
                || frames < remaining(g.source)
        }) {
            return Finish;
        }
    }
    // Never rotate between frozen mobile targets.
    if beam.is_some_and(|id| view.contact(id).is_none_or(|b| !b.kind.building())) {
        return Continue;
    }
    let mut attacker = None;
    let mut reach = 0;
    let mut speed = 0;
    for g in near {
        let d = distance_sq(g.at, u.cell);
        if d > g.reach.pow(2)
            && (g.pursuit_speed == 0
                || !closes_during_jump(d, g.reach, g.pursuit_speed, gun.rof.max(1) as u32))
        {
            continue;
        }
        if g.fixed || attacker.is_some_and(|old| old != g.source) {
            return Continue;
        }
        attacker = Some(g.source);
        reach = reach.max(g.reach);
        speed = g.pursuit_speed;
    }
    let Some(foe) = attacker.and_then(|id| view.contact(id)) else {
        return Continue;
    };
    let Some(their) = profiles.get(foe.type_id) else {
        return Continue;
    };
    if foe.hp <= 0
        || foe.invulnerable
        || !view.enemies.contains(&foe.owner)
        || their.flies
        || their.underwater
        || p.rate_vs(their) <= 0
        || !crate::sim::temporal::can_warp_target(
            sim.occupancy(),
            sim.entities(),
            sim.interner(),
            sim.chrono_warps(),
            sim.session().binary_frame(),
            foe.id,
            rules,
        )
    {
        return Continue;
    }
    let Some(gun) = weapon_against(sim, rules, u.id, foe.id)
        .filter(|w| w.damage > 0 && rules.weapon_warhead(w).is_some_and(|wh| wh.temporal))
    else {
        return Continue;
    };
    let d = distance_sq(u.cell, foe.cell);
    if remaining(u.id) > 0 {
        return Continue;
    }
    // A second pursuer can close during a long erasure even if
    // it cannot reach us within one reload.
    let duration = (their.hp.max(1) as u32)
        .saturating_mul(10)
        .div_ceil(gun.damage as u32);
    if near.iter().any(|g| {
        g.source != foe.id
            && g.pursuit_speed > 0
            && closes_during_jump(
                distance_sq(g.at, u.cell),
                g.reach,
                g.pursuit_speed,
                duration,
            )
    }) {
        return Continue;
    }
    let ready = sim.selected_weapon_fire_error(rules, u.id, TargetKind::Entity(foe.id), true);
    if matches!(
        ready,
        FireError::Ok | FireError::Facing | FireError::Rotating
    ) && tactics::can_fire_now(sim, rules, u.id, foe.id)
    {
        // A point-blank hit can arrive during the firing animation.
        if d <= reach * reach
            && remaining(foe.id) < 3
            && weapon_against(sim, rules, foe.id, u.id).is_some_and(|w| {
                rules.weapon_warhead(w).is_some_and(|wh| {
                    wh.temporal
                        || wh.mind_control
                        || wh.parasite
                        || f64::from(w.damage) * f64::from(w.burst.max(1)) * wh.verses_f64[p.armor]
                            >= f64::from(u.hp)
                })
            })
        {
            return Continue;
        }
        return Freeze(foe);
    }
    // Avoid spending a full reload on a building just as a single
    // short-range pursuer is about to enter the beam's range.
    let range = gun.range_leptons / 256;
    if beam.is_none()
        && speed > 0
        && range > reach
        && d > reach * reach
        && matches!(ready, FireError::Range)
        && closes_during_jump(d, range, speed, gun.rof.max(1) as u32)
    {
        return Wait;
    }
    Continue
}
