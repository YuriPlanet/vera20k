//! Coordinate existing bombers and launchers using normal movement and attack orders.
use super::*;
use crate::sim::commander_state::Barrage;
use crate::sim::spawn_manager::SpawnSlotState;

type Cell = (u16, u16);

pub(super) fn covering(goal: Cell, cell: Cell, gun: &Profile) -> bool {
    gun.hits_air() && distance_sq(cell, goal) <= (gun.air_range.clamp(1, 64) + 6).pow(2)
}

pub(super) fn heavy_bomber(u: &Own, profiles: &Profiles) -> bool {
    u.kind == Kind::Air && profiles.get(u.type_id).is_some_and(bomb_drop)
}

pub(crate) fn bomb_drop(p: &Profile) -> bool {
    p.flies && !p.airport_bound && p.passengers == 0 && p.speed <= 6
        && p.ground_range <= 3 && p.rate_vs_buildings() > 0
}

pub(super) fn needed(aa: i64) -> usize {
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

fn complete(slots: impl IntoIterator<Item = SpawnSlotState>) -> bool {
    let mut slots = slots.into_iter().peekable();
    slots.peek().is_some() && slots.all(|s| s == SpawnSlotState::ReadyDocked)
}

fn ready(sim: &Simulation, id: u64) -> bool {
    sim.spawn_manager(id)
        .is_some_and(|m| complete(m.slots().iter().map(|s| s.state())))
}

// Observe actual sorties, not orders or time spent sailing to a firing
// position. Allow for travel and repair. Switch objectives only after a
// second observation with no net damage, then retry after a bounded pause.
fn watch(state: &mut ArmyState, id: u64, hp: i32, frame: u32) {
    let seen = state.sortie_progress.entry(id).or_insert((hp,frame,0));
    if seen.2 > frame { return; }
    if hp < seen.0 || seen.2 != 0 || frame.saturating_sub(seen.1) > 1800 {
        *seen = (hp,frame,0);
    } else if frame.saturating_sub(seen.1) >= 450 {
        seen.2 = frame.saturating_add(1200);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn fire_with_no_progress_yields_to_the_next_objective() {
    let mut s = ArmyState::default();
    watch(&mut s, 3,1000,0);
    watch(&mut s, 3,800,450);
    assert_eq!(s.sortie_progress[&3].2,0);
    watch(&mut s, 3,800,900);
    assert_eq!(s.sortie_progress[&3].2,2100);
    watch(&mut s, 3,800,2100);
    assert_eq!(s.sortie_progress[&3].2,0);
}

// Interrupt continuous shore fire during recovery, never between the
// launches of a single sortie. A nearby attacker can still force a response.
pub(super) fn reload(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    u: &Own,
) -> bool {
    if u.docked || orders.held(u.id) {
        return false;
    }
    let Some(manager) = sim.spawn_manager(u.id) else {
        return false;
    };
    if manager.slots().len() < 2 || ready(sim, u.id) {
        return false;
    }
    let Some(hull) = profiles.get(u.type_id) else {
        return false;
    };
    if view.contacts().any(|e| {
        e.kind == Kind::Naval
            && profiles.get(e.type_id).is_some_and(|p| {
                p.rate_vs(hull) > 0
                    && distance_sq(u.cell, e.cell) <= (p.ground_range.clamp(1, 64) + 1).pow(2)
            })
    }) {
        return false;
    }
    let live = sim
        .entities()
        .attack_target_of(u.id)
        .and_then(|t| t.object_id());
    let target = live.or_else(|| {
        state
            .orders
            .get(&u.id)
            .filter(|o| o.kind == ATTACK)
            .map(|o| o.target)
    });
    let Some(e) = target
        .and_then(|id| view.contact(id))
        .filter(|e| e.kind.building())
    else {
        return false;
    };
    if !view.contacts().any(|gun| {
        profiles
            .get(gun.type_id)
            .is_some_and(|p| covering(e.cell, gun.cell, p))
    }) {
        return false;
    }
    if manager.slots().iter().any(|s| {
        matches!(
            s.state(),
            SpawnSlotState::KamikazeWait | SpawnSlotState::InFlight | SpawnSlotState::Attacking
        )
    }) {
        watch(state,e.id,e.hp,view.frame);
        return true;
    }
    if live.is_some() && u.mission == Some(MissionType::Attack) {
        orders.push([Command::Stop { entity_id: u.id }]);
        state.orders.insert(
            u.id,
            LastOrder {
                kind: ATTACK,
                target: e.id,
                frame: view.frame,
            },
        );
    }
    true
}

fn salvo_ready(armed: usize, guns: usize, age: u32) -> bool {
    armed > 0 && (armed == guns || (age >= 600 && armed >= 2 && armed * 4 >= guns * 3))
}

// Probe a ring inside range. Prefer fewer AA arcs, then separation from
// the other lanes to limit splash. Never stage inside direct enemy fire.
fn launch_site(
    grid: &ZoneGrid,
    view: &View,
    profiles: &Profiles,
    u: &Own,
    goal: Cell,
    used: &[(&Own, Cell)],
    sites: &formation::Bombardment,
) -> Option<Cell> {
    let hull = profiles.get(u.type_id)?;
    let reach = reach_in_grid(grid, profiles, u)?;
    let r = hull.ground_range.clamp(5, 32) - 1;
    let guns: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            let direct = if p.rate_vs(hull) > 0 {
                p.ground_range.clamp(0, 64)
            } else {
                0
            };
            (direct > 0).then_some((e.cell, direct))
        })
        .collect();
    let mut best = None;
    for (dx, dy) in [
        (10, 0),
        (9, 4),
        (7, 7),
        (4, 9),
        (0, 10),
        (-4, 9),
        (-7, 7),
        (-9, 4),
        (-10, 0),
        (-9, -4),
        (-7, -7),
        (-4, -9),
        (0, -10),
        (4, -9),
        (7, -7),
        (9, -4),
    ] {
        let Some(x) = goal.0.checked_add_signed((dx * r / 10) as i16) else {
            continue;
        };
        let Some(y) = goal.1.checked_add_signed((dy * r / 10) as i16) else {
            continue;
        };
        let Some(at) = reach_cell_in_grid(grid, reach, (x, y), 3) else {
            continue;
        };
        if distance_sq(at, goal) > r * r
            || distance_sq(at, goal) < (r / 2).pow(2)
            || guns.iter().any(|&(gun, fire)| {
                fire > 0 && distance_to_way_sq(gun, u.cell, at) <= (fire + 1).pow(2)
            })
        {
            continue;
        }
        let aa = sites.exposure(at, goal);
        let crowd = used
            .iter()
            .filter(|(_, p)| distance_sq(*p, at) <= (r / 2).max(4).pow(2))
            .count();
        // An apparently optimal lane is not an extra launch position
        // when a teammate already occupies it.
        if used.iter().any(|(_,p)|distance_sq(*p,at)<=4) {continue;}
        let key = (aa + 2 * crowd as i64, aa, distance_sq(u.cell, at), at);
        if best.is_none_or(|old| key < old) {
            best = Some(key);
        }
    }
    best.map(|(_, _, _, at)| at)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_covered_sortie_waits_for_every_slot_and_the_other_launchers() {
    use SpawnSlotState::*;
    assert!(!complete([]));
    assert!(!complete([ReadyDocked, Regenerating, Reloading]));
    assert!(complete([ReadyDocked; 3]));
    assert!(complete([ReadyDocked; 5]));
    assert!(!salvo_ready(2, 5, 200));
    assert!(!salvo_ready(2, 5, 650));
    assert!(salvo_ready(4, 5, 650));
    assert!(salvo_ready(5, 5, 10));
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

fn lost_bomb_run(mission: Option<MissionType>, same_target: bool, age: u32) -> bool {
    !same_target && matches!(mission, Some(MissionType::Move | MissionType::Attack)) && age >= 90
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn resume_a_bomb_run_after_a_move_erases_the_engine_target() {
    assert!(lost_bomb_run(Some(MissionType::Move), false, 90));
    assert!(!lost_bomb_run(Some(MissionType::Move), false, 30));
    assert!(!lost_bomb_run(Some(MissionType::Attack), true, 300));
    assert!(lost_bomb_run(Some(MissionType::Attack), false, 120));
}

// Unscreened targets need only enough launchers to cover their remaining
// health. Against dense AA keep the joint release first. Only a failed
// approach or a surviving objective opens the short fallback window.
#[allow(clippy::too_many_arguments)]
fn split_fire(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, state: &mut ArmyState,
    orders: &mut Orders<'_>, units: &[&Own], goal: &Seen, fallback: bool,
) {
    let sites = formation::Bombardment::read(view, profiles);
    let guns: Vec<_> = view.contacts().filter_map(|e| {
        let p = profiles.get(e.type_id)?;
        p.hits_air().then_some((e.cell,p))
    }).collect();
    for &u in units {
        if orders.held(u.id) || !ready(sim,u.id) || !clear(view,profiles,u.cell,false) {
            continue;
        }
        let Some(ty) = sim.interner().object_type(u.type_id,rules) else {continue};
        let Some(gun) = profiles.get(u.type_id) else {continue};
        let shot = view.contacts().filter_map(|e| {
            if state.sortie_progress.get(&e.id).is_some_and(|q| q.2>view.frame) {return None;}
            if !orders.needs_fire(e) || e.hp <= 0 || distance_sq(u.cell,e.cell)>gun.ground_range.clamp(1,64).pow(2) {
                return None;
            }
            let p = profiles.get(e.type_id)?;
            if p.is_wall || p.is_insignificant || p.capturable_tech || p.flies || p.underwater || gun.rate_vs(p)<=0 {
                return None;
            }
            let site=e.kind.building();
            if !site && (!fallback || !formation::mobile_sortie_ok(sim.entities(), state, e, view.frame)) {
                return None;
            }
            let d=distance_sq(u.cell,e.cell);
            let damage=super::super::model::sortie_damage(ty,rules,p.armor,d)?;
            let cover=guns.iter().filter(|(at,g)| covering(e.cell,*at,g)).map(|(_,g)|i64::from(g.cost.max(0))).sum();
            let screened = needed(cover) > 1;
            let worth = if site { sites.worth(e.owner, p, screened) } else { i64::from(p.cost) };
            // Try disabling the screen before spending fallback shots on
            // units. A redundant power plant does not open a gap.
            if screened && !(fallback && site && (p.hits_air()
                || sites.blackout(e.owner, p) > 0)) { return None; }
            let hp=orders.remaining_hp(e);
            let score = formation::Bombardment::return_on_fire(worth, hp, damage, sites.exposure(u.cell, e.cell));
            Some(((site, score, hp<i64::from(e.hp), damage>=hp, e.id==goal.id,
                std::cmp::Reverse(d), std::cmp::Reverse(e.id)),e,damage))
        }).max_by_key(|x|x.0);
        if let Some((_,e,damage))=shot {
            orders.attack(state,&[u],e);
            orders.assign_damage(e,damage);
            orders.hold(u.id);
            if !e.kind.building() && state.orders.get(&u.id).is_some_and(|o|
                o.kind == ATTACK && o.target == e.id) {
                formation::reserve_sortie(state, e.id, view.frame);
            }
        }
    }
}


#[allow(
    clippy::too_many_arguments,
    reason = "combine the available branches on the current survey"
)]
pub(super) fn coordinate(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    main: &mut Vec<&Own>,
    naval: &mut Vec<&Own>,
    jets: &[&Own],
    last_base: Option<Cell>,
) {
    let frame = view.frame;
    state.sortie_progress.retain(|&id,v| view.contact(id).is_some()
        && (frame < v.2 || frame.saturating_sub(v.1) <= 1800));
    bombing::observe(view, state);
    let failed = state.sortie_progress.values().any(|v| v.2 > frame);
    // Keep released bombers on their building until it falls or stops
    // being a legal target, even after the joint wave has expired.
    main.retain(|u| {
        if !heavy_bomber(u, profiles) || orders.held(u.id) {
            return true;
        }
        let Some(target) = state.bomb_runs.get(&u.id).map(|r|r.building)
            .or_else(|| state.orders.get(&u.id)
                .filter(|o| matches!(o.kind, ATTACK | PASSING_SHOT | RESUMING_RUN))
                .map(|o|o.target))
            .and_then(|id| view.contact(id))
            .filter(|e| bombing::legal(profiles, u, e))
        else {
            return true;
        };
        // A Move can erase the engine target without clearing our cached
        // Attack. Give the engine time to accept it before retrying.
        let same_target = sim.entities().attack_target_of(u.id)
            == Some(crate::sim::combat::TargetKind::Entity(target.id));
        if state.orders.get(&u.id).is_some_and(|o| o.kind == ATTACK &&
            lost_bomb_run(u.mission, same_target, frame.saturating_sub(o.frame))) {
            state.orders.remove(&u.id);
        }
        run(sim, rules, view, profiles, dangers, state, orders, u, target);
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
    // A heavy bomber that has already reached an enemy base should finish
    // a nearby building even when no safe staging lane is left.
    main.retain(|&u| {
        if !bomber(u) || orders.held(u.id) {return true;}
        let nearby = view.seen.iter().any(|e| distance_sq(e.cell,u.cell)<=14*14
            && bombing::legal(profiles, u, e)).then(|| {
            bombing::choose(sim, view, profiles, dangers, state, u, None, Some(14), None)
        }).flatten();
        if let Some(e) = nearby {
            run(sim, rules, view, profiles, dangers, state, orders, u, e);
            orders.hold(u.id);
            return false;
        }
        true
    });
    let units: Vec<_> = units.into_iter().filter(|u| !orders.held(u.id)).collect();
    if units.is_empty() {state.barrage=None;return;}
    // A timed-out wing should try a softer target before staging again.
    let wing = units.iter().filter(|u| bomber(u)).count();
    // If the wing is already waiting, look for a softer objective before
    // the whole plan times out. Keep the old target if no safer one exists.
    let waiting = state.barrage.as_ref().is_some_and(|b| {
        b.fired.is_none() && frame.saturating_sub(b.since) >= 600
    });
    let retry = wing > 0 && (waiting || (state.barrage_retry > 0
        && frame >= state.barrage_retry && state.barrage.is_none()));
    let air_goal = units.iter().find(|u| bomber(u)).and_then(|u| {
        if !retry && let Some(plan) = &state.barrage
            && let Some(e) = view.contact(plan.target)
            && bombing::legal(profiles, u, e)
            && !state.sortie_progress.get(&e.id).is_some_and(|q|q.2 > frame) {
            return Some(e.id);
        }
        bombing::choose(sim,view,profiles,dangers,state,u,None,None,Some(wing)).map(|e|e.id)
    });
    // When no distant objective pays, leave the ships free to fire.
    // A bomber already over hostile territory took the local branch above.
    let units:Vec<_>=units.into_iter().filter(|u| {
        if !bomber(u) || air_goal.is_some() || !view.seen.iter().any(|e| bombing::legal(profiles, u, e)) {return true;}
        orders.hold(u.id);
        false
    }).collect();
    main.retain(|u|!orders.held(u.id));
    if units.is_empty() {state.barrage=None; return;}
    let sites = formation::Bombardment::read(view, profiles);
    let screens: Vec<_> = view.contacts().filter(|_| failed).filter_map(|e| {
        let gun = profiles.get(e.type_id)?;
        gun.hits_air().then(|| (e.cell, (gun.air_range.clamp(1, 64) + 6).pow(2), gun.value(e.hp)))
    }).collect();
    let Some(target) = view
        .seen
        .iter()
        .filter(|e| {
            e.kind.building()
                && !state.sortie_progress.get(&e.id).is_some_and(|q| q.2 > frame)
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
            let alternative = if failed && units.iter().any(|u| !bomber(u)
                && distance_sq(u.cell,e.cell)<=32*32 && profiles.get(u.type_id)
                    .zip(profiles.get(e.type_id)).is_some_and(|(g,t)|g.rate_vs(t)>0)) {
                if !screens.iter().any(|(at,r,_)| distance_sq(*at,e.cell)<=*r) { 2 }
                else { u8::from(profiles.get(e.type_id).is_some_and(|p|p.hits_air())) }
            } else { 0 };
            (
                air_goal == Some(e.id),
                alternative,
                state.barrage.as_ref().is_some_and(|b| b.target == e.id),
                state.mode == Mode::Advance && distance_sq(e.cell, state.target_cell) <= 16 * 16,
                profiles.get(e.type_id).map_or(0, |p| sites.worth(e.owner, p,
                    screens.iter().any(|(at,r,_)| distance_sq(*at,e.cell)<=*r))),
                std::cmp::Reverse(e.id),
            )
        })
    else {
        state.barrage = None;
        if let Some(base) = last_base {
            for &u in units.iter().filter(|u| bomber(u)) {
                bomb_leg(sim, rules, view, profiles, state, orders, u, None, Some(base));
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
        split_fire(sim,rules,view,profiles,state,orders,&units,target,false);
        naval.retain(|u|!orders.held(u.id));
        for &u in units.iter().filter(|u| bomber(u)) {
            if profiles
                .get(u.type_id)
                .zip(profiles.get(target.type_id))
                .is_some_and(|(g, t)| g.rate_vs(t) > 0)
            {
                run(sim, rules, view, profiles, dangers, state, orders, u, target);
                orders.hold(u.id);
            }
        }
        main.retain(|u| !orders.held(u.id));
        state.barrage = None;
        return;
    }
    if frame < state.barrage_retry || (failed && wing == 0 && !profiles.get(target.type_id).is_some_and(|p|p.hits_air())) {
        split_fire(sim,rules,view,profiles,state,orders,&units,target,true);
        main.retain(|u|!orders.held(u.id));
        naval.retain(|u|!orders.held(u.id));
        return;
    }
    let waiting_since = state.barrage.as_ref().filter(|b| wing>0 && b.fired.is_none()
        && b.sites.keys().any(|id| units.iter().any(|u| u.id==*id && bomber(u)))).map(|b|b.since);
    let mut plan = state
        .barrage
        .take()
        .filter(|b| b.target == target.id)
        .unwrap_or(Barrage {
            target: target.id,
            goal,
            since: waiting_since.unwrap_or(frame),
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
        if !fly && distance_sq(u.cell, goal) > 56 * 56 {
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
        let site = plan.sites.get(&u.id).copied().filter(|&at| clear(view,profiles,at,fly)
            && (fly || !positions.iter().any(|(_,other)|distance_sq(*other,at)<=4))).or_else(|| {
            if !fly {
                return launch_site(sim.zone_grid()?, view, profiles, u, goal, &positions, &sites);
            }
            [sign, -sign, 0]
                .into_iter()
                .find_map(|side| staging(sim, view, profiles, u, goal, side, fly))
        });
        if fly && site.is_none() {
            // No route can avoid all air defenses. Regroup on our side
            // rather than leaving a ready wing in perpetual guard mode.
            let fallback = toward(u.cell, goal, 10);
            let pos = if clear(view,profiles,fallback,true) && view.contacts().all(|e|
                profiles.get(e.type_id).is_none_or(|p|!p.hits_air() ||
                    distance_to_way_sq(e.cell,u.cell,fallback)>(p.air_range.clamp(1,64)+1).pow(2)))
                { fallback } else { u.cell };
            plan.sites.insert(u.id,pos);
            positions.push((*u,pos));
            continue;
        }
        if let Some(pos) = site {
            if plan.fired.is_none()
                && (!clear(view, profiles, pos, fly) || (!fly && !clear(view, profiles, u.cell, fly)))
            {
                continue;
            }
            plan.sites.insert(u.id, pos);
            positions.push((*u, pos));
        }
    }
    let bombers = positions.iter().filter(|(u, _)| bomber(u)).count();
    let guns = positions.len() - bombers;
    if positions.is_empty() {
        state.barrage = Some(plan);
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
    let support = close || armed >= 2 || jet_support;
    // Do not restart the wait every time a better building is sighted.
    // A wing under fire must commit instead of dying at its staging site.
    let pressed = positions.iter().any(|(u,_)| bomber(u) && view.contacts().any(|e|
        profiles.get(e.type_id).is_some_and(|p| p.hits_air()
            && distance_sq(e.cell,u.cell) <= p.air_range.clamp(1,64).pow(2))));
    let commit = pressed || (age >= 1200 && air_goal==Some(target.id));
    let required = if support || commit { 1 } else { needed(cover) };
    let enough = bombers >= required;
    let staged = positions
        .iter()
        .filter(|(u, pos)| bomber(u) && distance_sq(u.cell, *pos) <= 25)
        .count();
    // Ships reloading at a different cadence are absent from positions.
    // Let a lone ready ship wait for a nearby partner against heavy cover.
    let waiting_for_partner = guns == 1 && bombers == 0 && age < 450
        && view.army().any(|u| u.kind == Kind::Naval && !u.docked && launch(u)
            && !ready(sim,u.id) && distance_sq(u.cell,goal)<=32*32);
    if plan.fired.is_none() && !waiting_for_partner
        && ((bombers > 0
            && enough
            && (pressed || wave_ready(staged, bombers, required, age))
            && (pressed || guns == 0 || salvo_ready(armed,guns,age) || age >= 600))
            || (bombers == 0 && salvo_ready(armed,guns,age)))
    {
        // Leave late arrivals out of the released wave. They must not
        // fly alone through the defenses on a subsequent think either.
        positions.retain(|(u, pos)| {
            if (bomber(u) && distance_sq(u.cell, *pos) > 25)
                || (!bomber(u) && (!ready(sim,u.id) || distance_sq(u.cell,*pos)>4)) {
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
        if !fly && plan.fired.is_none() && age > 900 && armed == 0 {
            continue;
        }
        if plan.fired.is_some() {
            if !fly && (plan.fired != Some(frame) || !ready(sim, u.id) || distance_sq(u.cell, pos) > 4) {
                continue;
            }
            run(sim, rules, view, profiles, dangers, state, orders, u, target);
        } else {
            if !fly && !clear(view, profiles, u.cell, fly) {
                continue;
            }
            if distance_sq(u.cell, pos) > 4 {
                // Leaving a factory can replace the staging order with
                // an exit move. The Move mission alone is not evidence
                // that the aircraft is heading to its assigned lane.
                if fly && state.orders.get(&u.id).is_some_and(|last| {
                    last.kind == MOVE && last.target == cell_key(pos)
                        && frame.saturating_sub(last.frame) >= 90
                }) && sim.entities().get(u.id).and_then(|e| e.navigation.nav_com())
                    != Some(crate::sim::components::NavTargetRef::cell(pos.0, pos.1))
                {
                    state.orders.remove(&u.id);
                }
                if fly {
                    bomb_leg(sim, rules, view, profiles, state, orders, u, None, Some(pos));
                } else {
                    orders.move_to_exact(state, u, pos);
                }
            } else if u.mission == Some(MissionType::Attack)
                || (u.mission == Some(MissionType::Move) && (!fly || sim.entities().get(u.id)
                    .and_then(|e| e.navigation.nav_com()).is_some()))
            {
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
    staged > 0 && (staged == total || (age >= 450 && staged >= required))
}

#[test]
fn late_reinforcements_do_not_hold_a_ready_bomber_wave() {
    assert!(wave_ready(1, 3, 1, 450));
    assert!(!wave_ready(1, 3, 3, 450));
    assert!(!wave_ready(0, 0, 1, 600));
    assert!(!wave_ready(2, 3, 3, 600));
    assert!(!wave_ready(3, 4, 3, 449));
    assert!(wave_ready(3, 4, 3, 450));
    assert!(wave_ready(2, 2, 3, 10)); // the caller still checks support
}

/// Leave the bomb footprint without chasing the aircraft. Preserve an
/// escape already in progress while it is carrying the unit clear.
pub(super) fn evade(sim:&Simulation, view:&View, profiles:&Profiles, state:&mut ArmyState, orders:&mut Orders<'_>, resting:&mut BTreeSet<u64>) {
    let threats:Vec<_>=view.contacts().filter_map(|e|{
        let gun=profiles.get(e.type_id)?;
        (e.kind==Kind::Air && bomb_drop(gun)).then_some((e.cell,gun))
    }).collect();
    if threats.is_empty(){return;}
    for u in view.army().filter(|u| matches!(u.kind,Kind::Infantry|Kind::Vehicle)
        && !u.docked && !u.deployed && !u.deploy_transitioning && !u.invulnerable) {
        if orders.held(u.id) || resting.contains(&u.id){continue;}
        let Some(p)=fighting_profile(profiles,u) else{continue};
        let Some(&(at,_))=threats.iter().filter(|(c,g)|distance_sq(*c,u.cell)<=16 && g.rate_vs(p)>0 && p.rate_vs(g)<=0)
            .min_by_key(|(c,_)|distance_sq(*c,u.cell)) else{continue};
        let Some(reach)=reach_of(sim,profiles,u) else{continue};
        let safe=|c| threats.iter().all(|(b,_)|distance_sq(*b,c)>25);
        if u.mission==Some(MissionType::Move) && state.orders.get(&u.id).is_some_and(|o|
            matches!(o.kind, MOVE | orders::DODGE) && safe(decode_cell_key(o.target)) && distance_to_way_sq(at,u.cell,decode_cell_key(o.target))>=distance_sq(at,u.cell)) {
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        let (x,y)=u.cell;
        let dest=(-6i16..=6).flat_map(|dx|(-6i16..=6).map(move |dy|(x.saturating_add_signed(dx),y.saturating_add_signed(dy))))
            .filter(|&c|distance_sq(c,u.cell)<=36 && safe(c)
                && distance_to_way_sq(at,u.cell,c)>=distance_sq(at,u.cell)
                && reaches(sim,reach,c,0) && !orders.blocks_ground_cell(c,u.kind==Kind::Infantry))
            .min_by_key(|&c|(distance_sq(c,u.cell),distance_sq(c,view.base_center)));
        if let Some(c)=dest {
            orders.dodge(state,u,c);
            orders.hold(u.id);
            resting.insert(u.id);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn slow_free_flying_bombers_scatter_ground_units() {
    use super::tests::{engineer_at,huts_view};
    let Some(retail)=crate::rules::retail_ini_fixture::retail_battle_rules() else{return};
    let r=&retail.rules;
    let mut sim=crate::sim::arena_fixture::rival_arena_with_size(r,7,96);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let ps=Profiles::new(sim.interner(),r);
    let key=|s|sim.interner().get(s).unwrap();
    let u=Own{kind:Kind::Vehicle,type_id:key("MTNK"),..engineer_at(8,(40,40))};
    let mut view=huts_view(1000,vec![u],vec![]);
    let mut orders=Orders::new(view.owner,0,view.frame);
    view.seen.push(Seen{id:20,type_id:key("ZEP"),kind:Kind::Air,owner:key("Russians"),
        hp:2000,cell:(40,40),cargo:vec![],invulnerable:false,on_bridge:false});
    let mut state=ArmyState::default();
    let mut resting=BTreeSet::new();
    evade(&sim,&view,&ps,&mut state,&mut orders,&mut resting);
    assert!(resting.contains(&8));
    assert_eq!(state.orders[&8].kind, orders::DODGE);
    assert!(distance_sq(decode_cell_key(state.orders[&8].target),(40,40))>25);
    let mut gun=ps.get(key("ZEP")).unwrap().clone();
    assert!(bomb_drop(&gun));
    gun.airport_bound=true;
    assert!(!bomb_drop(&gun));
}

/// Estimate exposure to one bomb, allowing for armor and splash falloff.
// A cell shot replaces the engine mission. Remember the building until
// the bomber clears the contact, even if the gun moves between thinks.
const RESUMING_RUN: u8 = 33;
const PASSING_SHOT: u8 = 34;

/// Keep the building as the mission even when taking a passing shot.
#[allow(clippy::too_many_arguments)]
fn run(sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, dangers: Option<&Dangers>,
    state: &mut ArmyState, orders: &mut Orders<'_>, u: &Own, goal: &Seen) {
    if !heavy_bomber(u, profiles) {
        orders.attack(state, &[u], goal);
        return;
    }
    let (goal, turn) = bombing::navigate(sim, view, profiles, dangers, state, u, goal);
    bomb_leg(sim, rules, view, profiles, state, orders, u, Some(goal), turn);
}

// A waypoint is still part of the flight. A shot may interrupt that leg,
// but it must never turn an incidental contact into a pursuit.
#[allow(clippy::too_many_arguments)]
fn bomb_leg(sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, u: &Own, objective: Option<&Seen>, turn: Option<Cell>) {
    let Some(gun) = profiles.get(u.type_id) else { return };
    let radius = gun.ground_range.clamp(1, 3);
    let actual = sim.entities().attack_target_of(u.id).and_then(|t| t.object_id());
    let in_range = |at| distance_sq(u.cell, at) <= radius * radius;
    let weapon = sim.interner().object_type(u.type_id, rules).and_then(|ty|
        crate::sim::combat::combat_weapon::weapon_for_index(ty,sim.entities().get(u.id)?.veterancy.rank(),0)?.weapon(rules));
    let warhead = weapon.and_then(|w|rules.warhead(w.warhead.as_deref()?));
    // Seen.cell is the foundation origin. Aim at the covered tile,
    // counting each structure only once in the collateral estimate.
    let nearest = |at: Cell, origin: Cell, p: &Profile| {
        let (w, h) = p.foundation;
        (at.0.clamp(origin.0, origin.0.saturating_add(w.saturating_sub(1))),
         at.1.clamp(origin.1, origin.1.saturating_add(h.saturating_sub(1))))
    };
    let safe = |at: Cell| {
        let splash = gun.splash.clamp(0,10);
        let impact = |cell, ty, hp: i32| {
            let Some(p)=profiles.get(ty) else {return 0};
            let d=distance_sq(at,nearest(at,cell,p));
            if d > splash*splash { return 0; }
            if p.flies {return 0;}
            let cap = i64::from(hp.max(0)) * 1000;
            if let (Some(w),Some(wh))=(weapon,warhead)
                && let Some(verses)=wh.verses_f64.get(p.armor)
            {
                let spread = wh.cell_spread_f64.clamp(0.0, 10.0);
                if f64::from(d) > spread * spread {return 0;}
                let edge = wh.percent_at_max_f64.clamp(0.0, 1.0);
                let scale = if d==0 {1.0} else {
                    1.0 - (1.0-edge)*f64::from(d).sqrt()/spread
                };
                return (f64::from(w.damage) * verses * scale * 1000.0)
                    .round().clamp(0.0,cap as f64) as i64;
            }
            gun.rate_vs(p).max(0).min(cap) / i64::from(1+d)
        };
        let mut friendly=0;
        for entity in sim.entities().values() {
            let owner=entity.owner();
            if entity.stable_id()==u.id || (owner!=view.owner &&
                !sim.house_alliances().is_allied(sim.interner(),view.owner,owner)) { continue; }
            if warhead.is_some_and(|w| if owner==view.owner {
                !w.affects_owner.unwrap_or(w.affects_allies)
            } else { !w.affects_allies }) { continue; }
            let cell=(entity.position.rx(),entity.position.ry());
            if let Some(h)=sim.entities().health(entity.stable_id()) {
                friendly+=impact(cell,entity.type_ref(),h.current());
            }
        }
        friendly==0 || friendly<=view.contacts().filter(|e|!e.invulnerable)
            .map(|e|impact(e.cell,e.type_id,e.hp)).sum::<i64>()
    };
    // A vertical weapon will steer toward an out-of-range cell. Only
    // take a shot under the flight path and never pursue a moving unit.
    let overhead = |at: Cell| {
        if !in_range(at) && distance_sq(at, u.cell) > (radius + 1).pow(2) { return false; }
        let Some((entity, w)) = sim.entities().get(u.id).zip(weapon) else { return in_range(at) };
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        let dx = i64::from(x) - (i64::from(at.0) * 256 + 128);
        let dy = i64::from(y) - (i64::from(at.1) * 256 + 128);
        dx * dx + dy * dy <= i64::from(w.range_leptons.clamp(0, 3 * 256)).pow(2)
    };
    let ready = sim.entities().rearm_timer(u.id).is_none_or(|timer|
        timer.remaining(sim.session().binary_frame() as i32) == 0);
    let target = objective.map_or(0, |e| e.id);
    let last = state.orders.get(&u.id).filter(|o| o.target == target);
    let recent = |kind| last.is_some_and(|o| o.kind == kind && view.frame.saturating_sub(o.frame) < 90);
    let spent = recent(PASSING_SHOT) || recent(RESUMING_RUN);
    let at_goal = objective.is_some_and(|e| in_range(e.cell));
    if ready && !at_goal && recent(PASSING_SHOT)
        && let Some(crate::sim::combat::TargetKind::Cell(x, y)) = sim.entities().attack_target_of(u.id)
        && overhead((x, y)) && safe((x, y))
    {
        return;
    }
    if ready && !at_goal && !spent {
        let passing = view.contacts().filter_map(|e| {
            if e.id == target || e.invulnerable || e.hp <= 0 { return None; }
            let p = profiles.get(e.type_id)?;
            if p.flies || gun.rate_vs(p) <= 0 { return None; }
            let at = if e.kind.building() {
                if !bombing::legal(profiles, u, e) { return None; }
                nearest(u.cell, e.cell, p)
            } else { e.cell };
            if !overhead(at) || !safe(at) { return None; }
            Some(((p.rate_vs(gun) > 0, std::cmp::Reverse(distance_sq(u.cell, at)), std::cmp::Reverse(e.id)), at))
        }).max();
        if let Some((_, at)) = passing && orders.issue(state, &[u], FIRE_CELL, cell_key(at), None,
            |attacker_id| Command::ForceAttackCell { attacker_id, target_rx: at.0, target_ry: at.1 }) {
            state.orders.insert(u.id, LastOrder { kind: PASSING_SHOT, target, frame: view.frame });
            return;
        }
    }
    if !at_goal && let Some(at) = turn {
        if at == u.cell {
            if actual.is_some() || matches!(u.mission, Some(MissionType::Move | MissionType::Attack)) {
                orders.push([Command::Stop {entity_id: u.id}]);
                state.orders.remove(&u.id);
            }
        } else if sim.entities().get(u.id).and_then(|e| e.navigation.nav_com())
            != Some(crate::sim::components::NavTargetRef::cell(at.0, at.1)) {
            orders.move_to_exact(state, u, at);
        }
        return;
    }
    let Some(goal) = objective else {return};
    if in_range(goal.cell) && !safe(goal.cell) {
        if sim.entities().attack_target_of(u.id).is_some() || u.mission == Some(MissionType::Attack) {
            orders.push([Command::Stop {entity_id:u.id}]);
        }
        state.orders.insert(u.id, LastOrder{kind:ATTACK, target:goal.id, frame:view.frame});
    } else {
        if spent && actual != Some(goal.id) && state.orders.get(&u.id).is_some_and(|o|
            o.kind == RESUMING_RUN && view.frame.saturating_sub(o.frame)<90) {
            return;
        }
        if spent {
            if actual == Some(goal.id) {
                state.orders.get_mut(&u.id).unwrap().kind = ATTACK;
                return;
            }
            state.orders.remove(&u.id);
        }
        orders.attack(state, &[u], goal);
        if spent && ready && let Some(order) = state.orders.get_mut(&u.id) {
            order.kind = RESUMING_RUN;
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_passing_shot_keeps_the_building_and_never_chases_a_tank() {
    use super::tests::{engineer_at,huts_view};
    let Some(retail)=crate::rules::retail_ini_fixture::retail_battle_rules() else{return};
    let r=&retail.rules;
    let mut sim=crate::sim::arena_fixture::rival_arena_with_size(r,7,96);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let ps=Profiles::new(sim.interner(),r);
    let key=|s|sim.interner().get(s).unwrap();
    let u=Own{kind:Kind::Air,type_id:key("ZEP"),..engineer_at(9999,(40,40))};
    let mut view=huts_view(1000,vec![u.clone()],vec![]);
    let goal=Seen{id:20,type_id:key("GACNST"),kind:Kind::Building,owner:key("Americans"),
        hp:1000,cell:(60,60),cargo:vec![],invulnerable:false,on_bridge:false};
    for (name,cell,shot) in [("MTNK",(40,44),false),("MTNK",(40,41),true),("MTNK",u.cell,true),("FV",u.cell,true),("GAPOWR",(39,39),true)] {
        view.seen=vec![Seen{id:21,kind:if name=="GAPOWR" {Kind::Building} else {Kind::Vehicle},type_id:key(name),cell,..goal.clone()}];
        let mut orders=Orders::new(view.owner,0,view.frame);
        let mut state=ArmyState::default();
        run(&sim,r,&view,&ps,None,&mut state,&mut orders,&u,&goal);
        assert_eq!(state.orders[&u.id].target,goal.id);
        assert_eq!(orders.groups().iter().flatten().any(|c|matches!(c.payload, Command::ForceAttackCell{..})),shot);

        if shot {
            view.frame += 30;
            let mut next=Orders::new(view.owner,0,view.frame);
            run(&sim,r,&view,&ps,None,&mut state,&mut next,&u,&goal);
            assert!(next.groups().iter().flatten().any(|c|matches!(c.payload, Command::Attack{target_id:20,..})));
            let mut retry=Orders::new(view.owner,0,view.frame+30);
            view.frame += 30;
            run(&sim,r,&view,&ps,None,&mut state,&mut retry,&u,&goal);
            assert!(retry.groups().is_empty());
            view.frame += 120;
            let mut reloaded=Orders::new(view.owner,0,view.frame);
            run(&sim,r,&view,&ps,None,&mut state,&mut reloaded,&u,&goal);
            let aim = if name == "GAPOWR" { u.cell } else { cell };
            assert!(reloaded.groups().iter().flatten().any(|c|matches!(c.payload,
                Command::ForceAttackCell{target_rx,target_ry,..} if (target_rx,target_ry)==aim)));
            assert!(!next.groups().iter().flatten().any(|c|matches!(c.payload, Command::ForceAttackCell{..})));
        }
    }
}
