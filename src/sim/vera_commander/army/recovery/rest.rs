//! Recovery without a repair bay. The patient is its own provider, so
//! normal service reservations protect it without claiming a facility.
use super::*;

type Cell = (u16, u16);

pub(in super::super) fn heals(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    use crate::sim::combat::veterancy;
    use crate::sim::self_heal::{SelfHealArm, contributor_count, gain_arm};
    let Some(e) = sim.entities().get(id) else {
        return false;
    };
    let Some(ty) = sim.interner().object_type(e.type_ref(), rules) else {
        return false;
    };
    if sim.session().extra_upgrade_crates()
        && e.seldom.crate_multipliers.heal_amount(ty.strength) > 0
    {
        return true;
    }
    if veterancy::holds_self_heal(e, ty) {
        if rules.ares() {
            let rank = e.veterancy.rank_kind();
            let (amount, limit) = ty
                .techno_combat()
                .self_healing()
                .amount_and_max(rank as usize);
            if amount > 0
                && f64::from_bits(limit.bits()) * f64::from(ty.strength)
                    >= f64::from(ty.strength - 1)
            {
                return true;
            }
        } else if veterancy::self_heal_interval_frames(rules.general.repair_rate_minutes) != 0 {
            return true;
        }
    }
    // A hospital covers infantry and organic vehicles. A machine shop
    // covers other vehicles. Recheck ownership even between heal pulses.
    let arm = if rules.phobos() {
        let Some(arm) = gain_arm(ty) else {
            return false;
        };
        arm
    } else if e.category().is_infantry() || e.category().is_unit() && ty.organic {
        SelfHealArm::Infantry
    } else if e.category().is_unit() {
        SelfHealArm::Units
    } else {
        return false;
    };
    if arm.frames(rules) == 0 || arm.amount(rules) <= 0 {
        return false;
    }
    if rules.phobos() {
        return contributor_count(
            sim.interner(),
            sim.session(),
            sim.houses(),
            sim.house_alliances(),
            e.owner(),
            arm,
            rules,
            None,
        ) > 0;
    }
    sim.houses().get(&e.owner()).is_some_and(|house| match arm {
        SelfHealArm::Infantry => house.self_heal_infantry() > 0,
        SelfHealArm::Units => house.self_heal_units() > 0,
    })
}

// Prefer the previous refuge while it stays clear. Leave a safe position
// alone. If surrounded, take a shorter step out of the heaviest fire.
pub(super) fn refuge(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    unit: &Own,
    hull: &Profile,
    orders: &Orders<'_>,
    previous: Option<Cell>,
    risk: impl Fn(Cell) -> i64,
) -> Option<Cell> {
    let from = unit.cell;
    let initial = risk(from);
    let reach = reach_of(sim, profiles, unit);
    // A clear destination across a second battery is a poor escape.
    // Prefer a route that never exceeds the current exposure.
    let route_clear = |at: Cell| {
        let n = from.0.abs_diff(at.0).max(from.1.abs_diff(at.1));
        (2..n).step_by(2).all(|i| {
            let along = |a: u16, b: u16| {
                ((u32::from(a) * u32::from(n - i) + u32::from(b) * u32::from(i)) / u32::from(n))
                    as u16
            };
            risk((along(from.0, at.0), along(from.1, at.1))) <= initial
        })
    };
    let free = |at: Cell| {
        if at == from {
            return true;
        }
        if sim
            .playfield_bounds()
            .is_some_and(|b| !b.contains_geometry_packed(i32::from(at.0), i32::from(at.1)))
        {
            return false;
        }
        hull.flies
            || (!orders.blocks_ground_cell(at, false)
                && reach.is_some_and(|r| reaches(sim, r, at, 0))
                && sim.occupancy().get(at.0, at.1).is_none_or(|occ| {
                    occ.iter_layer(MovementLayer::Ground)
                        .all(|o| o.entity_id == unit.id)
                }))
    };
    // Self-healing has no docking point. A unit that stops just off
    // the marker can recover there instead of circling the same cell.
    // Check live exposure first, including after a new threat arrives.
    if initial == 0 && previous.is_some_and(|at| distance_sq(from, at) <= 4) {
        return Some(from);
    }
    if let Some(at) = previous.filter(|&at| risk(at) == 0 && free(at) && route_clear(at)) {
        return Some(at);
    }
    if initial == 0 {
        return Some(from);
    }
    let mut best = None;
    // Leave room for a mobile gun to follow during the next turn.
    // A short hop to the first clear cell lets it shoot again as we brake.
    let rings = if hull.flies { [14, 20, 28, 9, 5] } else { [5, 9, 14, 20, 28] };
    for step in rings {
        for dx in -step..=step {
            for dy in [-step, step] {
                for (x, y) in [(dx, dy), (dy, dx)] {
                    let (Some(x), Some(y)) =
                        (from.0.checked_add_signed(x), from.1.checked_add_signed(y))
                    else {
                        continue;
                    };
                    let at = (x, y);
                    let exposure = risk(at);
                    if exposure >= initial {
                        continue;
                    }
                    // Prefer a heading that leaves the firing arc early.
                    let exposed = hull.flies && risk(toward(from, at, 5)) > 0;
                    let key = (
                        false,
                        exposure,
                        (exposed, distance_sq(from, at)),
                        distance_sq(view.base_center, at),
                        at,
                    );
                    if best.is_none_or(|old| key < old) && free(at) {
                        let key = (!route_clear(at), key.1, key.2, key.3, key.4);
                        if best.is_none_or(|old| key < old) {
                            best = Some(key);
                        }
                    }
                }
            }
        }
        if best.is_some_and(|k| !k.0 && k.1 == 0) {
            break;
        }
    }
    best.map(|k| k.4)
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::super::tests::{engineer_at, huts_view};
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};

    #[test]
    fn both_stock_organic_swimmers_receive_paid_yard_repairs() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        for (name, yard, natural) in [("DLPH", "GAYARD", false), ("SQD", "NAYARD", true)] {
            let mut sim = rival_arena_with_size(rules, 7, 64);
            sim.intern_rule_type_ids(rules);
            sim.resolve_type_handles(rules);
            flood(
                &mut sim,
                rules,
                64,
                (0..64).flat_map(|y| (24..64).map(move |x| (x, y))),
            );
            let pier = sim
                .spawn_object(yard, "Russians", 30, 30, 0, rules)
                .unwrap();
            let id = sim
                .spawn_object(name, "Russians", 37, 31, 0, rules)
                .unwrap();
            let house = sim.interner().get("Russians").unwrap();
            sim.houses_mut_for_test()
                .get_mut(&house)
                .unwrap()
                .economy_mut_for_test()
                .set_credits_for_test(10_000);
            sim.entities_mut_for_test()
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(20);
            assert_eq!(heals(&sim, rules, id), natural, "{name}");
            let cmd = Command::clicked_mission(
                id,
                MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(pier),
            );
            assert!(sim.apply_command("Russians", &cmd, Some(rules)), "{name}");
            let mut pulse = false;
            for _ in 0..450 {
                let hp = sim.entities().health(id).unwrap().current();
                sim.advance_tick(&[], Some(rules), None, None, 33);
                let after = sim.entities().health(id).unwrap().current();
                if after > hp + 1
                    && sim
                        .entities()
                        .get(pier)
                        .unwrap()
                        .seldom
                        .radio_contacts
                        .contains(id)
                {
                    pulse = true;
                    break;
                }
            }
            assert!(
                pulse,
                "{name} must receive a dock pulse larger than passive regeneration"
            );
        }
    }

    #[test]
    fn a_resting_flier_clears_the_platform_bonus_and_leaves_room_for_pursuit() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=GLIDER\n1=CHASE\n2=SHORT\n3=GROUND\n\
             [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [GLIDER]\nConsideredAircraft=yes\nStrength=600\nSpeed=15\nJumpjet=yes\nSelfHealing=yes\nPrimary=Gun\n\
             [CHASE]\nSpeed=8\nStrength=200\nAirRangeBonus=4\nPrimary=Missile\n\
             [SHORT]\nSpeed=8\nStrength=200\nPrimary=Missile\n\
             [GROUND]\nSpeed=8\nStrength=200\nAirRangeBonus=4\nPrimary=Gun\n\
             [Missile]\nDamage=60\nROF=40\nRange=6\nWarhead=AP\nProjectile=Air\n\
             [Air]\nAA=yes\nAG=no\n[Gun]\nDamage=50\nRange=5\nROF=10\nProjectile=Shell\nWarhead=AP\n[Shell]\nAG=yes\n"
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 7, 96);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let id = sim.spawn_object("GLIDER", "Russians", 40, 40, 0, &rules).unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let key = |name| sim.interner().get(name).unwrap();
        let from = (40, 40);
        let u = Own {
            type_id: key("GLIDER"), hp: 160, airborne: true, kind: Kind::Air,
            mission: Some(MissionType::Move), ..engineer_at(id, from)
        };
        let mut view = huts_view(90, vec![u], vec![]);
        view.owner = key("Russians");
        for (name, danger) in [("CHASE", true), ("SHORT", false), ("GROUND", false)] {
            view.seen = vec![Seen {
                id: id+1, type_id: key(name), owner: key("Americans"),
                kind: Kind::Vehicle, cell: (31, 41), hp: 200,
                on_bridge: false, cargo: vec![], invulnerable: false,
            }];
            let mut state = ArmyState::default();
            state.repair_queue.insert(id, (id, 60, from));
            let mut orders = Orders::new(view.owner, 0, view.frame);
            super::super::pull_back(&sim, &rules, &view, &profiles, &mut state, &mut orders);
            let goal = state.repair_queue[&id].2;
            assert_eq!(goal != from, danger, "{name}");
            if !danger {
                assert!(orders.groups().is_empty(), "already stopped at the refuge");
            } else {
                assert!(distance_sq(goal, from) >= 14 * 14 && goal.0 > from.0);
                assert!(orders.groups().iter().flatten().any(|o| matches!(o.payload,
                    Command::Move { entity_id, .. } if entity_id == id)));
            }
        }
    }

    #[test]
    fn recovery_uses_live_abilities_and_releases_at_full_health() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[General]\nRepairRate=.016\n[VehicleTypes]\n0=SWIM\n1=SCOUT\n2=FLIER\n3=RIG\n\
             [RIG]\nStrength=200\nSpeed=6\nSelfHealing=yes\nDeploysInto=WORKSITE\nResourceGatherer=yes\n\
             [SWIM]\nStrength=200\nOrganic=yes\nNaval=yes\nUnderwater=yes\nSpeed=6\nPrimary=Gun\nMovementZone=Water\nSpeedType=Float\n\
             [SCOUT]\nStrength=200\nSpeed=6\nPrimary=Gun\nEliteAbilities=SELF_HEAL\n\
             [FLIER]\nStrength=200\nSpeed=8\nPrimary=Gun\nJumpjet=yes\nSelfHealing=yes\n\
             [InfantryTypes]\n0=RANGER\n1=PLAIN\n[RANGER]\nSelfHealing=yes\nStrength=200\nSpeed=6\nPrimary=Gun\n\
             [PLAIN]\nStrength=200\nSpeed=6\nPrimary=Gun\n[Water]\nFloat=100%\n\
             [Gun]\nDamage=50\nRange=5\nROF=10\nProjectile=Shell\nWarhead=AP\n[Shell]\nAG=yes\n\
             [BuildingTypes]\n0=PIER\n1=WORKSITE\n[WORKSITE]\nRefinery=yes\nStrength=200\n[PIER]\nNaval=yes\nUnitRepair=yes\nStrength=1000\nNumberOfDocks=1\n"
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 7, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        flood(
            &mut sim,
            &rules,
            64,
            (0..64).flat_map(|y| (32..64).map(move |x| (x, y))),
        );
        let yard = sim
            .spawn_object("PIER", "Russians", 35, 21, 0, &rules)
            .unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let owner = sim.interner().get("Russians").unwrap();
        let mut units = vec![Own {
            type_id: sim.interner().get("PIER").unwrap(),
            kind: Kind::Building,
            hp: 1000,
            ..engineer_at(yard, (35, 21))
        }];
        let mut patients = vec![];
        for (name, x) in [
            ("SWIM", 44),
            ("SCOUT", 18),
            ("FLIER", 20),
            ("RANGER", 22),
            ("PLAIN", 24),
            ("RIG", 26),
        ] {
            let id = sim
                .spawn_object(name, "Russians", x, 21, 0, &rules)
                .unwrap();
            let type_id = sim.interner().get(name).unwrap();
            let kind = profiles.get(type_id).unwrap().kind;
            if name == "SCOUT" {
                assert!(!heals(&sim, &rules, id));
                sim.entity_mut_for_test(id).unwrap().veterancy.set_elite();
            }
            if matches!(name, "SCOUT" | "FLIER" | "RANGER") {
                assert!(heals(&sim, &rules, id), "{name}");
                patients.push(id);
            }
            units.push(Own {
                type_id,
                kind,
                hp: 40,
                mission: Some(MissionType::Attack),
                ..engineer_at(id, (x, 21))
            });
        }
        let swimmer = units[1].id;
        let plain = units[5].id;
        let rig = units[6].id;
        assert!(heals(&sim, &rules, rig));
        units[6].mission = Some(MissionType::Move);
        let mut view = huts_view(90, units, vec![]);
        view.owner = owner;
        let flier = &view.own[3];
        let hull = profiles.get(flier.type_id).unwrap();
        let orders = Orders::new(owner, 90, 90);
        let near = (flier.cell.0 + 1, flier.cell.1 + 1);
        let far = (flier.cell.0 + 5, flier.cell.1);
        for (marker, danger, expected) in [
            (near, false, flier.cell),
            (near, true, near),
            (far, false, far),
        ] {
            assert_eq!(refuge(&sim, &view, &profiles, flier, hull, &orders,
                Some(marker), |c| i64::from(danger && c == flier.cell)), Some(expected));
        }
        let mut state = ArmyState::default();
        state.repair_queue.insert(rig, (rig, 60, (26, 21)));
        for (frame, hp) in [(90, 40), (120, 180), (150, 200)] {
            view.frame = frame;
            for u in &mut view.own {
                if patients.contains(&u.id) {
                    u.hp = hp;
                    if frame > 90 {
                        u.mission = Some(MissionType::Guard);
                    }
                }
            }
            review(&sim, &rules, &view, &profiles, &mut state);
            let mut o = Orders::new(owner, frame.into(), frame);
            o.start_tasks(&mut state, &view, false);
            let held = o.during(Duty::Service, |o| {
                pull_back(&sim, &rules, &view, &profiles, &mut state, o)
            });
            for &id in &patients {
                assert_eq!(held.contains(&id), hp < 200, "{frame} {id}");
                assert_eq!(
                    state.repair_queue.get(&id).map(|q| q.0),
                    (hp < 200).then_some(id)
                );
                if hp < 200 {
                    assert!(!o.reserve(id, Duty::Engage));
                }
            }
            assert!(!held.contains(&plain));
            assert!(!held.contains(&rig) && !state.repair_queue.contains_key(&rig));
            assert!(!state.orders.contains_key(&rig));
            assert_eq!(state.orders[&swimmer].target, yard);
            o.finish_tasks(&mut state, &mut vec![]);
        }
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.grant_self_heal(1, 0);
        assert!(heals(&sim, &rules, swimmer));
        assert!(heals(&sim, &rules, plain));
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .revoke_self_heal(1, 0);
        assert!(!heals(&sim, &rules, swimmer));
        assert!(!heals(&sim, &rules, plain));
    }

    #[test]
    fn optional_repairs_yield_to_dependent_patients_and_preserve_cash() {
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[General]\nRepairRate=.016\nRepairStep=10\nRepairPercent=20%\n\
             [AircraftTypes]\n0=JET\n[JET]\nStrength=300\nAirportBound=yes\nDock=PAD\n\
             [VehicleTypes]\n0=REGEN\n1=REGULAR\n2=CREW\n\
             [REGEN]\nStrength=300\nCost=3000\nSpeed=5\nArmor=heavy\nPrimary=Gun\nSelfHealing=yes\n\
             [REGULAR]\nStrength=300\nCost=200\nSpeed=5\nArmor=heavy\nPrimary=Gun\n\
             [CREW]\nStrength=200\nSpeed=8\nArmor=light\nPrimary=Tool\nSecondary=Gun\n\
             [Tool]\nDamage=-20\nRange=2\nROF=10\nProjectile=Shell\nWarhead=AP\n\
             [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Gun]\nDamage=40\nRange=5\nROF=30\nProjectile=Shell\nWarhead=AP\n[Shell]\nAG=yes\n\
             [BuildingTypes]\n0=BAY\n[BAY]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n"
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 7, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let profiles = Profiles::new(sim.interner(), &rules);
        let owner = sim.interner().get("Russians").unwrap();
        let mut add = |name: &str, x, hp| {
            let id = sim
                .spawn_object(name, "Russians", x, 22, 0, &rules)
                .unwrap();
            let type_id = sim.interner().get(name).unwrap();
            let kind = profiles.get(type_id).unwrap().kind;
            sim.entities_mut_for_test()
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(hp);
            Own {
                kind,
                type_id,
                hp,
                mission: Some(MissionType::Guard),
                ..engineer_at(id, (x, 22))
            }
        };
        let bay = add("BAY", 20, 500);
        let regen = add("REGEN", 25, 40);
        let crew = add("CREW", 26, 200);
        let regular = add("REGULAR", 27, 190);
        let mut jet = add("JET", 30, 140);
        jet.kind = Kind::Air;
        let diagnose = |sim: &Simulation, units: Vec<Own>, state: &mut ArmyState, frame: u32| {
            let mut view = huts_view(frame, units, vec![]);
            view.owner = owner;
            view.base_center = (20, 22);
            review(sim, &rules, &view, &profiles, state);
            let mut o = Orders::new(owner, frame.into(), frame);
            o.start_tasks(state, &view, false);
            o.during(Duty::Service, |o| {
                pull_back(sim, &rules, &view, &profiles, state, o)
            });
            o.finish_tasks(state, &mut vec![]);
        };
        for (credits, eligible) in [(100, false), (CASH_RESERVE + 1, false), (10000, true)] {
            sim.houses_mut_for_test()
                .get_mut(&owner)
                .unwrap()
                .economy_mut_for_test()
                .set_credits_for_test(credits);
            let mut s = ArmyState::default();
            diagnose(&sim, vec![bay.clone(), regen.clone()], &mut s, 90);
            assert_eq!(
                s.orders
                    .get(&regen.id)
                    .is_some_and(|o| o.kind == ENTER && o.target == bay.id),
                eligible,
                "{credits}"
            );
            assert_eq!(s.repair_queue.contains_key(&regen.id), !eligible);
        }
        let mut s = ArmyState::default();
        diagnose(
            &sim,
            vec![bay.clone(), regen.clone(), regular.clone()],
            &mut s,
            90,
        );
        assert_eq!(s.orders[&regular.id].target, bay.id);
        assert_eq!(s.repair_queue[&regen.id].0, regen.id);
        let mut s = ArmyState::default();
        diagnose(
            &sim,
            vec![bay.clone(), regen.clone(), crew.clone()],
            &mut s,
            90,
        );
        assert_eq!(s.orders[&crew.id].target, regen.id);
        assert!(!s.orders.contains_key(&regen.id));
        // A new, less damaged patient needs this crew more, even after
        // the old patient crosses the usual 80 percent cutoff.
        let mut part = regen.clone();
        part.hp = 265;
        diagnose(
            &sim,
            vec![bay.clone(), part, crew.clone(), regular.clone()],
            &mut s,
            120,
        );
        assert_eq!(s.orders[&crew.id].target, regular.id);
        assert_eq!(s.repair_queue[&regen.id].0, regen.id);
        assert!(!s.orders.contains_key(&regen.id));
        // The aircraft already waiting on its pad owns the next opening.
        let mut queued = ArmyState::default();
        queued.repair_queue.insert(jet.id, (bay.id, 60, (20, 21)));
        diagnose(&sim, vec![bay.clone(), regen.clone(), jet], &mut queued, 90);
        assert_eq!(queued.repair_queue[&regen.id].0, regen.id);
        assert_eq!(queued.repair_queue.len(), 2);
        assert!(!queued.orders.contains_key(&regen.id));
        // A drop in cash cancels an optional approach, without placing
        // this patient at the front of the regular queue.
        let mut trip = ArmyState::default();
        diagnose(&sim, vec![bay.clone(), regen.clone()], &mut trip, 90);
        assert_eq!(trip.orders[&regen.id].kind, ENTER);
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .economy_mut_for_test()
            .set_credits_for_test(0);
        let mut approaching = regen.clone();
        approaching.mission = Some(MissionType::Enter);
        diagnose(&sim, vec![bay.clone(), approaching], &mut trip, 120);
        assert!(!trip.orders.contains_key(&regen.id));
        assert_eq!(trip.repair_queue[&regen.id].0, regen.id);
        let mut v = huts_view(
            150,
            vec![regen.clone(), crew.clone(), regular.clone()],
            vec![],
        );
        v.owner = owner;
        let mut state = ArmyState::default();
        let mut o = Orders::new(owner, 150, 150);
        repair_vehicles(
            &sim,
            &rules,
            &v,
            &profiles,
            &mut state,
            &mut o,
            &v.army().collect::<Vec<_>>(),
            &[],
            true,
            &mut vec![],
        );
        assert_eq!(state.orders[&crew.id].target, regular.id);
    }
}
