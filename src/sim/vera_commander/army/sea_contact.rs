//! Commit a local fleet to a winnable exchange and keep rescue craft behind the line.
use super::strikes::{
    approach_cell, batteries, break_away, clear_shot, clear_water, evading, exit_course,
    firing_arcs, recovering_wing, safe_course, selected_weapon, shore_blocked, weapon_between,
};
use super::*;

// Decide a local exchange before each hull independently leaves coastal fire.
// Count only guns with a legal shot now. Never chase a shore unit inland.
pub(super) fn local_exchange(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &[&Own],
) {
    let ready: Vec<_> = fleet
        .iter()
        .copied()
        .filter_map(|ship| {
            let hull = profiles.get(ship.type_id)?;
            (strikes::raider(hull)
                && free_ship(orders, ship)
                && ship.hp > hull.hp / 3
                && !evading(state, ship, view.frame))
            .then_some((ship, hull))
        })
        .collect();
    if ready.is_empty() {
        return;
    }
    let mut bids = Vec::new();
    for enemy in view.contacts().filter(|e| {
        e.hp > 0
            && !e.invulnerable
            && (e.kind.building() || matches!(e.kind, Kind::Infantry | Kind::Vehicle))
    }) {
        let Some(target) = profiles.get(enemy.type_id) else {
            continue;
        };
        if target.is_wall || target.is_insignificant || target.capturable_tech {
            continue;
        }
        let mut aimed = false;
        let mut threat = false;
        let mut team = Vec::new();
        for &(ship, hull) in &ready {
            if distance_sq(ship.cell, enemy.cell) > (hull.ground_range + 3).pow(2)
                || hull.rate_vs(target) <= 0
                || !tactics::can_fire_now(sim, rules, ship.id, enemy.id)
            {
                continue;
            }
            aimed |= sim
                .entities()
                .attack_target_of(ship.id)
                .and_then(|t| t.object_id())
                == Some(enemy.id);
            threat |= target.hits_ships
                && target.rate_vs(hull) > 0
                && distance_sq(ship.cell, enemy.cell)
                    <= (target.ground_range.clamp(0, 64) + 1).pow(2);
            team.push((ship, hull));
        }
        if team.is_empty() || !(threat || target.naval_factory || aimed && enemy.kind.building()) {
            continue;
        }
        // Leave ordinary duels and uncontested raids to the normal handlers.
        if team.len() == 1 && !aimed {
            continue;
        }
        let rate: i64 = team.iter().map(|(_, p)| p.rate_vs(target)).sum();
        let frames = (i64::from(enemy.hp) * 1000 + rate - 1) / rate;
        // One gun cannot shoot every ship at once. Check that every
        // participant survives focused fire, then budget the total loss.
        let mut exposed = false;
        let mut total_hp = 0i64;
        let mut incoming = BTreeMap::new();
        let viable = team.iter().all(|&(ship, hull)| {
            total_hp += i64::from(ship.hp);
            let mut pressure = 0i64;
            for (at, r, rate) in batteries(view, profiles, hull, false) {
                if distance_sq(at, ship.cell) > (r + 1).pow(2) {
                    continue;
                }
                pressure = pressure.saturating_add(rate);
                let worst = incoming.entry(at).or_insert(0);
                *worst = rate.max(*worst);
            }
            exposed |= pressure > 0;
            pressure.saturating_mul(frames + 60) < i64::from(ship.hp) * 800
        }) && incoming
            .values()
            .copied()
            .sum::<i64>()
            .saturating_mul(frames + 60)
            < total_hp * 300;
        if !viable || !exposed && !target.naval_factory {
            continue;
        }
        let rank = (
            threat && frames <= 150,
            target.naval_factory,
            aimed,
            std::cmp::Reverse(frames),
            std::cmp::Reverse(enemy.id),
        );
        bids.push((rank, enemy, team));
    }
    bids.sort_by_key(|b| std::cmp::Reverse(b.0));
    for (_, enemy, team) in bids {
        // The original damage estimate is no longer valid if another
        // exchange has claimed any of these guns.
        if team.iter().any(|(ship, _)| orders.held(ship.id)) {
            continue;
        }
        for (ship, _) in team {
            orders.attack(state, &[ship], enemy);
            orders.hold(ship.id);
        }
    }
}

// A missile carrier's launch radius is not a continuous direct-fire arc.
// Commit one nearby group together. Real projectiles, repairs and rescue
// have already had their turn. Torpedo escorts still contest the approach.
pub(super) fn close_on_launcher(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &[&Own],
) {
    let mut raids = Vec::new();
    for site in view
        .contacts()
        .filter(|e| e.kind == Kind::Naval && !e.invulnerable && e.hp > 0)
    {
        let Some(p) = profiles.get(site.type_id).filter(|p| escorts::battery(p)) else {
            continue;
        };
        let mut team = vec![];
        let mut defenders = BTreeSet::new();
        let mut committed = 0;
        for &u in fleet {
            if !free_ship(orders, u)
                || sim.entities().parasite(u.id).eater().is_some()
                || evading(state, u, view.frame)
                || distance_sq(u.cell, site.cell) > 32 * 32
            {
                continue;
            }
            let Some(hull) = profiles.get(u.type_id) else {
                continue;
            };
            if !counterbattery::specialist(hull)
                || !counterbattery::hunter(hull, p)
                || hull.parasite
                || u.hp <= hull.hp / 3
                || is_wave(sim, rules, u.type_id, u.id)
                || !counterbattery::same_sea(sim, u.cell, site.cell)
                || !weapon_between(sim, rules, site.id, u.id)
                    .is_some_and(|w| w.spawner && !w.never_use)
                || recovering_wing(sim, u.id)
            {
                continue;
            }
            let Some(weapon) = selected_weapon(sim, rules, u, site)
                .filter(|g| !g.never_use && !g.spawner && g.range_leptons >= 256 && g.damage > 0)
            else {
                continue;
            };
            let range = (weapon.range_leptons / 256 - 1).clamp(1, 24);
            let at = if distance_sq(u.cell, site.cell) <= range * range {
                u.cell
            } else {
                approach_cell(u.cell, site.cell, range)
            };
            if !safe_course(u.cell, at, &firing_arcs(view, profiles, hull, true), |c| {
                counterbattery::same_sea(sim, u.cell, c)
            }) {
                continue;
            }
            let mut engaged = false;
            for e in view
                .contacts()
                .filter(|e| e.kind == Kind::Naval && e.id != site.id && e.hp > 0)
            {
                let Some(q) = profiles.get(e.type_id) else {
                    continue;
                };
                if q.rate_vs(hull) <= 0
                    || distance_to_way_sq(e.cell, u.cell, at)
                        > (q.ground_range.clamp(1, 32) + 3).pow(2)
                    || !counterbattery::same_sea(sim, u.cell, e.cell)
                {
                    continue;
                }
                let Some(w) =
                    weapon_between(sim, rules, e.id, u.id).filter(|w| !w.never_use && !w.spawner)
                else {
                    continue;
                };
                let reach = (w.range_leptons / 256).clamp(1, 32);
                if distance_to_way_sq(e.cell, u.cell, at) <= (reach + 3).pow(2) {
                    defenders.insert(e.id);
                    engaged |= distance_sq(u.cell, e.cell) <= reach.pow(2)
                        && (q.parasite
                            || e.invulnerable
                            || sim
                                .entities()
                                .attack_target_of(u.id)
                                .and_then(|a| a.object_id())
                                == Some(e.id));
                }
            }
            if engaged {
                continue;
            }
            if sim
                .entities()
                .attack_target_of(u.id)
                .and_then(|a| a.object_id())
                == Some(site.id)
                || state.orders.get(&u.id).is_some_and(|o| {
                    o.kind == ATTACK
                        && o.target == site.id
                        && view.frame.saturating_sub(o.frame) < 120
                })
            {
                committed += 1;
            }
            team.push(u);
        }
        if (team.len() < 2 && committed == 0)
            || team.len() <= defenders.len() * 2
            || crate::sim::commander_bridge::strike_sheltered(sim, rules, site.id)
        {
            continue;
        }
        raids.push((
            (
                std::cmp::Reverse(committed),
                defenders.len(),
                site.hp,
                site.id,
            ),
            site,
            team,
        ));
    }
    raids.sort_by_key(|x| x.0);
    for (_, site, team) in raids {
        if team.iter().any(|s| orders.held(s.id)) {
            continue;
        }
        for s in team {
            if !clear_shot(sim, rules, view, profiles, state, orders, s, site) {
                orders.attack(state, &[s], site);
            }
            orders.hold(s.id);
        }
    }
}

fn is_wave(sim: &Simulation, rules: &RuleSet, ty: InternedId, id: u64) -> bool {
    sim.interner()
        .object_type(ty, rules)
        .and_then(|t| sonar::wave(t, rules, sim.entities().get(id)?.veterancy.rank()))
        .is_some()
}

fn free_ship(orders: &Orders<'_>, u: &Own) -> bool {
    !u.docked
        && !orders.held(u.id)
        && !matches!(u.mission, Some(MissionType::Enter | MissionType::Unload))
}

// Defend the screen between volleys, including the short interval when
// contact was lost. A remembered cell can steer a ship, never lock a target.
pub(super) fn guard_screen(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    let tracks: Vec<_> = memory
        .objects
        .values()
        .filter_map(|o| {
            let gun = profiles.get(o.type_id)?;
            (gun.underwater
                && gun.naval
                && o.hp > 0
                && !o.lost
                && view.enemies.contains(&o.owner)
                && view.frame.saturating_sub(o.seen) <= 270)
                .then_some((o.cell, gun))
        })
        .collect();
    if tracks.is_empty() {
        return;
    }
    for u in view
        .army()
        .filter(|u| u.kind == Kind::Naval && !u.invulnerable)
    {
        let Some(hull) = profiles.get(u.type_id) else {
            continue;
        };
        if !free_ship(orders, u) || hull.speed <= 0 || !hull.hits_air() || hull.hits_submerged {
            continue;
        }
        let mut arcs: Vec<_> = tracks
            .iter()
            .filter_map(|&(at, gun)| {
                let r = gun.damaging_range[hull.armor].clamp(1, 32) + 3;
                (gun.rate_vs(hull) > 0
                    && distance_sq(u.cell, at) <= (r + 5).pow(2)
                    && counterbattery::same_sea(sim, u.cell, at))
                .then_some((at, r))
            })
            .collect();
        if arcs.is_empty() {
            continue;
        }
        if evading(state, u, view.frame) {
            orders.hold(u.id);
            continue;
        }
        let wet =
            |at| counterbattery::same_sea(sim, u.cell, at) && !orders.blocks_ground_cell(at, false);
        if !clear_water(u.cell, &arcs) {
            arcs.extend(firing_arcs(view, profiles, hull, true));
            if let Some(to) = exit_course(u.cell, &arcs, wet) {
                break_away(orders, state, u, to);
                orders.hold(u.id);
                continue;
            }
        }
        // Keep firing at aircraft from the edge. Do not sail back on a
        // patrol or pursuit while the last torpedo lane is still fresh.
        if let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) = sim
            .entities()
            .get(u.id)
            .and_then(|e| e.navigation.nav_com())
            && !safe_course(u.cell, (rx, ry), &arcs, |_| true)
        {
            orders.push([Command::Stop { entity_id: u.id }]);
            state.orders.remove(&u.id);
        }
        if let Some(e) = view
            .contacts()
            .filter(|e| {
                e.kind == Kind::Air
                    && !e.invulnerable
                    && profiles.get(e.type_id).is_some_and(|q| hull.rate_vs(q) > 0)
                    && distance_sq(e.cell, u.cell) <= hull.air_range.clamp(0, 64).pow(2)
            })
            .min_by_key(|e| (distance_sq(e.cell, u.cell), e.hp, e.id))
        {
            orders.attack(state, &[u], e);
        }
        orders.hold(u.id);
    }
}

// A wave can rescue or pierce several hulls. Do not spend it trading
// head-on with healthy torpedo boats. A surface gun can hit the origin
// by firing at water, even when it cannot acquire a submerged object.
pub(super) fn support(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &[&Own],
) {
    for &s in fleet {
        if !free_ship(orders, s)
            || evading(state, s, view.frame)
            || sim.entities().parasite(s.id).eater().is_some()
        {
            continue;
        }
        let Some(hull) = profiles.get(s.type_id) else {
            continue;
        };
        let sonic = is_wave(sim, rules, s.type_id, s.id);
        if !sonic && !hull.parasite {
            continue;
        }
        let mut danger = Vec::new();
        let mut targets = Vec::new();
        for e in view
            .contacts()
            .filter(|e| e.hp > 0 && distance_sq(s.cell, e.cell) <= 32 * 32)
        {
            let Some(p) = profiles.get(e.type_id) else {
                continue;
            };
            if e.kind != Kind::Naval && !p.naval_factory {
                continue;
            }
            let d = distance_sq(s.cell, e.cell);
            let weak = e.hp <= p.hp / 5 && !e.invulnerable;
            let rescue = is_wave(sim, rules, e.type_id, e.id);
            if hull.parasite {
                if rescue {
                    danger.push((e.cell, p.ground_range.clamp(1, 32) + 3));
                }
            } else if !weak && p.rate_vs(hull) > 0 {
                // A dual-role launcher can select torpedoes against a
                // submerged target. Use that weapon's range, not the
                // range of the missiles it fires at a base.
                let return_fire = weapon_between(sim, rules, e.id, s.id);
                if !return_fire.is_some_and(|w| w.spawner) {
                    let r = return_fire
                        .filter(|w| w.range_leptons > 0)
                        .map_or(p.damaging_range[hull.armor], |w| w.range_leptons / 256);
                    danger.push((e.cell, r.clamp(1, 32) + 2));
                }
            }
            if e.invulnerable
                || !sonic && p.naval_factory
                || d > 18 * 18
                || hull.rate_vs(p) <= 0
                || crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
                || (!p.naval_factory && !counterbattery::same_sea(sim, s.cell, e.cell))
            {
                continue;
            }
            let Some(gun) = selected_weapon(sim, rules, s, e).filter(|w| !w.never_use) else {
                continue;
            };
            let reach = (gun.range_leptons / 256).clamp(1, 32);
            if sonic && !weak && p.rate_vs(hull) > 0 && !p.naval_factory {
                continue;
            }
            if hull.parasite && !rescue && !weak && p.underwater {
                continue;
            }
            let at = if d <= reach.pow(2) {
                s.cell
            } else {
                approach_cell(s.cell, e.cell, reach)
            };
            if !s.invulnerable && shore_blocked(view, profiles, hull, s.cell, at) {
                continue;
            }
            // Work from outside the opposing surface gun's range. Do not
            // expect stealth to absorb direct splash fire from that gun.
            if sonic
                && !weak
                && p.hits_ships
                && !escorts::battery(p)
                && p.vs_ground[hull.armor] > 0
                && !s.invulnerable
            {
                let r = p.damaging_range[hull.armor].clamp(1, 32);
                danger.push((e.cell, r));
                if r >= reach {
                    continue;
                }
            }
            let active = sim
                .entities()
                .attack_target_of(s.id)
                .and_then(|t| t.object_id())
                == Some(e.id);
            targets.push((
                (
                    !active,
                    !weak,
                    !escorts::battery(p),
                    !p.naval_factory,
                    d,
                    e.id,
                ),
                e,
                at,
                rescue,
            ));
        }
        let best = targets
            .into_iter()
            .filter(|&(_, e, at, rescue)| {
                if s.invulnerable {
                    return true;
                }
                if hull.parasite && rescue {
                    return danger
                        .iter()
                        .all(|&(c, r)| c == e.cell || distance_sq(c, e.cell) > r * r);
                }
                clear_water(at, &danger)
                    && safe_course(s.cell, at, &danger, |c| {
                        counterbattery::same_sea(sim, s.cell, c)
                    })
            })
            .min_by_key(|t| t.0);
        if let Some((_, e, at, _)) = best {
            // Preserve the existing penetrating shot through a building
            // or several targets when the firing position is safe.
            if sonic && at == s.cell {
                let mut ray = vec![s];
                sonar::direct(sim, rules, view, profiles, state, orders, &mut ray, false);
                if ray.is_empty() {
                    orders.hold(s.id);
                    continue;
                }
            }
            orders.attack(state, &[s], e);
            orders.hold(s.id);
        } else if !s.invulnerable && !danger.is_empty() {
            if !clear_water(s.cell, &danger) {
                danger.extend(firing_arcs(view, profiles, hull, true));
                if let Some(to) = exit_course(s.cell, &danger, |at| {
                    counterbattery::same_sea(sim, s.cell, at)
                        && !orders.blocks_ground_cell(at, false)
                }) {
                    break_away(orders, state, s, to);
                    orders.hold(s.id);
                }
            } else if danger
                .iter()
                .any(|&(at, r)| distance_sq(s.cell, at) <= (r + 6).pow(2))
            {
                let pursuit = sim
                    .entities()
                    .attack_target_of(s.id)
                    .and_then(|t| t.object_id())
                    .and_then(|i| view.contact(i));
                if pursuit.is_some_and(|e| !clear_water(e.cell, &danger))
                    || sim.entities().get(s.id).is_some_and(|x| {
                        matches!(x.navigation.nav_com(),
                        Some(crate::sim::components::NavTargetRef::Cell {rx,ry})
                        if !safe_course(s.cell,(rx,ry),&danger,|_|true))
                    })
                {
                    orders.push([Command::Stop { entity_id: s.id }]);
                    state.orders.remove(&s.id);
                }
                orders.hold(s.id);
            }
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn fleet_roles_follow_the_live_weapons_and_recent_contacts() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::vera_commander::view::Remembered;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_water_arena(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let mut friend = |name, x, y| {
        let id = sim.spawn_object(name, "Americans", x, y, 0, rules).unwrap();
        Own {
            type_id: sim.interner().get(name).unwrap(),
            kind: Kind::Naval,
            hp: 500,
            mission: Some(MissionType::AreaGuard),
            ..engineer_at(id, (x, y))
        }
    };
    let fleet = vec![
        friend("DEST", 38, 50),
        friend("DEST", 38, 52),
        friend("DLPH", 49, 49),
        friend("AEGIS", 50, 54),
    ];
    let mut enemy = |name, x, y| {
        let id = sim.spawn_object(name, "Russians", x, y, 0, rules).unwrap();
        Seen {
            id,
            cell: (x, y),
            type_id: sim.interner().get(name).unwrap(),
            kind: Kind::Naval,
            hp: 600,
            owner: sim.interner().get("Russians").unwrap(),
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        }
    };
    let launcher = enemy("DRED", 63, 51);
    let sub = enemy("SUB", 51, 50);
    let profiles = Profiles::new(sim.interner(), rules);
    let mut view = huts_view(1000, fleet, vec![]);
    view.enemies = vec![sub.owner];
    view.owner = sim.interner().get("Americans").unwrap();
    let check = |v: &View| {
        let team = v.own.iter().collect::<Vec<_>>();
        let mut state = ArmyState::default();
        let mut orders = Orders::new(v.owner, 0, v.frame);
        close_on_launcher(&sim, rules, v, &profiles, &mut state, &mut orders, &team);
        support(&sim, rules, v, &profiles, &mut state, &mut orders, &team);
        (0..team.len())
            .map(|i| state.orders.get(&team[i].id).map(|o| (o.kind, o.target)))
            .collect::<Vec<_>>()
    };
    view.seen = vec![launcher.clone()];
    let attack = Some((ATTACK, launcher.id));
    assert_eq!(check(&view), vec![attack, attack, attack, None]);
    view.seen.push(sub.clone());
    let blocked = check(&view);
    assert_eq!(blocked[0], None);
    assert_eq!(blocked[1], None);
    assert_ne!(blocked[2], attack);
    assert!(blocked[2].is_some());
    view.seen.clear();
    let mut memory = Memory::default();
    memory.objects.insert(
        sub.id,
        Remembered {
            cell: sub.cell,
            type_id: sub.type_id,
            owner: sub.owner,
            hp: 600,
            building: false,
            seen: 900,
            lost: false,
            cargo: vec![],
        },
    );
    for (frame, escape) in [(1000, true), (1300, false)] {
        view.frame = frame;
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 0, frame);
        guard_screen(&sim, &view, &memory, &profiles, &mut state, &mut orders);
        assert_eq!(orders.held(view.own[3].id), escape);
        assert_eq!(state.orders.contains_key(&view.own[3].id), escape);
        assert!(!orders.held(view.own[0].id));
    }
}
