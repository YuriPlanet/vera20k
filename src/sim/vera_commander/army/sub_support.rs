//! Keep a surface-strike wing within supporting distance of the submarine line.
use super::*;

type Point = (u16, u16);

pub(crate) fn line(p: &Profile) -> bool {
    p.naval && p.underwater && !p.organic && p.hits_ships && !p.only_submerged
}

pub(crate) fn escort(sim: &Simulation, rules: &RuleSet, p: &Profile, id: InternedId) -> bool {
    p.hits_ships
        && p.passengers == 0
        && !p.only_submerged
        && sim.interner().object_type(id, rules).is_some_and(|ty| {
            air_screen::sustained(p, ty.ammo <= 0 && !ty.spawned && !ty.missile_spawn)
        })
}

fn boats<'a>(view: &'a View, profiles: &'a Profiles) -> impl Iterator<Item = &'a Own> {
    view.army().filter(|s| {
        s.kind == Kind::Naval && !s.docked && s.hp > 0 && profiles.get(s.type_id).is_some_and(line)
    })
}

// Do not replace the front line with its escorts. A route to the opponent
// over land says nothing about whether ships are fighting off the coast.
fn complement(hulls: usize, hostiles: usize) -> usize {
    if hulls < 2 || hostiles == 0 {
        return 0;
    }
    (hulls.div_ceil(2) + hostiles.min(hulls).div_ceil(3))
        .min(hulls)
        .min(12)
}

pub(crate) fn needs_wing(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
) -> bool {
    let subs: Vec<_> = boats(view, profiles).collect();
    if subs.len() < 2 {
        return false;
    }
    let hostiles = view
        .contacts()
        .filter(|e| {
            e.kind == Kind::Naval
                && e.hp > 0
                && profiles.get(e.type_id).is_some_and(|p| {
                    !p.underwater && (p.hits_air() || p.hits_ships || p.hits_submerged)
                })
                && subs.iter().any(|s| distance_sq(s.cell, e.cell) <= 40 * 40)
        })
        .count();
    let want = complement(subs.len(), hostiles);
    if want == 0 {
        return false;
    }
    let serves = |id| profiles.get(id).is_some_and(|p| escort(sim, rules, p, id));
    let ready = view
        .army()
        .filter(|u| u.hp > 0 && serves(u.type_id))
        .count();
    ready
        + super::super::supply::pending(sim, view)
            .filter(|&id| serves(id))
            .count()
        < want
}

pub(super) fn available(sim: &Simulation, rules: &RuleSet, profiles: &Profiles, u: &Own) -> bool {
    u.airborne
        && !u.docked
        && !u.in_team
        && !u.deploy_transitioning
        && u.passengers == 0
        && profiles
            .get(u.type_id)
            .is_some_and(|p| u.hp > p.hp * 2 / 5 && escort(sim, rules, p, u.type_id))
}

fn open(sim: &Simulation, from: Point, to: Point, guns: &[(Point, i32)]) -> bool {
    sim.playfield_bounds()
        .is_none_or(|b| b.contains_geometry_packed(i32::from(to.0), i32::from(to.1)))
        && !guns
            .iter()
            .any(|&(at, r)| distance_to_way_sq(at, from, to) <= r * r)
}

// Check both shoulders of the approach. A retreating AA ship may still
// cover the straight line but have left the near side of a pursuer open.
pub(super) fn angle(
    sim: &Simulation,
    from: Point,
    target: Point,
    r: i32,
    guns: &[(Point, i32)],
) -> Option<Point> {
    let near = strikes::approach_cell(from, target, r);
    if open(sim, from, near, guns) {
        return Some(near);
    }
    let k = r * 7 / 10;
    [
        (r, 0),
        (k, k),
        (0, r),
        (-k, k),
        (-r, 0),
        (-k, -k),
        (0, -r),
        (k, -k),
    ]
    .into_iter()
    .map(|(x, y)| {
        (
            target.0.saturating_add_signed(x as i16),
            target.1.saturating_add_signed(y as i16),
        )
    })
    .filter(|&at| at != from && distance_sq(target, at) <= r * r && open(sim, from, at, guns))
    .min_by_key(|&at| distance_sq(from, at))
}

// Prior to ordinary AA avoidance, only release a wing for an actual
// attacker. Compare a short exchange with the protected hull's remaining
// life. A second overlapping gun is charged even if it isn't the target.
fn affordable(
    health: i64,
    incoming: i64,
    travel: i64,
    enemy_hp: i32,
    fire: i64,
    hull_hp: i32,
    pressure: i64,
) -> bool {
    if fire <= 0 || health <= 0 || pressure <= 0 {
        return false;
    }
    let fight = (i64::from(enemy_hp.max(1)) * 1000 + fire - 1) / fire;
    let exposure = incoming.saturating_mul(travel + fight + 30);
    travel.saturating_mul(pressure) < i64::from(hull_hp) * 1000
        && exposure < health * 250
        && exposure < i64::from(hull_hp) * 500
}

pub(super) fn rescue(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let subs: BTreeMap<_, _> = boats(view, profiles).map(|s| (s.id, s)).collect();
    if subs.is_empty() {
        return;
    }
    let wing: Vec<_> = view
        .army()
        .filter(|u| !orders.held(u.id) && available(sim, rules, profiles, u))
        .collect();
    if wing.is_empty() {
        return;
    }
    let mut threats = vec![];
    let mut guns = vec![];
    for e in view.contacts().filter(|e| e.hp > 0) {
        let Some(gun) = profiles.get(e.type_id) else {
            continue;
        };
        if gun.hits_air() && gun.air_range > 0 {
            guns.push((e.cell, gun));
        }
        if e.invulnerable || !(e.kind == Kind::Naval || gun.flies) || !orders.needs_fire(e) {
            continue;
        }
        let Some(victim) = sim
            .entities()
            .attack_target_of(e.id)
            .and_then(|t| t.object_id())
            .and_then(|id| subs.get(&id))
        else {
            continue;
        };
        if distance_sq(victim.cell, e.cell) > 22 * 22
            || sim.entities().cloak(e.id).is_some_and(|c| c.state() != 0)
            || crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
        {
            continue;
        }
        let Some(hull) = profiles.get(victim.type_id) else {
            continue;
        };
        let pressure = gun.rate_vs(hull);
        if pressure <= 0 {
            continue;
        }
        threats.push((
            (
                i64::from(victim.hp) * 1000 / pressure,
                !gun.flies,
                e.hp,
                e.id,
            ),
            e,
            gun,
            victim.hp,
            pressure,
        ));
    }
    threats.sort_by_key(|q| q.0);
    for (_, target, gun, hp, pressure) in threats {
        let mut team = vec![];
        let (mut health, mut fire, mut travel) = (0i64, 0i64, 0i64);
        for &u in &wing {
            if orders.held(u.id) || distance_sq(u.cell, target.cell) > 18 * 18 {
                continue;
            }
            let Some(p) = profiles.get(u.type_id) else {
                continue;
            };
            let Some(w) = strikes::selected_weapon(sim, rules, u, target) else {
                continue;
            };
            let range = (w.range_leptons / 256).clamp(1, 64);
            let d = distance_sq(u.cell, target.cell);
            if w.never_use
                || w.drain_weapon
                || w.damage <= 0
                || w.range_leptons <= 0
                || p.rate_vs(gun) <= 0
                || rules
                    .weapon_projectile(w)
                    .is_none_or(|shot| if gun.flies { !shot.aa } else { !shot.ag })
                || i64::from(d) * 65536 < i64::from(w.minimum_range_leptons.max(0)).pow(2)
            {
                continue;
            }
            let ready = tactics::can_fire_now(sim, rules, u.id, target.id);
            if !ready && d <= range * range {
                continue;
            }
            let at = if ready {
                u.cell
            } else {
                strikes::approach_cell(u.cell, target.cell, range)
            };
            let time = i64::from(isqrt(distance_sq(u.cell, at))) * 128 / i64::from(p.speed.max(1));
            if time > 100 {
                continue;
            }
            team.push((u, p, at));
            travel = travel.max(time);
            health += i64::from(u.hp);
            fire += p.rate_vs(gun);
        }
        let incoming: i64 = guns
            .iter()
            .map(|&(at, aa)| {
                team.iter()
                    .filter(|(u, _, to)| {
                        distance_to_way_sq(at, u.cell, *to) <= (aa.air_range.min(64) + 1).pow(2)
                    })
                    .map(|(_, p, _)| aa.rate_vs(p))
                    .max()
                    .unwrap_or(0)
            })
            .sum();
        // A whole wing's hit points cannot save a single exposed leader.
        // Prefer a free shot if only one approach is covered.
        if incoming > 0
            && team
                .iter()
                .any(|(u, _, _)| incoming.saturating_mul(travel + 30) >= i64::from(u.hp) * 450)
        {
            continue;
        }
        if !affordable(health, incoming, travel, target.hp, fire, hp, pressure) {
            continue;
        }
        for (u, _, at) in team {
            if at == u.cell {
                orders.attack(state, &[u], target);
            } else {
                orders.move_to_exact(state, u, at);
            }
            orders.hold(u.id);
        }
    }
}

// Gather behind the leading boat while it closes. Use the previous
// destination while it is still safe and near the same meeting point.
pub(super) fn stage(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fliers: &[&Own],
) {
    let subs: Vec<_> = boats(view, profiles)
        .filter(|s| {
            !matches!(s.mission, Some(MissionType::Enter | MissionType::Unload))
                && !strikes::evading(state, s, view.frame)
                && profiles.get(s.type_id).is_some_and(|p| s.hp > p.hp / 2)
        })
        .collect();
    if subs.len() < 2 {
        return;
    }
    let mut fronts = vec![];
    for e in view
        .contacts()
        .filter(|e| e.kind == Kind::Naval && e.hp > 0 && !e.invulnerable)
    {
        let Some(hull) = profiles.get(e.type_id) else {
            continue;
        };
        if hull.underwater || !(hull.hits_air() || hull.hits_ships || hull.hits_submerged) {
            continue;
        }
        if let Some((d, lead)) = subs
            .iter()
            .map(|s| (distance_sq(e.cell, s.cell), *s))
            .filter(|&(d, _)| d <= 30 * 30)
            .min_by_key(|(d, s)| (*d, s.id))
        {
            fronts.push((d, lead, e));
        }
    }
    if fronts.is_empty() {
        return;
    }
    let quota = complement(subs.len(), fronts.len());
    let mut wing: Vec<_> = fliers
        .iter()
        .copied()
        .filter(|u| available(sim, rules, profiles, u))
        .collect();
    wing.sort_by_key(|u| {
        (
            fronts
                .iter()
                .map(|(_, s, _)| distance_sq(s.cell, u.cell))
                .min(),
            u.id,
        )
    });
    for (slot, u) in wing.into_iter().take(quota).enumerate() {
        if orders.held(u.id)
            || sim
                .entities()
                .attack_target_of(u.id)
                .and_then(|t| t.object_id())
                .is_some_and(|id| tactics::can_fire_now(sim, rules, u.id, id))
        {
            continue;
        }
        let Some(p) = profiles.get(u.type_id) else {
            continue;
        };
        let Some(&(_, lead, e)) = fronts
            .iter()
            .filter(|(_, s, _)| distance_sq(u.cell, s.cell) <= 48 * 48)
            .min_by_key(|(d, s, e)| (*d / 64 + distance_sq(u.cell, s.cell) / 100, s.id, e.id))
        else {
            continue;
        };
        let guns = air_screen::arcs(view, profiles, p);
        let behind = toward(lead.cell, view.base_center, 4);
        let side = if slot % 2 == 1 { 1 } else { -1 };
        let mut at = sideways(
            behind,
            lead.cell,
            e.cell,
            side * (slot.div_ceil(2) as i32) * 2,
        );
        if !open(sim, u.cell, at, &guns) {
            let Some(safe) = (6..=18)
                .step_by(2)
                .map(|k| toward(lead.cell, u.cell, k))
                .find(|&a| a != u.cell && open(sim, u.cell, a, &guns))
            else {
                continue;
            };
            at = safe;
        }
        if distance_sq(at, e.cell) > 38 * 38 {
            continue;
        }
        if let Some(last) = state.orders.get(&u.id).filter(|o| o.kind == MOVE) {
            let previous = decode_cell_key(last.target);
            if distance_sq(previous, at) <= 4 * 4 && open(sim, u.cell, previous, &guns) {
                at = previous;
            }
        }
        orders.move_to_exact(state, u, at);
        orders.hold(u.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::tests::{engineer_at, huts_view};
    use super::*;

    #[test]
    fn replacement_pressure_requires_a_front_and_preserves_hulls() {
        assert_eq!(complement(1, 9), 0);
        assert_eq!(complement(8, 0), 0);
        assert!(complement(6, 5) > complement(3, 1));
        assert!(complement(10, 15) < 10);
    }

    #[test]
    fn relief_must_arrive_alive_and_in_time() {
        assert!(affordable(1800, 1000, 50, 400, 4000, 900, 2000));
        assert!(!affordable(1800, 4000, 50, 400, 4000, 900, 2000));
        assert!(!affordable(1800, 0, 100, 400, 4000, 180, 2000));
    }

    #[test]
    fn a_submarine_wing_stages_outside_coverage_and_helps_a_retreating_boat() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_water_arena(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let a = sim
            .spawn_object("BSUB", "Russians", 48, 50, 0, rules)
            .unwrap();
        let b = sim
            .spawn_object("BSUB", "Russians", 46, 50, 0, rules)
            .unwrap();
        let i = sim
            .spawn_object("DISK", "Russians", 39, 50, 0, rules)
            .unwrap();
        let threat = sim
            .spawn_object("DEST", "Americans", 50, 50, 0, rules)
            .unwrap();
        let key = |name: &str| sim.interner().get(name).unwrap();
        let profiles = Profiles::new(sim.interner(), rules);
        let boat = |id, cell| Own {
            type_id: key("BSUB"),
            kind: Kind::Naval,
            hp: 1200,
            ..engineer_at(id, cell)
        };
        let wing = Own {
            type_id: key("DISK"),
            kind: Kind::Air,
            hp: 600,
            airborne: true,
            ..engineer_at(i, (39, 50))
        };
        let mut view = huts_view(
            500,
            vec![boat(a, (48, 50)), boat(b, (46, 50)), wing.clone()],
            vec![],
        );
        view.owner = key("Russians");
        view.base_center = (30, 50);
        view.seen.push(Seen {
            id: threat,
            type_id: key("DEST"),
            kind: Kind::Naval,
            owner: key("Americans"),
            hp: 500,
            cell: (68, 50),
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        });
        assert!(needs_wing(&sim, rules, &view, &profiles));
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 0, view.frame);
        stage(
            &sim,
            rules,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &[&wing],
        );
        assert_eq!(state.orders[&i].kind, MOVE);
        let at = decode_cell_key(state.orders[&i].target);
        assert!(at.0 > 39 && at.0 < 48);
        let mut more = wing.clone();
        more.id = 900;
        view.own.push(more);
        assert!(!needs_wing(&sim, rules, &view, &profiles));
        view.own.pop();
        view.seen[0].cell = (50, 50);
        view.own[0].mission = Some(MissionType::Enter);
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(threat)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(a)));
        let mut aid = Orders::new(view.owner, 0, 700);
        rescue(&sim, rules, &view, &profiles, &mut state, &mut aid);
        assert!(aid.held(i));
        assert!(!aid.held(a));
        let mut protected = Orders::new(view.owner, 0, 800);
        protected.hold(i);
        let mut other = ArmyState::default();
        rescue(&sim, rules, &view, &profiles, &mut other, &mut protected);
        assert!(other.orders.is_empty());
    }

    #[test]
    fn surface_roles_follow_weapon_capabilities() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_water_arena(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let profiles = Profiles::new(sim.interner(), rules);
        let id = |name: &str| sim.interner().get(name).unwrap();
        let mut hull = profiles.get(id("BSUB")).unwrap().clone();
        assert!(line(&hull));
        hull.hits_ships = false;
        assert!(!line(&hull));
        let mut flier = profiles.get(id("DISK")).unwrap().clone();
        assert!(escort(&sim, rules, &flier, id("DISK")));
        assert!(!escort(
            &sim,
            rules,
            profiles.get(id("SHAD")).unwrap(),
            id("SHAD")
        ));
        assert!(escort(&sim, rules, &flier, id("JUMPJET")));
        flier.hits_ships = false;
        assert!(!escort(&sim, rules, &flier, id("DISK")));
        assert!(angle(&sim, (40, 50), (55, 50), 6, &[((47, 50), 2)]).is_some());
        assert!(angle(&sim, (40, 50), (55, 50), 6, &[((55, 50), 12)]).is_none());
    }
}
