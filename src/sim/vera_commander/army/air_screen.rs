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
    let ships: Vec<_> = raiders(view, profiles).collect();
    let aa: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            (p.air_range > 0 && p.hits_air()).then_some((e, p))
        })
        .collect();
    for &unit in fliers {
        if orders.held(unit.id) || unit.docked || !unit.airborne {
            continue;
        }
        let Some(p) = profiles.get(unit.type_id) else {
            continue;
        };
        if p.airport_bound || !(p.drains_buildings || (p.hits_air() && p.hits_ships)) {
            continue;
        }
        let mut screened = false;
        let mut incoming = 0;
        let mut guns = Vec::new();
        for &(e, gun) in &aa {
            let rate = gun.rate_vs(p);
            if rate <= 0 {
                continue;
            }
            let r = gun.air_range.clamp(1, 64) + 3;
            guns.push((e.cell, r));
            if distance_sq(unit.cell, e.cell) <= r * r {
                screened |= e.kind == Kind::Naval;
                incoming += rate;
            }
        }
        // Keep a winning close-range fight. Otherwise break off before
        // an unsupported flier crosses a mobile naval screen.
        if screened {
            let winning = aa.iter().any(|&(e, gun)| {
                if e.kind != Kind::Naval
                    || e.invulnerable
                    || gun.rate_vs(p) <= 0
                    || distance_sq(unit.cell, e.cell) > p.ground_range.pow(2)
                {
                    return false;
                }
                let outgoing: i64 = fliers
                    .iter()
                    .filter_map(|u| {
                        let attacker = profiles.get(u.type_id)?;
                        (u.airborne && distance_sq(u.cell, e.cell) <= attacker.ground_range.pow(2))
                            .then(|| attacker.rate_vs(gun))
                    })
                    .sum();
                outgoing * i64::from(unit.hp) > incoming * i64::from(e.hp)
            });
            if !winning
                && let Some(at) = strikes::escape(unit.cell, &guns, |(x, y)| {
                    sim.occupancy().get(x, y).is_some()
                })
            {
                orders.move_to_exact(state, unit, at);
                orders.hold(unit.id);
                continue;
            }
        }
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
                            || !ent.cloak().is_some_and(|c| c.state() != 0)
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
