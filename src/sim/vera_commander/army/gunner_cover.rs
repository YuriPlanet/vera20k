//! Restore the carrier's anti-air weapon during a local raid.
use super::*;

/// A promoted hull can gain a stronger missile than its anti-armor gunner.
/// Keep specialist crews on the normal boarding path.
pub(in super::super) fn keep_missiles(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    car: &Own,
    rider: InternedId,
) -> bool {
    prefer_empty(sim, rules, profiles, view, car, rider, None)
}

fn prefer_empty(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    car: &Own,
    rider: InternedId,
    siege: Option<&Seen>,
) -> bool {
    use crate::sim::combat::combat_weapon::own_weapon;
    use crate::sim::combat::veterancy::VeterancyRank;
    let Some(live) = sim.entities().get(car.id) else {
        return false;
    };
    if live.veterancy.rank_kind() != VeterancyRank::Elite
        || !profiles.get(rider).is_some_and(|p| p.deploys)
        || !profiles.combat_gunner(car.type_id, rider)
    {
        return false;
    }
    let Some(hull) = sim.interner().object_type(car.type_id, rules) else {
        return false;
    };
    let Some(foot) = sim.interner().object_type(rider, rules) else {
        return false;
    };
    let gun = |slot| {
        let weapon = own_weapon(live, hull, slot, rules)?.weapon_id?;
        Some(Profile::live_gun(
            hull,
            rules,
            usize::try_from(slot).ok()?,
            weapon,
        ))
    };
    let (Some(empty), Some(loaded)) = (gun(0), gun(foot.ifv_mode)) else {
        return false;
    };
    let heavy = crate::rules::armor::armor_index("heavy").index();
    let soft = crate::rules::armor::ArmorId::NONE.index();
    if !empty.hits_air()
        || !loaded.hits_air()
        || loaded.vs_plain[heavy] <= loaded.vs_plain[soft]
        || empty.vs_plain[heavy] <= loaded.vs_plain[heavy]
    {
        return false;
    }
    if let Some(site) = siege {
        let Some(p) = profiles.get(site.type_id) else {
            return false;
        };
        let (x, y) = site.cell;
        let nearest = (
            car.cell
                .0
                .clamp(x, x.saturating_add(p.foundation.0.saturating_sub(1))),
            car.cell
                .1
                .clamp(y, y.saturating_add(p.foundation.1.saturating_sub(1))),
        );
        let damage = empty.rate_vs(p);
        // Allow time for unloading and a new target lock. Never let a
        // small gain or a nearly destroyed building cause a crew change.
        if distance_sq(car.cell, nearest) > (empty.ground_range.clamp(0, 128) + 2).pow(2)
            || damage <= 0
            || damage * 2 <= loaded.rate_vs(p) * 3
            || i64::from(site.hp) * 1000 <= loaded.rate_vs(p) * 90
        {
            return false;
        }
    }
    // Extra range can be worth more than damage if it opens a shot.
    !view.contacts().any(|enemy| {
        let Some(target) = profiles.get(enemy.type_id) else {
            return false;
        };
        if enemy.invulnerable
            || enemy.hp <= 0
            || (!target.flies && !matches!(enemy.kind, Kind::Vehicle | Kind::Naval))
        {
            return false;
        }
        let d = distance_sq(car.cell, enemy.cell);
        let high = target.flies
            && sim
                .entities()
                .get_with_status(enemy.id)
                .is_some_and(|(entity, status)| {
                    let Some(terrain) = sim.resolved_terrain() else {
                        return false;
                    };
                    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                    crate::sim::movement::air_movement::is_high_flying_in_query(
                        entity,
                        status,
                        &cells,
                        Some((rules, sim.interner())),
                    )
                });
        let can_hit = |p: &Profile| {
            let reach = if high {
                p.air_range.saturating_add(p.high_air_bonus)
            } else if target.flies {
                p.air_range
            } else {
                p.ground_range
            };
            d <= reach.clamp(0, 128).pow(2) && p.rate_vs(target) > 0
        };
        can_hit(&loaded) && (!can_hit(&empty) || loaded.rate_vs(target) > empty.rate_vs(target))
    })
}

pub(super) fn respond(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    resting: &mut BTreeSet<u64>,
) {
    const CHANGE_GUN: u8 = 63;
    // An existing passenger may have boarded before the promotion.
    // Re-evaluate on a sustained siege, including an automatic attack.
    if state.mode != Mode::Retreat {
        for car in view
            .army()
            .filter(|u| u.kind == Kind::Vehicle && u.passengers <= 1)
        {
            if let Some(last) = state.orders.get(&car.id)
                && last.kind == CHANGE_GUN
                && view.frame.saturating_sub(last.frame) < 120
            {
                if car.passengers == 0
                    && car.mission != Some(MissionType::Unload)
                    && let Some(site) = view.contact(last.target)
                    && !site.invulnerable
                    && site.hp > 0
                    && site.kind.building()
                    && available(car, profiles, view, state, orders, resting)
                {
                    orders.attack(state, &[car], site);
                    orders.hold(car.id);
                }
                continue;
            }
            let Some(&rider) = car.cargo.first() else {
                continue;
            };
            let Some(site) = sim
                .entities()
                .attack_target_of(car.id)
                .and_then(|target| target.object_id())
                .or_else(|| {
                    state
                        .orders
                        .get(&car.id)
                        .filter(|o| o.kind == ATTACK && view.frame.saturating_sub(o.frame) < 120)
                        .map(|o| o.target)
                })
                .and_then(|id| view.contact(id))
                .filter(|e| e.kind.building() && !e.invulnerable && e.hp > 0)
            else {
                continue;
            };
            if !available(car, profiles, view, state, orders, resting)
                || !prefer_empty(sim, rules, profiles, view, car, rider, Some(site))
                || view.contacts().any(|e| {
                    profiles.get(e.type_id).is_some_and(|p| {
                        profiles.get(rider).is_some_and(|foot| p.rate_vs(foot) > 0)
                            && distance_sq(e.cell, car.cell)
                                <= (p.ground_range.clamp(0, 64) + 1).pow(2)
                    })
                })
            {
                continue;
            }
            if car.mission != Some(MissionType::Unload)
                && orders.issue(state, &[car], CHANGE_GUN, site.id, None, |transport_id| {
                    Command::UnloadPassengers { transport_id }
                })
            {
                state.crew_wait.remove(&car.id);
                orders.hold(car.id);
                resting.insert(car.id);
            }
        }
    }
    let Some(cells) = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated)
    else {
        return;
    };
    let threats: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            if !p.flies || !p.hits_ground() || e.invulnerable {
                return None;
            }
            let (obj, status) = sim.entities().get_with_status(e.id)?;
            crate::sim::movement::air_movement::is_high_flying_in_query(obj, status, &cells, None)
                .then_some((e, p))
        })
        .collect();
    cover(view, profiles, state, orders, resting, &threats);
}

fn available(
    u: &Own,
    profiles: &Profiles,
    view: &View,
    state: &ArmyState,
    orders: &Orders<'_>,
    resting: &BTreeSet<u64>,
) -> bool {
    let Some(hull) = profiles.get(u.type_id) else {
        return false;
    };
    if !hull.gunner
        || !hull.hits_air()
        || hull.no_manual_enter
        || hull.open_topped
        || u.kind != Kind::Vehicle
        || u.docked
        || u.in_team
        || u.on_bridge
        || u.passengers > 1
        || orders.held(u.id)
        || resting.contains(&u.id)
        || state.repair_queue.contains_key(&u.id)
        || insertion::reserved(state, u.id)
        || tech_rides::committed_to_trip(view, state, u)
        || state.tech_ride.is_some_and(|ride| ride.carrier == u.id)
        || state.boarding.values().any(|&(to, _)| to == u.id)
    {
        return false;
    }
    true
}

fn cover(
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    resting: &mut BTreeSet<u64>,
    threats: &[(&Seen, &Profile)],
) {
    if threats.is_empty() || state.mode == Mode::Retreat {
        return;
    }
    for u in view.army() {
        if !available(u, profiles, view, state, orders, resting) {
            continue;
        }
        let Some(hull) = profiles.get(u.type_id) else {
            continue;
        };
        let reach = (hull.air_range + hull.high_air_bonus).clamp(0, 128);
        let Some((target, d)) = threats
            .iter()
            .filter(|(_, p)| hull.rate_vs(p) > 0)
            .map(|(e, _)| (e.id, distance_sq(u.cell, e.cell)))
            .filter(|&(_, d)| d <= (reach + 2).pow(2))
            .min_by_key(|&(id, d)| (d, id))
        else {
            continue;
        };
        if u.passengers == 1 {
            let Some(&gunner) = u.cargo.first() else {
                continue;
            };
            let Some(loaded) = profiles.part(Part::Gunner(u.type_id, gunner)) else {
                continue;
            };
            if loaded.hits_air()
                || loaded.repairs()
                || !loaded.hits_ground()
                || !profiles
                    .get(gunner)
                    .is_some_and(|r| r.kind == Kind::Infantry && !r.spy)
            {
                continue;
            }
            if u.mission != Some(MissionType::Unload) {
                let before = orders.groups().len();
                orders.unload(u.id);
                if orders.groups().len() == before {
                    continue;
                }
                state.orders.remove(&u.id);
            }
        } else if d <= reach.pow(2) {
            // A car waiting for a future passenger is free to intercept.
            // A crew already on the way is excluded above.
            let duty = if orders.duty_of(state, u.id) == Some(Duty::Crew) {
                Duty::AirIntercept
            } else {
                Duty::Defend
            };
            if !orders.reserve(u.id, duty) {
                continue;
            }
            orders.during(duty, |o| o.issue_attack(state, &[u], target));
        }
        // Leave the gun empty until the raid clears. Normal crew selection
        // can then pick up the former rider if still nearby and suitable.
        state.crew_wait.remove(&u.id);
        orders.hold(u.id);
        resting.insert(u.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_air_raid_frees_missiles_then_releases_the_car() {
    use super::tests::{engineer_at, huts_view};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::intern::StringInterner;
    use crate::sim::vera_commander::crew_plan::tests::crew_rules;
    let text = crew_rules()
        .replace("=FV\n", "=WAGON\n")
        .replace("[FV]", "[WAGON]\nAirRangeBonus=4")
        .replace("SNIPE", "MARKSMAN")
        + "[AircraftTypes]\n0=JET\n[JET]\nStrength=200\nArmor=light\nPrimary=HoverMissile\n";
    let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
    let mut ids = StringInterner::new();
    let [car, rifle, missile, engineer, jet] =
        ["WAGON", "MARKSMAN", "GGI", "ENGINEER", "JET"].map(|id| ids.intern(id));
    let profiles = Profiles::new(&ids, &rules);
    let enemy = Seen {
        id: 90,
        type_id: jet,
        owner: InternedId::default(),
        hp: 100,
        kind: Kind::Air,
        cell: (19, 10),
        cargo: vec![],
        on_bridge: false,
        invulnerable: false,
    };
    let mut state = ArmyState::default();
    for (gunner, near, protected, unload, hold) in [
        (Some(missile), true, false, false, false),
        (Some(engineer), true, false, false, false),
        (Some(rifle), false, false, false, false),
        (Some(rifle), true, true, false, false),
        (Some(rifle), true, false, true, true),
        (None, true, false, false, true),
        (None, false, false, false, false),
    ] {
        let u = Own {
            type_id: car,
            kind: Kind::Vehicle,
            passengers: u32::from(gunner.is_some()),
            cargo: gunner.into_iter().collect(),
            ..engineer_at(50, (10, 10))
        };
        let view = huts_view(60, vec![u], vec![]);
        let mut orders = Orders::new(view.owner, 60, 60);
        let mut resting = BTreeSet::new();
        if protected {
            state.repair_queue.insert(50, (80, 0, (15, 20)));
        } else {
            state.repair_queue.remove(&50);
        }
        if near && gunner.is_none() {
            state.crew_wait.insert(50, 30);
            state.tasks.insert(
                50,
                crate::sim::commander_state::UnitTask {
                    duty: Duty::Crew,
                    since: 30,
                    confirmed: 30,
                    resume_wave: None,
                },
            );
        }
        orders.start_tasks(&mut state, &view, false);
        let threats = [(&enemy, profiles.get(jet).unwrap())];
        cover(
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &mut resting,
            if near { &threats } else { &[] },
        );
        assert_eq!(orders.held(50), hold, "{gunner:?}");
        assert_eq!(
            orders
                .groups()
                .iter()
                .flatten()
                .any(|e| matches!(e.payload, Command::UnloadPassengers { transport_id: 50 })),
            unload
        );
        if near && gunner.is_none() {
            assert_eq!(state.orders[&50].target, 90);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn elite_carriers_keep_a_better_empty_missile_unless_the_longer_gun_opens_fire() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::crew_plan::tests::crew_rules;
    let text = crew_rules()
        .replace("=FV\n", "=WAGON\n")
        .replace("[FV]", "[WAGON]")
        .replace("GGI", "SENTRY")
        .replace(
            "Weapon1=HoverMissile",
            "Weapon1=HoverMissile\nEliteWeapon1=Salvo",
        )
        + "[Salvo]\nDamage=80\nROF=50\nBurst=4\nRange=6\nProjectile=AAHeatSeeker2\nWarhead=HE\n";
    let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n{text}"
    )))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("WAGON", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let [wagon, gunner, sniper, repair, tank] = ["WAGON", "SENTRY", "SNIPE", "ENGINEER", "HTNK"]
        .map(|name| sim.interner().get(name).unwrap());
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut car = engineer_at(id, (10, 10));
    car.type_id = wagon;
    car.kind = Kind::Vehicle;
    let mut view = huts_view(150, vec![], vec![]);
    let prefer =
        |sim: &Simulation, v: &View, rider| keep_missiles(sim, &rules, &profiles, v, &car, rider);
    assert!(!prefer(&sim, &view, gunner));
    sim.entity_mut_for_test(id).unwrap().veterancy.set_elite();
    assert!(prefer(&sim, &view, gunner));
    assert!(!prefer(&sim, &view, sniper));
    assert!(!prefer(&sim, &view, repair));
    view.seen.push(Seen {
        id: 91,
        type_id: tank,
        owner: InternedId::default(),
        hp: 400,
        kind: Kind::Vehicle,
        cell: (17, 10),
        cargo: vec![],
        on_bridge: false,
        invulnerable: false,
    });
    assert!(!prefer(&sim, &view, gunner));
    view.seen[0].cell = (16, 10);
    assert!(prefer(&sim, &view, gunner));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn retail_elite_prefers_empty_missiles_only_over_the_anti_armor_crew() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 8, 48);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let id = sim
        .spawn_object("FV", "Americans", 10, 10, 0, rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let mut car = engineer_at(id, (10, 10));
    car.type_id = sim.interner().get("FV").unwrap();
    car.kind = Kind::Vehicle;
    let view = huts_view(150, vec![], vec![]);
    let prefer = |sim: &Simulation, name| {
        keep_missiles(
            sim,
            rules,
            &profiles,
            &view,
            &car,
            sim.interner().get(name).unwrap(),
        )
    };
    assert!(!prefer(&sim, "GGI"));
    sim.entity_mut_for_test(id).unwrap().veterancy.set_elite();
    assert!(prefer(&sim, "GGI"));
    let building = Seen {
        id: 123,
        owner: view.owner,
        type_id: sim.interner().get("CAOUTP").unwrap(),
        kind: Kind::Building,
        cell: (14, 10),
        hp: 1800,
        cargo: vec![],
        invulnerable: false,
        on_bridge: false,
    };
    let siege = |site: &Seen| {
        prefer_empty(
            &sim,
            rules,
            &profiles,
            &view,
            &car,
            sim.interner().get("GGI").unwrap(),
            Some(site),
        )
    };
    assert!(siege(&building));
    assert!(!siege(&Seen {
        hp: 1,
        ..building.clone()
    }));
    assert!(!siege(&Seen {
        cell: (29, 10),
        ..building.clone()
    }));
    for name in ["SNIPE", "GHOST", "ENGINEER", "CLEG"] {
        assert!(!prefer(&sim, name), "{name}");
    }
    // The existing rider boarded before the promotion. At the edge of
    // the empty weapon's range, switch and resume the same demolition.
    let mut crewed = car.clone();
    crewed.hp = 200;
    crewed.passengers = 1;
    crewed.cargo.push(sim.interner().get("GGI").unwrap());
    crewed.mission = Some(MissionType::Attack);
    let mut v = huts_view(1000, vec![crewed], vec![]);
    v.owner = sim.interner().get("Americans").unwrap();
    v.enemies = vec![sim.interner().get("Russians").unwrap()];
    v.seen = vec![Seen {
        owner: v.enemies[0],
        cell: (11, 17),
        ..building.clone()
    }];
    let mut state = ArmyState::default();
    state.orders.insert(
        id,
        LastOrder {
            kind: ATTACK,
            target: building.id,
            frame: 970,
        },
    );
    let mut check = |v: &View| {
        let mut orders = Orders::new(v.owner, 0, v.frame);
        orders.start_tasks(&mut state, v, false);
        respond(
            &sim,
            rules,
            v,
            &profiles,
            &mut state,
            &mut orders,
            &mut BTreeSet::new(),
        );
        orders
            .groups()
            .iter()
            .flatten()
            .map(|o| o.payload.clone())
            .collect::<Vec<_>>()
    };
    assert!(
        matches!(check(&v).as_slice(),[Command::UnloadPassengers{transport_id}] if *transport_id==id)
    );
    v.frame += 60;
    v.own[0].mission = Some(MissionType::Guard);
    v.own[0].cargo.clear();
    v.own[0].passengers = 0;
    assert!(
        matches!(check(&v).as_slice(),[Command::Attack{attacker_id,target_id}] if *attacker_id==id && *target_id==building.id)
    );
}
