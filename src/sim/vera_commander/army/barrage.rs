//! Coordinate existing bombers and launchers using normal movement and attack orders.
use super::*;
use crate::sim::commander_state::Barrage;
use crate::sim::spawn_manager::SpawnSlotState;

type Cell = (u16, u16);

pub(super) fn covering(goal: Cell, cell: Cell, gun: &Profile) -> bool {
    gun.hits_air() && distance_sq(cell, goal) <= (gun.air_range.clamp(1, 64) + 6).pow(2)
}

pub(super) fn heavy_bomber(u: &Own, profiles: &Profiles) -> bool {
    u.kind == Kind::Air && profiles.get(u.type_id).is_some_and(|p| p.flies && !p.airport_bound
        && p.passengers == 0 && p.speed <= 6 && p.ground_range <= 3 && p.rate_vs_buildings() > 0)
}

fn needed(aa: i64) -> usize {
    if aa < 700 {
        1
    } else {
        (1 + aa.div_euclid(1400) as usize).clamp(2, 6)
    }
}

fn clear(view: &View, profiles: &Profiles, cell: Cell, air: bool) -> bool {
    !view.contacts().any(|e| {
        profiles.get(e.type_id).is_some_and(|p| {
            let r = if air { p.air_range } else { p.ground_range };
            r > 0 && distance_sq(cell, e.cell) <= (r.min(64) + 2).pow(2)
        })
    })
}

fn ready(sim: &Simulation, id: u64) -> bool {
    sim.spawn_manager(id).is_some_and(|m| {
        m.slots()
            .iter()
            .any(|s| s.state() == SpawnSlotState::ReadyDocked)
    })
}

fn staging(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    u: &Own,
    target: Cell,
    side: i32,
    bomber: bool,
) -> Option<Cell> {
    let p = profiles.get(u.type_id)?;
    let radius = if bomber {
        18
    } else {
        p.ground_range.clamp(5, 30) - 2
    };
    let axis = toward(target, view.base_center, radius * 3 / 4);
    let raw = sideways(axis, view.base_center, target, side * radius / 2);
    let at = if bomber {
        raw
    } else {
        reach_cell(sim, reach_of(sim, profiles, u)?, raw, 3)?
    };
    if at.0 >= view.map_size.0 || at.1 >= view.map_size.1 || !clear(view, profiles, at, bomber) {
        return None;
    }
    if bomber {
        if !view.contacts().all(|e| {
            profiles.get(e.type_id).is_none_or(|g| {
                g.air_range <= 0
                    || distance_to_way_sq(e.cell, u.cell, at) > g.air_range.min(64).pow(2)
            })
        }) {
            return None;
        }
    } else if distance_sq(at, target) > (p.ground_range.clamp(1, 32) - 1).pow(2) {
        return None;
    }
    Some(at)
}

#[allow(
    clippy::too_many_arguments,
    reason = "combine the available branches on the current survey"
)]
pub(super) fn coordinate(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &mut Vec<&Own>,
    naval: &mut Vec<&Own>,
    jets: &[&Own],
    last_base: Option<Cell>,
) {
    let frame = view.frame;
    // Keep released bombers on their building until it falls or stops
    // being a legal target, even after the joint wave has expired.
    main.retain(|u| {
        if !heavy_bomber(u, profiles) || orders.held(u.id) {
            return true;
        }
        let Some(target) = state
            .orders
            .get(&u.id)
            .filter(|o| o.kind == ATTACK)
            .and_then(|o| view.contact(o.target))
            .filter(|e| e.kind.building() && !e.invulnerable)
        else {
            return true;
        };
        orders.attack(state, &[*u], target);
        orders.hold(u.id);
        false
    });
    let bomber = |u: &Own| heavy_bomber(u, profiles);
    let launch = |u: &Own| sim.spawn_manager(u.id).is_some()
        && profiles.get(u.type_id).is_some_and(|p|p.ground_range >= 9 && p.rate_vs_buildings()>0);
    let units: Vec<_> = main
        .iter()
        .chain(naval.iter())
        .copied()
        .filter(|u| !orders.held(u.id) && !u.docked && (bomber(u) || launch(u)))
        .collect();
    if units.is_empty() {
        state.barrage = None;
        return;
    }
    let Some(target) = view
        .seen
        .iter()
        .filter(|e| {
            e.kind.building()
                && !e.invulnerable
                && profiles
                    .get(e.type_id)
                    .is_some_and(|p| !p.is_wall && !p.is_insignificant && !p.capturable_tech)
                && units.iter().any(|u| {
                    profiles
                        .get(u.type_id)
                        .zip(profiles.get(e.type_id))
                        .is_some_and(|(g, t)| g.rate_vs(t) > 0)
                })
        })
        .max_by_key(|e| {
            (
                state.barrage.as_ref().is_some_and(|b| b.target == e.id),
                state.mode == Mode::Advance && distance_sq(e.cell, state.target_cell) <= 16 * 16,
                building_worth(profiles, e.type_id),
                std::cmp::Reverse(e.id),
            )
        })
    else {
        state.barrage = None;
        if let Some(base) = last_base {
            for &u in units.iter().filter(|u| bomber(u)) {
                orders.move_to_exact(state, u, base);
                orders.hold(u.id);
            }
            main.retain(|u| !orders.held(u.id));
        }
        return;
    };
    let goal = target.cell;
    let aa: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let gun = profiles.get(e.type_id)?;
            (gun.hits_air() && distance_sq(e.cell, goal) <= (gun.air_range.clamp(1, 64) + 6).pow(2))
                .then_some((e, gun))
        })
        .collect();

    let cover = aa.iter().map(|(e, g)| g.value(e.hp)).sum::<i64>();
    if needed(cover) == 1 {
        for &u in units.iter().filter(|u| bomber(u)) {
            if profiles
                .get(u.type_id)
                .zip(profiles.get(target.type_id))
                .is_some_and(|(g, t)| g.rate_vs(t) > 0)
            {
                orders.attack(state, &[u], target);
                orders.hold(u.id);
            }
        }
        main.retain(|u| !orders.held(u.id));
        state.barrage = None;
        return;
    }
    if frame < state.barrage_retry {
        return;
    }
    let mut plan = state
        .barrage
        .take()
        .filter(|b| b.target == target.id)
        .unwrap_or(Barrage {
            target: target.id,
            goal,
            since: frame,
            ..Default::default()
        });
    let age = frame.saturating_sub(plan.since);
    if age > 3000 || plan.fired.is_some_and(|f| frame.saturating_sub(f) > 600) {
        state.barrage_retry = frame.saturating_add(450);
        return;
    }
    let mut positions: Vec<_> = Vec::new();
    for u in &units {
        if !profiles
            .get(u.type_id)
            .zip(profiles.get(target.type_id))
            .is_some_and(|(g, t)| g.rate_vs(t) > 0)
        {
            continue;
        }
        if plan.fired.is_some() && !plan.sites.contains_key(&u.id) {
            continue;
        }
        let fly = bomber(u);
        if !fly && distance_sq(u.cell, goal) > 40 * 40 {
            continue;
        }
        let sign = if positions
            .iter()
            .filter(|(v, _): &&(&Own, Cell)| bomber(v) == fly)
            .count()
            % 2
            == 0
        {
            -1
        } else {
            1
        };
        let site = plan.sites.get(&u.id).copied().or_else(|| {
            [sign, -sign, 0]
                .into_iter()
                .find_map(|side| staging(sim, view, profiles, u, goal, side, fly))
        });
        if let Some(pos) = site {
            if plan.fired.is_none()
                && (!clear(view, profiles, pos, fly) || !clear(view, profiles, u.cell, fly))
            {
                continue;
            }
            plan.sites.insert(u.id, pos);
            positions.push((*u, pos));
        }
    }
    let bombers = positions.iter().filter(|(u, _)| bomber(u)).count();
    let guns = positions.len() - bombers;
    if bombers == 0 && guns < 2 && plan.fired.is_none() {
        return;
    }
    let push = state.mode == Mode::Advance && distance_sq(state.target_cell, goal) <= 16 * 16;
    let close = push
        && main
            .iter()
            .filter(|u| {
                state.wave.contains(&u.id) && !bomber(u) && distance_sq(u.cell, goal) <= 24 * 24
            })
            .take(3)
            .count()
            >= 3;
    let armed = positions
        .iter()
        .filter(|(u, pos)| !bomber(u) && distance_sq(u.cell, *pos) <= 4 && ready(sim, u.id))
        .count();
    let jet_support = jets.iter().any(|j| {
        j.airborne
            && state.orders.get(&j.id).is_some_and(|o| {
                matches!(o.kind, ATTACK | STRIKE_ATTACK)
                    && view
                        .contact(o.target)
                        .is_some_and(|e| distance_sq(e.cell, goal) <= 14 * 14)
            })
    });
    let enough = bombers >= needed(cover) || (bombers > 0 && (close || armed >= 2 || jet_support));
    let staged = positions
        .iter()
        .filter(|(u, pos)| bomber(u) && distance_sq(u.cell, *pos) <= 25)
        .count();
    if plan.fired.is_none()
        && ((bombers > 0
            && enough
            && wave_ready(staged, bombers, needed(cover), age)
            && (guns < 2 || armed >= 2 || close || jet_support || age >= 450))
            || (armed >= 2 && (bombers == 0) && (armed == guns || age >= 180)))
    {
        // Leave late arrivals out of the released wave. They must not
        // fly alone through the defenses on a subsequent think either.
        positions.retain(|(u, pos)| {
            if bomber(u) && distance_sq(u.cell, *pos) > 25 {
                plan.sites.remove(&u.id);
                false
            } else {
                true
            }
        });
        plan.sites
            .retain(|id, _| positions.iter().any(|(u, _)| u.id == *id));
        plan.fired = Some(frame);
    }
    for (u, pos) in positions {
        let fly = bomber(u);
        if !fly && plan.fired.is_none() && age > 450 && armed < 2 {
            continue;
        }
        if plan.fired.is_some() {
            if !fly && (!ready(sim, u.id) || distance_sq(u.cell, pos) > 4) {
                continue;
            }
            orders.attack(state, &[u], target);
        } else {
            if !clear(view, profiles, u.cell, fly) {
                continue;
            }
            if distance_sq(u.cell, pos) > 4 {
                orders.move_to_exact(state, u, pos);
            } else if matches!(u.mission, Some(MissionType::Attack | MissionType::Move)) {
                orders.push([Command::Stop { entity_id: u.id }]);
                state.orders.remove(&u.id);
            }
        }
        orders.hold(u.id);
    }
    main.retain(|u| !orders.held(u.id));
    naval.retain(|u| !orders.held(u.id));
    state.barrage = Some(plan);
}

// New bombers may keep joining after the first group has reached its
// launch points. A late reinforcement must not reset a ready wave.
fn wave_ready(staged: usize, total: usize, required: usize, age: u32) -> bool {
    staged == total || (age >= 450 && staged >= required)
}

#[test]
fn late_reinforcements_do_not_hold_a_ready_bomber_wave() {
    assert!(!wave_ready(2, 3, 3, 600));
    assert!(!wave_ready(3, 4, 3, 449));
    assert!(wave_ready(3, 4, 3, 450));
    assert!(wave_ready(2, 2, 3, 10)); // the caller still checks support
}
