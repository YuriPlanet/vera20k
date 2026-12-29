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

/// Include ships and vehicles even on the last leg of an air mission.
pub(super) fn arcs(view: &View, profiles: &Profiles, flier: &Profile) -> Vec<((u16, u16), i32)> {
    view.contacts()
        .filter_map(|e| {
            let gun = profiles.get(e.type_id)?;
            (gun.air_range > 0 && gun.hits_air() && gun.rate_vs(flier) > 0)
                .then_some((e.cell, gun.air_range.min(64) + 3))
        })
        .collect()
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
                    !p.airport_bound && (p.drains_buildings || (p.hits_air() && p.hits_ships))
                })
        })
        .collect();
    for &unit in &fliers {
        if orders.held(unit.id) {
            continue;
        }
        let p = profiles.get(unit.type_id).unwrap();
        let close: Vec<_> = view
            .contacts()
            .filter_map(|e| {
                let gun = profiles.get(e.type_id)?;
                (gun.hits_air()
                    && gun.air_range > 0
                    && gun.rate_vs(p) > 0
                    && distance_sq(unit.cell, e.cell) <= (gun.air_range.min(64) + 3).pow(2))
                .then_some((e, gun))
            })
            .collect();
        if !close.iter().any(|(e, _)| !e.kind.building()) {
            continue;
        }
        let incoming: i64 = close.iter().map(|(_, gun)| gun.rate_vs(p)).sum();
        let winning = close.iter().any(|&(e, gun)| {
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
