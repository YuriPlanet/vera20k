//! Alt-click a repair building while the aircraft is returning. During a
//! plain Move the same object order would just send it past the building.
use super::*;

const APPROACH: u8 = 17;
const SERVICE: u8 = 18;
const APPROACH_TIMEOUT: u32 = 450;
const SERVICE_TIMEOUT: u32 = 900;

fn deadline(kind: u8) -> u32 {
    if kind == SERVICE { SERVICE_TIMEOUT } else { APPROACH_TIMEOUT }
}

pub(super) fn is_service_trip(order: &LastOrder) -> bool {
    matches!(order.kind, APPROACH | SERVICE)
}

pub(super) fn reserved_bay(order: &LastOrder, frame: u32) -> Option<u64> {
    (is_service_trip(order)
        && frame.saturating_sub(order.frame) < deadline(order.kind)).then_some(order.target)
}

fn landed(jet: &Own, contact: bool) -> bool {
    contact && !jet.airborne && matches!(jet.mission, Some(MissionType::Sleep | MissionType::Guard))
}

// A busy bay is still a recovery option. Never reserve it for a waiting jet.
fn wait_for_bay(hp: i32, strength: i32, busy: bool) -> bool {
    hp < strength && (busy || hp.saturating_mul(2) <= strength)
}

pub(super) fn route(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    strike: &mut Vec<&Own>,
) {
    let healing: BTreeSet<_> = strike.iter().filter(|j| {
        sim.interner().object_type(j.type_id, rules).is_some_and(|ty| j.hp < ty.strength)
            && recovery::heals(sim, rules, j.id)
    }).map(|j| j.id).collect();
    let bill = |u: &Own, b: &Own| recovery::repair_bill(sim, rules, u, b);
    let mut spare = crate::sim::credit_income::available_money(sim.houses(), view.owner)
        .saturating_sub(recovery::CASH_RESERVE);
    let mut claimed: BTreeSet<_> = state
        .orders
        .iter()
        .filter_map(|(&id, o)| {
            let actor = view.unit(id)?;
            let bay = match actor.kind {
                Kind::Air => reserved_bay(o, view.frame)?,
                Kind::Vehicle | Kind::Naval if o.kind == ENTER
                    && view.frame.saturating_sub(o.frame) < SERVICE_TIMEOUT
                    && view.unit(o.target).is_some_and(|b| b.kind.building()
                        && sim.interner().object_type(b.type_id, rules)
                            .is_some_and(|t| t.unit_repair && !t.helipad)) => o.target,
                _ => return None,
            };
            // Recheck voluntary approaches after the other patients
            // have claimed their share. Never charge a trip twice.
            if !(o.kind == APPROACH && healing.contains(&id))
                && let Some(cost) = view.unit(bay).and_then(|b| bill(actor, b))
            {
                spare = spare.saturating_sub(cost);
            }
            Some(bay)
        })
        .collect();
    // Patients without another way to heal go first. Within the
    // optional group, fund trips in progress before new departures.
    let original: BTreeMap<_, _> = strike.iter().enumerate().map(|(i,j)| (j.id, i)).collect();
    strike.sort_by_key(|j| {
        let optional = healing.contains(&j.id);
        (optional, optional && !state.orders.get(&j.id).is_some_and(is_service_trip),
            state.repair_queue.get(&j.id).map_or(u32::MAX, |q| q.1))
    });
    state.repair_queue.retain(|id, q| q.0 == *id || view.unit(*id)
        .is_some_and(|u| u.kind != Kind::Air || original.contains_key(id)));
    strike.retain(|&jet| {
        let prior = state.repair_queue.remove(&jet.id);
        if jet.in_team || jet.hp <= 0 {
            return false;
        }
        if super::recovery::captive(sim, jet.id) {
            return true;
        }
        let Some(ty) = sim.interner().object_type(jet.type_id, rules) else {
            return true;
        };
        let mut last = state
            .orders
            .get(&jet.id)
            .copied()
            .filter(|o| matches!(o.kind, APPROACH | SERVICE | ENTER));
        let returning = jet.airborne && jet.mission == Some(MissionType::Enter);
        if last.is_none() && (jet.hp >= ty.strength || prior.is_none() && !landed(jet, true)) {
            return true;
        }
        let facility = |b: &Own| sim.interner().object_type(b.type_id, rules);
        let contact = |id| {
            sim.entities()
                .get(jet.id)
                .is_some_and(|e| e.seldom.radio_contacts.contains(id))
        };
        let near = |b: &&Own| (prior.is_none_or(|q| q.0 != b.id), distance_sq(jet.cell, b.cell), b.id);
        let available = |b: &Own| {
            sim.entities().get(b.id).is_some_and(|e| {
                e.seldom.radio_contacts.has_free_or(jet.id)
                    && e.building_online()
                    && !e.in_construction_bstate()
            })
        };
        let pad = view
            .own
            .iter()
            .filter(|b| {
                b.kind.building()
                    && facility(b).is_some_and(|t| {
                        t.helipad && ty.dock.iter().any(|id| id.eq_ignore_ascii_case(&t.id))
                    })
                    && available(b)
            })
            .min_by_key(|b| (!contact(b.id), near(b)));
        let Some(pad) = pad else {
            // A lost or fully occupied airfield must not suspend recovery forever.
            if let Some(order) = last {
                if view.frame.saturating_sub(order.frame) < deadline(order.kind)
                    && view.unit(order.target).is_some_and(available)
                {
                    return false;
                }
                state.orders.remove(&jet.id);
            }
            return true;
        };
        if last.is_none_or(|o| o.kind == ENTER && o.target == pad.id)
            && jet.hp < ty.strength && !landed(jet, contact(pad.id))
            && let Some(place) = prior.filter(|q| view.unit(q.0).is_some())
        {
            // Keep an interrupted wait out of the strike pool. Do not
            // restart a landing that is already in progress.
            state.repair_queue.insert(jet.id, place);
            if !returning && !orders.held(jet.id)
                && last.is_none_or(|o| view.frame.saturating_sub(o.frame) >= recovery::REVIEW_FRAMES)
            {
                state.orders.remove(&jet.id);
                orders.enter(state, &[jet], pad.id);
                orders.hold(jet.id);
            }
            return false;
        }
        let optional = healing.contains(&jet.id);
        let on_pad = landed(jet, contact(pad.id));
        // An actual free pad repair already provides help. Self-healing
        // alone still allows a trip to an idle depot or yard.
        if jet.hp < ty.strength && on_pad && facility(pad).is_some_and(|site| {
            site.unit_reload && pad.mission == Some(MissionType::Repair)
                && bill(jet, pad) == Some(0)
        }) {
            if let Some(o) = last.filter(is_service_trip) {
                claimed.remove(&o.target);
            }
            state.orders.remove(&jet.id);
            orders.protect_patient(jet.id);
            return false;
        }
        if optional && on_pad {
            orders.protect_patient(jet.id);
        }
        // A launch or diversion can fail before the aircraft leaves its pad.
        // Release the stale claim for this pass and choose a live berth again.
        if let Some(order) = last
            && matches!(order.kind, APPROACH | SERVICE)
            && view.frame.saturating_sub(order.frame) >= recovery::REVIEW_FRAMES
            && landed(jet, contact(pad.id))
            && !contact(order.target)
        {
            state.orders.remove(&jet.id);
            claimed.remove(&order.target);
            last = None;
        }
        // A voluntary flight never queues. Recheck funds before the
        // diversion, while the plane can still return normally.
        let affordable = |bay: &Own, budget: i32| {
            !state.repair_queue.values().any(|q| q.0 == bay.id)
                && bill(jet, bay).is_some_and(|cost| cost <= budget)
        };
        if optional && let Some(o) = last.filter(|o| o.kind == APPROACH) {
            if let Some(b) = view.unit(o.target).filter(|b| affordable(b, spare)) {
                spare = spare.saturating_sub(bill(jet, b).unwrap_or(0));
            } else {
                claimed.remove(&o.target);
                state.orders.remove(&jet.id);
                if returning {
                    // Protect the return already in progress without issuing
                    // a second landing command or keeping the old bay.
                    state.orders.insert(jet.id, LastOrder {
                        kind: ENTER, target: pad.id, frame: view.frame,
                    });
                } else if !on_pad && !orders.held(jet.id) {
                    orders.enter(state, &[jet], pad.id);
                }
                orders.protect_patient(jet.id);
                orders.hold(jet.id);
                return false;
            }
        }
        // A waiting jet occupies its pad, not a repair berth. The shipyard
        // and depot share this queue with their surface patients.
        if !optional && on_pad && jet.hp < ty.strength
            && last.is_none_or(|o| o.kind == ENTER && o.target == pad.id)
        {
            let choice = view.own.iter().filter(|b| {
                b.kind.building() && distance_sq(pad.cell, b.cell) <= 32 * 32
                    && facility(b).is_some_and(|t| t.unit_repair && !t.helipad)
                    && sim.entities().get(b.id).is_some_and(|e|
                        e.building_online() && !e.in_construction_bstate())
            }).min_by_key(|b| {
                let load = state.repair_queue.values().filter(|q| q.0 == b.id).count();
                (claimed.contains(&b.id) || !available(b), load, near(b))
            });
            if let Some(b) = choice && (claimed.contains(&b.id) || !available(b)) {
                orders.protect_patient(jet.id);
                state.orders.remove(&jet.id);
                state.repair_queue.insert(jet.id, (b.id, prior.map_or(view.frame, |q| q.1), pad.cell));
                return false;
            }
        }
        if last.is_none() && !contact(pad.id) {
            return true;
        }
        // A failed repair may also have sent a badly damaged jet back to its
        // pad. Recheck the queue before releasing it to the strike planner. A
        // lightly damaged one flies on, so an unpaid bay can't ground it.
        if last.is_some_and(|o| o.kind == ENTER && o.target == pad.id)
            && landed(jet, contact(pad.id))
            && (optional || wait_for_bay(jet.hp, ty.strength, true))
        {
            state.orders.remove(&jet.id);
            last = None;
        }
        // Queue on the pad, without claiming a slot or issuing a move.
        // Re-evaluate actual availability every think, including when no
        // safe takeoff point exists or the previous bay has been lost.
        let mut busy = false;
        let bay = last.is_none().then(|| view.own.iter().filter(|b| {
            if !b.kind.building() || distance_sq(pad.cell, b.cell) > 32 * 32
                || !facility(b).is_some_and(|t| t.unit_repair && !t.helipad)
                || !sim.entities().get(b.id).is_some_and(|e|
                    e.building_online() && !e.in_construction_bstate())
            {
                return false;
            }
            if claimed.contains(&b.id) || !available(b) {
                busy = true;
                return false;
            }
            !optional || affordable(b, spare)
        }).min_by_key(near)).flatten();
        if last.is_none() && bay.is_none() {
            return !optional && !wait_for_bay(jet.hp, ty.strength, busy);
        }
        // Leave room for takeoff and the transition to auto-return. Never divert
        // a sortie that is still coming home from its target.
        let staging = if last.is_none() {
            let Some(point) = [
                (-7, 8),
                (7, 8),
                (-7, -8),
                (7, -8),
                (0, 10),
                (0, -10),
                (10, 0),
                (-10, 0),
            ]
            .into_iter()
            .filter_map(|(dx, dy)| {
                Some((
                    pad.cell.0.checked_add_signed(dx)?,
                    pad.cell.1.checked_add_signed(dy)?,
                ))
            })
            .find(|&c| {
                reach_at(sim, MovementZone::Normal, c).is_some()
                    && !orders.blocks_ground_cell(c, false)
                    && !view.own.iter().any(|u| distance_sq(u.cell, c) <= 4)
                    && !view.contacts().any(|e| distance_sq(e.cell, c) <= 100)
            }) else {
                // A critical patient cannot safely take off to stage a repair.
                return !optional && !wait_for_bay(jet.hp, ty.strength, busy);
            };
            point
        } else {
            pad.cell
        };
        let mut send = |bay: &Own, kind, point: (u16, u16)| {
            if orders.held(jet.id) {
                return;
            }
            let command = if kind == APPROACH {
                Command::Move {
                    entity_id: jet.id,
                    target_rx: point.0,
                    target_ry: point.1,
                }
            } else {
                Command::MoveToObject {
                    entity_id: jet.id,
                    target_id: bay.id,
                }
            };
            orders.push([command]);
            state.orders.insert(
                jet.id,
                LastOrder {
                    kind,
                    target: bay.id,
                    frame: view.frame,
                },
            );
            orders.hold(jet.id);
        };
        if let Some(order) = last {
            let age = view.frame.saturating_sub(order.frame);
            if order.kind == ENTER {
                if order.target == pad.id && landed(jet, contact(order.target)) {
                    if jet.ammo_full {
                        state.orders.remove(&jet.id);
                        return true;
                    }
                    return false;
                }
                if age < APPROACH_TIMEOUT && order.target == pad.id {
                    return false;
                }
            } else if let Some(bay) = view.unit(order.target)
                && jet.hp < ty.strength
                && available(bay)
                && facility(bay).is_some_and(|t| t.unit_repair && !t.helipad)
            {
                if order.kind == SERVICE && (age < SERVICE_TIMEOUT || contact(bay.id) && !jet.airborne)
                    && !(age >= recovery::REVIEW_FRAMES && jet.mission == Some(MissionType::Attack))
                {
                    return false;
                }
                if order.kind == APPROACH && age < APPROACH_TIMEOUT
                    && !(age >= recovery::REVIEW_FRAMES && jet.mission == Some(MissionType::Attack))
                {
                    if returning {
                        send(bay, SERVICE, bay.cell);
                    }
                    return false;
                }
            }
            // A lost bay or an interrupted service also goes through the pad.
            if !orders.held(jet.id) {
                state.orders.remove(&jet.id);
                orders.enter(state, &[jet], pad.id);
                orders.hold(jet.id);
            }
            return false;
        }
        let Some(bay) = bay else { return false };
        claimed.insert(bay.id);
        spare = spare.saturating_sub(bill(jet, bay).unwrap_or(0));
        send(bay, APPROACH, staging);
        false
    });
    // Keep the outbound and return legs protected while the jet is
    // between entries in the pad queue. No extra clicks are necessary.
    for &id in original.keys() {
        if state.repair_queue.contains_key(&id)
            || state.orders.get(&id).is_some_and(|o| matches!(o.kind, APPROACH | SERVICE | ENTER))
        {
            orders.protect_patient(id);
            orders.reserve(id, Duty::Service);
        }
    }
    strike.sort_by_key(|j| original[&j.id]);
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::tests::{engineer_at, huts_view};
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    #[test]
    fn self_healing_jets_use_only_spare_funded_depots_and_yards() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nRepairRate=.016\nRepairStep=10\nRepairPercent=20%\n\
             [BuildingTypes]\n0=FIELD\n1=SHOP\n2=HARBOR\n[AircraftTypes]\n0=WING\n[VehicleTypes]\n0=CAR\n[CAR]\nStrength=300\nSpeed=6\n\
             [FIELD]\nStrength=1000\nHelipad=yes\nNumberOfDocks=4\nUnitReload=yes\n\
             [SHOP]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
             [HARBOR]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\nNaval=yes\n\
             [WING]\nStrength=200\nCost=2000\nAirportBound=yes\nDock=FIELD\nEliteAbilities=SELF_HEAL\n",
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 17, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Russians").unwrap();
        let mut spawn = |name: &str, kind, x| {
            let id = sim.spawn_object(name, "Russians", x, 20, 0, &rules).unwrap();
            Own {
                kind, type_id: sim.interner().get(name).unwrap(),
                hp: 50, mission: Some(MissionType::Sleep), ..engineer_at(id, (x, 20))
            }
        };
        let field = spawn("FIELD", Kind::Building, 20);
        let shop = spawn("SHOP", Kind::Building, 24);
        let yard = spawn("HARBOR", Kind::Building, 29);
        let jet = spawn("WING", Kind::Air, 20);
        let other = spawn("WING", Kind::Air, 21);
        let car = spawn("CAR", Kind::Vehicle, 27);
        for id in [jet.id, other.id] {
            let e = sim.entity_mut_for_test(id).unwrap();
            e.seldom.radio_contacts.insert(field.id);
            e.veterancy.set_elite();
            assert!(recovery::heals(&sim, &rules, id));
        }
        let mut view = huts_view(60, vec![field.clone(), shop.clone(), yard.clone(), jet.clone(), other.clone(), car.clone()], vec![]);
        view.owner = owner;
        let funds = |sim: &mut Simulation, n| {
            sim.houses_mut_for_test().get_mut(&owner).unwrap().economy_mut_for_test().set_credits_for_test(n);
        };
        let think = |sim: &Simulation, view: &View, state: &mut ArmyState, ids: &[u64]| {
            let mut strike: Vec<_> = ids.iter().map(|&id| view.unit(id).unwrap()).collect();
            let mut orders = Orders::new(owner, view.frame.into(), view.frame);
            orders.start_tasks(state, view, false);
            orders.during(Duty::Service, |orders| route(sim, &rules, view, state, orders, &mut strike));
            orders.finish_tasks(state, &mut vec![]);
            assert!(strike.is_empty());
            orders.into_groups().into_iter().flatten().map(|e| e.payload).collect::<Vec<_>>()
        };
        let cost = recovery::repair_bill(&sim, &rules, &jet, &shop).unwrap();
        assert!(cost > 0);
        let mut s = ArmyState::default();
        funds(&mut sim, recovery::CASH_RESERVE + cost - 1);
        assert!(think(&sim, &view, &mut s, &[jet.id]).is_empty());
        assert!(s.repair_queue.is_empty() && s.orders.is_empty());
        funds(&mut sim, recovery::CASH_RESERVE + cost);
        view.frame += 30;
        assert_eq!(think(&sim, &view, &mut s, &[jet.id, other.id]).len(), 1);
        assert_eq!(s.orders[&jet.id].target, shop.id);
        assert!(!s.orders.contains_key(&other.id));
        assert!(s.repair_queue.is_empty());

        // A queued surface patient owns the nearer bay. The second jet
        // stays on its pad, with no place in either line.
        funds(&mut sim, 10_000);
        let mut queued = ArmyState::default();
        queued.repair_queue.insert(car.id, (shop.id, 30, shop.cell));
        assert_eq!(think(&sim, &view, &mut queued, &[jet.id, other.id]).len(), 1);
        assert_eq!(queued.orders[&jet.id].target, yard.id);
        assert_eq!(queued.repair_queue.len(), 1);
        assert!(!queued.orders.contains_key(&other.id));

        // A jet lacking the ability gets first choice even if listed last.
        sim.entity_mut_for_test(other.id).unwrap().veterancy = Default::default();
        let mut mixed = ArmyState::default();
        assert_eq!(think(&sim, &view, &mut mixed, &[jet.id, other.id]).len(), 2);
        assert_eq!(mixed.orders[&other.id].target, shop.id);
        assert_eq!(mixed.orders[&jet.id].target, yard.id);

        view.frame += 30;
        view.own[3].airborne = true;
        view.own[3].mission = Some(MissionType::Enter);
        let mut broke = s.clone();
        for (state, bay) in [(&mut s, shop.id), (&mut queued, yard.id)] {
            assert_eq!(think(&sim, &view, state, &[jet.id]), vec![
                Command::MoveToObject { entity_id: jet.id, target_id: bay }
            ]);
        }
        funds(&mut sim, 0);
        assert!(think(&sim, &view, &mut broke, &[jet.id]).is_empty());
        assert_eq!(broke.orders[&jet.id].kind, ENTER);
        assert_eq!(broke.orders[&jet.id].target, field.id);
        view.frame += 30;
        assert!(think(&sim, &view, &mut broke, &[jet.id]).is_empty());
    }

    #[test]
    fn free_pad_repairs_and_enabled_healing_upgrades_work_without_cash() {
        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nPhobos=yes\nRepairStep=8\nRepairPercent=15%\n\
             [BuildingTypes]\n0=PAD\n1=BAY\n[AircraftTypes]\n0=JET\n\
             [PAD]\nStrength=1000\nHelipad=yes\nNumberOfDocks=4\nUnitReload=yes\nUnits.UseRepairCost=no\n\
             [BAY]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
             [JET]\nAirportBound=yes\nStrength=150\nDock=PAD\nCost=1200\n",
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 17, 64);
        sim.session_mut_for_test().set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let mut add = |name: &str, kind, x| {
            let id = sim.spawn_object(name, "Russians", x, 20, 0, &rules).unwrap();
            Own { kind, type_id: sim.interner().get(name).unwrap(), ..engineer_at(id, (x, 20)) }
        };
        let mut pad = add("PAD", Kind::Building, 20);
        let bay = add("BAY", Kind::Building, 25);
        let mut jet = add("JET", Kind::Air, 20);
        jet.mission = Some(MissionType::Sleep);
        jet.hp = 45;
        let actor = sim.entity_mut_for_test(jet.id).unwrap();
        actor.seldom.radio_contacts.insert(pad.id);
        actor.seldom.crate_multipliers.bump(crate::sim::crates::UpgradeKind::Healing);
        for (custom, working, extra, stay) in [
            (true, true, false, true),
            (true, false, false, false),
            (false, true, false, false),
            (false, true, true, true),
        ] {
            rules.set_phobos_for_test(custom);
            sim.session_mut_for_test().game_options_mut_for_test().extra_upgrade_crates = extra;
            pad.mission = Some(if working { MissionType::Repair } else { MissionType::Guard });
            let view = huts_view(90, vec![pad.clone(), bay.clone(), jet.clone()], vec![]);
            let mut strike = vec![&jet];
            let mut orders = Orders::new(view.owner, 90, 90);
            let mut state = ArmyState::default();
            route(&sim, &rules, &view, &mut state, &mut orders, &mut strike);
            assert!(strike.is_empty());
            assert_eq!(orders.into_groups().is_empty(), stay, "{custom} {working} {extra}");
            assert!(state.repair_queue.is_empty());
        }
    }

    #[test]
    fn a_critical_jet_waits_even_after_losing_the_bay() {
        assert!(wait_for_bay(75, 150, true));
        assert!(wait_for_bay(76, 150, true));
        assert!(wait_for_bay(25, 150, false));
        assert!(!wait_for_bay(150, 150, true));
    }

    #[test]
    fn a_loaded_jet_waits_for_a_vehicle_then_uses_the_free_bay() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=PAD\n1=BAY\n[AircraftTypes]\n0=JET\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\n\
             [PAD]\nStrength=1000\nHelipad=yes\nNumberOfDocks=4\nUnitReload=yes\n\
             [BAY]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
             [JET]\nAirportBound=yes\nStrength=150\nDock=PAD\nEliteAbilities=SELF_HEAL\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 17, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let pad = sim
            .spawn_object("PAD", "Russians", 20, 20, 0, &rules)
            .unwrap();
        let bay = sim
            .spawn_object("BAY", "Russians", 24, 24, 0, &rules)
            .unwrap();
        let jet = sim.spawn_object("JET", "Russians", 20, 20, 0, &rules).unwrap();
        sim.entity_mut_for_test(jet).unwrap().seldom.radio_contacts.insert(pad);
        let own = |id, name, kind, cell| Own {
            kind, type_id: sim.interner().get(name).unwrap(), ..engineer_at(id, cell)
        };
        let mut view = huts_view(60, vec![
            own(pad, "PAD", Kind::Building, (20, 20)),
            own(bay, "BAY", Kind::Building, (24, 24)),
            own(jet, "JET", Kind::Air, (20, 20)),
            own(99, "TANK", Kind::Vehicle, (25, 24)),
        ], vec![]);
        view.own[2].mission = Some(MissionType::Sleep);
        view.own[2].ammo_full = true;
        view.own[2].hp = 45;
        let mut state = ArmyState::default();
        state.orders.insert(99, LastOrder {kind: ENTER, frame: 30, target: bay});
        state.orders.insert(jet, LastOrder {kind: ENTER, frame: 30, target: pad});
        for busy in [true, false] {
            if !busy { state.orders.remove(&99); }
            let mut strike = vec![&view.own[2]];
            let mut orders = Orders::new(view.owner, 1, view.frame);
            route(&sim, &rules, &view, &mut state, &mut orders, &mut strike);
            assert!(strike.is_empty());
            assert_eq!(orders.into_groups().is_empty(), busy);
            assert_eq!(state.orders.get(&jet).map(|o| o.target), (!busy).then_some(bay));
            view.frame += 30;
        }
        // An interrupted wait survives the surface pass and cannot
        // turn into an attack, even after a second think in the air.
        let mut away = state.clone();
        away.orders.remove(&jet);
        away.repair_queue.insert(jet, (bay, 60, (20, 20)));
        let profiles = Profiles::new(sim.interner(), &rules);
        view.own[2].airborne = true;
        view.own[2].mission = Some(MissionType::Attack);
        for _ in 0..2 {
            let mut orders = Orders::new(view.owner, 1, view.frame);
            recovery::pull_back(&sim, &rules, &view, &profiles, &mut away, &mut orders);
            let mut strike = vec![&view.own[2]];
            route(&sim, &rules, &view, &mut away, &mut orders, &mut strike);
            assert!(strike.is_empty());
            assert_eq!(away.repair_queue[&jet].1, 60);
            assert_eq!(away.orders[&jet].target, pad);
            view.own[2].mission = Some(MissionType::Enter);
        }
        view.own[2].airborne = false;
        view.own[2].mission = Some(MissionType::Sleep);
        // A failed takeoff is retried after the review window. A busy
        // berth does not make the grounded jet available for a sortie.
        for (age, retried) in [(99, false), (100, true)] {
            view.frame = 90 + age;
            let mut strike = vec![&view.own[2]];
            let mut orders = Orders::new(view.owner, 1, view.frame);
            route(&sim, &rules, &view, &mut state, &mut orders, &mut strike);
            assert!(strike.is_empty());
            assert_eq!(!orders.into_groups().is_empty(), retried);
        }
        // A promoted plane with a real healing ability can wait on
        // the pad even with an open bay. Full health releases it.
        sim.entity_mut_for_test(jet).unwrap().veterancy.set_elite();
        for hp in [45, 149, 150] {
            view.own[2].hp = hp;
            let mut strike = vec![&view.own[2]];
            let mut orders = Orders::new(view.owner, 1, view.frame);
            let mut promoted = ArmyState::default();
            route(&sim, &rules, &view, &mut promoted, &mut orders, &mut strike);
            assert_eq!(strike.is_empty(), hp < 150);
            assert!(promoted.repair_queue.is_empty() && orders.into_groups().is_empty());
        }
        sim.entity_mut_for_test(jet).unwrap().veterancy = Default::default();
        view.own[2].hp = 45;
        // Losing the last repair bay does not make a critical jet fit to fly.
        view.own.remove(1);
        state.orders.clear();
        let mut strike = vec![&view.own[1]];
        let mut orders = Orders::new(view.owner, 1, view.frame);
        route(&sim, &rules, &view, &mut state, &mut orders, &mut strike);
        assert!(strike.is_empty());
        assert!(orders.into_groups().is_empty());
    }

    #[test]
    fn service_only_on_return_then_back_to_pad_even_when_loaded() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=PAD\n1=BAY\n[AircraftTypes]\n0=JET\n\
             [PAD]\nStrength=1000\nHelipad=yes\nNumberOfDocks=4\nUnitReload=yes\n\
             [BAY]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
             [JET]\nAirportBound=yes\nStrength=150\nDock=PAD\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 17, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let pad = sim
            .spawn_object("PAD", "Russians", 20, 20, 0, &rules)
            .unwrap();
        let bay = sim
            .spawn_object("BAY", "Russians", 24, 24, 0, &rules)
            .unwrap();
        let unit = |id, name, kind, cell| Own {
            kind,
            type_id: sim.interner().get(name).unwrap(),
            ..engineer_at(id, cell)
        };
        let mut view = huts_view(
            30,
            vec![
                unit(pad, "PAD", Kind::Building, (20, 20)),
                unit(bay, "BAY", Kind::Building, (24, 24)),
                unit(90, "JET", Kind::Air, (30, 30)),
            ],
            vec![],
        );
        let mut state = ArmyState::default();
        let mut think = |state: &mut ArmyState, mission, hp| {
            view.frame += 30;
            view.own[2].airborne = true;
            view.own[2].mission = Some(mission);
            view.own[2].hp = hp;
            let mut group = vec![&view.own[2]];
            let mut orders = Orders::new(view.owner, 1, view.frame);
            route(&sim, &rules, &view, state, &mut orders, &mut group);
            (
                group.len(),
                orders
                    .into_groups()
                    .into_iter()
                    .flatten()
                    .map(|e| e.payload)
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(think(&mut state, MissionType::Attack, 50).0, 1);
        assert_eq!(think(&mut state, MissionType::Enter, 50), (1, vec![]));
        state.orders.insert(
            90,
            LastOrder {
                kind: APPROACH,
                target: bay,
                frame: 90,
            },
        );
        assert_eq!(
            think(&mut state, MissionType::Enter, 50).1,
            vec![Command::MoveToObject {
                entity_id: 90,
                target_id: bay
            }]
        );
        assert_eq!(think(&mut state, MissionType::Guard, 125), (0, vec![]));
        assert_eq!(
            think(&mut state, MissionType::Guard, 150).1,
            vec![Command::clicked_mission(
                90,
                MissionType::Enter,
                TargetKind::Entity(pad)
            )]
        );
        assert_eq!(think(&mut state, MissionType::Enter, 150), (0, vec![]));
        assert!(!landed(&view.own[2], true));
        view.own[2].mission = Some(MissionType::Sleep);
        view.own[2].airborne = false;
        assert!(landed(&view.own[2], true));
        assert!(!landed(&view.own[2], false));

        // If the old target no longer offers a pad, switch immediately.
        state.orders.insert(90, LastOrder { kind: ENTER, target: bay, frame: view.frame });
        let mut group = vec![&view.own[2]];
        let mut orders = Orders::new(view.owner, 1, view.frame);
        route(&sim, &rules, &view, &mut state, &mut orders, &mut group);
        assert_eq!(state.orders[&90].target, pad);

        // With no pad, an active trip may finish but cannot hold a jet past
        // either timeout. An already lost pad releases its return order too.
        view.own.remove(0);
        view.own[1].hp = 50;
        for (kind, target, age, held) in [
            (APPROACH, bay, 449, true),
            (APPROACH, bay, 450, false),
            (SERVICE, bay, 899, true),
            (SERVICE, bay, 900, false),
            (ENTER, pad, 1, false),
        ] {
            view.frame = 1000 + age;
            state.orders.insert(90, LastOrder { kind, target, frame: 1000 });
            let mut group = vec![&view.own[1]];
            let mut orders = Orders::new(view.owner, 1, view.frame);
            route(&sim, &rules, &view, &mut state, &mut orders, &mut group);
            assert_eq!(state.orders.contains_key(&90), held);
            assert_eq!(group.is_empty(), held);
            assert!(orders.into_groups().is_empty());
        }
    }
    #[test]
    fn ground_patients_and_jets_share_both_lines_without_double_booking() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=PAD\n1=BAY\n2=PORT\n[PORT]\nStrength=600\nNaval=yes\nUnitRepair=yes\nNumberOfDocks=1\n[AircraftTypes]\n0=JET\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\n\
             [PAD]\nStrength=1000\nHelipad=yes\nNumberOfDocks=4\nUnitReload=yes\n\
             [BAY]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
             [JET]\nAirportBound=yes\nStrength=150\nDock=PAD\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 17, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let pad = sim
            .spawn_object("PAD", "Russians", 20, 20, 0, &rules)
            .unwrap();
        let bay = sim
            .spawn_object("BAY", "Russians", 24, 24, 0, &rules)
            .unwrap();
        let jet = sim.spawn_object("JET", "Russians", 20, 20, 0, &rules).unwrap();
        sim.entity_mut_for_test(jet).unwrap().seldom.radio_contacts.insert(pad);
        let port = sim.spawn_object("PORT", "Russians", 30, 24, 0, &rules).unwrap();
        let second = sim.spawn_object("JET", "Russians", 21, 20, 0, &rules).unwrap();
        sim.entity_mut_for_test(second).unwrap().seldom.radio_contacts.insert(pad);
        let own = |id, name, kind, cell| Own {
            kind, type_id: sim.interner().get(name).unwrap(), ..engineer_at(id, cell)
        };
        let mut view = huts_view(60, vec![
            own(pad, "PAD", Kind::Building, (20, 20)),
            own(bay, "BAY", Kind::Building, (24, 24)),
            own(jet, "JET", Kind::Air, (20, 20)),
            own(99, "TANK", Kind::Vehicle, (25, 24)),
        ], vec![]);
        view.own[2].mission = Some(MissionType::Sleep);
        view.own[2].ammo_full = true;
        view.own[2].hp = 45;
        let mut state = ArmyState::default();
        let mut other = view.own[2].clone();
        other.id = second;
        view.own.push(other);
        view.own.push(own(port, "PORT", Kind::Building, (30, 24)));
        view.own.push(own(98, "TANK", Kind::Naval, (31, 24)));
        view.own.sort_by_key(|u| u.id);
        for (id, target) in [(99, bay), (98, port)] {
            state.orders.insert(id, LastOrder { kind: ENTER, frame: 30, target });
        }
        let mut orders = Orders::new(view.owner, 1, view.frame);
        let mut strike = vec![view.unit(jet).unwrap(), view.unit(second).unwrap()];
        route(&sim, &rules, &view, &mut state, &mut orders, &mut strike);
        assert!(strike.is_empty() && orders.groups().is_empty());
        assert_eq!(state.repair_queue[&jet].0, bay);
        assert_eq!(state.repair_queue[&second].0, port);

        state.orders.remove(&98);
        view.frame += 30;
        let mut orders = Orders::new(view.owner, 2, view.frame);
        let mut strike = vec![view.unit(jet).unwrap(), view.unit(second).unwrap()];
        route(&sim, &rules, &view, &mut state, &mut orders, &mut strike);
        assert_eq!(state.orders[&jet].target, port);
        assert!(!state.orders.contains_key(&second));
        assert!(state.repair_queue.contains_key(&second));
        assert!(!state.repair_queue.contains_key(&jet));
        assert_eq!(state.orders[&99].target, bay);
    }
}
