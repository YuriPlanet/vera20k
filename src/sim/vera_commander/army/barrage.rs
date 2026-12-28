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

fn bomb_drop(p: &Profile) -> bool {
    p.flies && !p.airport_bound && p.passengers == 0 && p.speed <= 6
        && p.ground_range <= 3 && p.rate_vs_buildings() > 0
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

#[allow(
    clippy::too_many_arguments,
    reason = "combine the available branches on the current survey"
)]
pub(super) fn coordinate(
    sim: &Simulation,
    rules: &RuleSet,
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
            .filter(|o| matches!(o.kind, ATTACK | BOMB_RUN | PASSING_SHOT | RESUMING_RUN))
            .and_then(|o| view.contact(o.target))
            .filter(|e| e.kind.building() && !e.invulnerable)
        else {
            return true;
        };
        // A Move can erase the engine target without clearing our cached
        // Attack. Give the engine time to accept it before retrying.
        let same_target = sim.entities().attack_target_of(u.id)
            == Some(crate::sim::combat::TargetKind::Entity(target.id));
        if matches!(state.orders[&u.id].kind, ATTACK | BOMB_RUN) && lost_bomb_run(u.mission, same_target, frame.saturating_sub(state.orders[&u.id].frame)) {
            state.orders.remove(&u.id);
        }
        run(sim, rules, view, profiles, state, orders, u, target);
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
        let Some(gun) = profiles.get(u.type_id) else {return true};
        let nearby = view.seen.iter().filter(|e| e.kind.building() && !e.invulnerable
            && distance_sq(e.cell,u.cell)<=14*14
            && profiles.get(e.type_id).is_some_and(|p| !p.is_wall && !p.is_insignificant
                && !p.capturable_tech && gun.rate_vs(p)>0))
            .max_by_key(|e| (building_worth(profiles,e.type_id),std::cmp::Reverse(distance_sq(e.cell,u.cell))));
        if let Some(e) = nearby {
            run(sim, rules, view, profiles, state, orders, u, e);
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
    let screens: Vec<_> = view.contacts().filter(|_| retry).filter_map(|e| {
        let gun = profiles.get(e.type_id)?;
        gun.hits_air().then(|| (e.cell, (gun.air_range.clamp(1, 64) + 6).pow(2), gun.value(e.hp)))
    }).collect();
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
            let feasible = retry && needed(screens.iter()
                .filter(|(c, r, _)| distance_sq(*c, e.cell) <= *r)
                .map(|(_, _, v)| *v).sum()) <= wing
                && profiles.get(e.type_id).is_some_and(|target| units.iter().any(|u| {
                    bomber(u) && profiles.get(u.type_id).is_some_and(|g| g.rate_vs(target) > 0)
                }));
            (
                feasible,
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
                run(sim, rules, view, profiles, state, orders, u, target);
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
        let site = plan.sites.get(&u.id).copied().filter(|&at| clear(view,profiles,at,fly)).or_else(|| {
            [sign, -sign, 0]
                .into_iter()
                .find_map(|side| staging(sim, view, profiles, u, goal, side, fly))
        });
        if fly && site.is_none() {
            // No route can avoid all air defenses. Regroup on our side
            // rather than leaving a ready wing in perpetual guard mode.
            let fallback = toward(u.cell, goal, 10);
            let pos = if clear(view,profiles,fallback,true) { fallback } else { u.cell };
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
    let support = close || armed >= 2 || jet_support;
    let required = if support { 1 } else { needed(cover) };
    let enough = bombers >= required;
    let staged = positions
        .iter()
        .filter(|(u, pos)| bomber(u) && distance_sq(u.cell, *pos) <= 25)
        .count();
    if plan.fired.is_none()
        && ((bombers > 0
            && enough
            && wave_ready(staged, bombers, required, age)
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
            run(sim, rules, view, profiles, state, orders, u, target);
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
            o.kind==MOVE && safe(decode_cell_key(o.target)) && distance_to_way_sq(at,u.cell,decode_cell_key(o.target))>=distance_sq(at,u.cell)) {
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
            orders.move_to_exact(state,u,c);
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
    assert!(distance_sq(decode_cell_key(state.orders[&8].target),(40,40))>25);
    let mut gun=ps.get(key("ZEP")).unwrap().clone();
    assert!(bomb_drop(&gun));
    gun.airport_bound=true;
    assert!(!bomb_drop(&gun));
}

// A cell shot replaces the engine mission. Remember the building until
// the bomber clears the contact, even if the gun moves between thinks.
const RESUMING_RUN: u8 = 33;
const PASSING_SHOT: u8 = 34;
// Only a building attack cleared by run() may be restored between thinks.
// A deliberate passing shot or a friendly-fire stop must run its course.
const BOMB_RUN: u8 = 41;

pub(in crate::sim::vera_commander) fn restore_runs(
    sim: &Simulation,
    owner: InternedId,
    groups: &mut Vec<Vec<crate::sim::command::CommandEnvelope>>,
) {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::TargetKind;
    use crate::sim::command::CommandEnvelope;
    let Some(state) = sim.houses().get(&owner).and_then(|h| h.vera_commander()) else { return };
    let entities = sim.entities();
    for (&id, order) in &state.army.orders {
        if !matches!(order.kind, BOMB_RUN | RESUMING_RUN)
            || sim.session().battle_frame() == order.frame
        {
            continue;
        }
        // Retaliation replaces the target without changing the Attack
        // mission. Do not interfere with a move, stop or ground shot.
        let Some(TargetKind::Entity(actual)) = entities.attack_target_of(id) else { continue };
        if actual == order.target
            || !entities.mission(id).is_some_and(|m| m.effective().known() == Some(MissionType::Attack))
            || !entities.get_if_object_alive(id).is_some_and(|u| u.owner() == owner)
            || crate::sim::commander_bridge::in_team(sim, id)
        {
            continue;
        }
        let Some(goal) = entities.get_if_object_alive(order.target) else { continue };
        if goal.category() != EntityCategory::Structure || goal.owner() == owner
            || !sim.houses().get(&goal.owner()).is_some_and(|h| !h.multiplay_passive() && !h.is_defeated())
            || sim.house_alliances().is_allied(sim.interner(), owner, goal.owner())
            || crate::sim::superweapon::invulnerability::is_invulnerable(
                goal.invulnerability(), sim.session().binary_frame())
        {
            continue;
        }
        groups.push(vec![CommandEnvelope::new(owner, sim.session().tick(),
            Command::Attack { attacker_id: id, target_id: order.target })]);
    }
}


/// Keep the building as the mission even when taking a passing shot.
#[allow(clippy::too_many_arguments)]
fn run(sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, u: &Own, goal: &Seen) {
    if !heavy_bomber(u, profiles) {
        orders.attack(state, &[u], goal);
        return;
    }
    let Some(gun) = profiles.get(u.type_id) else { return };
    let radius = gun.ground_range.clamp(1, 3);
    let actual = sim.entities().attack_target_of(u.id).and_then(|t| t.object_id());
    let in_range = |at| distance_sq(u.cell, at) <= radius * radius;
    let passing = view.contacts().filter(|e| !e.invulnerable && e.hp > 0 && in_range(e.cell)
        && profiles.get(e.type_id).is_some_and(|p| !p.flies && p.rate_vs(gun)>0 && gun.rate_vs(p)>0))
        .max_by_key(|e| (actual==Some(e.id), std::cmp::Reverse(distance_sq(u.cell, e.cell)), std::cmp::Reverse(e.id)));
    let weapon = sim.interner().object_type(u.type_id, rules).and_then(|ty|
        crate::sim::combat::combat_weapon::weapon_for_index(ty,sim.entities().get(u.id)?.veterancy.rank(),0)?.weapon(rules));
    let warhead = weapon.and_then(|w|rules.warhead(w.warhead.as_deref()?));
    let safe = |at: Cell| {
        let splash = gun.splash.clamp(0,10);
        let impact = |cell, ty, hp: i32| {
            let d=distance_sq(at,cell);
            if d > splash*splash { return 0; }
            let Some(p)=profiles.get(ty) else {return 0};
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
            if distance_sq(at,cell)>splash*splash {continue;}
            if let Some(h)=sim.entities().health(entity.stable_id()) {
                friendly+=impact(cell,entity.type_ref(),h.current());
            }
        }
        friendly==0 || friendly<=view.contacts().filter(|e|!e.invulnerable)
            .map(|e|impact(e.cell,e.type_id,e.hp)).sum::<i64>()
    };
    let spent = state.orders.get(&u.id).is_some_and(|o|
        matches!(o.kind, PASSING_SHOT | RESUMING_RUN) && o.target == goal.id);
    if !spent && !in_range(goal.cell)
        && let Some(e)=passing.filter(|e|e.id!=goal.id && safe(e.cell)) {
        // An area shot cannot chase a moving vehicle away from the objective.
        if sim.entities().attack_target_of(u.id) != Some(crate::sim::combat::TargetKind::Cell(e.cell.0, e.cell.1)) {
            orders.fire_at_cell(state, &[u], e.cell);
        }
        state.orders.insert(u.id, LastOrder{kind:PASSING_SHOT, target:goal.id, frame:view.frame});
    } else if in_range(goal.cell) && !safe(goal.cell) {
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
                if passing.is_none() {
                    state.orders.get_mut(&u.id).unwrap().kind = BOMB_RUN;
                }
                return;
            }
            state.orders.remove(&u.id);
        }
        let kind = if spent && passing.is_some() { RESUMING_RUN } else { BOMB_RUN };
        orders.issue_attack_kind(state, &[u], kind, goal.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_passing_shot_keeps_the_building_and_ignores_harmless_units() {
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
    for (name,shot) in [("MTNK",false),("FV",true)] {
        view.seen=vec![Seen{id:21,kind:Kind::Vehicle,type_id:key(name),cell:u.cell,..goal.clone()}];
        let mut orders=Orders::new(view.owner,0,view.frame);
        let mut state=ArmyState::default();
        run(&sim,r,&view,&ps,&mut state,&mut orders,&u,&goal);
        assert_eq!(state.orders[&u.id].target,goal.id);
        assert_eq!(state.orders[&u.id].kind, if shot { PASSING_SHOT } else { BOMB_RUN });
        assert_eq!(orders.groups().iter().flatten().any(|c|matches!(c.payload, Command::ForceAttackCell{..})),shot);

        if shot {
            view.frame += 30;
            let mut next=Orders::new(view.owner,0,view.frame);
            run(&sim,r,&view,&ps,&mut state,&mut next,&u,&goal);
            assert!(next.groups().iter().flatten().any(|c|matches!(c.payload, Command::Attack{target_id:20,..})));
            let mut retry=Orders::new(view.owner,0,view.frame+30);
            view.frame += 30;
            run(&sim,r,&view,&ps,&mut state,&mut retry,&u,&goal);
            assert!(retry.groups().is_empty());
            assert!(!next.groups().iter().flatten().any(|c|matches!(c.payload, Command::ForceAttackCell{..})));
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn only_an_interrupted_bomb_run_reasserts_the_hostile_building() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::combat::TargetKind;
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::mission::MissionId;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Russians").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
    let id = sim.spawn_object("ZEP", "Russians", 33, 30, 64, rules).unwrap();
    let gun = sim.spawn_object("FV", "Americans", 34, 32, 64, rules).unwrap();
    let goal = sim.spawn_object("GACNST", "Americans", 50, 50, 64, rules).unwrap();
    sim.entities_mut_for_test().mission_mut_for_test(id).unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
    let check = |sim: &mut Simulation, kind, current, expected| {
        sim.vera_commander_mut(owner).unwrap().army.orders.insert(id,
            LastOrder { kind, target: goal, frame: 1 });
        sim.entities_mut_for_test().attack_target_mut_for_test(id).unwrap()
            .set_for_test(Some(current));
        let mut groups = Vec::new();
        restore_runs(sim, owner, &mut groups);
        assert_eq!(groups.len(), usize::from(expected));
        if expected {
            assert!(matches!(groups[0][0].payload, Command::Attack {
                attacker_id, target_id
            } if attacker_id == id && target_id == goal));
        }
    };
    check(&mut sim, BOMB_RUN, TargetKind::Entity(gun), true);
    check(&mut sim, RESUMING_RUN, TargetKind::Entity(gun), true);
    check(&mut sim, BOMB_RUN, TargetKind::Entity(goal), false);
    check(&mut sim, PASSING_SHOT, TargetKind::Entity(gun), false);
    check(&mut sim, ATTACK, TargetKind::Entity(gun), false);
    check(&mut sim, BOMB_RUN, TargetKind::Cell(34, 32), false);
    sim.house_alliances_mut_for_test()
        .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
    check(&mut sim, BOMB_RUN, TargetKind::Entity(gun), false);
}
