//! Intercept the launcher as well as its incoming payload.
use super::*;

pub(crate) fn same_sea(sim: &Simulation, from: (u16, u16), to: (u16, u16)) -> bool {
    reachable_near(sim, MovementZone::Water, from, to, 0).is_some()
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_nearby_boomer_across_a_strip_of_land_is_unreachable() {
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = rival_arena_with_size(rules, 7, 64);
    flood(
        &mut sim,
        rules,
        64,
        (0..64).flat_map(|y| (0..64).filter(|&x| x != 32 && x != 33).map(move |x| (x, y))),
    );
    assert!(same_sea(&sim, (31, 24), (27, 24)));
    assert!(!same_sea(&sim, (31, 24), (34, 24)));
}

pub(crate) fn threatens(e: &Seen, view: &View, profiles: &Profiles) -> bool {
    urgency(e, view, profiles) > 0
}

// Leave time for a surface intercept. Distinguish approaching ships from
// launchers already in range of a yard, instead of sorting only by HP.
pub(super) fn urgency(e: &Seen, view: &View, profiles: &Profiles) -> u8 {
    if e.invulnerable || !matches!(e.kind, Kind::Naval | Kind::Vehicle) {
        return 0;
    }
    let Some(p) = profiles.get(e.type_id) else { return 0 };
    if p.flies || p.ground_range < crate::sim::ai_tower_caps::SIEGE_RANGE {
        return 0;
    }
    let range = p.ground_range.min(64);
    let warning = range + if e.kind == Kind::Naval { 12 } else { 5 };
    view.own.iter().filter_map(|u| {
        if !u.kind.building() && u.kind != Kind::Harvester { return None; }
        let d = distance_sq(u.cell, e.cell);
        if d > warning * warning { return None; }
        let asset = profiles.get(u.type_id)?;
        if p.rate_vs(asset) <= 0 { return None; }
        Some(if d > (range + 2).pow(2) { 1 }
            else if asset.construction_yard { 3 } else { 2 })
    }).max().unwrap_or(0)
}

// Keep the ordinary kill tier intact for sortie size and readiness checks.
pub(super) fn air_rank(
    e: &Seen, view: &View, profiles: &Profiles, rank: (u8, i64), enabled: bool,
) -> (u8, (u8, i64)) {
    let urgent = enabled && rank.1 > 0 && e.kind == Kind::Naval;
    (if urgent { urgency(e, view, profiles).saturating_sub(1) } else { 0 }, rank)
}

// A grab can make an undamaged ship request repairs on the next think.
// Once attached the attacker cannot be recalled with a Stop command.
fn on_repair_berth(sim: &Simulation, rules: &RuleSet, target: &Seen) -> bool {
    if rules.ares() || target.kind != Kind::Naval {
        return false;
    }
    sim.occupancy()
        .first_building_on_layer(target.cell.0, target.cell.1, MovementLayer::Ground)
        .and_then(|id| sim.entities().get(id))
        .is_some_and(|yard| {
            (yard.owner() == target.owner
                || sim.house_alliances().is_allied(sim.interner(), yard.owner(), target.owner))
                && sim.interner().object_type(yard.type_ref(), rules)
                    .is_some_and(|ty| ty.naval && ty.weapons_factory && ty.unit_repair)
        })
}

pub(super) fn respond(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &mut Vec<&Own>,
) {
    if fleet.is_empty() {
        return;
    }
    sonar::direct(sim, rules, view, profiles, state, orders, fleet);
    let screens: Vec<_> = view.own.iter().filter_map(|unit| {
        if unit.kind != Kind::Naval {
            return None;
        }
        let profile = profiles.get(unit.type_id)?;
        profile.hits_air().then_some((unit.cell, profile))
    }).collect();
    // The engine allocates this class from the primary warhead. The
    // profile's land-vehicle damage test misses water-only parasites.
    let grabs = |ship: &Own| sim.entities().get(ship.id)
        .is_some_and(|unit| unit.parasite().class().is_some());
    let mut targets = Vec::new();
    let mut sheltered = BTreeSet::new();
    let mut berths = BTreeMap::new();
    for e in view
        .contacts()
        .filter(|e| !e.invulnerable && matches!(e.kind, Kind::Naval | Kind::Vehicle))
    {
        let Some(p) = profiles.get(e.type_id) else {
            continue;
        };
        if crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id) {
            if e.kind == Kind::Naval {
                berths.insert(e.id, e.cell);
            }
            sheltered.insert(e.id);
            continue;
        }
        if on_repair_berth(sim, rules, e) {
            berths.insert(e.id, e.cell);
        }
        let danger = urgency(e, view, profiles);
        let siege = danger > 0;
        if !siege
            && !(p.hits_ships
                && screens.iter().any(|&(cell, aa)| {
                    distance_sq(cell, e.cell) <= (p.ground_range.clamp(1, 64) + 2).pow(2)
                        && p.rate_vs(aa) > 0
                }))
        {
            continue;
        }
        let committed = fleet.iter().any(|ship| state.orders.get(&ship.id)
            .is_some_and(|o| o.kind == ATTACK && o.target == e.id
                && view.frame.saturating_sub(o.frame) < 180));
        targets.push(((std::cmp::Reverse(danger), !committed, e.hp, e.id), e, p));
    }
    targets.sort_by_key(|t| t.0);
    let can_reach = |s: &Own, e: &Seen, p: &Profile, danger: u8| {
        let d = distance_sq(s.cell, e.cell);
        d <= if danger > 0 || p.underwater { 64 * 64 } else { 32 * 32 }
            && (!p.underwater || same_sea(sim, s.cell, e.cell))
            && profiles.get(s.type_id).is_some_and(|gun| {
                if berths.contains_key(&e.id) && grabs(s) {
                    return false;
                }
                let r = gun.ground_range.clamp(1, 32);
                gun.rate_vs(p) > 0 && (d <= r * r || strikes::firing_water(s.cell, e.cell, r,
                    |at| same_sea(sim, s.cell, at)).is_some())
            })
    };
    // Preserve individual assignments when several launchers have the
    // same urgency. A higher threat or an unreachable target breaks the lock.
    let mut assigned = BTreeMap::new();
    for &ship in fleet.iter() {
        if let Some(o) = state.orders.get(&ship.id)
            && o.kind == ATTACK && view.frame.saturating_sub(o.frame) < 180
            && let Some((key, enemy, gun)) = targets.iter().find(|(_, e, _)| e.id == o.target)
            && can_reach(ship, enemy, gun, key.0.0)
        {
            assigned.insert(ship.id, (o.target, key.0.0));
        }
    }
    for ((std::cmp::Reverse(danger), _, _, _), e, p) in targets {
        let mut ships: Vec<_> = fleet.iter().copied().filter(|s| {
            !orders.held(s.id) && !s.docked && assigned.get(&s.id)
                .is_none_or(|&(id, level)| id == e.id || level < danger)
                && can_reach(s, e, p, danger)
        }).collect();
        ships.sort_by_key(|s| (
            !assigned.get(&s.id).is_some_and(|&(id, _)| id == e.id),
            !profiles.get(s.type_id).is_some_and(specialist),
            distance_sq(s.cell, e.cell), s.id));
        ships.truncate(3);
        if ships.is_empty() {
            continue;
        }
        orders.attack(state, &ships, e);
        fleet.retain(|s| !ships.iter().any(|u| u.id == s.id));
    }
    // Free hunters can take a shot without following a passing ship across the sea.
    fleet.retain(|&ship| {
        let Some(gun) = profiles.get(ship.type_id) else { return true };
        if orders.held(ship.id) || ship.docked || !specialist(gun) { return true; }
        let current = state.orders.get(&ship.id).filter(|o| o.kind == ATTACK);
        let target = view.contacts().filter(|e| {
            e.kind == Kind::Naval && !e.invulnerable && !sheltered.contains(&e.id)
                && !(grabs(ship) && berths.contains_key(&e.id))
                && distance_sq(ship.cell, e.cell) <= gun.ground_range.clamp(0, 64).pow(2)
                && profiles.get(e.type_id).is_some_and(|q| hunter(gun, q))
                && same_sea(sim, ship.cell, e.cell)
        }).min_by_key(|e| (
            !current.is_some_and(|o| o.target == e.id),
            !profiles.get(e.type_id).is_some_and(|q| q.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE),
            e.hp, distance_sq(ship.cell, e.cell), e.id,
        ));
        if let Some(e) = target {
            orders.attack(state, &[ship], e);
            return false;
        }
        true
    });
    // Attack-move can acquire a ship even without an explicit target.
    // Screen the berth from open water until the victim leaves it.
    if !berths.is_empty() {
        fleet.retain(|ship| {
            if ship.docked || orders.held(ship.id) || !grabs(ship) {
                return true;
            }
            let target = sim.entities().attack_target_of(ship.id).and_then(|t| t.object_id());
            if target.is_some_and(|id| !berths.contains_key(&id)) {
                return true;
            }
            let Some(gun) = profiles.get(ship.type_id) else { return true };
            let buffer = gun.sight.max(gun.ground_range).clamp(4, 16) + 3;
            let nearby = |cell, range: i32| berths.values().any(|&at|
                distance_sq(cell, at) <= range * range);
            if !nearby(ship.cell, buffer + 3) {
                return true;
            }
            if nearby(ship.cell, buffer)
                && let Some(at) = strikes::firing_water(ship.cell, ship.cell, buffer + 2, |at|
                    !nearby(at, buffer) && same_sea(sim, ship.cell, at))
            {
                orders.move_to(state, &[*ship], at);
            } else if target.is_some() || ship.mission == Some(MissionType::Move) {
                orders.push([Command::Stop { entity_id: ship.id }]);
                state.orders.remove(&ship.id);
            }
            orders.hold(ship.id);
            false
        });
    }
    // Cancel an approach if the victim entered a protected yard en route.
    // Do not touch a ship already reassigned to a reachable threat above.
    for &ship in fleet.iter() {
        if !ship.docked && !orders.held(ship.id)
            && let Some(crate::sim::combat::TargetKind::Entity(id)) = sim.entities().attack_target_of(ship.id)
            && (sheltered.contains(&id) || (berths.contains_key(&id)
                && grabs(ship)))
        {
            orders.push([Command::Stop { entity_id: ship.id }]);
            state.orders.remove(&ship.id);
            orders.hold(ship.id);
        }
    }
}

/// Prefer a dedicated ship killer over an AA picket or another bomber.
pub(crate) fn hunter(p: &Profile, target: &Profile) -> bool {
    p.kind == Kind::Naval && p.hits_ships && p.speed > 0 && p.rate_vs(target) > 0
        && (!p.only_submerged || target.underwater)
}

pub(crate) fn specialist(p: &Profile) -> bool {
    !p.hits_air() && p.ground_range < crate::sim::ai_tower_caps::SIEGE_RANGE
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn retail_interceptors_are_distinct_from_bombardment_and_air_cover() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {return};
    let r=&retail.rules;
    let mut sim=crate::sim::arena_fixture::rival_arena_with_size(r,7,64);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let ps=Profiles::new(sim.interner(),r);
    let get=|s:&str|ps.get(sim.interner().get(s).unwrap()).unwrap();
    for name in ["DEST","SUB","SQD"] {
        let p=get(name);
        assert!(hunter(p,get("DRED")) && specialist(p), "{name}");
    }
    for name in ["HYD","DRED","CARRIER"] {assert!(!specialist(get(name)));}
    assert!(!hunter(get("HYD"),get("BSUB")));
    assert!(hunter(get("DEST"),get("BSUB")));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn keep_the_intercept_until_the_ship_is_sheltered() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(&mut sim, rules, 96, (32..64).flat_map(|x| (32..64).map(move |y| (x, y))));
    let pier = sim.spawn_object("NAYARD", "Russians", 40, 40, 0, rules).unwrap();
    let launcher = sim.spawn_object("DRED", "Russians", 48, 40, 0, rules).unwrap();
    sim.entities_mut_for_test().get_mut(launcher).unwrap().position.set_rx_for_test(40);
    let id = sim.spawn_object("SQD", "Americans", 36, 40, 0, rules).unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    let key = |name| sim.interner().get(name).unwrap();
    let yard = Own { type_id: key("GACNST"), kind: Kind::Building, ..engineer_at(101, (25,40)) };
    let ship = Own { type_id: key("DEST"), kind: Kind::Naval, ..engineer_at(102, (39,40)) };
    let mut view = huts_view(1000, vec![yard], vec![]);
    let enemy = Seen {
        id: launcher, type_id: key("DRED"), kind: Kind::Naval, owner: key("Russians"),
        hp: 800, cell: (40,40), cargo: vec![], invulnerable: false, on_bridge: false,
    };
    assert_eq!(urgency(&enemy, &view, &profiles), 3);
    let mut far = enemy.clone();
    far.cell.0 = 25 + profiles.get(enemy.type_id).unwrap().ground_range as u16 + 10;
    assert_eq!(urgency(&far, &view, &profiles), 1);
    assert!(air_rank(&enemy, &view, &profiles, (1, 3), true)
        > air_rank(&far, &view, &profiles, (3, 90), true));
    let other = Seen { id: 5000, hp: 500, cell: (41,40), ..enemy.clone() };
    assert!(on_repair_berth(&sim, rules, &enemy));
    assert!(!on_repair_berth(&sim, rules, &far));
    let grabber = Own { id, type_id: key("SQD"), ..ship.clone() };
    view.seen = vec![enemy.clone()];
    let mut probe = ArmyState::default();
    let mut orders = Orders::new(view.owner, 0, view.frame);
    let mut fleet = vec![&grabber, &ship];
    respond(&sim, rules, &view, &profiles, &mut probe, &mut orders, &mut fleet);
    assert!(fleet.is_empty());
    assert_eq!(probe.orders[&grabber.id].kind, MOVE);
    assert!(orders.held(grabber.id));
    assert_eq!(probe.orders[&ship.id].target, launcher);
    view.seen = vec![other, enemy];
    let run = |sim: &Simulation| {
        let mut state = ArmyState::default();
        state.orders.insert(ship.id, LastOrder { kind: ATTACK, frame: 970, target: launcher });
        let mut orders = Orders::new(view.owner, 0, view.frame);
        respond(sim, rules, &view, &profiles, &mut state, &mut orders, &mut vec![&ship]);
        state.orders[&ship.id].target
    };
    assert_eq!(run(&sim), launcher);
    let second = Own { id: 103, ..ship.clone() };
    let mut state = ArmyState::default();
    for (id, target) in [(ship.id, launcher), (second.id, 5000)] {
        state.orders.insert(id, LastOrder { kind: ATTACK, frame: 970, target });
    }
    for tick in [1000, 1030] {
        let mut orders = Orders::new(view.owner, tick, tick as u32);
        respond(&sim, rules, &view, &profiles, &mut state, &mut orders, &mut vec![&ship, &second]);
        assert_eq!(state.orders[&ship.id].target, launcher);
        assert_eq!(state.orders[&second.id].target, 5000);
    }
    sim.entities_mut_for_test().get_mut(launcher).unwrap().mark_live_contact_with(pier);
    assert!(crate::sim::commander_bridge::strike_sheltered(&sim, rules, launcher));
    assert_eq!(run(&sim), 5000);
    view.seen.remove(0);
    let approach = Own { id, type_id: sim.interner().get("SQD").unwrap(), ..ship };
    sim.entities_mut_for_test().attack_target_mut_for_test(id).unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(launcher)));
    let mut orders = Orders::new(view.owner, 0, 1000);
    respond(&sim, rules, &view, &profiles, &mut state, &mut orders, &mut vec![&approach]);
    assert!(orders.groups().iter().flatten().any(|cmd|
        matches!(cmd.payload, Command::Stop { entity_id } | Command::Move { entity_id, .. } if entity_id == id)));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_passing_cruiser_is_a_target_and_a_friendly_carrier_gets_cover() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {return};
    let r = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 96);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    crate::sim::arena_fixture::flood(&mut sim, r, 96, (32..64).flat_map(|x| (32..64).map(move |y| (x, y))));
    let ps = Profiles::new(sim.interner(), r);
    let key = |name| sim.interner().get(name).unwrap();
    let ship = |id, name, x| Own { type_id: key(name), kind: Kind::Naval, ..engineer_at(id, (x,40)) };
    let aa = ship(21, "AEGIS", 35);
    let hull = ship(22, "CARRIER", 55);
    let mut view = huts_view(1000, vec![aa.clone(), hull], vec![]);
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 0, view.frame);
    strikes::screen_air(&sim, &view, &ps, &mut state, &mut orders, &mut vec![&aa]);
    assert_eq!(state.orders[&21].kind, MOVE);
    view.own.clear();
    view.seen.push(Seen { id: 100, type_id: key("AEGIS"), kind: Kind::Naval,
        owner: key("Russians"), hp: 800, cell: (40,40), cargo: vec![], invulnerable: false, on_bridge: false });
    for name in ["SUB", "DEST", "DLPH"] {
        let hunter = ship(24, name, 38);
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 0, view.frame);
        respond(&sim, r, &view, &ps, &mut state, &mut orders, &mut vec![&hunter]);
        assert!(state.orders.get(&24).is_some_and(|o|o.target == 100), "{name}");
    }
}
