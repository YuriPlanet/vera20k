//! Reserve a mobile firing platform for combat infantry before routine drafts.
use super::*;
pub(in super::super) mod muster;
pub(super) mod position;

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

// Capacity is per vehicle. Two single spaces cannot seat one large rider.
#[derive(Clone, Copy, Debug)]
pub(in super::super) struct Vacancy {
    pub car: InternedId,
    pub room: i32,
    pub need: u8,
}

impl Vacancy {
    pub(in super::super) fn fits(
        self,
        sim: &Simulation,
        rules: &RuleSet,
        profiles: &Profiles,
        id: InternedId,
    ) -> bool {
        profiles
            .get(self.car)
            .is_some_and(|p| !p.no_manual_enter && size(p, profiles, id) <= self.room)
            && profiles.part(Part::Rider(self.car, id)).is_some()
            && tech_rides::accepts(sim, rules, self.car, id)
    }
}

const CORE: u8 = 1 | 2;

// Bit 0 reserves the rifle. The other bits are individual missile seats.
// Remove the highest one first so role 2 matches until the last seat is filled.
fn complement(capacity: i32, incoming: bool) -> u8 {
    if incoming && capacity >= 3 {
        (1 << capacity.min(4)) - 1
    } else {
        CORE
    }
}

// Train ahead of an approaching bomber. Filling the last seats only
// after it reaches the base is too late, and a full car cannot swap riders.
pub(in super::super) fn bomber_alert(profiles: &Profiles, view: &View) -> bool {
    view.contacts().any(|e| profiles.get(e.type_id).is_some_and(recovery::committed_bomber))
}

fn requirements(profiles: &Profiles, view: &View, car: InternedId) -> u8 {
    let incoming = bomber_alert(profiles, view);
    complement(profiles.get(car).map_or(0, |p| p.passengers), incoming)
}

fn fill(need: u8, weapon: u8) -> u8 {
    if weapon == 2 && need & 2 != 0 {
        need & !(1 << need.ilog2())
    } else {
        need & !weapon
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_bomber_adds_two_missile_seats_without_displacing_the_rifle() {
    let mut need = complement(5, true);
    for left in [3, 2, 1] {
        need = fill(need, 2);
        assert_eq!(need.count_ones(), left);
        assert_eq!(need & 1, 1);
    }
    assert_eq!(fill(need, 1), 0);
    assert_eq!(complement(5, false), CORE);
    assert_eq!(complement(2, true), CORE);
}

pub(in super::super) fn size(car: &Profile, profiles: &Profiles, rider: InternedId) -> i32 {
    if car.gunner || car.count_heads {
        1
    } else {
        profiles.get(rider).map_or(1, |r| r.size.max(1))
    }
}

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
        .fold(requirements(profiles, view, car.type_id), |need, id| {
            fill(need, role(profiles, car.type_id, id))
        })
}

// Save seats for missing weapons only if it can be trained now.
// The ordinary crew wait bounds the delay if cash or production changes.
pub(super) fn save_seat(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    car: &Own,
    state: &mut ArmyState,
    need: u8,
    after: i32,
) -> bool {
    if need == 0
        || !at_home(view, profiles, car.cell)
        || !can_board(state, car)
        || state
            .crew_wait
            .get(&car.id)
            .is_some_and(|&since| view.frame.saturating_sub(since) >= if bomber_alert(profiles, view) { CREW_WAIT_FRAMES } else { BOARD_FRAMES / 2 })
    {
        return false;
    }
    let possible = core_space(sim, rules, profiles, view, car.type_id, need) > after;
    if possible {
        state.crew_wait.entry(car.id).or_insert(view.frame);
    }
    possible
}

fn core_space(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    car: InternedId,
    need: u8,
) -> i32 {
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, view.owner);
    let funds = crate::sim::credit_income::available_money(sim.houses(), view.owner);
    let Some(p) = profiles.get(car) else { return 0 };
    let mut minimum = [i32::MAX; 2];
    for (id, cost) in
        super::super::crew_plan::crew_types_with_roster(sim, rules, view.owner, profiles, &roster)
    {
        let required = need & role(profiles, car, id);
        if required != 0 && cost <= funds && tech_rides::accepts(sim, rules, car, id) {
            let count = if required == 2 { (need >> 1).count_ones() as i32 } else { 1 };
            let space = size(p, profiles, id).saturating_mul(count);
            let slot = &mut minimum[required.trailing_zeros() as usize];
            *slot = (*slot).min(space);
        }
    }
    minimum
        .iter()
        .copied()
        .filter(|&s| s != i32::MAX)
        .fold(0i32, i32::saturating_add)
}

// Saved trips can still have a live engine order even after the planner
// drops them. Cancel only the old trip, never a new destination.
pub(super) fn cancel_pickup(
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    rider: Option<&Own>,
    car: u64,
) {
    if let Some(u) = rider
        && !u.in_team
        && !u.docked
        && !orders.held(u.id)
        && matches!(u.mission, Some(MissionType::Enter | MissionType::Move))
        && state
            .orders
            .get(&u.id)
            .is_some_and(|o| o.kind == ENTER && o.target == car)
    {
        orders.during(Duty::Transport, |o| {
            o.push([Command::Stop { entity_id: u.id }])
        });
        state.orders.remove(&u.id);
        orders.hold(u.id);
    }
}

/// Count only people physically aboard for launch. An assigned rider can
/// die or be delayed. A modded carrier with one space left and only larger
/// legal riders is already full for this purpose.
pub(super) fn waiting(sim: &Simulation, rules: &RuleSet, profiles: &Profiles, u: &Own) -> bool {
    use crate::rules::object_type::ObjectCategory;
    let Some(p) = profiles
        .get(u.type_id)
        .filter(|p| carrier(p) && !p.no_manual_enter)
    else {
        return false;
    };
    if u.passengers as i32 >= p.passengers {
        return false;
    }
    let used = u
        .cargo
        .iter()
        .map(|&id| size(p, profiles, id))
        .fold(0i32, i32::saturating_add);
    let slot = Vacancy {
        car: u.type_id,
        room: p.passengers.saturating_sub(used),
        need: 0,
    };
    slot.room > 0
        && rules
            .type_array_ids(ObjectCategory::Infantry)
            .iter()
            .filter_map(|id| sim.interner().get(id))
            .any(|id| {
                profiles.get(id).is_some_and(|r| r.kind == Kind::Infantry)
                    && slot.fits(sim, rules, profiles, id)
            })
}

// An empty vehicle only needs to come within boarding distance.
// Stacking moves on the rally cell can leave it with no navigation
// target for the entire time it waits for a passenger.
pub(super) fn crew_post(
    sim: &Simulation,
    profiles: &Profiles,
    state: &ArmyState,
    orders: &Orders<'_>,
    car: &Own,
    taken: &BTreeSet<(u16, u16)>,
) -> Option<(u16, u16)> {
    free_post(sim, profiles, state, orders, car, taken, state.rally)
}

fn free_post(
    sim: &Simulation,
    profiles: &Profiles,
    state: &ArmyState,
    orders: &Orders<'_>,
    car: &Own,
    taken: &BTreeSet<(u16, u16)>,
    rally: (u16, u16),
) -> Option<(u16, u16)> {
    if sim.zone_grid().is_none() {
        return Some(rally);
    }
    let free = |at: (u16, u16)| {
        !taken.contains(&at)
            && !orders.blocks_ground_cell(at, false)
            && unit_reaches(sim, profiles, car, at, 0)
            && sim
                .occupancy()
                .get(at.0, at.1)
                .is_none_or(|c| c.iter_layer(MovementLayer::Ground).next().is_none())
    };
    let old = state
        .orders
        .get(&car.id)
        .filter(|o| o.kind == MOVE)
        .map(|o| decode_cell_key(o.target));
    if let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) = sim
        .entities()
        .get(car.id)
        .and_then(|e| e.navigation.nav_com())
        && old == Some((rx, ry))
        && distance_sq((rx, ry), rally) <= 9
        && free((rx, ry))
    {
        return old;
    }
    (-3i16..=3)
        .flat_map(|dx| (-3i16..=3).map(move |dy| (dx, dy)))
        .filter(|&(dx, dy)| dx * dx + dy * dy <= 9)
        .filter_map(|(dx, dy)| {
            Some((
                rally.0.checked_add_signed(dx)?,
                rally.1.checked_add_signed(dy)?,
            ))
        })
        .filter(|&at| free(at))
        .min_by_key(|&at| (Some(at) == old, distance_sq(at, car.cell), at))
}

/// A vehicle found away from a factory cannot recruit in place. Join the
/// nearest reachable infantry producer before asking for passengers.
pub(super) fn meet_crew(
    sim: &Simulation,
    profiles: &Profiles,
    view: &View,
    state: &ArmyState,
    orders: &Orders<'_>,
    car: &Own,
    taken: &BTreeSet<(u16, u16)>,
) -> Option<(u16, u16)> {
    if car.docked || at_home(view, profiles, car.cell)
        || state.boarding.values().any(|&(to, _)| to == car.id)
    {
        return None;
    }
    let mut sites: Vec<_> = view.own.iter().filter(|b| {
        b.kind.building() && b.hp > 0 && profiles.get(b.type_id).is_some_and(|p| {
            p.factory == Some(crate::rules::object_type::FactoryType::InfantryType)
        })
    }).map(|b| b.cell).collect();
    sites.sort_by_key(|&at| (distance_sq(car.cell, at), at));
    sites.into_iter().chain([view.base_center]).find_map(|at| {
        free_post(sim, profiles, state, orders, car, taken, at)
    })
}

/// Unit CAN_LOAD rejects a vehicle whose center is over a building,
/// including walkable factory exits. Keep the same post while approaching.
pub(super) fn loading_post(
    sim: &Simulation,
    profiles: &Profiles,
    state: &ArmyState,
    orders: &Orders<'_>,
    u: &Own,
) -> (u16, u16) {
    let clear = |at: (u16, u16)| {
        sim.occupancy()
            .first_building_on_layer(at.0, at.1, MovementLayer::Ground)
            .is_none()
    };
    if let Some(last) = state.orders.get(&u.id).filter(|o| o.kind == GUARD_AREA) {
        let old = decode_cell_key(last.target);
        if distance_sq(old, u.cell) <= 36
            && clear(old)
            && (old == u.cell || !orders.blocks_ground_cell(old, false))
        {
            return old;
        }
    }
    if clear(u.cell) {
        return u.cell;
    }
    let (x, y) = u.cell;
    (1i16..=4)
        .find_map(|r| {
            (-r..=r)
                .flat_map(|dx| (-r..=r).map(move |dy| (dx, dy)))
                .filter(|(dx, dy)| dx.abs().max(dy.abs()) == r)
                .filter_map(|(dx, dy)| Some((x.checked_add_signed(dx)?, y.checked_add_signed(dy)?)))
                .filter(|&at| {
                    clear(at)
                        && !orders.blocks_ground_cell(at, false)
                        && sim.occupancy().get(at.0, at.1).is_none_or(|occ| {
                            occ.iter_layer(MovementLayer::Ground).next().is_none()
                        })
                        && unit_reaches(sim, profiles, u, at, 0)
                })
                .min_by_key(|&at| distance_sq(at, u.cell))
        })
        .unwrap_or(u.cell)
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
        if tuning.next_gen
            && tuning.crew_plan
            && !orders.held(carrier.id)
            && muster::exiting(sim, view, profiles, carrier)
            && let Some(team) = muster::roster(
                sim,
                rules,
                profiles,
                view,
                state,
                tuning,
                carrier.type_id,
                None,
            )
        {
            reserved.insert(carrier.id);
            for id in team.soldiers {
                if !orders.firing(id)
                    && !orders.held(id)
                    && view.unit(id).is_some_and(|u| {
                        !view.contacts().any(|e| distance_sq(e.cell, u.cell) <= 100)
                    })
                {
                    reserved.insert(id);
                }
            }
            continue;
        }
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
        let size_of = |ty| size(p, profiles, ty);
        // Count even riders briefly absent from this pass, e.g. when
        // a door is busy. Otherwise a sixth rider can claim the fifth seat.
        let mut room = seats_left(p, carrier, state, view, profiles);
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
                    || !(sim.can_enter_transport(rules, u.id, carrier.id)
                        || old && tech_rides::fits_type(sim, rules, carrier, u.type_id))
                {
                    return None;
                }
                if !old
                    && (!tuning.next_gen
                        || !tuning.crew_plan
                        || !at_home(view, profiles, carrier.cell)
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
        let mut need = missing(carrier, profiles, view, state);
        let alert = bomber_alert(profiles, view);
        let mut squad = Force::default();
        squad.add_loaded(profiles, carrier.type_id, carrier.hp, &carrier.cargo);
        while !candidates.is_empty() {
            let Some((index, _)) =
                candidates
                    .iter()
                    .enumerate()
                    .min_by_key(|&(_, &(new, d, u))| {
                        let missing = role(profiles, carrier.type_id, u.type_id) & need;
                        (new, alert && missing != 2, missing == 0, d, u.id)
                    })
            else {
                break;
            };
            let (new, _, u) = candidates.swap_remove(index);
            if !new {
                reserved.extend([u.id, carrier.id]);
                continue;
            }
            let size = size_of(u.type_id);
            if size > room {
                continue;
            }
            if room - size < need.count_ones() as i32
                && role(profiles, carrier.type_id, u.type_id) & need == 0
                && save_seat(
                    sim,
                    rules,
                    profiles,
                    view,
                    carrier,
                    state,
                    need,
                    room - size,
                )
            {
                break;
            }
            let opposition = enemy.get_or_insert_with(|| {
                super::super::production::planning_enemy(view, memory, profiles, tuning, sim).whole
            });
            let air_defense = alert && need & role(profiles, carrier.type_id, u.type_id) == 2;
            if !air_defense && !super::super::crew_plan::would_board(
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
            need = fill(need, role(profiles, carrier.type_id, u.type_id));
            reserved.extend([u.id, carrier.id]);
            room -= size;
            if room == 0 {
                break;
            }
        }
    }
    reserved
}

// A factory on a distant expansion needs its own crew just as much as the
// first one. Check actual factories, not the map center or a faction name.
pub(super) fn at_home(view: &View, profiles: &Profiles, at: (u16, u16)) -> bool {
    use crate::rules::object_type::FactoryType;
    near_base(view, at)
        || view.own.iter().any(|b| {
            b.kind.building()
                && distance_sq(b.cell, at) <= 12 * 12
                && profiles.get(b.type_id).is_some_and(|p| {
                    !p.naval_factory
                        && matches!(
                            p.factory,
                            Some(FactoryType::UnitType | FactoryType::InfantryType)
                        )
                })
        })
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
            Some(
                Duty::Withdraw
                    | Duty::Evade
                    | Duty::Service
                    | Duty::Transport
                    | Duty::PowerAssembly
                    | Duty::Crew
            )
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
                || !position::worth_crushing(sim, view, profiles, car, tank)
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

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;

    #[test]
    fn an_uncrewed_platform_returns_to_recruit_without_a_factory_order() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        sim.set_input_delay_ticks(0);
        sim.run_commanders_idle_for_test();
        let id = sim.spawn_object("BFRT", "Americans", 51, 68, 0, rules).unwrap();
        sim.spawn_object("GAPILE", "Americans", 46, 36, 0, rules).unwrap();
        let owner = sim.interner().get("Americans").unwrap();
        let ps = Profiles::new(sim.interner(), rules);
        let mut state = ArmyState::default();
        let mut moves = 0;
        for f in 0..900 {
            if f % 30 == 0 {
                let mut v = View::read(&sim, rules, &ps, owner, true, true).unwrap();
                v.base_center = (46, 36);
                let car = v.unit(id).unwrap();
                let mut orders = Orders::new(owner, 1, f);
                if let Some(at) = meet_crew(&sim, &ps, &v, &state, &orders, car, &BTreeSet::new()) {
                    assert!(distance_sq(at, (46, 36)) <= 9);
                    orders.move_to_exact(&mut state, car, at);
                } else {
                    assert!(at_home(&v, &ps, car.cell));
                    assert_eq!(moves, 1);
                    return;
                }
                for cmd in orders.into_groups().into_iter().flatten() {
                    moves += 1;
                    assert!(sim.apply_command("Americans", &cmd.payload, Some(rules)));
                }
            }
            sim.advance_tick(&[], Some(rules), None, None, 67);
        }
        panic!("vehicle never reached the crew");
    }

    #[test]
    fn a_carrier_joins_its_crew_beside_an_occupied_rally_and_keeps_its_route() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        sim.set_input_delay_ticks(0);
        sim.run_commanders_idle_for_test();
        let id = sim
            .spawn_object("FV", "Americans", 50, 68, 0, rules)
            .unwrap();
        sim.spawn_object("GGI", "Americans", 46, 36, 0, rules)
            .unwrap();
        let owner = sim.interner().get("Americans").unwrap();
        let ps = Profiles::new(sim.interner(), rules);
        let mut state = ArmyState::default();
        state.rally = (46, 36);
        let mut moves = vec![];
        for f in 0..600 {
            if f % 30 == 0 {
                let view = View::read(&sim, rules, &ps, owner, true, true).unwrap();
                let car = view.unit(id).unwrap();
                if distance_sq(car.cell, state.rally) <= 36 {
                    break;
                }
                let mut orders = Orders::new(owner, sim.session().tick(), f);
                let at = crew_post(&sim, &ps, &state, &orders, car, &BTreeSet::new()).unwrap();
                assert_ne!(at, state.rally);
                assert_ne!(
                    crew_post(&sim, &ps, &state, &orders, car, &BTreeSet::from([at])),
                    Some(at)
                );
                orders.move_to(&mut state, &[car], at);
                for cmd in orders.into_groups().into_iter().flatten() {
                    moves.push(at);
                    assert!(sim.apply_command("Americans", &cmd.payload, Some(rules)));
                }
            }
            sim.advance_tick(&[], Some(rules), None, None, 67);
        }
        let v = View::read(&sim, rules, &ps, owner, true, true).unwrap();
        assert!(distance_sq(v.unit(id).unwrap().cell, state.rally) <= 36);
        assert_eq!(moves.len(), 1, "{moves:?}");
    }

    #[test]
    fn a_local_loading_post_is_issued_once_per_destination() {
        let mut car = super::super::tests::engineer_at(7, (7, 8));
        car.mission = Some(MissionType::AreaGuard);
        car.kind = Kind::Vehicle;
        let mut state = ArmyState::default();
        for (frame, x, n) in [(1, 7, 1), (31, 7, 0), (61, 8, 1)] {
            car.cell.0 = x;
            let mut orders = Orders::new(InternedId::default(), 1, frame);
            orders.park(&mut state, &car, car.cell);
            assert_eq!(
                orders
                    .groups()
                    .iter()
                    .flatten()
                    .filter(|e| matches!(e.payload, Command::Guard { entity_id: 7, target: Some(TargetKind::Cell(rx, 8)) } if rx == x))
                    .count(),
                n
            );
        }
    }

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
        // A reservation does not make the vehicle ready, even when it
        // accounts for its last free seat and the usual wait has expired.
        let mut almost = tank.clone();
        almost.cargo.extend([key("GHOST"), key("CLEG")]);
        almost.passengers = 4;
        state.crew_wait.insert(almost.id, 0);
        assert_eq!(
            seats_left(ps.get(car).unwrap(), &almost, &state, &view, &ps),
            0
        );
        assert!(waiting(&sim, rules, &ps, &almost));
        almost.cargo.push(key("GGI"));
        almost.passengers = 5;
        assert!(!waiting(&sim, rules, &ps, &almost));
        state.boarding.insert(8, (9, 15));
        assert_eq!(missing(&tank, &ps, &view, &state), 2);
        assert!(!carrier(ps.get(key("HTK")).unwrap()));
        assert!(ps.part(Part::Rider(car, key("ENGINEER"))).is_none());
        for name in ["GHOST", "SNIPE", "CLEG", "SHK", "YURI"] {
            assert!(ps.part(Part::Rider(car, key(name))).is_some());
        }
    }

    #[test]
    fn defend_only_after_the_last_rider_boards() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::arena_fixture::{discover, rival_arena_with_size};
        use crate::sim::house_state::HouseDifficulty;
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let r = &retail.rules;
        for (vera, seats, delivery, defend) in [
            (false, 0, false, true), (true, 0, false, false), (true, 4, false, false),
            (true, 5, false, true), (true, 5, true, false),
        ] {
            let mut sim = rival_arena_with_size(r, 7, 96);
            sim.intern_rule_type_ids(r);
            sim.resolve_type_handles(r);
            sim.set_input_delay_ticks(0);
            sim.session_mut_for_test().game_options_mut_for_test().short_game = false;
            let car = sim.spawn_object("BFRT", "Russians", 45, 48, 0, r).unwrap();
            discover(&mut sim, car);
            let load = |sim: &Simulation| sim.entities().get(car).unwrap().passenger_role().passenger_count();
            for i in 0..seats {
                let rider = sim.spawn_object("E1", "Russians", 44, 48, 0, r).unwrap();
                discover(&mut sim, rider);
                assert!(sim.apply_command(
                    "Russians",
                    &Command::clicked_mission(rider, MissionType::Enter, TargetKind::Entity(car)),
                    Some(r)
                ));
                for _ in 0..250 {
                    sim.advance_tick(&[], Some(r), None, None, 33);
                    if load(&sim) > i {
                        break;
                    }
                }
                assert_eq!(load(&sim), i + 1);
            }
            if vera {
                let owner = sim.interner().get("Russians").unwrap();
                let h = sim.houses_mut_for_test().get_mut(&owner).unwrap();
                h.set_difficulty_for_test(HouseDifficulty::Hard);
                h.play_ai_profile(AiProfile::Adaptive, r, 0, 0);
                assert!(h.plays_commander());
                let army = &mut h.vera_commander_mut().unwrap().army;
                if delivery {
                    let passenger = sim.entities().get(car).unwrap()
                        .passenger_role().cargo().unwrap().passengers()[0];
                    let army = &mut sim.houses_mut_for_test().get_mut(&owner).unwrap()
                        .vera_commander_mut().unwrap().army;
                    army.insertions.push(crate::sim::commander_state::Insertion {
                        carrier: car, passenger, boarded: true, spy: true, ..Default::default()
                    });
                } else if seats < 5 {
                    army.crew_wait.insert(car, 0);
                    army.tasks.insert(car, crate::sim::commander_state::UnitTask {
                        duty: Duty::Crew, since: 0, confirmed: 0, resume_wave: None,
                    });
                }
                sim.play_computer_inputs().unwrap();
            }
            assert!(sim.apply_command(
                "Russians",
                &Command::Guard { entity_id: car, target: Some(TargetKind::Cell(45, 48)) },
                Some(r)
            ));
            let enemy = sim.spawn_object("E2", "Americans", 47, 48, 0, r).unwrap();
            discover(&mut sim, enemy);
            assert!(sim.apply_command(
                "Americans",
                &Command::Attack { attacker_id: enemy, target_id: car },
                Some(r)
            ));
            let health = |sim: &Simulation, id| sim.entities().core_of(id).map_or(0, |c| c.health().current());
            let hp = health(&sim, car);
            let enemy_hp = health(&sim, enemy);
            let mut engaged = false;
            for _ in 0..240 {
                sim.advance_tick(&[], Some(r), None, None, 33);
                if sim.entities().attack_target_of(car).and_then(|t| t.object_id()) == Some(enemy) {
                    engaged = true;
                    break;
                }
            }
            assert_eq!(engaged, defend, "vera={vera}, passengers={seats}");
            if !defend {
                assert!(health(&sim, car) < hp, "the incoming attack must connect");
                assert_eq!(health(&sim, enemy), enemy_hp, "the crew fired before departure");
            }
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

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_loading_post_clears_the_factory_footprint() {
    use super::tests::engineer_at;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let id = sim
        .spawn_object("BFRT", "Americans", 44, 45, 0, rules)
        .unwrap();
    sim.spawn_object("GAWEAP", "Americans", 45, 45, 0, rules)
        .unwrap();
    let car = Own {
        kind: Kind::Vehicle,
        type_id: sim.interner().get("BFRT").unwrap(),
        ..engineer_at(id, (45, 45))
    };
    let ps = Profiles::new(sim.interner(), rules);
    let orders = Orders::new(sim.interner().get("Americans").unwrap(), 1, 1);
    let post = loading_post(&sim, &ps, &ArmyState::default(), &orders, &car);
    assert_ne!(post, car.cell);
    assert!(
        sim.occupancy()
            .first_building_on_layer(post.0, post.1, MovementLayer::Ground)
            .is_none()
    );
    assert!(distance_sq(post, car.cell) <= 32);
}
