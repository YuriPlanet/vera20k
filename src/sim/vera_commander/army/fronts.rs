//! Independent objectives and assembly positions chosen before either attack departs.
use super::*;
use crate::sim::commander_state::FrontOrder;

// Other missions must leave the two attack groups together, even while
// the ordinary army is gathering. Group IDs are sorted once at selection.
pub(super) fn committed(state: &ArmyState, unit: u64) -> bool {
    state
        .fronts
        .iter()
        .any(|p| p.units.binary_search(&unit).is_ok())
}

fn losing(odds: i64, threshold: i64) -> bool {
    odds * threshold < 10_000
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn two_fronts_use_army_retreat_threshold() {
    assert!(!losing(150, 170));
    assert!(losing(50, 170));
}

fn viable(group: &[&Own], profiles: &Profiles, tuning: &BrainTuning, defenders: &Force) -> bool {
    let force = force_of(group, profiles);
    group.len() >= 6
        && force.value >= i64::from(tuning.min_attack_value).max(4000)
        && (defenders.is_empty()
            || ratio(&force, defenders, profiles) >= i64::from(tuning.attack_percent))
}

// Strategic reports can stand for a whole formation. Count the individual
// contacts at their positions when judging either attack group.
fn defenders<'a>(profiles: &Profiles, contacts: impl Iterator<Item = &'a Seen>) -> Force {
    let mut force = Force::default();
    for enemy in contacts {
        if enemy.kind.fights()
            || enemy.kind == Kind::Defense
            || (!enemy.cargo.is_empty()
                && profiles.get(enemy.type_id).is_some_and(|p| p.occupy_fire))
        {
            force.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
        }
    }
    force
}

#[allow(
    clippy::too_many_arguments,
    reason = "two fronts use the same survey and army budget"
)]
fn plan(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
    orders: &Orders<'_>,
    main: &[&Own],
) -> Vec<FrontOrder> {
    if main.len() < 16
        || state.mode != Mode::Gather
        || view.frame < state.front_retry
        || (state.retreat_frame != 0
            && view.frame.saturating_sub(state.retreat_frame) < RETREAT_COOLDOWN)
    {
        return vec![];
    }
    let guard: BTreeSet<_> = keep_guard(view, profiles, tuning, state, main)
        .into_iter()
        .collect();
    let mut available: Vec<_> = main
        .iter()
        .copied()
        .filter(|u| {
            u.kind == Kind::Vehicle
                && !guard.contains(&u.id)
                && state.scout != Some(u.id)
                && !orders.held(u.id)
                && !u.docked
                && !u.deployed
                && profiles.get(u.type_id).is_some_and(|p| {
                    p.speed >= 5 && p.rate_vs_buildings() > 0 && !p.flies && !p.parasite
                })
        })
        .collect();
    if available.len() < 14 {
        return vec![];
    }
    // Reuse the local survey for defenders, active miners and firing ranges.
    let mut longest = 0;
    let contacts = super::super::view::ContactGrid::new(view.contacts().inspect(|e| {
        if let Some(p) = profiles.get(e.type_id) {
            longest = longest.max(p.ground_range.clamp(0, 64));
        }
    }));
    let defenders_at = |cell| defenders(profiles, contacts.within(cell, 12));
    let excluded: BTreeSet<_> = state
        .unreachable
        .iter()
        .copied()
        .chain(state.avoid.iter().map(|&(bad, _)| bad))
        .collect();
    let mut sites = Vec::new();
    for (&id, obj) in memory.objects.iter() {
        if !obj.building || obj.lost || excluded.contains(&id) {
            continue;
        }
        let Some(p) = profiles.get(obj.type_id) else {
            continue;
        };
        if !p.refinery && !p.construction_yard && p.factory.is_none() && p.power <= 0 {
            continue;
        }
        let defenders = defenders_at(obj.cell);
        let active_mine = p.refinery
            && contacts
                .within(obj.cell, 14)
                .any(|e| e.owner == obj.owner && e.kind == Kind::Harvester);
        let worth = building_worth(profiles, obj.type_id)
            + if active_mine {
                2200
            } else if p.refinery {
                500
            } else {
                0
            };
        let distance = i64::from(isqrt(distance_sq(obj.cell, view.base_center)));
        let score = worth * 10000 / (1000 + defenders.value) / (20 + distance);
        sites.push((std::cmp::Reverse(score), id, obj.cell, defenders));
    }
    sites.sort_by_key(|t| (t.0, t.1));
    let mut plans: Vec<FrontOrder> = vec![];
    let budget = available.len() / 2;
    for (_, target, goal, defenders) in sites.into_iter().take(16) {
        if plans.iter().any(|p| distance_sq(p.goal, goal) < 20 * 20) {
            continue;
        }
        let from = view.base_center;
        if distance_sq(from, goal) < 24 * 24 {
            continue;
        }
        let mut chosen = None;
        for side in if plans.is_empty() {
            [-12, 12, -8, 8]
        } else {
            [12, -12, 8, -8]
        } {
            let raw = sideways(toward(goal, from, 19), from, goal, side);
            let Some(stage) = reachable_near(sim, MovementZone::Normal, from, raw, 3) else {
                continue;
            };
            if plans.iter().any(|p| distance_sq(p.stage, stage) < 18 * 18)
                || !defenders_at(stage).is_empty()
                || !defenses_on_way(memory, profiles, from, stage, 9).is_empty()
                || contacts.within(stage, longest + 5).any(|e| {
                    profiles.get(e.type_id).is_some_and(|p| {
                        p.ground_range > 0
                            && distance_sq(e.cell, stage)
                                <= (p.ground_range.clamp(1, 64) + 5).pow(2)
                    })
                })
            {
                continue;
            }
            let mut group: Vec<_> = available
                .iter()
                .copied()
                .filter(|u| {
                    unit_reaches(sim, profiles, u, stage, 1)
                        && unit_reaches(sim, profiles, u, goal, 4)
                })
                .collect();
            group.sort_by_key(|u| (distance_sq(u.cell, stage), u.id));
            group.truncate(budget);
            if viable(&group, profiles, tuning, &defenders) {
                let mut units: Vec<_> = group.iter().map(|u| u.id).collect();
                units.sort_unstable();
                chosen = Some(FrontOrder {
                    target,
                    goal,
                    stage,
                    units,
                    since: view.frame,
                    launch: None,
                });
                break;
            }
        }
        if let Some(p) = chosen {
            let assigned: BTreeSet<_> = p.units.iter().copied().collect();
            available.retain(|u| !assigned.contains(&u.id));
            plans.push(p);
            if plans.len() == 2 {
                return plans;
            }
        }
    }
    Vec::new()
}

#[allow(
    clippy::too_many_arguments,
    reason = "reserve both attack groups before ordinary wave selection"
)]
pub(super) fn direct(
    sim: &Simulation,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &mut Vec<&Own>,
    alarm: bool,
) {
    if alarm
        || !tuning.next_gen
        || !tuning.multi_tactics
        || tuning.turtle
        || state.mode == Mode::Retreat
    {
        if !state.fronts.is_empty() {
            // Units already assigned to defense are absent from this pool.
            // Cancel the rest's outward orders even inside the rally radius.
            let recalled: Vec<_> = main
                .iter()
                .copied()
                .filter(|u| committed(state, u.id) && !orders.held(u.id) && !u.docked)
                .collect();
            main.retain(|u| !committed(state, u.id));
            orders.during(Duty::Withdraw, |orders| orders.move_to(state, &recalled, state.rally));
            for unit in recalled {
                orders.hold(unit.id);
            }
            state.fronts.clear();
            state.front_retry = view.frame.saturating_add(900);
        }
        return;
    }
    let opposition_at = |cell, radius| {
        let nearby = view.nearby(std::iter::once((cell, radius)), |_| true);
        defenders(profiles, nearby.into_iter())
    };
    let mut plans = std::mem::take(&mut state.fronts);
    if plans.is_empty() {
        plans = plan(sim, view, memory, profiles, tuning, state, orders, main);
        if plans.is_empty() {
            return;
        }
    }
    let staging = plans.iter().any(|p| p.launch.is_none());
    let mut ready = true;
    let mut active = vec![];
    for p in plans {
        // Preserve the order of the army while splitting out this group once.
        let assigned = |id| p.units.binary_search(&id).is_ok();
        let units: Vec<_> = main
            .iter()
            .copied()
            .filter(|u| assigned(u.id) && !u.docked && !orders.held(u.id))
            .collect();
        main.retain(|u| !assigned(u.id));
        let age = view.frame.saturating_sub(p.since);
        let center = centroid(&units).unwrap_or(p.stage);
        let opposition = opposition_at(center, 10);
        let outmatched = !opposition.is_empty()
            && losing(
                ratio(&force_of(&units, profiles), &opposition, profiles),
                i64::from(tuning.retreat_percent),
            );
        if !memory
            .objects
            .get(&p.target)
            .is_some_and(|o| o.cell == p.goal && !o.lost)
            || units.len() < 4
            || units.len() * 2 < p.units.len()
            || (staging && !viable(&units, profiles, tuning, &opposition_at(p.goal, 12)))
            || outmatched
            || age > 3600
            || (staging && age > 1200)
        {
            orders.during(Duty::Withdraw, |orders| orders.move_to(state, &units, state.rally));
            for u in &units {
                orders.hold(u.id);
            }
            continue;
        }
        ready &= units
            .iter()
            .filter(|u| distance_sq(u.cell, p.stage) <= 36)
            .count()
            * 4
            >= p.units.len() * 3;

        active.push((p, units));
    }
    if active.is_empty() || (staging && active.len() != 2) {
        for (_, recalled) in active {
            orders.during(Duty::Withdraw, |orders| orders.move_to(state, &recalled, state.rally));
            for u in &recalled {
                orders.hold(u.id);
            }
        }
        state.front_retry = view.frame.saturating_add(900);
        return;
    }
    if staging && ready {
        for (p, _) in &mut active {
            p.launch = Some(view.frame);
        }
    }
    for (p, units) in active {
        if p.launch.is_none() {
            orders.during(Duty::Assemble, |orders| orders.move_to(state, &units, p.stage));
        } else if let Some(e) = view.contact(p.target)
            && distance_sq(centroid(&units).unwrap_or(p.stage), p.goal) <= 8 * 8
        {
            orders.attack(state, &units, e);
        } else {
            orders.during(Duty::Advance, |orders| orders.attack_move(state, &units, p.goal));
        }
        for u in units {
            orders.hold(u.id);
        }
        state.fronts.push(p);
    }
}
