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
pub(crate) fn urgency(e: &Seen, view: &View, profiles: &Profiles) -> u8 {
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
    sim: &Simulation, e: &Seen, view: &View, profiles: &Profiles, rank: (u8, i64), enabled: bool,
) -> (u8, (u8, i64)) {
    // A profitable sortie can silence the gun that is driving our fleet
    // away. Leave interception losses and payload feasibility to the planner.
    if enabled && rank.1 > 0 && (matches!(e.kind, Kind::Vehicle | Kind::Infantry) || e.kind.building())
        && let Some(ship) = sim.entities().attack_target_of(e.id)
            .and_then(|t|view.unit(t.object_id()?)).filter(|u| u.kind == Kind::Naval && !u.invulnerable)
        && let Some(hull) = profiles.get(ship.type_id)
        && let Some((_,range,rate)) = strikes::shore_fire(profiles, hull, e)
        && distance_sq(ship.cell, e.cell) <= (range+1).pow(2)
        && rate.saturating_mul(120) >= i64::from(ship.hp)*50
    {
        // A single nuisance shot must not outrank a kill. Increase the
        // value within the same kill tier, especially for a launcher.
        let bonus = if escorts::battery(hull) { rank.1 } else { rank.1 / 2 };
        return (0, (rank.0, rank.1.saturating_add(bonus)));
    }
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

pub(super) fn firing(sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, ship: &Own) -> bool {
    if ship.docked || ship.mission != Some(MissionType::Attack) {
        return false;
    }
    let Some(gun) = profiles.get(ship.type_id) else { return false };

    let Some(e) = sim.entities().attack_target_of(ship.id)
        .and_then(|t| t.object_id()).and_then(|id| view.contact(id)) else { return false };
    let Some(target) = profiles.get(e.type_id) else { return false };
    // Leave covered shore shots to the salvo planner when the wing
    // has rearmed. A live engine target does not prove shots get through.
    if e.kind.building() && sim.spawn_manager(ship.id).is_some()
        && view.contacts().any(|a| profiles.get(a.type_id).is_some_and(|p|
            p.hits_air() && distance_sq(a.cell,e.cell) <= (p.air_range.clamp(1,64)+6).pow(2)))
    {
        return false;
    }
    // A short-range shore bombardment can be interrupted for a local
    // launcher, but not for one across the map while this gun is firing.
    if gun.ground_range < crate::sim::ai_tower_caps::SIEGE_RANGE {
        if !e.kind.building() || !specialist(gun)
            || strikes::exposed(view, profiles, gun, ship.cell) { return false; }
        if view.contacts().any(|threat| threat.kind == Kind::Naval && !threat.invulnerable
            && profiles.get(threat.type_id).is_some_and(|p|
                fleet_threat(threat, p, &[ship], profiles) && hunter(gun, p)
                && same_sea(sim, ship.cell, threat.cell))) {
            return false;
        }
    }
    // A stale torpedo chase must not monopolize a dual-purpose hull
    // just because the shore weapon could have reached that far.
    (e.kind.building() || e.kind == Kind::Naval)
        && (e.kind != Kind::Naval || gun.ground_range < crate::sim::ai_tower_caps::SIEGE_RANGE
            || contacts::in_range(strikes::selected_weapon(sim, rules, ship, e), ship, e))
        && !crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
        && objective::damage_in_reach(sim, ship, gun, e, target, distance_sq(ship.cell, e.cell)) > 0
}

// A launcher in reach of an advancing fleet matters even far from home.
fn fleet_threat(e: &Seen, gun: &Profile, fleet: &[&Own], profiles: &Profiles) -> bool {
    e.kind == Kind::Naval && gun.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE
        && fleet.iter().any(|u| !u.docked && distance_sq(u.cell, e.cell)
            <= (gun.ground_range.min(64) + 10).pow(2)
            && profiles.get(u.type_id).is_some_and(|p| gun.rate_vs(p) > 0))
}

// The engine can pursue a target long after the commander drops its
// duplicate-order record. Prefer a newly issued attack while it takes
// effect, then use the live pursuit. Never extend a lost contact.
fn pursuit(order: Option<&LastOrder>, now: u32, mission: Option<MissionType>, live: Option<u64>) -> Option<u64> {
    if let Some(o) = order.filter(|o| o.kind == ATTACK && now.saturating_sub(o.frame) < 180) {
        return Some(o.target);
    }
    live.filter(|_| mission == Some(MissionType::Attack))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_interceptor_keeps_a_live_pursuit_after_the_command_record_expires() {
    let order = LastOrder {kind: ATTACK, target: 2, frame: 100};
    let attack = Some(MissionType::Attack);
    assert_eq!(pursuit(Some(&order), 130, attack, Some(1)), Some(2));
    assert_eq!(pursuit(Some(&order), 400, attack, Some(1)), Some(1));
    assert_eq!(pursuit(None, 400, attack, Some(1)), Some(1));
    assert_eq!(pursuit(None, 400, Some(MissionType::Move), Some(1)), None);
    assert_eq!(pursuit(Some(&order), 400, attack, None), None);
}

// Compare sailing distance for this interceptor, not the health of
// every launcher on the map. A warning has a twelve-cell lead on a
// bombardment. Keep half that lead as the cost of turning around.
// A threat to a construction yard always takes precedence.
fn intercept_rank(level: u8, distance: i32, keeping: bool) -> (std::cmp::Reverse<u8>, i32, bool) {
    let priority = if keeping && level == 1 { 2 } else { level };
    let warning = if level == 1 { 12 } else { 0 };
    (std::cmp::Reverse(priority), distance + warning - if keeping { 6 } else { 0 }, !keeping)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_pursuit_has_a_cost_but_an_urgent_intercept_can_still_win() {
    assert!(intercept_rank(1, 41, true) < intercept_rank(2, 54, false));
    assert!(intercept_rank(2, 24, true) < intercept_rank(2, 20, false));
    assert!(intercept_rank(2, 18, false) < intercept_rank(2, 29, true));
    assert!(intercept_rank(3, 54, false) < intercept_rank(2, 18, true));
    assert!(intercept_rank(2, 30, false) < intercept_rank(1, 15, false));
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
    let screens: Vec<_> = view.own.iter().filter_map(|unit| {
        if unit.kind != Kind::Naval {
            return None;
        }
        let profile = profiles.get(unit.type_id)?;
        profile.hits_air().then_some((unit.cell, profile))
    }).collect();
    // The engine allocates this class from the primary warhead. The
    // profile's land-vehicle damage test misses water-only parasites.
    let grabs = |ship: &Own| sim.entities().parasite(ship.id).class().is_some();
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
        let danger = urgency(e, view, profiles).max(u8::from(fleet_threat(e, p, fleet, profiles)));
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
    let under_bombardment = targets.iter().any(|(key,_,_)| key.0.0 >= 2);
    // Resolve shots in range before assigning a distant launcher or a
    // gathering point. Do not follow a passing contact beyond weapon range.
    fleet.retain(|&ship| {
        let Some(gun) = profiles.get(ship.type_id) else { return true };
        if orders.held(ship.id) || ship.docked || !specialist(gun) { return true; }
        let current = state.orders.get(&ship.id).filter(|o| o.kind == ATTACK);
        let target = view.contacts().filter(|e| {
            e.kind == Kind::Naval && orders.needs_fire(e) && !sheltered.contains(&e.id)
                && !(grabs(ship) && berths.contains_key(&e.id))
                && distance_sq(ship.cell, e.cell) <= gun.ground_range.clamp(0, 64).pow(2)
                && profiles.get(e.type_id).is_some_and(|q| hunter(gun, q)
                    && (!under_bombardment || q.rate_vs(gun) > 0 || urgency(e,view,profiles) >= 2))
                && same_sea(sim, ship.cell, e.cell)
        }).min_by_key(|e| (
            !profiles.get(e.type_id).is_some_and(|p|
                p.rate_vs(gun) > 0 && distance_sq(e.cell,ship.cell) <= p.ground_range.clamp(1,64).pow(2)),
            !current.is_some_and(|o| o.target == e.id),
            orders.remaining_hp(e) >= i64::from(e.hp),
            !profiles.get(e.type_id).is_some_and(|q| q.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE),
            e.hp, distance_sq(ship.cell, e.cell), e.id,
        ));
        if let Some(e) = target {
            if !strikes::clear_shot(sim, rules, view, profiles, state, orders, ship, e) {
                if let Some(target) = profiles.get(e.type_id) {
                    let damage = objective::damage_in_reach(sim, ship, gun, e, target, distance_sq(ship.cell,e.cell));
                    orders.assign_damage(e,damage);
                }
                orders.attack(state, &[ship], e);
            }
            return false;
        }
        true
    });
    let can_reach = |s: &Own, e: &Seen, p: &Profile, danger: u8| {
        let d = distance_sq(s.cell, e.cell);
        (d <= if danger > 0 || p.underwater { 64 * 64 } else { 32 * 32 }
            || (danger >= 2 && e.kind == Kind::Naval && same_sea(sim, s.cell, e.cell)))
            && (!p.underwater || same_sea(sim, s.cell, e.cell))
            && profiles.get(s.type_id).is_some_and(|gun| {
                if berths.contains_key(&e.id) && grabs(s) {
                    return false;
                }
                if p.underwater && crate::sim::commander_bridge::anti_sub_patrol_radius(
                    sim.entities(), sim.interner(), rules, s.id,
                ).is_some_and(|r| d > r * r && strikes::local_gun_target(sim, rules, view, profiles, s)) {
                    return false;
                }
                let r = gun.ground_range.clamp(1, 32);
                // Bombardment ships may return fire, but should not cross
                // the sea chasing a moving escort instead of hitting shore.
                if (r >= crate::sim::ai_tower_caps::SIEGE_RANGE && !contacts::in_range(strikes::selected_weapon(sim, rules, s, e), s, e))
                    || (d > r * r && unsafe_screen_chase(gun, p)) {
                    return false;
                }
                gun.rate_vs(p) > 0 && (d <= r * r || strikes::firing_water(s.cell, e.cell, r,
                    |at| same_sea(sim, s.cell, at)).is_some())
            })
    };
    // Assign each interceptor to its best reachable threat. Resolve
    // nearby shots first (above) and give a full group overflow to the
    // next objective instead of sending everyone after the lowest HP.
    let mut assigned = BTreeMap::new();
    for &ship in fleet.iter().filter(|s| !orders.held(s.id) && !s.docked) {
        let live = sim.entities().attack_target_of(ship.id).and_then(|t| t.object_id());
        let current = pursuit(state.orders.get(&ship.id), view.frame, ship.mission, live);
        let Some(gun) = profiles.get(ship.type_id) else {continue};
        let mut choices = Vec::new();
        for (key, enemy, target) in &targets {
            if !can_reach(ship, enemy, target, key.0.0) {continue;}
            let rank = intercept_rank(key.0.0, isqrt(distance_sq(ship.cell, enemy.cell)),
                current == Some(enemy.id));
            choices.push(((rank, enemy.hp, enemy.id), *enemy));
        }
        choices.sort_unstable_by_key(|c| c.0);
        if let Some((_, enemy)) = choices.into_iter().find(|(_, e)|
            contacts::in_range(strikes::selected_weapon(sim, rules, ship, e), ship, e)
                || flotilla::naval_firing_position(sim, rules, view, profiles, ship, gun, e).is_some())
        {
            assigned.insert(ship.id, (enemy.id, current == Some(enemy.id)));
        }
    }
    let mut overflow = BTreeSet::new();
    for ((std::cmp::Reverse(danger), _, _, _), e, p) in targets {
        let mut ships: Vec<_> = fleet.iter().copied().filter(|s| {
            assigned.get(&s.id).is_some_and(|&(id,_)| id == e.id)
                || (overflow.contains(&s.id) && can_reach(s, e, p, danger)
                    && (contacts::in_range(strikes::selected_weapon(sim, rules, s, e), s, e)
                        || profiles.get(s.type_id).is_some_and(|gun|
                            flotilla::naval_firing_position(sim, rules, view, profiles, s, gun, e).is_some())))
        }).collect();
        ships.sort_by_key(|s| (
            distance_sq(s.cell, e.cell) > 24 * 24,
            !assigned.get(&s.id).is_some_and(|&(_, keeping)| keeping),
            !profiles.get(s.type_id).is_some_and(specialist),
            distance_sq(s.cell, e.cell), s.id));
        // Send nearby hunters before distant ones. Reinforce a base
        // already under fire without stripping the fleet on a prediction.
        // Keep an assembled group together against a common threat.
        // Leave a second wave for other targets in this sea.
        for extra in ships.iter().skip(12) {
            assigned.remove(&extra.id);
            overflow.insert(extra.id);
        }
        ships.truncate(12);
        if ships.is_empty() { continue; }
        orders.attack(state, &ships, e);
        fleet.retain(|s| !ships.iter().any(|u| u.id == s.id));
    }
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
    let ranged = super::super::production::ranged_counter;
    assert!(ranged(get("SUB"),get("BSUB")));
    assert!(!ranged(get("SQD"),get("BSUB")));
    assert!(!ranged(get("SUB"),get("DRED")));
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
    let gun = profiles.get(enemy.type_id).unwrap();
    assert!(fleet_threat(&enemy, gun, &[&ship], &profiles));
    assert!(!fleet_threat(&enemy, gun, &[], &profiles));
    let remote = Own { cell: (4, 4), ..ship.clone() };
    assert!(!fleet_threat(&enemy, gun, &[&remote], &profiles));
    assert!(!fleet_threat(&enemy, profiles.get(ship.type_id).unwrap(), &[&ship], &profiles));
    let mut far = enemy.clone();
    far.cell.0 = 25 + profiles.get(enemy.type_id).unwrap().ground_range as u16 + 10;
    assert_eq!(urgency(&far, &view, &profiles), 1);
    assert!(air_rank(&sim, &enemy, &view, &profiles, (1, 3), true)
        > air_rank(&sim, &far, &view, &profiles, (3, 90), true));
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
    strikes::screen_air(&sim, r, &view, &ps, &mut state, &mut orders, &mut vec![&aa]);
    assert_eq!(state.orders[&21].kind, MOVE);
    view.own.clear();
    view.seen.push(Seen { id: 100, type_id: key("AEGIS"), kind: Kind::Naval,
        owner: key("Russians"), hp: 800, cell: (40,40), cargo: vec![], invulnerable: false, on_bridge: false });
    // Keep the earlier passing-contact case, then add a distant
    // bombardment target to exercise the allocation order.
    let sub = ship(24, "SUB", 38);
    let mut probe = ArmyState::default();
    respond(&sim,r,&view,&ps,&mut probe,&mut Orders::new(view.owner,0,view.frame),&mut vec![&sub]);
    assert_eq!(probe.orders[&24].target,100);
    view.seen[0].type_id = key("DEST");
    view.own.push(Own { kind: Kind::Building, ..ship(99, "GACNST", 57) });
    let mut distant = view.seen[0].clone();
    distant.id = 101;
    distant.type_id = key("CARRIER");
    distant.cell = (54,40);
    assert!(urgency(&distant, &view,&ps) >= 2);
    view.seen.push(distant);
    for name in ["SUB", "DEST", "DLPH"] {
        let hunter = ship(24, name, 38);
        let mut state = ArmyState::default();
        state.orders.insert(hunter.id,LastOrder{kind:ATTACK,target:101,frame:view.frame-30});
        let mut orders = Orders::new(view.owner, 0, view.frame);
        respond(&sim, r, &view, &ps, &mut state, &mut orders, &mut vec![&hunter]);
        assert!(state.orders.get(&24).is_some_and(|o|o.target == 100), "{name}");
    }
}

/// The air screen must not chase the same surface gun it just evaded.
/// It can still fire in reach. Dedicated hunters can close the distance.
fn unsafe_screen_chase(gun: &Profile, target: &Profile) -> bool {
    gun.hits_air() && target.hits_ships && target.rate_vs(gun) > 0
        && target.ground_range.saturating_add(2) >= gun.ground_range
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_screen_does_not_chase_a_launcher_that_outranges_it() {
    let Some(retail)=crate::rules::retail_ini_fixture::retail_battle_rules() else {return};
    let r=&retail.rules;
    let mut sim=crate::sim::arena_fixture::rival_arena_with_size(r,7,64);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let profiles=Profiles::new(sim.interner(),r);
    let profile=|name| profiles.get(sim.interner().get(name).unwrap()).unwrap();
    let mut threat=profile("CARRIER").clone();
    let screen=profile("HYD");
    assert!(unsafe_screen_chase(screen,&threat));
    assert!(!unsafe_screen_chase(profile("DEST"),&threat));
    threat.hits_ships=false;
    assert!(!unsafe_screen_chase(screen,&threat));
}

// A loaded landing craft can lack any gun. Waiting for it to threaten a
// building by weapon range alone would leave the cargo free to disembark.
pub(crate) fn invasion(sim: &Simulation, e: &Seen, p: &Profile) -> bool {
    !e.invulnerable && !p.flies && p.passengers > 0
        && (p.naval || p.naval_vehicle || e.kind == Kind::Transport)
        && sim.entities().get(e.id).is_some_and(|u| u.passenger_role().passenger_count() > 0)
}

// The strategic alarm estimates force for a whole group. A local guard
// also needs an individual target, even before the first shot or between
// salvos. Watch every outpost, including one far from the main yard.
fn attacked_site<'a>(
    sim: &Simulation, view: &'a View, enemy: &Seen, gun: &Profile,
) -> Option<&'a Own> {
    let reach = gun.ground_range.clamp(0, 64) + 4;
    let victim = sim.entities().attack_target_of(enemy.id)
        .and_then(|t| t.object_id()).and_then(|id| view.unit(id))
        .filter(|u| !u.invulnerable && distance_sq(u.cell, enemy.cell) <= reach * reach);
    if let Some(u) = victim
        && (u.kind.building() || (enemy.kind == Kind::Naval
            && !matches!(u.kind, Kind::Air | Kind::Naval)
            && view.own.iter().any(|b| b.kind.building() && distance_sq(b.cell, u.cell) <= 20 * 20)))
    {
        return Some(u);
    }
    None
}

fn defended_site<'a>(
    sim: &Simulation, view: &'a View, profiles: &Profiles, enemy: &Seen,
    gun: &Profile, radius: i32,
) -> Option<(&'a Own, bool)> {
    if let Some(site) = attacked_site(sim, view, enemy, gun) {
        return Some((site, true));
    }
    let reach = gun.ground_range.clamp(0, 64) + 4;
    let perimeter = radius.max(0).saturating_pow(2);
    view.own.iter().filter(|b| {
        if !b.kind.building() || b.invulnerable { return false; }
        let d = distance_sq(b.cell, enemy.cell);
        d <= perimeter || (d <= reach * reach
            && profiles.get(b.type_id).is_some_and(|asset| gun.rate_vs(asset) > 0))
    }).min_by_key(|b| (distance_sq(b.cell, enemy.cell), b.id)).map(|b| (b, false))
}

fn approaching_post(sim: &Simulation, state: &ArmyState, u: &Own) -> Option<(u16, u16)> {
    let order = state.orders.get(&u.id)?;
    if order.kind != MOVE || u.mission != Some(MissionType::Move) {
        return None;
    }
    let crate::sim::components::NavTargetRef::Cell { rx, ry } =
        sim.entities().get(u.id)?.navigation.nav_com()? else { return None };
    ((rx, ry) == decode_cell_key(order.target)).then_some((rx, ry))
}

/// Send a small local reserve to a reachable firing position. Keep the
/// approach through subsequent decisions, including when a rally or a
/// withdrawal from the launcher's map range would otherwise take over.
pub(super) fn defend_sites(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, assigned: &mut BTreeSet<u64>,
    radius: i32, air: bool,
) {
    let mut raids: Vec<_> = view.contacts().filter_map(|e| {
        if e.invulnerable || e.hp <= 0 || e.kind.building() { return None; }
        let gun = profiles.get(e.type_id)?;
        if gun.flies != air { return None; }
        let (site, active) = defended_site(sim, view, profiles, e, gun, radius)?;
        let ty = sim.interner().object_type(e.type_id, rules)?;
        if ty.spawned || ty.missile_spawn
            || sim.entities().cloak(e.id).is_some_and(|c| c.state() != 0)
        { return None; }
        let asset = profiles.get(site.type_id)?;
        let armed = gun.rate_vs(asset) > 0;
        let siege = armed && gun.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE;
        let urgent = armed || e.kind == Kind::Engineer || !e.cargo.is_empty();
        let key = (!siege, !active, !urgent, distance_sq(e.cell, site.cell),
            std::cmp::Reverse(asset.building_worth), e.id);
        Some((key, site, e, gun, siege))
    }).collect();
    raids.sort_by_key(|r| r.0);
    let mut posts = BTreeSet::new();
    for (_, site, e, gun, siege) in raids {
        let mut reserves: Vec<_> = view.army().filter_map(|u| {
            if !matches!(u.kind, Kind::Vehicle | Kind::Infantry)
                || u.docked || u.deploy_transitioning || orders.held(u.id) || assigned.contains(&u.id)
                || distance_sq(u.cell, site.cell) > 36 * 36 || state.wave.contains(&u.id) || out_with_attack(state, u.id)
                || insertion::reserved(state, u.id) || state.tech_ride.is_some_and(|r| r.carrier == u.id)
                || state.boarding.contains_key(&u.id) || state.crew_wait.contains_key(&u.id)
                // Both ends of a boarding trip must stay available.
                || state.boarding.values().any(|&(carrier, _)| carrier == u.id)
                || state.trips.iter().any(|r| r.transport == u.id || r.passengers.contains(&u.id))
            { return None; }
            let p = fighting_profile(profiles, u)?;
            if p.flies || p.repairs() || (u.passengers > 0 && !p.gunner)
                || (air && !p.hits_air())
                || (!air && (!p.hits_ground() || p.only_submerged
                    || if gun.naval { !p.hits_ships } else { !p.hits_land }))
            { return None; }
            let w = strikes::selected_weapon(sim, rules, u, e)?;
            if w.never_use || w.damage <= 0 || w.range_leptons < 256
                || rules.weapon_projectile(w).is_none_or(|r| if air { !r.aa } else { !r.ag })
                || rules.weapon_warhead(w).is_none_or(|wh| wh.verses_f64[gun.armor] <= 0.0)
            { return None; }
            let range = (w.range_leptons / 256).min(24);
            let d = distance_sq(u.cell, e.cell);
            let near = |cell| distance_sq(cell, e.cell) <= range * range;
            if !air && !siege && d > (range + 14).pow(2) { return None; }
            let attacking = sim.entities().attack_target_of(u.id).and_then(|t| t.object_id()) == Some(e.id);
            let going = approaching_post(sim, state, u).filter(|&at| near(at));
            let escaped = !air && u.kind == Kind::Vehicle && d <= (range + 6).pow(2)
                && evacuation::recent_escape(state.orders.get(&u.id), view.frame);
            // An uncommitted guard walking back to a rally can respond
            // before it reaches that rally. Leave other moves alone.
            let rallying = u.mission == Some(MissionType::Move)
                && state.orders.get(&u.id).is_some_and(|o| o.kind == ATTACK_MOVE)
                && sim.entities().attack_target_of(u.id).is_none();
            if !attacking && going.is_none() && !escaped && !rallying
                && !matches!(u.mission, None | Some(MissionType::Guard | MissionType::AreaGuard))
            { return None; }
            let travel = (isqrt(d) - range).max(0) * 128 / p.speed.max(1);
            let priority = (!attacking, going.is_none(), travel, std::cmp::Reverse(p.rate_vs(gun)), u.id);
            Some((priority, u, range, going, near(u.cell)))
        }).collect();
        reserves.sort_by_key(|r| r.0);
        let mut sent = 0;
        for (_, u, range, going, in_range) in reserves {
            if in_range {
                orders.attack(state, &[u], e);
            } else if let Some(at) = going {
                posts.insert(at);
            } else if sent < 3 && !u.deployed && let Some(reach) = reach_of(sim, profiles, u)
                && siege && !air && !gun.naval && reaches(sim, reach, e.cell, 0)
            {
                // A ground launcher can redeploy while the guard closes.
                // Follow the launcher instead of walking to an obsolete cell.
                orders.attack(state, &[u], e);
            } else if sent < 3 && !u.deployed && let Some(reach) = reach_of(sim, profiles, u)
                && let Some(at) = strikes::firing_water(u.cell, e.cell, range, |at|
                    !posts.contains(&at) && distance_sq(u.cell, at) <= 32 * 32
                    && reaches(sim, reach, at, 0)
                    && !orders.blocks_ground_cell(at, u.kind == Kind::Infantry)
                    && sim.resolved_terrain().is_some_and(|m| m.cell(at.0, at.1)
                        .is_some_and(|c| c.land_type != crate::rules::terrain_rules::LandType::Water.as_index())))
            {
                orders.move_to_exact(state, u, at);
                posts.insert(at);
            } else { continue; }
            sent += 1;
            orders.hold(u.id);
            assigned.insert(u.id);
        }
    }
}

pub(super) fn coastal_support(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, naval: &[&Own], ground: &[&Own],
) {
    let mut contacts = Vec::new();
    for e in view.contacts().filter(|e| !e.invulnerable
        && matches!(e.kind,Kind::Transport | Kind::Naval)) {
        let Some(p) = profiles.get(e.type_id) else {continue};
        let loaded = invasion(sim,e,p);
        if !loaded && !p.hits_ships {continue;}
        let d = distance_sq(view.base_center,e.cell);
        if d > 48*48 && !view.own.iter().any(|b| b.kind.building()
            && distance_sq(b.cell,e.cell)<=24*24) {continue;}
        contacts.push((!loaded,d,e.id,e,p));
    }
    contacts.sort_by_key(|a| (a.0,a.1,a.2));
    for (empty,_,_,e,p) in contacts {
        if !empty {
            let mut ships:Vec<_> = naval.iter().copied().filter(|u| !u.docked && !orders.held(u.id)
                && distance_sq(u.cell,e.cell)<=40*40 && same_sea(sim,u.cell,e.cell)
                && profiles.get(u.type_id).is_some_and(|gun| specialist(gun) && hunter(gun,p))
                && strikes::selected_weapon(sim,rules,u,e).is_some()).collect();
            ships.sort_by_key(|u| (!state.orders.get(&u.id).is_some_and(|o|
                o.kind == ATTACK && o.target==e.id),distance_sq(u.cell,e.cell),u.id));
            for u in ships.into_iter().take(2) {
                if !strikes::clear_shot(sim,rules,view,profiles,state,orders,u,e) {
                    orders.attack(state,&[u],e);
                }
                orders.hold(u.id);
            }
        }
        // Leave attacks and formations intact. Only send idle reserves
        // to reachable firing cells, never give a land unit a sea waypoint.
        // Underwater describes the hull. A surface gun can engage
        // during a launch window, but never chase the cloaked hull.
        if p.underwater && (sim.entities().get(e.id).is_none() ||
            sim.entities().cloak(e.id).is_some_and(|c| c.state() != 0)) {
            continue;
        }
        let mut posts = BTreeSet::new();
        for &u in ground {
            let d = distance_sq(u.cell, e.cell);
            if u.docked || orders.held(u.id) || d > 22 * 22
                || !matches!(u.mission, None | Some(MissionType::Guard | MissionType::AreaGuard))
                || !profiles.get(u.type_id).is_some_and(|g| g.hits_ships
                    && (g.rate_vs(p) > 0 || p.underwater && !g.only_submerged
                        && g.vs_ground[p.armor] > 0))
            { continue; }
            let Some(w) = strikes::selected_weapon(sim, rules, u, e)
                .filter(|w| !w.never_use && w.damage > 0
                    && rules.weapon_warhead(w).is_some_and(|wh| wh.verses_f64[p.armor] > 0.0))
            else { continue };
            let range = (w.range_leptons / 256).clamp(0, 24);
            if range == 0 { continue; }
            if d <= range * range {
                orders.attack(state, &[u], e);
            } else if posts.len() < 3 && !u.deployed && !state.wave.contains(&u.id)
                // Do not walk into a longer-ranged gun for an incidental shot.
                && (p.underwater || p.ground_range < range
                    || fighting_profile(profiles, u).is_some_and(|g| p.rate_vs(g) == 0)
                    || attacked_site(sim, view, e, p).is_some())
                && d <= (range + 14).pow(2) && let Some(reach) = reach_of(sim, profiles, u)
                && let Some(at) = strikes::firing_water(u.cell, e.cell, range, |at|
                    !posts.contains(&at) && distance_sq(u.cell, at) <= 14 * 14
                    && reaches(sim, reach, at, 0)
                    && !orders.blocks_ground_cell(at, u.kind == Kind::Infantry)
                    && sim.resolved_terrain().is_some_and(|m| m.cell(at.0, at.1)
                        .is_some_and(|c| c.land_type != crate::rules::terrain_rules::LandType::Water.as_index())))
            {
                orders.move_to_exact(state, u, at);
                posts.insert(at);
            } else { continue; }
            orders.hold(u.id);
        }
    }
}

#[test]
fn shore_guns_can_engage_an_exposed_launcher_but_not_a_hidden_one() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(&mut sim, rules, 96,
        (48..70).flat_map(|x| (30..65).map(move |y| (x,y))));
    let id = sim.spawn_object("HTNK", "Russians", 46, 46, 0, rules).unwrap();
    let sub = sim.spawn_object("BSUB", "Americans", 49, 46, 0, rules).unwrap();
    let ps = Profiles::new(sim.interner(), rules);
    let key = |name: &str| sim.interner().get(name).unwrap();
    let tank = Own { type_id: key("HTNK"), kind: Kind::Vehicle, ..engineer_at(id, (46,46)) };
    let mut v = huts_view(1000, vec![tank.clone()], vec![]);
    v.owner = key("Russians");
    v.base_center = tank.cell;
    v.seen.push(Seen { id: sub, type_id: key("BSUB"), kind: Kind::Naval,
        owner: key("Americans"), hp: 600, cell: (49,46), cargo: vec![],
        invulnerable: false, on_bridge: false });
    let order = |sim: &Simulation, unit: &Own| {
        let mut state = ArmyState::default();
        let mut orders = Orders::new(v.owner, 0, v.frame);
        coastal_support(sim, rules, &v, &ps, &mut state, &mut orders, &[], &[unit]);
        state.orders.get(&id).map(|o| (o.kind,o.target))
    };
    sim.entities_mut_for_test().install_cloak_record(sub, crate::sim::cloak_disguise::CloakRuntime::new(0));
    assert_eq!(order(&sim, &tank), Some((ATTACK, sub)));
    assert_eq!(order(&sim, &Own { cell: (38,46), ..tank.clone() }).unwrap().0, MOVE);
    sim.entities_mut_for_test().install_cloak_state(sub, 1, true);
    assert_eq!(order(&sim, &tank), None);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn local_reserves_cover_a_site_under_air_or_naval_fire() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::combat::TargetKind;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    for (raider, guard, air, x) in [
        ("SHAD", "HTK", true, 46),
        ("SHAD", "HTNK", true, 46),
        ("DRED", "SREF", false, 52),
        ("DRED", "HTNK", false, 63),
    ] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        crate::sim::arena_fixture::flood(&mut sim, rules, 96,
            (48..76).flat_map(|x| (25..70).map(move |y| (x,y))));
        let id = sim.spawn_object(guard, "Russians", 24, 46, 0, rules).unwrap();
        let enemy = sim.spawn_object(raider, "Americans", x, 46, 0, rules).unwrap();
        let ps = Profiles::new(sim.interner(), rules);
        let key = |name: &str| sim.interner().get(name).unwrap();
        let unit = Own { type_id: key(guard), kind: Kind::Vehicle,
            mission: Some(MissionType::AreaGuard), ..engineer_at(id, (24,46)) };
        let site = Own { type_id: key("NAMISL"), kind: Kind::Building,
            ..engineer_at(99999, (42,46)) };
        let mut v = huts_view(1000, vec![unit, site], vec![]);
        v.owner = key("Russians");
        v.seen.push(Seen { id: enemy, type_id: key(raider),
            kind: if air { Kind::Air } else { Kind::Naval },
            owner: key("Americans"), hp: 180, cell: (x,46), cargo: vec![],
            invulnerable: false, on_bridge: false });
        let check = |sim: &Simulation, held| {
            let mut state = ArmyState::default();
            let mut orders = Orders::new(v.owner, 0, v.frame);
            if held { orders.hold(id); }
            defend_sites(sim, rules, &v, &ps, &mut state, &mut orders, &mut BTreeSet::new(), 13, air);
            state.orders.get(&id).map(|o| (o.kind, decode_cell_key(o.target)))
        };
        let before = check(&sim, false);
        sim.entities_mut_for_test().attack_target_mut_for_test(enemy).unwrap()
            .set_for_test(Some(TargetKind::Entity(99999)));
        if air {
            // The engine picks the ground gun until the helicopter lifts off.
            assert_eq!(check(&sim, false), None);
            sim.entities_mut_for_test().get_mut(enemy).unwrap().position.put_z(600);
        }
        assert_eq!(check(&sim, true), None);
        let result = check(&sim, false);
        if !air { assert_eq!(before, result); }
        if guard == "HTNK" {
            assert_eq!(result, None);
        } else {
            let (kind, at) = result.unwrap_or_else(|| panic!("{guard} did not respond to {raider}"));
            assert_eq!(kind, MOVE);
            assert!(at.0 < 48);
            assert!(distance_sq(at, (x,46)) <= ps.get(v.own[0].type_id).map(|p|
                if air { p.air_range } else { p.ground_range }).unwrap().pow(2));
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn idle_intruders_at_outposts_draw_only_available_guards_with_a_working_weapon() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    for (raider, reach, at, damage, expect) in [
        ("NewBattery", 16, 50, 80, Some(ATTACK)),
        ("OtherBattery", 16, 50, 80, Some(ATTACK)),
        ("NewBattery", 5, 50, 80, None),
        ("Visitor", 0, 37, 80, Some(MOVE)),
        ("Visitor", 0, 37, 0, None),
        ("Visitor", 0, 28, 80, Some(ATTACK)),
        ("Visitor", 0, 50, 80, None),
    ] {
        let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
            "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=Patrol\n1={raider}\n[Patrol]\nStrength=300\nCost=900\nSpeed=6\nPrimary=Gun\n\
             [{raider}]\nStrength=200\nCost=800\nSpeed=4\nPrimary=Battery\n\
             [BuildingTypes]\n0=Depot\n[Depot]\nStrength=800\nCost=1000\n\
             [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Gun]\nDamage={damage}\nROF=40\nRange=6\nProjectile=Round\nWarhead=AP\n\
             [Battery]\nDamage=90\nROF=60\nRange={reach}\nProjectile=Round\nWarhead=AP\n[Round]\nAG=yes\n"
        ))).unwrap();
        let mut sim = rival_arena_with_size(&rules, 7, 96);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let id = sim.spawn_object("Patrol", "Russians", 24, 46, 0, &rules).unwrap();
        let enemy = sim.spawn_object(raider, "Americans", at, 46, 0, &rules).unwrap();
        let ps = Profiles::new(sim.interner(), &rules);
        let key = |name: &str| sim.interner().get(name).unwrap();
        let unit = Own { type_id: key("Patrol"), kind: Kind::Vehicle,
            mission: Some(MissionType::AreaGuard), ..engineer_at(id, (24,46)) };
        let site = Own { type_id: key("Depot"), kind: Kind::Building,
            ..engineer_at(99999, (32,46)) };
        let mut v = huts_view(1000, vec![unit, site], vec![]);
        v.owner = key("Russians");
        v.base_center = (80, 80);
        v.seen.push(Seen { id: enemy, type_id: key(raider), kind: Kind::Vehicle,
            owner: key("Americans"), hp: 180, cell: (at,46), cargo: vec![],
            invulnerable: false, on_bridge: false });
        let check = |v: &View, wave: bool| {
            let mut state = ArmyState::default();
            if wave { state.wave.push(id); }
            let mut orders = Orders::new(v.owner, 0, v.frame);
            defend_sites(&sim, &rules, v, &ps, &mut state, &mut orders, &mut BTreeSet::new(), 13, false);
            state.orders.get(&id).map(|o| o.kind)
        };
        assert_eq!(check(&v, false), expect, "{raider} at {at}, reach {reach}, damage {damage}");
        assert_eq!(check(&v, true), None);
        v.own[0].mission = Some(MissionType::Enter);
        assert_eq!(check(&v, false), None);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_screen_can_fire_over_a_torpedo_arc_even_inside_the_shore_launcher_range() {
    use super::tests::{engineer_at, huts_view};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let r = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 96);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    crate::sim::arena_fixture::flood(&mut sim, r, 96, (32..64).flat_map(|x| (32..64).map(move |y| (x, y))));
    let sub = sim.spawn_object("BSUB", "Russians", 40, 56, 0, r).unwrap();
    let first = sim.spawn_object("AEGIS", "Americans", 40, 33, 0, r).unwrap();
    let second = sim.spawn_object("AEGIS", "Americans", 41, 33, 0, r).unwrap();
    let ps = Profiles::new(sim.interner(), r);
    let key = |name| sim.interner().get(name).unwrap();
    let picket =
        |id, x| Own { type_id: key("AEGIS"), kind: Kind::Naval, hp: 800, ..engineer_at(id, (x, 33)) };
    let mut v = huts_view(1000, vec![picket(first, 40), picket(second, 41)], vec![]);
    v.seen.push(Seen {
        id: sub,
        type_id: key("BSUB"),
        kind: Kind::Naval,
        owner: key("Russians"),
        hp: 1000,
        cell: (40, 56),
        cargo: vec![],
        invulnerable: false,
        on_bridge: false,
    });
    v.seen.push(Seen {
        id: 99999,
        type_id: key("DISK"),
        kind: Kind::Air,
        owner: key("Russians"),
        hp: 400,
        cell: (40, 54),
        cargo: vec![],
        invulnerable: false,
        on_bridge: false,
    });
    assert!(strikes::safe_post(&sim, r, &v, &ps, &v.own[0], (40, 44)));
    assert!(!strikes::safe_post(&sim, r, &v, &ps, &v.own[0], (40, 50)));
    let mut state = ArmyState::default();
    let mut orders = Orders::new(v.owner, 0, v.frame);
    strikes::screen_air(&sim, r, &v, &ps, &mut state, &mut orders, &mut v.own.iter().collect());
    assert_ne!(state.orders[&first].target, state.orders[&second].target);
    for o in state.orders.values() {
        assert_eq!(o.kind, ATTACK_MOVE);
        let at = decode_cell_key(o.target);
        assert!(distance_sq(at, (40, 54)) <= 12 * 12);
        assert!(distance_sq(at, (40, 56)) > 7 * 7);
    }
}
