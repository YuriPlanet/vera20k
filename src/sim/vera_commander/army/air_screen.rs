//! Local air cover against ships bombarding the base.
use super::*;

pub(crate) fn patrol(p: &Profile, ship: &Profile) -> bool {
    // A submarine's profile is permanent. Its immunity to a surface
    // weapon lasts only while submerged. Check exposure before firing.
    p.flies
        && p.speed > 0
        && !p.airport_bound
        && p.air_range > 0
        && p.hits_air()
        && p.hits_ships
        && !p.only_submerged
        && p.ground_range > 0
        && p.vs_ground[ship.armor] > 0
}

pub(crate) fn raiders<'a>(
    view: &'a View,
    profiles: &'a Profiles,
) -> impl Iterator<Item = (&'a Seen, &'a Profile)> {
    view.contacts().filter_map(|e| {
        if e.kind != Kind::Naval || counterbattery::urgency(e, view, profiles) < 2 {
            return None;
        }
        Some((e, profiles.get(e.type_id)?))
    })
}

pub(super) fn air_defenses<'a>(
    view: &'a View, profiles: &'a Profiles,
) -> impl Iterator<Item = (&'a Seen, &'a Profile, &'a Profile, i32)> {
    view.contacts().filter(|e| e.hp > 0)
        .filter_map(|e| Some((e, profiles.get(e.type_id)?)))
        .flat_map(|(e, hull)| {
            profiles.mounted_weapons(e.type_id, hull, &e.cargo)
                .filter(|(gun, range)| *range > 0 && gun.hits_air())
                .map(move |(gun, range)| (e, hull, gun, range))
        })
}

/// Include ships and vehicles even on the last leg of an air mission.
pub(super) fn arcs(view: &View, profiles: &Profiles, flier: &Profile) -> Vec<((u16, u16), i32)> {
    air_defenses(view, profiles)
        .filter(|(_, _, gun, _)| gun.rate_vs(flier) > 0)
        .map(|(e, _, _, range)| (e.cell, range + 3))
        .collect()
}

// A wing can replace a wounded front rank before it has to break contact.
// Only direct, sustained fire counts. A returning bomber, an aircraft
// spawned by a ship and a deployed artillery weapon cannot cover the gap.
pub(super) fn sustained(p: &Profile, unlimited: bool) -> bool {
    unlimited
        && p.flies
        && !p.airport_bound
        && p.speed > 0
        && p.hits_ground()
        && (p.hits_air() || p.mobile_gunship() || p.drains_buildings)
}

fn can_press(count: usize, rate: i64, hp: i64, approach: i64, incoming: i64, enemy_hp: i32) -> bool {
    if count < 3 || rate <= 0 || incoming <= 0 {
        return false;
    }
    let fight = (i64::from(enemy_hp.max(1)) * 1000 + rate - 1) / rate;
    // Keep enough strength to disengage even under overlapping fire.
    incoming.saturating_mul(approach + fight + 30) < hp.saturating_mul(350)
}

pub(super) fn relieve(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let wing: Vec<_> = view
        .army()
        .filter_map(|u| {
            if !u.airborne
                || u.in_team
                || u.docked
                || u.deploy_transitioning
                || orders.held(u.id)
                || u.passengers != 0
                || u.hp <= 0
            {
                return None;
            }
            let p = profiles.get(u.type_id)?;
            let ty = sim.interner().object_type(u.type_id, rules)?;
            sustained(p, ty.ammo <= 0 && !ty.spawned && !ty.missile_spawn).then_some((u, p))
        })
        .collect();
    if wing.len() < 3 {
        return;
    }
    let mut guns: Vec<_> = air_defenses(view, profiles)
        .filter_map(|(e, hull, p, reach)| {
            let distance = wing
                .iter()
                .filter(|(_, f)| p.rate_vs(f) > 0)
                .map(|(u, _)| distance_sq(e.cell, u.cell))
                .min()?;
            (distance <= (reach + 10).pow(2)).then_some((distance, e, hull, p, reach))
        })
        .collect();
    // Favor an ongoing suppression run over a marginally nearer gun.
    // Spawned aircraft still contribute incoming fire, but pursuing them
    // with the whole wing would leave the original defense untouched.
    let mut focused = BTreeSet::new();
    for (u, _) in &wing {
        if let Some(id) = sim.entities().attack_target_of(u.id).and_then(|t| t.object_id()) {
            focused.insert(id);
        }
    }
    guns.sort_by_key(|&(d, e, _, _, reach)| {
        (d > reach.pow(2), !focused.contains(&e.id), d, e.hp, e.id)
    });
    for &(d, e, gun, _, reach) in &guns {
        if e.invulnerable
            || sim.interner().object_type(e.type_id, rules)
                .is_none_or(|ty| ty.spawned || ty.missile_spawn)
            || d > (reach + 3).pow(2)
            || crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
        {
            continue;
        }
        let mut wave = vec![];
        let (mut hp, mut rate, mut delay) = (0i64, 0i64, 0i64);
        for &(u, p) in &wing {
            if orders.held(u.id) || u.hp <= p.hp * 2 / 5 || p.rate_vs(gun) <= 0 {
                continue;
            }
            let Some(w) = strikes::selected_weapon(sim, rules, u, e) else {
                continue;
            };
            if w.never_use || w.damage <= 0 || w.range_leptons <= 0 || w.drain_weapon
                || rules.weapon_projectile(w).is_some_and(|round| if gun.flies { !round.aa } else { !round.ag })
            {
                continue;
            }
            let range = (w.range_leptons / 256).clamp(1, 64);
            let distance = distance_sq(u.cell, e.cell);
            if distance > (range + 6).pow(2)
                || i64::from(distance) * 65536 < i64::from(w.minimum_range_leptons.max(0)).pow(2)
            {
                continue;
            }
            let travel = i64::from((isqrt(distance) + 1 - range).max(0) * 128 / p.speed.max(1));
            if travel > 120 {
                continue;
            }
            let fire = if p.mobile_gunship() {
                i64::from(if gun.flies {p.walking_vs_air[gun.armor]} else {p.walking_vs[gun.armor]})
            } else {
                p.rate_vs(gun)
            };
            if fire <= 0 {
                continue;
            }
            let at = if distance <= range * range {
                u.cell
            } else {
                strikes::approach_cell(u.cell, e.cell, range)
            };
            wave.push((u, p, at));
            rate += fire;
            hp += i64::from(u.hp);
            delay = delay.max(travel);
        }
        if wave.len() < 3 {
            continue;
        }
        let incoming = guns
            .iter()
            .map(|&(_, other, _, aa, range)| {
                wave.iter()
                    .filter(|(u, _, at)| {
                        distance_to_way_sq(other.cell, u.cell, *at) <= (range + 1).pow(2)
                    })
                    .map(|(_, f, _)| aa.rate_vs(f))
                    .max()
                    .unwrap_or(0)
            })
            .sum();
        if !can_press(wave.len(), rate, hp, delay, incoming, e.hp) {
            continue;
        }
        for (u, _, _) in wave {
            orders.attack(state, &[u], e);
            orders.hold(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn reserve_fire_must_arrive_and_outweigh_overlapping_guns() {
    assert!(can_press(8, 8000, 1600, 45, 1600, 400));
    assert!(!can_press(2, 2000, 400, 45, 1600, 400));
    assert!(!can_press(8, 8000, 1600, 45, 6400, 400));
    assert!(!can_press(8, 8000, 1600, 100, 3200, 400));
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let profiles = Profiles::new(sim.interner(), rules);
    let disarmer = profiles.get(sim.interner().get("ENGINEER").unwrap()).unwrap();
    assert!(!disarmer.hits_air());
    for name in ["DISK", "JUMPJET", "SCHP", "ORCA", "BEAG", "ZEP"] {
        let id = sim.interner().get(name).unwrap();
        let p = profiles.get(id).unwrap();
        let ty = sim.interner().object_type(id, rules).unwrap();
        assert_eq!(
            sustained(p, ty.ammo <= 0),
            matches!(name, "DISK" | "JUMPJET" | "SCHP"),
            "{name}"
        );
        assert!(!sustained(p, false));
    }
}

/// A small airborne interception should not drag an entire wing away
/// from a production site. Keep a firing group on the site while the
/// nearest wingmates intercept locally, without pursuing a retreating decoy.
pub(super) fn finish_raid(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    assigned: &mut BTreeSet<u64>,
) {
    let wing: Vec<_> = view
        .army()
        .filter_map(|u| {
            if !u.airborne
                || u.docked
                || u.in_team
                || orders.held(u.id)
                || assigned.contains(&u.id)
                || u.passengers > 0
                || u.invulnerable
            {
                return None;
            }
            let p = profiles.get(u.type_id)?;
            if !p.hits_air()
                || u.hp <= p.hp * 2 / 5
                || !p.hits_land
                || p.rate_vs_buildings() <= 0
                || !sustained(
                    p,
                    sim.interner()
                        .object_type(u.type_id, rules)
                        .is_some_and(|ty| ty.ammo <= 0 && !ty.spawned && !ty.missile_spawn),
                )
            {
                return None;
            }
            Some((
                u,
                p,
                sim.entities()
                    .attack_target_of(u.id)
                    .and_then(|t| t.object_id()),
            ))
        })
        .collect();
    if wing.len() < 3 {
        return;
    }
    for goal in view
        .contacts()
        .filter(|e| e.kind.building() && !e.invulnerable && e.hp > 0)
    {
        let Some(asset) = profiles.get(goal.type_id) else {
            continue;
        };
        if !(asset.construction_yard
            || asset.refinery
            || asset.factory.is_some()
            || asset.naval_factory)
        {
            continue;
        }
        let mut local: Vec<_> = wing
            .iter()
            .copied()
            .filter(|(u, p, _)| {
                !orders.held(u.id)
                    && p.rate_vs(asset) > 0
                    && distance_sq(u.cell, goal.cell) <= (p.ground_range.clamp(1, 64) + 5).pow(2)
            })
            .collect();
        let engaged = local.iter().filter(|(u, _, lock)| {
            *lock == Some(goal.id)
                || state.orders.get(&u.id).is_some_and(|o| {
                    o.kind == ATTACK && o.target == goal.id
                        && view.frame.saturating_sub(o.frame) <= 120
                })
        }).count();
        if local.len() < 3 || engaged < 2 {
            continue;
        }
        let mut defenders = BTreeMap::new();
        let mut surface = 0i64;
        let mut incoming = 0i64;
        for (e, hull, gun, r) in air_defenses(view, profiles) {
            let risk = local.iter().filter_map(|(u,p,_)| {
                let gap = isqrt(distance_sq(u.cell, goal.cell));
                let at = toward(u.cell, goal.cell, (gap - p.ground_range).max(0));
                (distance_to_way_sq(e.cell, u.cell, at) <= (r.clamp(1, 64) + 2).pow(2))
                    .then(|| gun.rate_vs(p))
            }).max().unwrap_or(0);
            if risk <= 0 { continue; }
            incoming = incoming.saturating_add(risk);
            if !hull.flies || e.invulnerable {
                surface = surface.saturating_add(risk);
            } else {
                defenders.insert(e.id, (e, hull));
            }
        }
        let hp: i64 = local.iter().map(|(u,_,_)| i64::from(u.hp)).sum();
        let fire: i64 = local.iter().map(|(_,p,_)| p.rate_vs(asset)).sum();
        if defenders.len() * 2 >= local.len()
            || incoming.saturating_mul(90) >= hp * 350
            || (surface > 0 && !can_press(local.len(), fire, hp, 60, incoming, goal.hp))
        {
            continue;
        }
        // An unopposed attack already in progress also keeps its target
        // when the interceptors have just left.
        local.sort_by_key(|(u, _, _)| (distance_sq(u.cell, goal.cell), u.id));
        for (_, (e, hull)) in defenders {
            if let Some((u, _, _)) = local
                .iter()
                .copied()
                .filter(|(u, p, _)| {
                    !orders.held(u.id)
                        && p.rate_vs(hull) > 0
                        && distance_sq(u.cell, e.cell) <= p.air_range.clamp(1, 64).pow(2)
                })
                .min_by_key(|(u, _, _)| (distance_sq(u.cell, e.cell), u.id))
            {
                orders.attack(state, &[u], e);
                orders.hold(u.id);
                assigned.insert(u.id);
            }
        }
        let group: Vec<_> = local
            .iter()
            .filter_map(|(u, _, _)| (!orders.held(u.id)).then_some(*u))
            .collect();
        orders.attack(state, &group, goal);
        for u in group {
            orders.hold(u.id);
            assigned.insert(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn one_local_interceptor_does_not_take_the_whole_wing_off_a_yard() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name| sim.interner().get(name).unwrap();
    let ty = key("JUMPJET");
    let own = (1..=5)
        .map(|n| Own {
            kind: Kind::Air,
            airborne: true,
            type_id: ty,
            hp: profiles.get(ty).unwrap().hp,
            ..engineer_at(1000 + n, (44, 44 + n as u16))
        })
        .collect();
    let mut view = huts_view(120, own, vec![]);
    view.owner = key("Russians");
    let target = |id, kind, name, cell| Seen {
        id,
        kind,
        type_id: key(name),
        owner: key("Americans"),
        hp: 125,
        cell,
        cargo: vec![],
        invulnerable: false,
        on_bridge: false,
    };
    view.seen
        .push(target(2000, Kind::Building, "GACNST", (48, 47)));
    view.seen.push(target(2001, Kind::Air, "JUMPJET", (45, 45)));
    let check = |v: &View| {
        let mut state = ArmyState::default();
        Orders::new(v.owner, 60, 60).attack(&mut state, &[&v.own[3], &v.own[4]], &v.seen[0]);
        let mut orders = Orders::new(v.owner, 120, 120);
        let mut assigned = BTreeSet::new();
        finish_raid(
            &sim,
            rules,
            v,
            &profiles,
            &mut state,
            &mut orders,
            &mut assigned,
        );
        (
            assigned.len(),
            state.orders.values().filter(|o| o.target == 2001).count(),
        )
    };
    view.seen[0].hp = 1000;
    assert_eq!(check(&view), (5, 1));
    view.seen
        .push(target(2002, Kind::Defense, "NASAM", (47, 48)));
    assert_eq!(check(&view), (0, 0));
}

/// Evaluate escape before assigning interceptors. Holding a post on the
/// edge of a moving screen otherwise lets retaliation drag a flier into it.
pub(super) fn evade(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let fliers: Vec<_> = view
        .army()
        .filter(|u| {
            u.airborne
                && !u.docked
                && profiles.get(u.type_id).is_some_and(|p| {
                    !p.airport_bound && (p.mobile_gunship() || p.drains_buildings || (p.hits_air() && p.hits_ships))
                })
        })
        .collect();
    for &unit in &fliers {
        if orders.held(unit.id) {
            continue;
        }
        let p = profiles.get(unit.type_id).unwrap();
        let close: Vec<_> = air_defenses(view, profiles)
            .filter(|(e, _, gun, range)| {
                gun.rate_vs(p) > 0 && distance_sq(unit.cell, e.cell) <= (range + 3).pow(2)
            })
            .collect();
        if !close.iter().any(|(e, ..)| !e.kind.building()) {
            continue;
        }
        let incoming: i64 = close.iter().map(|(_, _, gun, _)| gun.rate_vs(p)).sum();
        let winning = unit.hp > p.hp*2/5 && close.iter().any(|&(e, gun, ..)| {
            if e.invulnerable
                || e.kind.building()
                || p.rate_vs(gun) <= 0
                || distance_sq(unit.cell, e.cell) > p.ground_range.pow(2)
            {
                return false;
            }
            let outgoing: i64 = fliers
                .iter()
                .filter_map(|u| {
                    let attacker = profiles.get(u.type_id)?;
                    if orders.held(u.id) || u.hp <= attacker.hp*2/5 {return None;}
                    (distance_sq(u.cell, e.cell) <= attacker.ground_range.pow(2))
                        .then(|| attacker.rate_vs(gun))
                })
                .sum();
            outgoing * i64::from(unit.hp) > incoming * i64::from(e.hp)
        });
        if winning {
            continue;
        }
        let guns = arcs(view, profiles, p);
        let valid = |at: (u16, u16)| {
            sim.playfield_bounds()
                .is_none_or(|b| b.contains_geometry_packed(i32::from(at.0), i32::from(at.1)))
        };
        // Fly clear by more than the rounding of a single cell. Prefer
        // routes that never close on another gun, even in crossfire.
        let outer: Vec<_> = guns.iter().map(|&(at, r)| (at, r + 3)).collect();
        if let Some(to) = strikes::escape(unit.cell, &outer, valid)
            .or_else(|| strikes::escape(unit.cell, &guns, valid))
        {
            orders.move_to_exact(state, unit, to);
            orders.hold(unit.id);
        }
    }
}

pub(super) fn cover(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fliers: &[&Own],
) {
    if fliers.is_empty() {
        return;
    }
    // Help a fighting submarine line from a clear angle. The wing's
    // earlier loss estimate already released affordable attacks on
    // active air defenses. Do not send the rest through overlapping fire.
    let line: Vec<_> = view
        .army()
        .filter(|s| {
            !s.docked
                && s.kind == Kind::Naval
                && profiles
                    .get(s.type_id)
                    .is_some_and(sub_support::line)
        })
        .collect();
    if !line.is_empty() {
        for &u in fliers {
            if !u.airborne || u.docked || u.in_team || u.passengers != 0 || orders.held(u.id) {
                continue;
            }
            let Some(p) = profiles.get(u.type_id) else {
                continue;
            };
            if !sub_support::escort(sim, rules, p, u.type_id) {
                continue;
            }
            let guns = arcs(view, profiles, p);
            let live = sim
                .entities()
                .attack_target_of(u.id)
                .and_then(|t| t.object_id());
            let choice = view
                .contacts()
                .filter_map(|e| {
                    let d = distance_sq(u.cell, e.cell);
                    if e.invulnerable
                        || d > 24 * 24
                        || !orders.needs_fire(e)
                        || !line.iter().any(|s| distance_sq(s.cell, e.cell) <= 14 * 14)
                    {
                        return None;
                    }
                    let q = profiles.get(e.type_id)?;
                    if !(e.kind == Kind::Naval || q.flies)
                        || p.rate_vs(q) <= 0
                        || sim.entities().cloak(e.id).is_some_and(|c| c.state() != 0)
                        || crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
                    {
                        return None;
                    }
                    let w = strikes::selected_weapon(sim, rules, u, e)?;
                    if w.never_use
                        || w.drain_weapon
                        || w.damage <= 0
                        || w.range_leptons <= 0
                        || rules
                            .weapon_projectile(w)
                            .is_none_or(|shot| if q.flies { !shot.aa } else { !shot.ag })
                    {
                        return None;
                    }
                    let r = (w.range_leptons / 256).clamp(1, 64);
                    let ready = tactics::can_fire_now(sim, rules, u.id, e.id);
                    if !ready && d <= r * r {
                        return None;
                    }
                    let at = if ready {
                        if guns.iter().any(|&(c, range)| distance_sq(c, u.cell) <= range * range) {
                            return None;
                        }
                        u.cell
                    } else {
                        sub_support::angle(sim, u.cell, e.cell, r, &guns)?
                    };
                    Some((
                        (
                            !(q.flies || q.hits_air()),
                            live != Some(e.id),
                            !ready,
                            d,
                            e.id,
                        ),
                        e,
                        at,
                    ))
                })
                .min_by_key(|a| a.0);
            if let Some(((_, _, move_first, ..), e, at)) = choice {
                if move_first {
                    orders.move_to_exact(state, u, at);
                } else {
                    orders.attack(state, &[u], e);
                }
                orders.hold(u.id);
            }
        }
    }
    let ships: Vec<_> = raiders(view, profiles).collect();
    if ships.is_empty() {
        return;
    }
    for &unit in fliers {
        if orders.held(unit.id) || unit.docked || !unit.airborne {
            continue;
        }
        let Some(p) = profiles.get(unit.type_id) else {
            continue;
        };
        let guns = arcs(view, profiles, p);
        let target = ships
            .iter()
            .filter(|&&(e, hull)| {
                patrol(p, hull)
                    && orders.needs_fire(e)
                    && !crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
                    && sim.entities().get(e.id).is_some_and(|ent| {
                        !hull.underwater
                            || p.hits_submerged
                            || !ent.has_attachments()
                            || !sim.entities().cloak(e.id).is_some_and(|c| c.state() != 0)
                    })
            })
            .min_by_key(|&&(e, _)| (distance_sq(unit.cell, e.cell), e.id));
        let Some(&(e, _)) = target else { continue };
        let r = p.ground_range.clamp(1, 64);
        let at = strikes::approach_cell(unit.cell, e.cell, r);
        if distance_sq(unit.cell, e.cell) <= r * r {
            if strikes::selected_weapon(sim, rules, unit, e).is_none_or(|w| w.never_use) {
                continue;
            }
            orders.attack(state, &[unit], e);
        } else if strikes::safe_course(unit.cell, at, &guns, |_| true)
            && guns.iter().all(|&(c, r)| distance_sq(c, at) > r * r)
        {
            orders.move_to_exact(state, unit, at);
        } else {
            continue;
        }
        orders.hold(unit.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn airborne_patrol_needs_both_a_surface_weapon_and_air_defence() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    let profiles = Profiles::new(sim.interner(), rules);
    let p = |name: &str| profiles.get(sim.interner().get(name).unwrap()).unwrap();
    let mut changed = p("JUMPJET").clone();
    let sub = p("BSUB");
    assert!(patrol(&changed, sub));
    changed.hits_ships = false;
    assert!(!patrol(&changed, sub));
    changed.hits_ships = true;
    changed.air_range = 0;
    assert!(!patrol(&changed, sub));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_anti_air_arc_uses_the_current_gunner_and_the_carriers_altitude_bonus() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name| sim.interner().get(name).unwrap();
    let mut view = super::tests::huts_view(90, vec![], vec![]);
    view.seen.push(Seen {
        id: 3, type_id: key("FV"), kind: Kind::Vehicle, owner: key("Russians"),
        cell: (31, 41), hp: 200, cargo: vec![], invulnerable: false, on_bridge: false,
    });
    let flier = profiles.get(key("DISK")).unwrap();
    let covered = |v: &View| arcs(v, &profiles, flier).iter()
        .any(|&(at, reach)| distance_sq(at, (40, 40)) <= reach * reach);
    assert!(covered(&view));
    view.seen[0].cargo.push(key("ENGINEER"));
    assert!(!covered(&view));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_losing_flier_escapes_mobile_fire_before_accepting_an_intercept() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name| sim.interner().get(name).unwrap();
    for (name, kind, danger) in [
        ("HYD", Kind::Naval, true),
        ("HTK", Kind::Vehicle, true),
        ("MTNK", Kind::Vehicle, false),
    ] {
        let unit = Own {
            kind: Kind::Air,
            type_id: key("DISK"),
            airborne: true,
            hp: 250,
            ..engineer_at(2, (40, 40))
        };
        let mut view = huts_view(90, vec![unit], vec![]);
        view.seen.push(Seen {
            id: 3,
            type_id: key(name),
            kind,
            owner: key("Russians"),
            hp: 500,
            cell: (40, 48),
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        });
        let mut orders = Orders::new(view.owner, 0, view.frame);
        evade(
            &sim,
            &view,
            &profiles,
            &mut ArmyState::default(),
            &mut orders,
        );
        assert_eq!(orders.held(2), danger, "{name}");
        assert_eq!(
            orders.into_groups().iter().flatten().any(|o| {
                matches!(o.payload, Command::Move { entity_id: 2, target_ry, .. } if target_ry < 40)
            }),
            danger,
            "{name}"
        );
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn the_rear_rank_attacks_while_the_wounded_front_rank_leaves() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    for name in ["DISK", "JUMPJET", "SCHP"] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let profiles = Profiles::new(sim.interner(), rules);
        let ty = sim.interner().get(name).unwrap();
        let p = profiles.get(ty).unwrap();
        let gun = sim.spawn_object("HTK", "Americans", 48, 48, 0, rules).unwrap();
        let mut own = Vec::new();
        for i in 0..10 {
            let (x, y) = if i == 0 {
                (43, 48)
            } else {
                (40 - (i - 1) / 3, 47 + (i - 1) % 3)
            };
            let id = sim.spawn_object(name, "Russians", x, y, 0, rules).unwrap();
            own.push(Own {
                kind: Kind::Air,
                type_id: ty,
                airborne: true,
                hp: if i == 0 { p.hp / 4 } else { p.hp },
                ..engineer_at(id, (x, y))
            });
        }
        let front = own[0].id;
        let mut view = huts_view(120, own, vec![]);
        view.owner = sim.interner().get("Russians").unwrap();
        view.seen.push(Seen {
            id: gun,
            type_id: sim.interner().get("HTK").unwrap(),
            kind: Kind::Vehicle,
            owner: sim.interner().get("Americans").unwrap(),
            hp: 180,
            cell: (48, 48),
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        });
        let mut orders = Orders::new(view.owner, 120, 120);
        let mut state = ArmyState::default();
        relieve(&sim, rules, &view, &profiles, &mut state, &mut orders);
        evade(&sim, &view, &profiles, &mut state, &mut orders);
        let orders = orders.into_groups();
        assert!(
            orders
                .iter()
                .flatten()
                .any(|o| matches!(o.payload,Command::Move {entity_id,..} if entity_id==front)),
            "{name} front"
        );
        assert!(orders.iter().flatten().filter(|o|matches!(o.payload,Command::Attack{attacker_id,target_id} if attacker_id!=front && target_id==gun)).count()>=6,"{name} rear");
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn submarine_support_approaches_an_exposed_ship_but_stays_out_of_crossfire() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_water_arena(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let id = sim
        .spawn_object("DISK", "Russians", 38, 50, 0, rules)
        .unwrap();
    let line = sim
        .spawn_object("BSUB", "Russians", 48, 50, 0, rules)
        .unwrap();
    let transport = sim
        .spawn_object("LCRF", "Americans", 50, 50, 0, rules)
        .unwrap();
    let escort = sim
        .spawn_object("AEGIS", "Americans", 48, 53, 0, rules)
        .unwrap();
    let key = |name: &str| sim.interner().get(name).unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let wing = Own {
        type_id: key("DISK"),
        kind: Kind::Air,
        airborne: true,
        hp: 300,
        ..engineer_at(id, (38, 50))
    };
    let boat = Own {
        type_id: key("BSUB"),
        kind: Kind::Naval,
        hp: 400,
        ..engineer_at(line, (48, 50))
    };
    let enemy = |id, name, cell| Seen {
        id,
        type_id: key(name),
        kind: Kind::Naval,
        owner: key("Americans"),
        hp: 500,
        cell,
        cargo: vec![],
        invulnerable: false,
        on_bridge: false,
    };
    let mut view = huts_view(1000, vec![boat, wing.clone()], vec![]);
    view.owner = key("Russians");
    let check = |v: &View| {
        let mut orders = Orders::new(v.owner, 0, v.frame);
        cover(
            &sim,
            rules,
            v,
            &profiles,
            &mut ArmyState::default(),
            &mut orders,
            &[&wing],
        );
        orders.held(id)
    };
    view.seen.push(enemy(transport, "LCRF", (50, 50)));
    assert!(check(&view));
    view.seen.push(enemy(escort, "AEGIS", (48, 53)));
    assert!(!check(&view));
}
