//! Opportunistic raids by sustained fliers left free after defense and fleet support.
use super::*;
use crate::sim::combat::{TargetKind, fire_error::FireError};

type Point = (u16, u16);
type Arc = (Point, i32);
const RAID_LEG: u8 = 64;

fn raider(p: &Profile, unlimited: bool) -> bool {
    unlimited
        && p.flies
        && p.speed > 0
        && !p.airport_bound
        && p.passengers == 0
        && p.hits_land
        && p.hits_ground()
        && p.rate_vs_buildings() > 0
        && (p.hits_air() || p.mobile_gunship() || p.drains_buildings)
        && !barrage::bomb_drop(p)
}

fn guns(view: &View, profiles: &Profiles, p: &Profile) -> Vec<Arc> {
    let mut covered = vec![];
    for e in view.contacts().filter(|e| e.hp > 0) {
        let Some(q) = profiles.get(e.type_id) else {
            continue;
        };
        let mut push = |gun: &Profile| {
            if gun.hits_air() && gun.air_range > 0 && gun.rate_vs(p) > 0 {
                covered.push((e.cell, gun.air_range.min(64) + 2));
            }
        };
        push(q);
        for &r in &e.cargo {
            let seat = if q.open_topped {
                Part::Rider(e.type_id, r)
            } else {
                Part::Gunner(e.type_id, r)
            };
            if let Some(passenger) = profiles.part(seat) {
                push(passenger);
            }
        }
    }
    covered
}

fn clear(from: Point, to: Point, guns: &[Arc]) -> bool {
    guns.iter()
        .all(|&(p, r)| distance_to_way_sq(p, from, to) > r * r)
}

// A safe destination is not enough. Test the whole bend, including the
// last leg. Retain a valid intermediate waypoint as the formation moves.
fn course(
    from: Point,
    goal: Point,
    guns: &[Arc],
    prior: Option<Point>,
    valid: impl Fn(Point) -> bool,
) -> Option<(i32, Point)> {
    let length = isqrt(distance_sq(from, goal));
    if !valid(goal) || !clear(goal, goal, guns) {
        return None;
    }
    if clear(from, goal, guns) {
        return Some((length, goal));
    }
    let detour = |at: Point| {
        if distance_sq(from, at) <= 1
            || !valid(at)
            || !clear(from, at, guns)
            || !clear(at, goal, guns)
        {
            return None;
        }
        let steps = isqrt(distance_sq(from, at)) + isqrt(distance_sq(at, goal));
        (steps <= length + length / 2 + 14).then_some((steps, at))
    };
    if let Some(old) = prior.and_then(detour) {
        return Some(old);
    }
    let mut best = None;
    for along in [length / 2, length * 3 / 4, length] {
        let mid = toward(from, goal, along);
        for offset in [8, -8, 16, -16, 24, -24, 32, -32] {
            if let Some(route) = detour(sideways(mid, from, goal, offset))
                && best.is_none_or(|b| route < b)
            {
                best = Some(route);
            }
        }
    }
    best
}

fn payoff(p: &Profile, hp: i32) -> i64 {
    let value = if p.construction_yard {
        5
    } else if p.refinery || p.factory.is_some() || p.is_power_plant {
        4
    } else if p.power > 0 || p.cost >= 1000 {
        3
    } else {
        1
    };
    i64::from(p.cost.clamp(100, 20000)) * value * i64::from(p.hp.max(1))
        / i64::from(hp.max(1).max(p.hp / 3))
}

pub(super) fn raid(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &mut Vec<&Own>,
) {
    let mut wing = vec![];
    for &u in main.iter() {
        if !u.airborne
            || u.docked
            || u.in_team
            || u.passengers != 0
            || u.deploy_transitioning
            || orders.held(u.id)
            || state.guard.contains(&u.id)
            || state.wave.contains(&u.id)
            || state.relief.contains(&u.id)
            || on_flank(state, u.id)
        {
            continue;
        }
        let Some(p) = profiles.get(u.type_id) else {
            continue;
        };
        if u.hp <= p.hp / 2
            || !sim
                .interner()
                .object_type(u.type_id, rules)
                .is_some_and(|ty| raider(p, ty.ammo <= 0 && !ty.spawned && !ty.missile_spawn))
        {
            continue;
        }
        wing.push((u, p));
    }
    if wing.is_empty() {
        return;
    }
    // Use a common route for a small local flight. Do not collect units
    // from distant fronts or send the rest through a blocked corridor.
    wing.sort_by_key(|(u, _)| {
        (
            !state.orders.get(&u.id).is_some_and(|o| o.kind == RAID_LEG),
            u.id,
        )
    });
    let lead = wing[0].0;
    wing.retain(|(u, _)| u.type_id == lead.type_id && distance_sq(lead.cell, u.cell) <= 12 * 12);
    wing.truncate(6);
    let p = wing[0].1;
    let guns = guns(view, profiles, p);
    if !clear(lead.cell, lead.cell, &guns) {
        return;
    }
    let old = state.orders.get(&lead.id);
    let prev = old
        .filter(|o| o.kind == RAID_LEG)
        .map(|o| decode_cell_key(o.target));
    let mut choices = vec![];
    for e in view
        .contacts()
        .filter(|e| e.kind.building() && !e.invulnerable && e.hp > 0)
    {
        let Some(q) = profiles.get(e.type_id) else {
            continue;
        };
        if q.is_wall
            || q.is_insignificant
            || q.capturable_tech
            || q.hits_air()
            || p.rate_vs(q) <= 0
            || state.avoid.iter().any(|&(id, _)| id == e.id)
            || !orders.needs_fire(e)
            || !matches!(
                sim.selected_weapon_fire_error(rules, lead.id, TargetKind::Entity(e.id), true),
                FireError::Ok
                    | FireError::Range
                    | FireError::Moving
                    | FireError::Rearm
                    | FireError::Facing
                    | FireError::Rotating
            )
        {
            continue;
        }
        let d = isqrt(distance_sq(lead.cell, e.cell));
        if !clear(e.cell, e.cell, &guns) {
            continue;
        }
        let score = payoff(q, e.hp) / (20 + i64::from(d));
        let current = old.is_some_and(|o| o.kind == ATTACK && o.target == e.id);
        choices.push((!current, std::cmp::Reverse(score), e.id, e));
    }
    choices.sort_by_key(|v| (v.0, v.1, v.2));
    let mut best = None;
    for (new, _, _, e) in choices.into_iter().take(12) {
        let Some((steps, at)) = course(lead.cell, e.cell, &guns, prev, |c| {
            staging::air_slot_in_play(sim, view, c)
        }) else {
            continue;
        };
        let value = payoff(profiles.get(e.type_id).unwrap(), e.hp);
        let score = value * 100 / (20 + i64::from(steps));
        let rank = (
            new,
            std::cmp::Reverse(if prev == Some(at) {
                score * 5 / 4
            } else {
                score
            }),
            e.id,
        );
        if best.is_none_or(|(key, _, _)| rank < key) {
            best = Some((rank, e, at));
        }
    }
    // If mobile AA closes the last unguarded path, cancel only our own
    // unsafe approach. Never cancel an unrelated flight or a safe shot.
    let Some((_, target, via)) = best else {
        for (u, _) in wing {
            if state.orders.get(&u.id).is_some_and(|o| {
                o.kind == RAID_LEG && !clear(u.cell, decode_cell_key(o.target), &guns)
            }) {
                let back = toward(u.cell, view.base_center, 6);
                if clear(u.cell, back, &guns) {
                    orders.move_to_exact(state, u, back);
                    orders.hold(u.id);
                }
            }
        }
        return;
    };
    let mut taken = BTreeSet::new();
    for (u, _) in wing {
        if !clear(u.cell, via, &guns) {
            continue;
        }
        let live = sim
            .entities()
            .attack_target_of(u.id)
            .and_then(|t| t.object_id());
        if live.is_some_and(|id| id != target.id && tactics::can_fire_now(sim, rules, u.id, id)) {
            continue;
        }
        if via == target.cell && tactics::can_fire_now(sim, rules, u.id, target.id) {
            orders.attack(state, &[u], target);
        } else if via != u.cell {
            orders.issue(
                state,
                &[u],
                RAID_LEG,
                cell_key(via),
                Some(via),
                |entity_id| Command::Move {
                    entity_id,
                    target_rx: via.0,
                    target_ry: via.1,
                },
            );
        } else {
            continue;
        }
        orders.hold(u.id);
        taken.insert(u.id);
    }
    main.retain(|u| !taken.contains(&u.id));
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;

    #[test]
    fn reach_the_back_only_with_two_clear_legs() {
        let home = (20, 50);
        let rear = (68, 50);
        let guns = [((44, 50), 12)];
        let (_, via) = course(home, rear, &guns, None, |_| true).unwrap();
        assert_ne!(via, rear);
        assert!(clear(home, via, &guns) && clear(via, rear, &guns));
        let next = toward(home, via, 3);
        assert_eq!(
            course(next, rear, &guns, Some(via), |_| true).unwrap().1,
            via
        );
        assert!(course(home, rear, &[guns[0], (rear, 4)], Some(via), |_| true).is_none());
        assert!(course(home, rear, &guns, None, |c| c.1.abs_diff(50) < 8).is_none());
        assert_eq!(
            course(home, rear, &[], Some(via), |_| true).unwrap().1,
            rear
        );
    }
    #[test]
    fn raiders_must_have_a_sustained_mobile_weapon() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let profiles = Profiles::new(sim.interner(), rules);
        for name in ["DISK", "JUMPJET", "SCHP", "BEAG", "ZEP", "SHAD"] {
            let id = sim.interner().get(name).unwrap();
            let mut p = profiles.get(id).unwrap().clone();
            let ty = sim.interner().object_type(id, rules).unwrap();
            assert_eq!(
                raider(&p, ty.ammo <= 0),
                matches!(name, "DISK" | "JUMPJET" | "SCHP"),
                "{name}"
            );
            p.hits_land = false;
            assert!(!raider(&p, true));
        }
    }

    #[test]
    fn a_single_idle_flier_can_turn_behind_a_guard_and_drops_a_blocked_route() {
        use super::super::tests::{engineer_at, huts_view};
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let id = sim
            .spawn_object("JUMPJET", "Americans", 32, 50, 0, rules)
            .unwrap();
        let power = sim
            .spawn_object("NAPOWR", "Russians", 70, 50, 0, rules)
            .unwrap();
        let key = |name: &str| sim.interner().get(name).unwrap();
        let profiles = Profiles::new(sim.interner(), rules);
        let flier = Own {
            type_id: key("JUMPJET"),
            airborne: true,
            hp: 125,
            kind: Kind::Air,
            ..engineer_at(id, (32, 50))
        };
        let mut view = huts_view(600, vec![flier.clone()], vec![]);
        view.owner = key("Americans");
        view.base_center = (24, 50);
        let site = |id, name, cell| Seen {
            id,
            owner: key("Russians"),
            type_id: key(name),
            kind: Kind::Building,
            cell,
            hp: 500,
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        };
        view.seen.push(site(power, "NAPOWR", (70, 50)));
        view.seen.push(site(602, "NAFLAK", (51, 50)));
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 0, view.frame);
        let mut free = vec![&flier];
        raid(
            &sim,
            rules,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut free,
        );
        assert!(free.is_empty());
        let via = decode_cell_key(state.orders[&id].target);
        assert_ne!(via, (70, 50));
        assert_eq!(state.orders[&id].kind, RAID_LEG);
        view.seen.push(site(603, "NAFLAK", via));
        view.seen.push(site(604, "NAFLAK", (70, 50)));
        let mut orders = Orders::new(view.owner, 0, 700);
        raid(
            &sim,
            rules,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut vec![&flier],
        );
        assert_eq!(state.orders[&id].kind, MOVE);
        assert_eq!(decode_cell_key(state.orders[&id].target), (26, 50));
        state.guard.push(id);
        view.seen.truncate(1);
        let mut orders = Orders::new(view.owner, 0, 800);
        raid(
            &sim,
            rules,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut vec![&flier],
        );
        assert!(!orders.held(id));
    }
}
