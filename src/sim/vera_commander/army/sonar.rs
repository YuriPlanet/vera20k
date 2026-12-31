//! Aim damaging waves through occupied cells. The engine determines actual hits.
use super::*;
// Bridge demolition cancels its own cell shots on the next think.
const WAVE_SHOT: u8 = 31;
type Cell = (u16, u16);

pub(crate) fn wave(
    ty: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    rank: u16,
) -> Option<(i32, i32)> {
    let w = crate::sim::combat::combat_weapon::weapon_for_index(ty, rank, 0)?.weapon(rules)?;
    if w.never_use
        || !w.is_sonic
        || w.ambient_damage <= 0
        || w.range_leptons < 256
        || !rules.warhead(w.ambient_damage_warhead(rules)?)?.sonic
    {
        return None;
    }
    Some((
        (w.minimum_range_leptons.max(0) + 255) / 256,
        (w.range_leptons / 256).min(32),
    ))
}

fn footprint(at: Cell, size: (u16, u16)) -> impl Iterator<Item = Cell> {
    (0..size.0.max(1)).flat_map(move |x| {
        (0..size.1.max(1)).map(move |y| (at.0.saturating_add(x), at.1.saturating_add(y)))
    })
}

// Intersect a center-to-center ray with the open square of each cell.
// Rounding a projected point to whole cells misses shallow diagonals.
// Ignore a corner-only touch. Actual wave damage remains engine-owned.
pub(super) fn crosses(from: Cell, to: Cell, cell: Cell) -> bool {
    let (dx, dy) = (i64::from(to.0) - i64::from(from.0), i64::from(to.1) - i64::from(from.1));
    let (x, y) = (i64::from(cell.0) - i64::from(from.0), i64::from(cell.1) - i64::from(from.1));
    let along = x * dx + y * dy;
    along > 0 && along <= dx * dx + dy * dy
        && 2 * (x * dy - y * dx).abs() < dx.abs() + dy.abs()
}

fn best_ray(
    from: Cell,
    min: i32,
    range: i32,
    targets: &[Cell],
    friends: &[Cell],
    wet: impl Fn(Cell) -> bool,
) -> Option<Cell> {
    if targets.len() < 2 {
        return None;
    }
    let r = range as u16;
    let mut best = None;
    for x in from.0.saturating_sub(r)..=from.0.saturating_add(r) {
        for y in from.1.saturating_sub(r)..=from.1.saturating_add(r) {
            let at = (x, y);
            let d = distance_sq(from, at);
            if d < min * min || d > range * range || !wet(at) {
                continue;
            }
            let hits = targets
                .iter()
                .filter(|&&p| crosses(from, at, p))
                .count();
            if hits >= 2
                && !friends
                    .iter()
                    .any(|&p| crosses(from, at, p) || distance_to_way_sq(p, from, at) <= 1)
            {
                let key = (hits, d, at);
                if best.is_none_or(|old| key > old) {
                    best = Some(key);
                }
            }
        }
    }
    best.map(|(_, _, at)| at)
}

pub(crate) fn needs_screen(p: &Profile) -> bool {
    escorts::battery(p)
}

pub(crate) fn within_call(from: Cell, to: Cell) -> bool {
    distance_sq(from, to) <= 32 * 32
}

pub(super) fn direct(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &mut Vec<&Own>,
    rescue: bool,
) {
    let mut victims: Vec<_> = view
        .own
        .iter()
        .filter(|u| {
            rescue && matches!(u.kind, Kind::Naval | Kind::Transport)
                && sim
                    .entities()
                    .get(u.id)
                    .is_some_and(|e| e.parasite().eater().is_some())
        })
        .collect();
    if rescue && victims.is_empty() { return; }
    if !victims.is_empty() {
        fleet.sort_by_key(|s| victims.iter().map(|v| distance_sq(s.cell, v.cell)).min());
    }
    fleet.retain(|&s| {
        if s.docked || orders.held(s.id) || (rescue && victims.is_empty()) {
            return true;
        }
        let Some(entity) = sim.entities().get(s.id) else {
            return true;
        };
        let Some((min, r)) = sim
            .interner()
            .object_type(s.type_id, rules)
            .and_then(|t| wave(t, rules, entity.veterancy.rank()))
        else {
            return true;
        };
        if entity.parasite().eater().is_some() {
            return true;
        }
        let Some(p) = profiles.get(s.type_id) else {
            return true;
        };
        let wet = |at| counterbattery::same_sea(sim, s.cell, at);
        let friendly: Vec<_> = view
            .own
            .iter()
            .filter(|u| u.id != s.id && !u.airborne)
            .map(|u| (u.cell, u.type_id))
            .chain(view.allies.iter().map(|a| (a.cell, a.type_id)))
            .filter(|&(at, _)| distance_sq(at, s.cell) <= (r + 6).pow(2)
                || victims.iter().any(|u| distance_sq(at,u.cell) <= (r+2).pow(2)))
            .flat_map(|(at, id)| footprint(at, profiles.get(id).map_or((1, 1), |q| q.foundation)))
            .collect();
        let candidate = victims
            .iter()
            .enumerate()
            .filter(|(_, u)| wet(u.cell))
            .min_by_key(|(_, u)| (distance_sq(s.cell, u.cell), u.id));
        if let Some((i, u)) = candidate {
            let d = distance_sq(s.cell, u.cell);
            if d <= r * r
                && d >= min * min
                && !friendly
                    .iter()
                    .any(|&at| at != u.cell && crosses(s.cell, u.cell, at))
            {
                orders.cell_shot(state, &[s], u.cell, WAVE_SHOT);
                orders.hold(s.id);
                victims.remove(i);
                return false;
            }
            // If another friendly blocks the ray at close range, shift
            // to the nearest clear lane instead of abandoning the rescue.
            let open = |at| at != s.cell && at != u.cell && wet(at)
                && distance_sq(at, u.cell) >= min * min
                && !orders.blocks_ground_cell(at, false)
                && !friendly.iter().any(|&c| c != u.cell && crosses(at, u.cell, c));
            if let Some(at) = strikes::firing_water(s.cell, u.cell, (r - 1).max(1), open) {
                orders.move_to_exact(state, s, at);
                orders.hold(s.id);
                victims.remove(i);
                return false;
            }
        }
        if rescue { return true; }
        let mut cells = Vec::new();
        for e in view
            .contacts()
            .filter(|e| !e.invulnerable && distance_sq(e.cell, s.cell) <= (r + 6).pow(2))
        {
            let Some(q) = profiles.get(e.type_id) else {
                continue;
            };
            if (e.kind == Kind::Naval || q.naval_factory)
                && p.rate_vs(q) > 0
                && !crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
            {
                cells.extend(
                    footprint(e.cell, q.foundation).filter(|&at| distance_sq(at, s.cell) <= r * r),
                );
            }
        }
        cells.sort_unstable();
        cells.dedup();
        if let Some(at) = best_ray(s.cell, min, r, &cells, &friendly, wet) {
            orders.cell_shot(state, &[s], at, WAVE_SHOT);
            return false;
        }
        // Do not keep firing at an empty cell after a rescue or a moving target.
        if state.orders.get(&s.id).is_some_and(|o| o.kind == WAVE_SHOT) {
            orders.push([Command::Stop { entity_id: s.id }]);
            state.orders.remove(&s.id);
        }
        true
    });
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn wave_crosses_the_longest_safe_line() {
    let cells = [(12, 10), (13, 10), (14, 10), (10, 12), (10, 13)];
    let aim = |friends: &[Cell]| best_ray((10, 10), 0, 6, &cells, friends, |_| true);
    assert_eq!(aim(&[]), Some((16, 10)));
    assert_eq!(aim(&[(13, 10)]), Some((10, 16)));
    assert_eq!(aim(&[(13, 10), (10, 12)]), None);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn rescue_targets_the_grabbed_hull_then_stops() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 96);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    crate::sim::arena_fixture::flood(
        &mut sim,
        r,
        96,
        (32..64).flat_map(|x| (32..64).map(move |y| (x, y))),
    );
    let id = sim.spawn_object("DLPH", "Americans", 38, 40, 0, r).unwrap();
    let carrier = sim
        .spawn_object("CARRIER", "Americans", 41, 40, 0, r)
        .unwrap();
    let mut changed = r.object("DLPH").unwrap().clone();
    changed.id = "Renamed".into();
    assert!(wave(&changed, r, 0).is_some());
    changed.weapon_list.clear();
    assert!(wave(&changed, r, 0).is_none());
    let profiles = Profiles::new(sim.interner(), r);
    let ship = Own {
        type_id: sim.interner().get("DLPH").unwrap(),
        kind: Kind::Naval,
        ..engineer_at(id, (38, 40))
    };
    let hull = Own {
        type_id: sim.interner().get("CARRIER").unwrap(),
        kind: Kind::Naval,
        ..engineer_at(carrier, (41, 40))
    };
    let alongside = engineer_at(992, (41, 41));
    let view = huts_view(1000, vec![ship.clone(), hull, alongside], vec![]);
    let mut state = ArmyState::default();
    for grabbed in [true, false] {
        sim.entities_mut_for_test()
            .get_mut(carrier)
            .unwrap()
            .parasite_mut()
            .set_eater_for_test(grabbed.then_some(500));
        let mut orders = Orders::new(view.owner, 0, view.frame);
        let mut fleet = vec![&ship];
        for rescue in [true, false] {
            direct(&sim, r, &view, &profiles, &mut state, &mut orders, &mut fleet, rescue);
        }
        assert_eq!(orders.held(id), grabbed);
        assert_eq!(
            state.orders.get(&id).map(|o| (o.kind, o.target)),
            grabbed.then_some((WAVE_SHOT, cell_key((41, 40))))
        );
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn wave_counts_oblique_rows_but_not_corner_touches_or_cells_behind_the_target() {
    let a = (10, 10);
    let b = (15, 12);
    for c in [(11,10), (11,11), (12,11), (13,11), (14,11), (14,12)] {
        assert!(crosses(a, b, c) && crosses(b, a, c));
    }
    assert!(!crosses(a, b, (16,12)));
    assert!(!crosses(a, (12,12), (11,10)));
    let aim = |friends: &[Cell]| best_ray(a, 1, 6, &[(11,11), (12,11)], friends, |c| c == b);
    assert_eq!(aim(&[]), Some(b));
    assert_eq!(aim(&[(14,11)]), None);
}
