//! Sniper IFVs shoot from outside visible return fire, then relocate as
//! the enemy closes. Use the passenger weapon, not the empty hull.
use super::*;

pub(super) fn kite(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let Some(sniper) = sim.interner().get("SNIPE") else {
        return;
    };
    let mut targeted = BTreeSet::new();
    for u in view
        .army()
        .filter(|u| u.kind == Kind::Vehicle && u.cargo.first() == Some(&sniper) && !u.docked)
    {
        if orders.held(u.id) || !profiles.get(u.type_id).is_some_and(|p| p.gunner) {
            continue;
        }
        let Some(gun) = profiles.part(Part::Gunner(u.type_id, sniper)) else {
            continue;
        };
        let range = gun.ground_range.clamp(0, 30);
        if range < 8 {
            continue;
        }
        let danger = |cell| {
            view.seen
                .iter()
                .filter_map(|e| {
                    let their = profiles.get(e.type_id)?;
                    if their.ground_range <= 0 || their.rate_vs(gun) <= 0 {
                        return None;
                    }
                    Some((their.ground_range + 3 - isqrt(distance_sq(e.cell, cell))).max(0))
                })
                .sum::<i32>()
        };
        let risk = danger(u.cell);
        let target = view
            .seen
            .iter()
            .filter(|e| {
                e.kind == Kind::Infantry
                    && !e.invulnerable
                    && distance_sq(e.cell, u.cell) <= (range + 5).pow(2)
                    && profiles
                        .get(e.type_id)
                        .is_some_and(|t| !t.flies && gun.rate_vs(t) > 0)
            })
            .min_by_key(|e| {
                (
                    distance_sq(e.cell, u.cell) > range * range,
                    targeted.contains(&e.id),
                    distance_sq(e.cell, u.cell),
                    e.id,
                )
            });
        if risk == 0 {
            let Some(enemy) = target else { continue };
            if distance_sq(enemy.cell, u.cell) <= range * range {
                orders.attack(state, &[u], enemy);
                orders.hold(u.id);
                targeted.insert(enemy.id);
                continue;
            }
        }
        let Some(reach) = reach_of(sim, profiles, u) else {
            continue;
        };
        let score = |cell| {
            (
                danger(cell),
                target.map_or(0, |e| {
                    (isqrt(distance_sq(e.cell, cell)) - (range - 1)).abs()
                }),
                distance_sq(u.cell, cell),
            )
        };
        let best = [
            (-4, 0),
            (-3, -3),
            (0, -4),
            (3, -3),
            (4, 0),
            (3, 3),
            (0, 4),
            (-3, 3),
        ]
        .into_iter()
        .filter_map(|(dx, dy)| {
            reach_cell(
                sim,
                reach,
                (
                    u.cell.0.checked_add_signed(dx)?,
                    u.cell.1.checked_add_signed(dy)?,
                ),
                1,
            )
        })
        .filter(|&cell| !orders.blocks_ground_cell(cell, false))
        .map(|cell| (score(cell), cell))
        .min();
        if let Some((s, cell)) = best
            && (s.0 < risk || (risk == 0 && s < score(u.cell)))
        {
            orders.move_to(state, &[u], cell);
            orders.hold(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn loaded_sniper_backs_off_then_resumes_fire() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::crew_plan::tests::SNIPER_RULES;
    let rules = RuleSet::from_ini(&clear_ground_ini(SNIPER_RULES)).unwrap();
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let id = |name| sim.interner().get(name).unwrap();
    let unit = Own {
        kind: Kind::Vehicle,
        type_id: id("FV"),
        cargo: vec![id("SNIPE")],
        ..engineer_at(1, (25, 25))
    };
    let mut view = huts_view(0, vec![unit], vec![]);
    view.seen.push(Seen {
        id: 2,
        owner: id("Americans"),
        type_id: id("E1"),
        kind: Kind::Infantry,
        cell: (29, 25),
        hp: 125,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 1, 0);
    kite(&sim, &view, &profiles, &mut state, &mut orders);
    assert_eq!(state.orders[&1].kind, MOVE);
    let next = decode_cell_key(state.orders[&1].target);
    assert!(distance_sq(next, (29, 25)) > 36);
    view.own[0].cell = next;
    let mut orders = Orders::new(view.owner, 31, 30);
    kite(&sim, &view, &profiles, &mut state, &mut orders);
    assert_eq!(state.orders[&1].kind, ATTACK);
    assert_eq!(state.orders[&1].target, 2);
}
