//! A ship with both torpedoes and a shore launcher has two different
//! engagement envelopes. Never use the longest one for both targets.
use super::*;

pub(super) fn in_range(weapon: Option<&crate::rules::weapon_type::WeaponType>,
    ship: &Own, enemy: &Seen) -> bool {
    let Some(weapon) = weapon else {
        return false;
    };
    let d = i64::from(distance_sq(ship.cell, enemy.cell)) * 256 * 256;
    weapon.range_leptons > 0
        && !weapon.never_use
        && d <= i64::from(weapon.range_leptons).pow(2)
        && d >= i64::from(weapon.minimum_range_leptons.max(0)).pow(2)
}

// A hull capable of diving is not necessarily submerged now.
// Keep the type profile intact for production and threat estimates.
fn surface_window(gun: &Profile, target: &Profile, submerged: bool) -> bool {
    target.underwater && !submerged && !gun.hits_submerged && gun.hits_ships && !gun.only_submerged
}

fn clearer_lane(
    sim: &Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    view: &View,
    profiles: &Profiles,
    grid: &formation::Bombardment,
    ship: &Own,
    goal: (u16, u16),
    weapon: &crate::rules::weapon_type::WeaponType,
) -> Option<(u16, u16)> {
    let current = grid.exposure(ship.cell, goal);
    if current < 3 {
        return None;
    }
    let reach = reach_of(sim, profiles, ship)?;
    let range = (weapon.range_leptons / 256).clamp(1, 64);
    let min = ((weapon.minimum_range_leptons.max(0) + 255) / 256).min(64);
    let mut best = None;
    for r in [3i16, 6, 9] {
        for (dx, dy) in [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)] {
            let (Some(x), Some(y)) =
                (ship.cell.0.checked_add_signed(r * dx), ship.cell.1.checked_add_signed(r * dy))
            else {
                continue;
            };
            let at = (x, y);
            let d = distance_sq(at, goal);
            if d > range * range || d < min * min || d < distance_sq(ship.cell, goal) / 2 {
                continue;
            }
            let risk = grid.exposure(at, goal);
            let key = (risk, distance_sq(ship.cell, at), at);
            if risk * 2 > current
                || best.is_some_and(|old| old <= key)
                || !reaches(sim, reach, at, 0)
                || !strikes::safe_post(sim, rules, view, profiles, ship, at)
            {
                continue;
            }
            best = Some(key);
        }
    }
    best.map(|(_, _, at)| at)
}

pub(super) fn engage(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &[&Own],
) {
    use crate::sim::ai_tower_caps::SIEGE_RANGE;
    use crate::sim::spawn_manager::SpawnSlotState;
    let mut sites = None;
    for &ship in fleet {
        if ship.docked
            || orders.held(ship.id)
            || matches!(ship.mission, Some(MissionType::Enter | MissionType::Unload))
        {
            continue;
        }
        let Some(gun) = profiles
            .get(ship.type_id)
            .filter(|p| p.hits_ships && !p.hits_air() && p.ground_range >= SIEGE_RANGE)
        else {
            continue;
        };
        let ready = sim.spawn_manager(ship.id).is_none_or(|wing| {
            !wing.slots().is_empty()
                && wing
                    .slots()
                    .iter()
                    .all(|s| s.state() == SpawnSlotState::ReadyDocked)
        });
        let current = sim
            .entities()
            .attack_target_of(ship.id)
            .and_then(|t| t.object_id());
        // A launcher partway through a volley is not a reinforcement.
        // Keep a legal shore shot until the victim leaves range or fire
        // stops making progress. A ship in torpedo range still wins.
        let aim = current.or_else(|| {
            state
                .orders
                .get(&ship.id)
                .filter(|o| o.kind == ATTACK && view.frame.saturating_sub(o.frame) <= 90)
                .map(|o| o.target)
        });
        let shore = aim.and_then(|id| view.contact(id)).filter(|e| {
            matches!(e.kind, Kind::Vehicle | Kind::Infantry | Kind::Harvester)
                && !e.invulnerable
                && e.hp > 0
                && !crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
                && in_range(strikes::selected_weapon(sim, rules, ship, e), ship, e)
        });
        let missed = shore.is_some_and(|e| {
            let Some(w) = strikes::selected_weapon(sim, rules, ship, e) else {
                return true;
            };
            let history = state
                .torpedo_watch
                .entry(ship.id)
                .or_insert((e.id, e.hp, view.frame));
            strikes::stalled_shot(history, e.id, e.hp, view.frame, w.rof)
        });
        if missed && let Some(e) = shore
            && strikes::selected_weapon(sim, rules, ship, e).is_some_and(|w| w.spawner)
        {
            // The retry delay is not time spent firing at this target.
            state.torpedo_watch.remove(&ship.id);
            formation::reserve_sortie(state, e.id, view.frame);
        }
        // Shore troops enter range before the buildings behind them.
        // Leave the ship available to the approach and salvo planners
        // while a useful site is within half a range beyond this salvo.
        let approaching = sim.spawn_manager(ship.id).is_some() && view.seen.iter().any(|e| {
            let reach = gun.ground_range.clamp(1, 64);
            e.kind.building() && !e.invulnerable && e.hp > 0
                && distance_sq(ship.cell, e.cell) <= (reach + reach / 2).pow(2)
                && profiles.get(e.type_id).is_some_and(|p|
                    !p.is_wall && !p.is_insignificant && gun.rate_vs(p) > 0)
                && strikes::selected_weapon(sim, rules, ship, e).is_some_and(|w| w.spawner && !w.never_use)
        });
        let between_salvos = sim.spawn_manager(ship.id).is_none_or(|wing| {
            !wing.slots().iter().any(|s| matches!(s.state(),
                SpawnSlotState::KamikazeWait | SpawnSlotState::InFlight | SpawnSlotState::Attacking))
        });
        // Allow the ship that claimed a fallback shot to turn and fire.
        // Once it has launched, do not let the engine repeat the attack.
        let winding_up = ready && state.orders.get(&ship.id).is_some_and(|o| {
            o.kind == ATTACK && Some(o.target) == aim && view.frame.saturating_sub(o.frame) <= 90
        });
        let abandon = between_salvos && shore.is_some_and(|e| {
            strikes::selected_weapon(sim, rules, ship, e).is_some_and(|w| w.spawner)
                && (approaching || (!winding_up && !formation::mobile_sortie_ok(sim.entities(), state, e, view.frame)))
        });
        // An incidental shore shot must not restart a failed attack
        // one tick after the fleet resumes assembly. Finish a live
        // salvo and take nearby naval contacts even while forming.
        let forming = state.naval_waves.iter().any(|wave| {
            wave.stations.get(&ship.id).is_some_and(|&at| distance_sq(ship.cell, at) > 3 * 3)
        });
        let best = view
            .contacts()
            .filter_map(|e| {
                let d = distance_sq(ship.cell, e.cell);
                if e.invulnerable
                    || e.hp <= 0
                    || d > gun.ground_range.min(64).pow(2)
                    || (missed && aim == Some(e.id))
                    || !orders.needs_fire(e)
                {
                    return None;
                }
                let naval = e.kind == Kind::Naval;
                if !naval
                    && (!ready
                        || (forming && (ship.mission == Some(MissionType::Move) || aim != Some(e.id)))
                        || !(e.kind.building()
                            || matches!(e.kind, Kind::Vehicle | Kind::Infantry | Kind::Harvester)))
                {
                    return None;
                }
                let target = profiles.get(e.type_id)?;
                let mut exposed;
                let target = if naval && target.underwater && surface_window(gun, target,
                    sim.entities().cloak(e.id).is_some_and(|c| c.state() != 0)) {
                    if !ready { return None; }
                    exposed = target.clone();
                    exposed.underwater = false;
                    &exposed
                } else { target };
                let weapon = strikes::selected_weapon(sim, rules, ship, e)?;
                let site = e.kind.building();
                if target.flies
                    || (site && (target.is_wall || target.is_insignificant))
                    || (!naval && !site && weapon.spawner
                        && (approaching || !formation::mobile_sortie_ok(sim.entities(), state, e, view.frame)))
                    || (naval
                        && (!counterbattery::hunter(gun, target)
                            || !counterbattery::same_sea(sim, ship.cell, e.cell)))
                    || crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
                    || !in_range(Some(weapon), ship, e)
                {
                    return None;
                }
                let mut hit = objective::damage_in_reach(sim, ship, gun, e, target, d);
                if hit <= 0 {
                    return None;
                }
                // Screen strength ranks sites against sites. An exposed
                // infantryman must never beat a legal shot at a factory.
                let covered = !naval && weapon.spawner
                    && view.contacts().any(|a| {
                        profiles.get(a.type_id).is_some_and(|aa| {
                            aa.hits_air()
                                && distance_sq(e.cell, a.cell)
                                    <= (aa.air_range.clamp(1, 64) + 2).pow(2)
                        })
                    });
                let tier = if naval && target.rate_vs(gun) > 0 {
                    0
                } else if naval {
                    1
                } else if site {
                    2
                } else {
                    3
                };
                let worth = if site {
                    let grid = sites.get_or_insert_with(|| formation::Bombardment::read(view, profiles));
                    let exposure = if weapon.spawner {
                        if let Some(ty) = sim.interner().object_type(ship.type_id, rules) {
                            hit = super::super::model::sortie_damage(ty, rules, target.armor, d).unwrap_or(hit);
                        }
                        grid.exposure(ship.cell, e.cell)
                    } else { 0 };
                    let score = formation::Bombardment::return_on_fire(
                        grid.worth(e.owner, target, covered), orders.remaining_hp(e), hit, exposure,
                    );
                    // Make small changes in estimated damage insufficient
                    // to pull a launcher off its current building.
                    if current == Some(e.id) { score + score / 4 } else { score }
                } else {
                    0
                };
                Some((
                    (
                        tier,
                        covered && !site,
                        std::cmp::Reverse(worth),
                        current != Some(e.id),
                        orders.remaining_hp(e) > hit,
                        std::cmp::Reverse(target.cost),
                        d,
                        e.id,
                    ),
                    e,
                    hit,
                    !naval && !site && weapon.spawner,
                ))
            })
            .min_by_key(|entry| entry.0);
        if let Some((_, enemy, hit, fallback)) = best {
            // A short lateral move can take a missile out of an AA
            // corridor. Never break a live salvo, chase a moving target
            // or sail into a surface gun just to improve the angle.
            if enemy.kind.building() && current != Some(enemy.id) && between_salvos
                && !forming
                && let Some(grid) = &sites
                && let Some(weapon) = strikes::selected_weapon(sim, rules, ship, enemy).filter(|w| w.spawner)
                && let Some(at) = clearer_lane(sim, rules, view, profiles, grid, ship, enemy.cell, weapon)
            {
                orders.move_to_exact(state, ship, at);
            } else if !strikes::clear_shot(sim, rules, view, profiles, state, orders, ship, enemy) {
                orders.assign_damage(enemy, hit);
                orders.attack(state, &[ship], enemy);
                if fallback && state.orders.get(&ship.id).is_some_and(|o|
                    o.kind == ATTACK && o.target == enemy.id) {
                    formation::reserve_sortie(state, enemy.id, view.frame);
                }
            }
            orders.hold(ship.id);
        } else if abandon {
            // A live engine attack can otherwise repeat on its own.
            if current == aim && ship.mission == Some(MissionType::Attack) {
                orders.push([Command::Stop { entity_id: ship.id }]);
                state.orders.remove(&ship.id);
            }
        } else if !missed && shore.is_some() {
            orders.hold(ship.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_dual_role_hull_uses_torpedoes_in_passing_and_missiles_ashore() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        96,
        (32..55).flat_map(|x| (32..70).map(move |y| (x, y))),
    );
    let id = sim
        .spawn_object("BSUB", "Russians", 46, 46, 0, rules)
        .unwrap();
    let cruiser = sim
        .spawn_object("AEGIS", "Americans", 49, 46, 0, rules)
        .unwrap();
    let tank = sim
        .spawn_object("MTNK", "Americans", 57, 46, 0, rules)
        .unwrap();
    let factory = sim.spawn_object("GAWEAP", "Americans", 58, 47, 0, rules).unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name: &str| sim.interner().get(name).unwrap();
    let mut launcher = profiles.get(key("DRED")).unwrap().clone();
    let mut contact = profiles.get(key("BSUB")).unwrap().clone();
    assert!(!surface_window(&launcher, &contact, true));
    assert!(surface_window(&launcher, &contact, false));
    launcher.hits_ships = false;
    assert!(!surface_window(&launcher, &contact, false));
    launcher.hits_ships = true;
    contact.underwater = false;
    assert!(!surface_window(&launcher, &contact, false));
    let ship = Own {
        type_id: key("BSUB"),
        kind: Kind::Naval,
        ..engineer_at(id, (46, 46))
    };
    let mut view = huts_view(1000, vec![ship.clone()], vec![]);
    view.owner = key("Russians");
    let enemy = |id, name, kind, x| Seen {
        id,
        type_id: key(name),
        kind,
        owner: key("Americans"),
        hp: 300,
        cell: (x, 46),
        cargo: vec![],
        invulnerable: false,
        on_bridge: false,
    };
    view.seen = vec![
        enemy(cruiser, "AEGIS", Kind::Naval, 49),
        enemy(tank, "MTNK", Kind::Vehicle, 57),
    ];
    let target = |view: &View| {
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 0, view.frame);
        engage(
            &sim,
            rules,
            view,
            &profiles,
            &mut state,
            &mut orders,
            &[&ship],
        );
        state.orders.get(&id).map(|o| (o.kind, o.target))
    };
    assert_eq!(target(&view), Some((ATTACK, cruiser)));
    // The factory sits behind AA. The tank is exposed on the opposite
    // shore. Even a safe shot at the tank cannot displace the factory.
    view.seen[1].cell = (46, 35);
    view.seen.push(Seen { cell: (58, 47), ..enemy(factory, "GAWEAP", Kind::Building, 58) });
    view.seen.push(enemy(99999, "NASAM", Kind::Defense, 65));
    assert_eq!(target(&view), Some((ATTACK, cruiser)));
    view.seen[0].cell = (33, 46);
    assert_eq!(target(&view), Some((ATTACK, factory)));
    view.seen.truncate(3);
    // A battery near the launch point covers the initial line but not
    // the goal. Keep the alternate station in connected, in-range water.
    let mut off_axis = huts_view(1000, vec![ship.clone()], vec![]);
    off_axis.owner = key("Russians");
    off_axis.seen = vec![Seen { cell: (44, 49), ..enemy(99999, "NASAM", Kind::Defense, 44) }];
    let grid = formation::Bombardment::read(&off_axis, &profiles);
    let weapon = strikes::selected_weapon(&sim, rules, &ship, &view.seen[2]).unwrap();
    let goal = view.seen[2].cell;
    let lane = clearer_lane(&sim, rules, &off_axis, &profiles, &grid, &ship, goal, weapon).unwrap();
    assert!(grid.exposure(lane, goal) * 2 <= grid.exposure(ship.cell, goal));
    assert!(in_range(Some(weapon), &Own {cell: lane, ..ship.clone()}, &view.seen[2]));
    view.seen[2].invulnerable = true;
    assert_eq!(target(&view), Some((ATTACK, tank)));
    view.seen[2].invulnerable = false;
    let reach = profiles.get(ship.type_id).unwrap().ground_range;
    view.seen[2].cell = (46 + reach as u16 + 2, 46);
    assert_eq!(target(&view), None, "leave the ship free to close on the factory");
    view.seen.truncate(2);
    view.seen[0].cell = (49, 46);
    view.seen[1].cell = (57, 46);
    let gathering = |view: &View| {
        let mut state = ArmyState::default();
        state.naval_waves.push(crate::sim::commander_state::NavalWave {
            ships: vec![id],
            stations: [(id, (34, 46))].into(),
            ..Default::default()
        });
        let mut orders = Orders::new(view.owner, 0, view.frame);
        engage(&sim, rules, view, &profiles, &mut state, &mut orders, &[&ship]);
        state.orders.get(&id).map(|o| (o.kind, o.target))
    };
    assert_eq!(gathering(&view), Some((ATTACK, cruiser)));
    view.seen[0].cell = (33, 46);
    assert!(!in_range(strikes::selected_weapon(&sim, rules, &ship, &view.seen[0]), &ship, &view.seen[0]));
    assert_eq!(target(&view), Some((ATTACK, tank)));
    assert_eq!(gathering(&view), None);
    let mut trial = ArmyState::default();
    let mut first = Orders::new(view.owner, 0, view.frame);
    engage(&sim, rules, &view, &profiles, &mut trial, &mut first, &[&ship]);
    assert_eq!(trial.orders[&id].target, tank);
    trial.orders.clear();
    let mut second = Orders::new(view.owner, 0, view.frame);
    engage(&sim, rules, &view, &profiles, &mut trial, &mut second, &[&ship]);
    assert!(trial.orders.is_empty(), "an interrupted probe still counts for the fleet");
    view.seen[0].cell = (53, 53);
    assert!(!in_range(strikes::selected_weapon(&sim, rules, &ship, &view.seen[0]), &ship, &view.seen[0]));
    assert_eq!(target(&view), Some((ATTACK, tank)));
    view.seen[0].cell = (33, 46);
    view.seen[1].invulnerable = true;
    assert_eq!(target(&view), None);
    view.seen[1].invulnerable = false;
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(id)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(tank)));
    let mut state = ArmyState::default();
    for (frame, expected) in [(1000, true), (1030, true), (3000, false)] {
        view.frame = frame;
        let mut orders = Orders::new(view.owner, 0, frame);
        orders.assign_damage(&view.seen[1], 500);
        engage(
            &sim,
            rules,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &[&ship],
        );
        assert_eq!(orders.held(ship.id), expected, "at {frame}");
    }
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(id)
        .unwrap()
        .set_for_test(None);
    let mut retry = Orders::new(view.owner, 0, 3030);
    view.frame = 3030;
    engage(&sim, rules, &view, &profiles, &mut state, &mut retry, &[&ship]);
    assert!(!retry.held(id), "do not restart an ineffective sortie");
    state.orders.insert(
        id,
        LastOrder {
            kind: ATTACK,
            target: tank,
            frame: 5100,
        },
    );
    for (frame, expected) in [(5130, true), (5300, false)] {
        view.frame = frame;
        let mut orders = Orders::new(view.owner, 0, frame);
        orders.assign_damage(&view.seen[1], 500);
        engage(
            &sim,
            rules,
            &view,
            &profiles,
            &mut state,
            &mut orders,
            &[&ship],
        );
        assert_eq!(orders.held(ship.id), expected, "lost contact at {frame}");
    }
    sim.entities_mut_for_test().mission_mut_for_test(tank).unwrap()
        .set_current_for_test(crate::sim::mission::MissionId::from_known(MissionType::Move), 0);
    let mut moving = Orders::new(view.owner, 0, view.frame);
    engage(&sim, rules, &view, &profiles, &mut state, &mut moving, &[&ship]);
    assert!(!moving.held(id), "do not shoot during a pause between movement steps");
}
