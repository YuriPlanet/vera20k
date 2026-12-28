//! Reserve a mobile firing platform for combat infantry before routine drafts.
use super::*;

/// A single engineer should use a shuttle or a gunner vehicle instead.
pub(super) fn carrier(p: &Profile) -> bool {
    p.kind == Kind::Vehicle && p.open_topped && !p.gunner && p.passengers > 1
}

// Prefer one deployable rifle and one deployable anti-armor weapon. Use
// the weapon selected aboard, which may differ from the one used on foot.
pub(in super::super) fn role(profiles: &Profiles, car: InternedId, rider: InternedId) -> u8 {
    let Some(foot) = profiles.get(rider) else {
        return 0;
    };
    let Some(gun) = profiles.part(Part::Rider(car, rider)) else {
        return 0;
    };
    if !foot.deploys || !gun.hits_ground() {
        0
    } else if gun.hits_air()
        && gun.vs_plain[crate::rules::armor::armor_index("heavy").index()]
            > gun.vs_plain[crate::rules::armor::ArmorId::NONE.index()]
    {
        2
    } else if gun.vs_plain[crate::rules::armor::ArmorId::NONE.index()]
        > gun.vs_plain[crate::rules::armor::armor_index("heavy").index()]
    {
        1
    } else {
        0
    }
}

const CORE: u8 = 1 | 2;

pub(super) fn missing(car: &Own, profiles: &Profiles, view: &View, state: &ArmyState) -> u8 {
    let assigned = state.boarding.iter().filter_map(|(&unit, &(to, _))| {
        (to == car.id)
            .then(|| view.unit(unit))
            .flatten()
            .map(|u| u.type_id)
    });
    car.cargo
        .iter()
        .copied()
        .chain(assigned)
        .fold(CORE, |need, id| need & !role(profiles, car.type_id, id))
}

// Save a final seat for a missing weapon only if it can be trained now.
// The ordinary crew wait bounds the delay if cash or production changes.
pub(super) fn save_seat(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    car: &Own,
    state: &mut ArmyState,
    need: u8,
) -> bool {
    if need == 0
        || !near_base(view, car.cell)
        || !can_board(state, car)
        || state
            .crew_wait
            .get(&car.id)
            .is_some_and(|&since| view.frame.saturating_sub(since) >= BOARD_FRAMES)
    {
        return false;
    }
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, view.owner);
    let funds = crate::sim::credit_income::available_money(sim.houses(), view.owner);
    let possible =
        super::super::crew_plan::crew_types_with_roster(sim, rules, view.owner, profiles, &roster)
            .into_iter()
            .any(|(id, cost)| {
                cost <= funds
                    && (role(profiles, car.type_id, id) & need != 0)
                    && tech_rides::fits_type(sim, rules, car, id)
            });
    if possible {
        state.crew_wait.entry(car.id).or_insert(view.frame);
    }
    possible
}

/// Keep a home crew together until it boards. Suppressing later orders alone
/// would still let a defense or ferry planner count these units and remove
/// them from the pool that renews their seat.
#[allow(
    clippy::too_many_arguments,
    reason = "uses the same inputs as fill_carriers"
)]
pub(super) fn assemble(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &Orders<'_>,
    walkers: &[&Own],
    view: &View,
    memory: &Memory,
    tuning: &BrainTuning,
) -> BTreeSet<u64> {
    let mut reserved = BTreeSet::new();
    let mut enemy = None;
    for &carrier in walkers {
        let Some(p) = profiles.get(carrier.type_id) else {
            continue;
        };
        if !self::carrier(p)
            || p.no_manual_enter
            || carrier.passengers as i32 >= p.passengers
            || !can_board(state, carrier)
        {
            continue;
        }
        let eligible = |u: &Own| {
            !u.docked
                && !u.deployed
                && !u.deploy_transitioning
                && !orders.held(u.id)
                && can_board(state, u)
                && !matches!(
                    orders.duty_of(state, u.id),
                    Some(
                        Duty::Service
                            | Duty::Evade
                            | Duty::Withdraw
                            | Duty::Transport
                            | Duty::Defend
                    )
                )
                && !state.trips.iter().any(|t| t.passengers.contains(&u.id))
                && !state.drops.iter().any(|d| d.passengers.contains(&u.id))
        };
        if !eligible(carrier) {
            continue;
        }
        let heads = rules.ares_form()
            && sim
                .interner()
                .object_type(carrier.type_id, rules)
                .is_some_and(|ty| !ty.ares_passengers_by_size);
        let size_of = |ty| {
            if heads {
                1
            } else {
                profiles.get(ty).map_or(1, |r| r.size.max(1))
            }
        };
        let mut room = p.passengers - carrier.cargo.iter().copied().map(size_of).sum::<i32>();
        // Existing riders have first claim. A new seat is offered only near
        // home, before routine defenders and transports choose their units.
        let mut candidates: Vec<_> = walkers
            .iter()
            .copied()
            .filter_map(|u| {
                if u.kind != Kind::Infantry || reserved.contains(&u.id) {
                    return None;
                }
                let old = match state.boarding.get(&u.id) {
                    Some(&(to, since))
                        if to == carrier.id && view.frame.saturating_sub(since) < BOARD_FRAMES =>
                    {
                        true
                    }
                    Some(_) => return None,
                    None => false,
                };
                let d = distance_sq(u.cell, carrier.cell);
                let reach = if old { 2 * BOARD_CELLS } else { BOARD_CELLS };
                if d > reach * reach
                    || !eligible(u)
                    || !sim.can_enter_transport(rules, u.id, carrier.id)
                {
                    return None;
                }
                if !old
                    && (!tuning.next_gen
                        || !tuning.crew_plan
                        || !near_base(view, carrier.cell)
                        || orders.firing(u.id)
                        || orders.firing(carrier.id)
                        || state.scout == Some(u.id)
                        || c4_job(sim, view, profiles, tuning, u))
                {
                    return None;
                }
                Some((!old, d, u))
            })
            .collect();
        let mut filled = carrier
            .cargo
            .iter()
            .fold(0, |bits, &id| bits | role(profiles, carrier.type_id, id));
        let mut squad = Force::default();
        squad.add_loaded(profiles, carrier.type_id, carrier.hp, &carrier.cargo);
        while !candidates.is_empty() {
            let Some((index, _)) =
                candidates
                    .iter()
                    .enumerate()
                    .min_by_key(|&(_, &(new, d, u))| {
                        let missing = role(profiles, carrier.type_id, u.type_id) & !filled;
                        (new, missing == 0, d, u.id)
                    })
            else {
                break;
            };
            let (new, _, u) = candidates.swap_remove(index);
            let size = size_of(u.type_id);
            if size > room {
                continue;
            }
            if new {
                if room == 1
                    && role(profiles, carrier.type_id, u.type_id) & !filled == 0
                    && save_seat(sim, rules, profiles, view, carrier, state, CORE & !filled)
                {
                    break;
                }
                let opposition = enemy.get_or_insert_with(|| {
                    super::super::production::planning_enemy(view, memory, profiles, tuning, sim)
                        .whole
                });
                if !super::super::crew_plan::would_board(
                    &squad,
                    opposition,
                    profiles,
                    carrier.type_id,
                    u.type_id,
                ) || !unit_reaches(sim, profiles, u, carrier.cell, 2)
                {
                    continue;
                }
                state.boarding.insert(u.id, (carrier.id, view.frame));
            }
            filled |= role(profiles, carrier.type_id, u.type_id);
            reserved.extend([u.id, carrier.id]);
            room -= size;
            if room == 0 {
                break;
            }
        }
    }
    reserved
}

/// Only follow a live beam fired by our own passenger. A frozen vehicle
/// still occupies a cell. A normal move lets the engine apply crush rules.
pub(super) fn overrun(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    car: &Own,
) -> bool {
    use crate::sim::movement::bump_crush::{CrushCapability, CrushTarget, can_crush};
    if car.passengers == 0
        || car.docked
        || car.deployed
        || car.airborne
        || car.deploy_transitioning
        || orders.held(car.id)
        || state.mode == Mode::Retreat
        || !profiles
            .get(car.type_id)
            .is_some_and(|p| p.open_topped && p.speed > 0)
        || state.boarding.values().any(|&(to, _)| to == car.id)
        || matches!(
            orders.duty_of(state, car.id),
            Some(Duty::Withdraw | Duty::Evade | Duty::Service | Duty::Transport)
        )
    {
        return false;
    }
    let Some(ty) = sim.interner().object_type(car.type_id, rules) else {
        return false;
    };
    let Some(passengers) = sim
        .entities()
        .get(car.id)
        .and_then(|car| car.passenger_role().cargo())
    else {
        return false;
    };
    let victim = passengers
        .passengers()
        .iter()
        .filter_map(|&id| {
            let target = sim.entities().get(id)?.temporal().warp_target()?;
            let tank = view.contact(target)?;
            let entity = sim.entities().get(target)?;
            let obj = sim.interner().object_type(entity.type_ref(), rules)?;
            let d = distance_sq(car.cell, tank.cell);
            if tank.kind != Kind::Vehicle
                || tank.hp <= 0
                || tank.on_bridge != car.on_bridge
                || d == 0
                || d > BOARD_NEAR * BOARD_NEAR
                || !entity.temporal().is_warped()
                || !can_crush(
                    CrushCapability::new(ty.crusher, ty.omni_crusher),
                    CrushTarget {
                        category: entity.category(),
                        crushable: obj.crushable,
                        deploy_crush_immune: false,
                        omni_crush_resistant: obj.omni_crush_resistant,
                        iron_curtained: tank.invulnerable,
                        owner: entity.owner(),
                    },
                    |owner| !view.enemies.contains(&owner),
                )
                || !unit_reaches(sim, profiles, car, tank.cell, 0)
            {
                return None;
            }
            Some((d, target, tank.cell))
        })
        .min();
    let Some((_, _, at)) = victim else {
        return false;
    };
    if !orders.reserve(car.id, Duty::Engage) {
        return false;
    }
    orders.during(Duty::Engage, |o| o.move_to_exact(state, car, at));
    orders.hold(car.id);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squad_roles_follow_the_weapon_used_aboard() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        let ps = Profiles::new(sim.interner(), rules);
        let key = |n| sim.interner().get(n).unwrap();
        let car = key("BFRT");
        let mut other = rules.object("BFRT").unwrap().clone();
        other.id = "MobileFiringPost".to_owned();
        assert!(carrier(&Profile::of(&other, rules)));
        other.open_topped = false;
        assert!(!carrier(&Profile::of(&other, rules)));
        assert_eq!(role(&ps, car, key("E1")), 1);
        assert_eq!(role(&ps, car, key("GGI")), 2);
        use super::super::tests::{engineer_at, huts_view};
        let tank = Own {
            type_id: car,
            kind: Kind::Vehicle,
            cargo: vec![key("E1"), key("SNIPE")],
            passengers: 2,
            ..engineer_at(7, (11, 12))
        };
        let missile = Own {
            type_id: key("GGI"),
            kind: Kind::Infantry,
            ..engineer_at(8, (10, 12))
        };
        let view = huts_view(20, vec![tank.clone(), missile], Vec::new());
        let mut state = ArmyState::default();
        assert_eq!(missing(&tank, &ps, &view, &state), 2);
        state.boarding.insert(8, (tank.id, 15));
        assert_eq!(missing(&tank, &ps, &view, &state), 0);
        state.boarding.insert(8, (9, 15));
        assert_eq!(missing(&tank, &ps, &view, &state), 2);
        assert!(!carrier(ps.get(key("HTK")).unwrap()));
        assert!(ps.part(Part::Rider(car, key("ENGINEER"))).is_none());
        for name in ["GHOST", "SNIPE", "CLEG", "SHK", "YURI"] {
            assert!(ps.part(Part::Rider(car, key(name))).is_some());
        }
    }

    #[test]
    fn a_frozen_vehicle_can_be_crushed_on_the_move() {
        use crate::sim::arena_fixture::{discover, rival_arena_with_size};
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let r = &retail.rules;
        let mut sim = rival_arena_with_size(r, 7, 96);
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        sim.set_input_delay_ticks(0);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        let car = sim.spawn_object("BFRT", "Americans", 45, 48, 0, r).unwrap();
        let rider = sim.spawn_object("CLEG", "Americans", 44, 48, 0, r).unwrap();
        discover(&mut sim, car);
        discover(&mut sim, rider);
        assert!(sim.apply_command(
            "Americans",
            &Command::clicked_mission(rider, MissionType::Enter, TargetKind::Entity(car)),
            Some(r)
        ));
        for _ in 0..250 {
            sim.advance_tick(&[], Some(r), None, None, 33);
            if sim
                .entities()
                .get(car)
                .unwrap()
                .passenger_role()
                .passenger_count()
                > 0
            {
                break;
            }
        }
        assert_eq!(
            sim.entities()
                .get(car)
                .unwrap()
                .passenger_role()
                .passenger_count(),
            1
        );
        let victim = sim.spawn_object("APOC", "Russians", 49, 48, 0, r).unwrap();
        discover(&mut sim, victim);
        assert!(sim.apply_command(
            "Americans",
            &Command::Attack {
                attacker_id: car,
                target_id: victim,
            },
            Some(r)
        ));
        use super::super::tests::{engineer_at, huts_view};
        let ps = Profiles::new(sim.interner(), r);
        let key = |n| sim.interner().get(n).unwrap();
        let mut view = huts_view(
            1000,
            vec![Own {
                type_id: key("BFRT"),
                kind: Kind::Vehicle,
                cargo: vec![key("CLEG")],
                passengers: 1,
                hp: 600,
                ..engineer_at(car, (45, 48))
            }],
            vec![],
        );
        view.map_size = (96, 96);
        view.owner = key("Americans");
        view.enemies.push(key("Russians"));
        view.seen = vec![Seen {
            id: victim,
            type_id: key("APOC"),
            kind: Kind::Vehicle,
            owner: key("Russians"),
            hp: 800,
            cell: (49, 48),
            invulnerable: false,
            on_bridge: false,
            cargo: vec![],
        }];
        let mut orders = Orders::new(view.owner, 1000, 1000);
        let mut state = ArmyState::default();
        assert!(!overrun(
            &sim,
            r,
            &view,
            &ps,
            &mut state,
            &mut orders,
            &view.own[0]
        ));
        let mut start = None;
        let mut remaining = 0;
        for tick in 0..400 {
            if sim.entities().get(victim).is_none() {
                let car = sim.entities().get(car).unwrap();
                assert_eq!((car.position.rx(), car.position.ry()), (49, 48));
                // Natural erasure would have exhausted the passenger's beam.
                assert!(remaining > 1000, "beam almost exhausted: {remaining}");
                return;
            }
            remaining = sim
                .entities()
                .get(rider)
                .unwrap()
                .temporal()
                .warp_remaining()
                .unwrap_or(0);
            if start.is_none() && sim.entities().get(victim).unwrap().temporal().is_warped() {
                start = Some(tick);
                view.seen[0].invulnerable = true;
                assert!(!overrun(
                    &sim,
                    r,
                    &view,
                    &ps,
                    &mut state,
                    &mut orders,
                    &view.own[0]
                ));
                view.seen[0].invulnerable = false;
                assert!(overrun(
                    &sim,
                    r,
                    &view,
                    &ps,
                    &mut state,
                    &mut orders,
                    &view.own[0]
                ));
                assert_eq!(orders.groups().iter().flatten().count(), 1);
                let cmd = &orders.groups()[0][0].payload;
                assert!(matches!(
                    cmd,
                    Command::Move {
                        target_rx: 49,
                        target_ry: 48,
                        ..
                    }
                ));
                assert!(sim.apply_command("Americans", cmd, Some(r)));
            }
            sim.advance_tick(&[], Some(r), None, None, 33);
        }
        panic!("No crush, warp started at {start:?}");
    }
}
