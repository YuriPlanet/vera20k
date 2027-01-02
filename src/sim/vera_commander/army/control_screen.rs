//! Keep an unprotected advance outside the enemy's capture envelope.
use super::*;

fn vulnerable(unit: &Own, p: &Profile) -> bool {
    !unit.invulnerable && !unit.airborne && !p.immune_psionics && !p.flies
}

fn dominant(friends: usize, controllers: usize, force: i64, opposition: i64) -> bool {
    // Leave a full screen even if the first ranks change sides.
    friends >= controllers.saturating_mul(4).max(6) && force > 3 * opposition.max(0)
}

// Allow for a full command interval of movement. A loaded vehicle
// needs room to turn before it exposes its passengers to capture.
fn buffer(speed: i32, loaded: bool) -> i32 {
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed);
    (step.saturating_mul(30).saturating_add(255) / 256).clamp(1, 4) + i32::from(loaded)
}

#[test]
fn a_faster_or_loaded_unit_needs_room_to_turn() {
    assert!(buffer(8, false) > buffer(3, false));
    assert!(buffer(5, true) > buffer(5, false));
    assert!(!dominant(8, 3, 9000, 1000));
}

fn weight(p: &Profile, hp: i32) -> i64 {
    i64::from(p.cost.max(1)) * i64::from(hp.max(0)) / i64::from(p.hp.max(1))
}

pub(super) fn screen(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    resting: &mut BTreeSet<u64>,
) {
    let sources: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            p.vs_ground
                .iter()
                .zip(&p.vs_plain)
                .any(|(all, regular)| all > regular)
                .then_some((e, p))
        })
        .collect();
    if sources.is_empty() {
        return;
    }
    let mut danger = Vec::new();
    for u in view.army() {
        if u.docked
            || u.deployed
            || u.deploy_transitioning
            || orders.held(u.id)
            || resting.contains(&u.id)
            || !orders.available_for(u.id, Duty::Advance)
            || !matches!(u.kind, Kind::Infantry | Kind::Vehicle | Kind::Naval)
        {
            continue;
        }
        let Some(p) = profiles
            .get(u.type_id)
            .filter(|p| vulnerable(u, p) && p.speed > 0)
        else {
            continue;
        };
        danger.clear();
        for &(e, gun) in &sources {
            if distance_sq(u.cell, e.cell) > (gun.ground_range.clamp(0, 128) + 10).pow(2) {
                continue;
            }
            let Some(w) = recovery::weapon_between(sim, rules, e.id, u.id) else {
                continue;
            };
            if w.never_use
                || w.range_leptons <= 0
                || !w
                    .warhead
                    .as_deref()
                    .and_then(|name| rules.warhead(name))
                    .is_some_and(|wh| {
                        wh.mind_control && wh.verses_f64.get(p.armor).is_some_and(|v| *v > 0.0)
                    })
            {
                continue;
            }
            let range = ((w.range_leptons - 1) / 256 + 1).min(128);
            danger.push((e, range));
        }
        let margin = |cell| {
            danger
                .iter()
                .map(|(e, r)| isqrt(distance_sq(cell, e.cell)) - r)
                .min()
                .unwrap_or(i32::MAX)
        };
        let gap = margin(u.cell);
        let stop = buffer(p.speed, u.passengers > 0);
        if gap > stop + 2 {
            continue;
        }
        let mut friends = 0;
        let mut strength = 0;
        for a in view
            .army()
            .filter(|a| !a.docked && !resting.contains(&a.id) && distance_sq(a.cell, u.cell) <= 64)
        {
            let Some(ally) = profiles.get(a.type_id) else {
                continue;
            };
            if danger.iter().any(|(e, _)| {
                profiles.get(e.type_id).is_some_and(|t| {
                    ally.rate_vs(t) > 0
                        && distance_sq(a.cell, e.cell)
                            <= (ally.ground_range.clamp(0, 128) + 5).pow(2)
                })
            }) {
                friends += 1;
                strength += weight(ally, a.hp);
            }
        }
        let opposition: i64 = view
            .contacts()
            .filter(|e| {
                danger
                    .iter()
                    .any(|(c, _)| distance_sq(c.cell, e.cell) <= 100)
            })
            .filter_map(|e| {
                profiles
                    .get(e.type_id)
                    .filter(|t| t.hits_ground())
                    .map(|t| weight(t, e.hp))
            })
            .sum();
        // One multi-link controller can turn several of the first
        // vehicles. Count the exposed slots before committing the wave.
        let capacity = danger.iter().filter(|(e, r)| {
            distance_sq(u.cell, e.cell) <= (r + stop + 2).pow(2)
        }).map(|(e, _)| {
            sim.entities().get(e.id).and_then(|a| a.capture_manager())
                .map_or(1, |m| m.max_control().clamp(1, 32) as usize)
        }).sum();
        if dominant(friends, capacity, strength, opposition) {
            continue;
        }
        // The controller may have walked up during a previous attack.
        // A new attack order can chase a moving target, so only take a
        // legal shot from here, and keep a cell clear for its next step.
        if gap <= stop && (gap <= 1 || !danger.iter().any(|(e, _)|
            tactics::can_fire_now(sim, rules, u.id, e.id))) {
            let Some(reach) = reach_of(sim, profiles, u) else {
                continue;
            };
            let post = [2i16, 4, 6, 8]
                .into_iter()
                .flat_map(|n| {
                    [
                        (n, 0),
                        (-n, 0),
                        (0, n),
                        (0, -n),
                        (n, n),
                        (n, -n),
                        (-n, n),
                        (-n, -n),
                    ]
                })
                .filter_map(|(x, y)| {
                    Some((
                        u.cell.0.checked_add_signed(x)?,
                        u.cell.1.checked_add_signed(y)?,
                    ))
                })
                .filter(|&at| {
                    margin(at) > gap
                        && reaches(sim, reach, at, 0)
                        && !orders.blocks_ground_cell(at, u.kind == Kind::Infantry)
                })
                .max_by_key(|&at| {
                    (
                        margin(at).min(stop + 2),
                        -distance_sq(at, u.cell),
                        -distance_sq(at, view.base_center),
                    )
                });
            if let Some(cell) = post {
                orders.during(Duty::Evade, |o| o.move_to_exact(state, u, cell));
            } else {
                continue;
            }
        } else if let Some(target) = view
            .contacts()
            .filter(|e| {
                !e.invulnerable
                    && distance_sq(e.cell, u.cell) <= p.ground_range.clamp(0, 128).pow(2)
                    && profiles.get(e.type_id).is_some_and(|t| p.rate_vs(t) > 0)
                    && recovery::weapon_between(sim, rules, u.id, e.id).is_some_and(|gun| {
                        let d = i64::from(distance_sq(u.cell, e.cell)) * 256 * 256;
                        !gun.never_use
                            && gun.range_leptons > 0
                            && d <= i64::from(gun.range_leptons).pow(2)
                            && d >= i64::from(gun.minimum_range_leptons.max(0)).pow(2)
                    })
            })
            .min_by_key(|e| {
                (
                    !danger.iter().any(|(c, _)| c.id == e.id),
                    e.kind.building(),
                    distance_sq(u.cell, e.cell),
                    e.id,
                )
            })
        {
            orders.during(Duty::Engage, |o| o.attack(state, &[u], target));
        } else if matches!(
            u.mission,
            Some(MissionType::Move | MissionType::AttackMove | MissionType::Attack)
        ) {
            // Do not stop an escape or a unit already heading away.
            let away=sim.entities().get(u.id).and_then(|e|e.navigation.nav_com())
                .is_some_and(|dest|matches!(dest,crate::sim::components::NavTargetRef::Cell{rx,ry}
                    if danger.iter().all(|(e,_)| {
                        let dot=|x:u16,y:u16,c:u16| (i64::from(x)-i64::from(c))*(i64::from(y)-i64::from(c));
                        dot(rx,e.cell.0,u.cell.0)+dot(ry,e.cell.1,u.cell.1)<=0
                    })));
            if away {
                continue;
            }
            orders.push([Command::Stop { entity_id: u.id }]);
            state.orders.remove(&u.id);
        }
        resting.insert(u.id);
        orders.hold(u.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn protection_and_local_superiority_are_distinct_reasons_to_cross() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut unit = super::tests::engineer_at(2, (18, 22));
    let mut ty = rules.object("HTNK").unwrap().clone();
    let p = Profile::of(&ty, rules);
    assert!(vulnerable(&unit, &p));
    unit.invulnerable = true;
    assert!(!vulnerable(&unit, &p));
    unit.invulnerable = false;
    ty.immune_to_psionics = true;
    assert!(!vulnerable(&unit, &Profile::of(&ty, rules)));
    assert!(!dominant(4, 1, 6000, 1000));
    assert!(!dominant(8, 3, 10000, 2000));
    assert!(!dominant(8, 1, 2000, 2000));
    assert!(dominant(8, 1, 7000, 2000));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_controller_blocks_a_short_range_chase_but_allows_standoff_fire() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let enemy = sim
        .spawn_object("MIND", "Americans", 51, 51, 0, rules)
        .unwrap();
    let ps = Profiles::new(sim.interner(), rules);
    let ty = sim.interner().get("MIND").unwrap();
    let r = ps.get(ty).unwrap().ground_range as u16;
    assert!(r > 0);
    for (name, shield, expected) in [
        ("HTNK", false, Some(false)),
        ("HTNK", true, None),
        ("DRON", false, None),
        ("SREF", false, Some(true)),
    ] {
        let mut sim = sim.clone();
        let at = (51 - r - 2, 51);
        let id = sim
            .spawn_object(name, "Russians", at.0, at.1, 0, rules)
            .unwrap();
        let mut unit = engineer_at(id, at);
        unit.kind = Kind::Vehicle;
        unit.type_id = sim.interner().get(name).unwrap();
        unit.invulnerable = shield;
        unit.mission = Some(MissionType::Attack);
        let mut view = huts_view(120, vec![unit], vec![]);
        view.seen.push(Seen {
            id: enemy,
            owner: sim.interner().get("Americans").unwrap(),
            type_id: ty,
            kind: Kind::Vehicle,
            cell: (51, 51),
            hp: 500,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
        let mut orders = Orders::new(view.owner, 120, 120);
        let mut state = ArmyState::default();
        screen(
            &sim,
            rules,
            &view,
            &ps,
            &mut state,
            &mut orders,
            &mut BTreeSet::new(),
        );
        let actual = orders
            .groups()
            .iter()
            .flatten()
            .next()
            .map(|e| matches!(e.payload, Command::Attack { .. }));
        assert_eq!(actual, expected, "{name}, shield {shield}");
    }
}
