//! Local fire and movement for a mobile ground battery in an advancing column.
use super::*;
use crate::sim::combat::{TargetKind, fire_error::FireError};

type Cell = (u16, u16);

fn forward(from: Cell, goal: Cell, at: Cell) -> bool {
    if goal == (0, 0) {
        return false;
    }
    let dx = i64::from(goal.0) - i64::from(from.0);
    let dy = i64::from(goal.1) - i64::from(from.1);
    let x = i64::from(at.0) - i64::from(from.0);
    let y = i64::from(at.1) - i64::from(from.1);
    dx * x + dy * y > (dx * y - dy * x).abs()
}

struct Threat {
    at: Cell,
    range: i32,
}

fn exposure(at: Cell, threats: &[Threat]) -> i32 {
    threats
        .iter()
        .map(|t| (t.range + 1 - isqrt(distance_sq(at, t.at))).max(0))
        .sum()
}

// Take a short, reachable step. A retreat must reduce exposure, and a
// forward step must not open fire for a new defender. Prefer a firing
// position over a longer withdrawal that also loses our own shot.
#[allow(
    clippy::too_many_arguments,
    reason = "one local movement decision and its terrain"
)]
fn step(
    sim: &Simulation,
    profiles: &Profiles,
    orders: &Orders<'_>,
    unit: &Own,
    target: Cell,
    range: i32,
    threats: &[Threat],
    retreat: bool,
) -> Option<Cell> {
    let reach = reach_of(sim, profiles, unit)?;
    let map = sim.zone_grid()?.map_for(reach.zone())?;
    let start = exposure(unit.cell, threats);
    let gap = distance_sq(unit.cell, target);
    let mut best = None;
    for dx in -5i16..=5 {
        for dy in -5i16..=5 {
            let travel = i32::from(dx).pow(2) + i32::from(dy).pow(2);
            if travel == 0 || travel > 25 {
                continue;
            }
            let (Some(x), Some(y)) = (
                unit.cell.0.checked_add_signed(dx),
                unit.cell.1.checked_add_signed(dy),
            ) else {
                continue;
            };
            let cell = (x, y);
            let risk = exposure(cell, threats);
            let d = distance_sq(cell, target);
            if (retreat && risk >= start) || (!retreat && (risk != 0 || d >= gap)) {
                continue;
            }
            if !reach.stands(map, x, y)
                || orders.blocks_ground_cell(cell, false)
                || sim.occupancy().has_ground_and_deck_objects(x, y).0
            {
                continue;
            }
            let margin = d.saturating_sub(range.saturating_pow(2)).max(0);
            let key = (risk, margin, travel, cell);
            if best.is_none_or(|old| key < old) {
                best = Some(key);
            }
        }
    }
    best.map(|(_, _, _, cell)| cell)
}

#[allow(
    clippy::too_many_arguments,
    reason = "the firing unit, contacts, terrain and current assignments"
)]
pub(super) fn direct(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    unit: &Own,
    gun: &Profile,
) -> Option<tactics::Siege> {
    use tactics::Siege;
    let mut threats = Vec::new();
    let mut incoming = None;
    let mut shot: Option<((bool, bool, i32, u64), &Seen, FireError, bool)> = None;
    let mut next = None;
    let mut blocked = false;
    let mut covered = false;
    let range = gun.ground_range;
    let near = (range.saturating_add(6)).saturating_pow(2);
    for e in &view.seen {
        if e.hp <= 0 {
            continue;
        }
        let Some(p) = profiles.get(e.type_id) else {
            continue;
        };
        let d = distance_sq(e.cell, unit.cell);
        let occupied = p.occupy_fire && !e.cargo.is_empty();
        let their_range = staging::contact_range(e, profiles, true, false)
            .unwrap_or(0)
            .clamp(0, 120);
        let mut danger = false;
        if their_range > 0
            && d <= (their_range + 6).pow(2)
            && (p.rate_vs(gun) > 0 || !e.cargo.is_empty())
        {
            threats.push(Threat {
                at: e.cell,
                range: their_range,
            });
            danger = d <= their_range.pow(2)
                && (tactics::in_firing_position(sim, rules, e.id, unit.id) || !e.cargo.is_empty());
            if danger && incoming.is_none_or(|old| (d, e.cell) < old) {
                incoming = Some((d, e.cell));
            }
        }
        if e.invulnerable || d > near || gun.rate_vs(p) <= 0 {
            continue;
        }
        let err = sim.selected_weapon_fire_error(rules, unit.id, TargetKind::Entity(e.id), true);
        let in_position = tactics::in_firing_position(sim, rules, unit.id, e.id);
        if !in_position {
            blocked |= occupied && d <= range.saturating_pow(2);
            if d > range.saturating_pow(2)
                && forward(unit.cell, state.target_cell, e.cell)
                && orders.needs_fire(e)
                && !matches!(
                    err,
                    FireError::Illegal | FireError::Cant | FireError::Cloaked
                )
                && next.is_none_or(|old| (d, e.cell) < old)
            {
                next = Some((d, e.cell));
            }
            continue;
        }
        if !matches!(
            err,
            FireError::Ok
                | FireError::Facing
                | FireError::Rotating
                | FireError::Moving
                | FireError::Rearm
        ) {
            continue;
        }
        if !orders.needs_fire(e) {
            covered = true;
            continue;
        }
        let key = (!danger, e.kind.building(), d, e.id);
        if shot.is_none_or(|(old, ..)| key < old) {
            shot = Some((key, e, err, occupied));
        }
    }
    // A ready gun gets the first shot. During rearm, or when the threatening
    // unit cannot be hit, use that time to get behind the screen.
    if !blocked
        && let Some((_, at)) = incoming
        && shot.is_none_or(|(key, _, err, _)| key.0 || err == FireError::Rearm)
        && let Some(cell) = step(sim, profiles, orders, unit, at, range, &threats, true)
    {
        orders.move_to_exact(state, unit, cell);
        orders.hold(unit.id);
        return Some(Siege::Screen(at));
    }
    if let Some((_, enemy, _, occupied)) = shot {
        orders.attack(state, &[unit], enemy);
        tactics::record_siege_damage(sim, profiles, orders, unit, gun, enemy);
        orders.hold(unit.id);
        return Some(if blocked {
            Siege::Unscreened
        } else if occupied {
            Siege::ClearingGarrison
        } else if let Some((_, at)) = incoming {
            Siege::Screen(at)
        } else {
            Siege::Firing
        });
    }
    if blocked {
        return Some(Siege::Unscreened);
    }
    if !covered && let Some((_, at)) = next {
        if let Some(cell) = step(sim, profiles, orders, unit, at, range, &threats, false) {
            orders.move_to_exact(state, unit, cell);
            orders.hold(unit.id);
            return Some(Siege::Approach);
        }
        covered = true;
    }
    if covered {
        if unit.mission == Some(MissionType::Move)
            || state
                .orders
                .get(&unit.id)
                .is_some_and(|o| matches!(o.kind, MOVE | ATTACK_MOVE))
        {
            orders.push([Command::Stop { entity_id: unit.id }]);
            state.orders.remove(&unit.id);
        }
        orders.hold(unit.id);
        return Some(Siege::Firing);
    }
    None
}
