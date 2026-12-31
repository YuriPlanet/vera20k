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
                    sim.entities().get(e.id)?.cloak().is_some_and(|c| c.state() != 0)) {
                    if !ready { return None; }
                    exposed = target.clone();
                    exposed.underwater = false;
                    &exposed
                } else { target };
                if target.flies
                    || (naval
                        && (!counterbattery::hunter(gun, target)
                            || !counterbattery::same_sea(sim, ship.cell, e.cell)))
                    || crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
                    || !in_range(strikes::selected_weapon(sim, rules, ship, e), ship, e)
                {
                    return None;
                }
                let hit = objective::damage_in_reach(sim, ship, gun, e, target, d);
                if hit <= 0 {
                    return None;
                }
                // Only a spawned payload has to cross the AA screen.
                // Prefer an opening, but a fully armed group can also
                // strike a defended vehicle or the AA unit itself.
                let covered = !naval
                    && strikes::selected_weapon(sim, rules, ship, e)?.spawner
                    && view.contacts().any(|a| {
                        profiles.get(a.type_id).is_some_and(|aa| {
                            aa.hits_air()
                                && distance_sq(e.cell, a.cell)
                                    <= (aa.air_range.clamp(1, 64) + 2).pow(2)
                        })
                    });
                let threat = target.rate_vs(gun) > 0;
                let tier = if naval && threat {
                    0
                } else if naval {
                    1
                } else if target.construction_yard || target.factory.is_some() || threat {
                    2
                } else if e.kind.building() {
                    3
                } else {
                    4
                };
                Some((
                    (
                        covered,
                        tier,
                        current != Some(e.id),
                        orders.remaining_hp(e) > hit,
                        std::cmp::Reverse(target.cost),
                        d,
                        e.id,
                    ),
                    e,
                    hit,
                ))
            })
            .min_by_key(|entry| entry.0);
        if let Some((_, enemy, hit)) = best {
            if !strikes::clear_shot(sim, rules, view, profiles, state, orders, ship, enemy) {
                orders.assign_damage(enemy, hit);
                orders.attack(state, &[ship], enemy);
            }
            orders.hold(ship.id);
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
    state.orders.insert(
        id,
        LastOrder {
            kind: ATTACK,
            target: tank,
            frame: 3100,
        },
    );
    for (frame, expected) in [(3130, true), (3300, false)] {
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
}
