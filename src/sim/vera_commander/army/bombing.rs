//! Evaluate the whole bomb run. A cheap target at the end of a long
//! approach through hostile fire can cost more than it is worth.
use super::*;
use crate::sim::commander_state::BombRun;
use std::cmp::Reverse;

type Cell = (u16, u16);

pub(super) fn legal(profiles: &Profiles, u: &Own, e: &Seen) -> bool {
    e.kind.building()
        && e.hp > 0
        && !e.invulnerable
        && profiles
            .get(e.type_id)
            .zip(profiles.get(u.type_id))
            .is_some_and(|(p, g)| {
                !p.is_wall && !p.is_insignificant && !p.capturable_tech && g.rate_vs(p) > 0
            })
}

pub(super) fn observe(view: &View, state: &mut ArmyState) {
    state.bomb_runs.retain(|id, r| {
        let Some(e) = view.contact(r.building) else {
            return false;
        };
        if view.unit(*id).is_none() {
            // A dead bomber cannot report a failed sortie. A surviving
            // partner can still finish its run against the same target.
            if e.hp >= r.target_hp {
                state
                    .sortie_progress
                    .insert(e.id, (e.hp, view.frame, view.frame.saturating_add(1200)));
            }
            return false;
        }
        !e.invulnerable && e.kind.building()
    });
}

fn benefit(p: &Profile, hp: i32, redundant: bool) -> i64 {
    let cost = i64::from(p.cost.max(100));
    let worth = if p.construction_yard {
        p.building_worth
    } else if p.is_tech_building {
        p.building_worth.max(cost * 3)
    } else if p.power > 0 {
        p.building_worth + i64::from(p.power).min(cost) * 2
    } else if redundant {
        p.building_worth * 2 / 3
    } else {
        p.building_worth
    };
    // Finishing an already damaged site takes fewer passes.
    worth + worth * i64::from(p.hp.saturating_sub(hp).max(0)) / i64::from(p.hp.max(1))
}

fn tile_time(p:&Profile)->i64 {
    // Jumpjet pace is already in leptons per frame. Ordinary Speed
    // is a fraction of a cell per frame.
    let speed = p.jumpjet_pace.unwrap_or_else(||
        vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(p.speed));
    256*i64::from(route::TILE)/i64::from(speed.max(1))
}

// Count the concentrated incoming fire once across the wing. A route
// that loses the last bomber before release cannot earn any demolition.
fn proceeds(value:i64,cost:i64,loss:i64,wing:usize)->i64 {
    if loss>=1000*wing as i64 {return 0;}
    (value - cost.saturating_mul(loss.max(0))/1000).max(0)
}

#[test]
fn airships_need_a_survivor_and_a_profitable_objective() {
    assert_eq!(proceeds(6000,2000,1100,1),0);
    assert_eq!(proceeds(1000,2000,1100,3),0);
    assert_eq!(proceeds(6000,2000,1100,3),3800);
}

// Air defenses that can move into the last stretch may be outside
// the route grid today. Price a short interception and the first drop.
// Use this as a floor so a gun in the current lane is never counted twice.
fn terminal_loss(view: &View, profiles: &Profiles, u: &Own, bomber: &Profile, at: Cell) -> i64 {
    approach_loss(view, profiles, u.cell, u.hp, bomber, at)
}

// Price the same final approach before buying a slow bomber and when
// flying it. Include mobile interceptors and loaded anti-air weapons.
pub(crate) fn approach_loss(
    view: &View, profiles: &Profiles, from: Cell, hp: i32, bomber: &Profile, at: Cell,
) -> i64 {
    let frames = (tile_time(bomber) / i64::from(route::TILE)).clamp(1, 100);
    let approach = toward(at, from, isqrt(distance_sq(from, at)).min(8));
    let delay = frames * i64::from(isqrt(distance_sq(from, at)).min(12));
    let mut loss = 0i64;
    for e in view.contacts().filter(|e| e.hp > 0) {
        let Some(hull) = profiles.get(e.type_id) else { continue };
        let gap = isqrt(distance_to_way_sq(e.cell, approach, at));
        let charge = |gun: &Profile| {
            if !gun.hits_air() || gun.air_range <= 0 { return 0; }
            let reach = gun.air_range.min(64);
            let steps = (gap - reach).max(0);
            let closing = if hull.speed > 0 && !e.kind.building() {
                let speed = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(hull.speed);
                (delay * i64::from(speed.max(0)) / 256).min(7)
            } else { 0 };
            if i64::from(steps) > closing { return 0; }
            let time = if steps > 0 { frames * 2 } else { frames * 3 + 12 };
            gun.rate_vs(bomber).max(0).saturating_mul(time)
        };
        if !hull.gunner || e.cargo.is_empty() { loss = loss.saturating_add(charge(hull)); }
        for &id in &e.cargo {
            let part = if hull.gunner { Part::Gunner(e.type_id,id) }
                else { Part::Rider(e.type_id,id) };
            if let Some(gun) = profiles.part(part) { loss = loss.saturating_add(charge(gun)); }
        }
    }
    loss / i64::from(hp.max(1))
}

fn flight(
    sim: &Simulation,
    danger: Option<&Dangers>,
    fire: &[i64],
    u: &Own,
    gun: &Profile,
    to: Cell,
) -> Option<Way> {
    let Some(grid) = danger else {
        return Some(Way {
            turns: vec![to],
            ..Way::default()
        });
    };
    let frames = tile_time(gun);
    route::find_paced(
        sim,
        grid,
        fire,
        i64::from(u.hp.max(1)),
        None,
        frames,
        u.cell,
        to,
        &[],
    )
}

// Keep a local group of mobile gunners together. A bomber's allowance
// for a one-way run would strand a gunship that needs time over its target.
pub(super) fn raid_opening(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    danger: &Dangers,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fliers: &[&Own],
) {
    // Leave local responders for the home guard. A group already abroad
    // can finish its sortie without turning back for every local contact.
    let threatened = view.contacts().any(|e| !e.kind.building()
        && distance_sq(e.cell, view.base_center) <= 24 * 24
        && profiles.get(e.type_id).is_some_and(|gun| gun.hits_ground()));
    let ready = |u: &&Own| {
        u.airborne && !u.docked && !u.deploy_transitioning && !u.deployed
            && !orders.held(u.id)
            && (!threatened || distance_sq(u.cell, view.base_center) > 24 * 24)
            && profiles.get(u.type_id).is_some_and(|p| p.sustained_raider() && u.hp > p.hp / 2)
            && sim.interner().object_type(u.type_id, rules).is_some_and(|ty| ty.ammo <= 0)
    };
    let available: Vec<_> = fliers.iter().copied().filter(ready).collect();
    let Some(&lead) = available.iter().find(|lead| {
        available.iter().filter(|u| u.type_id == lead.type_id
            && distance_sq(u.cell, lead.cell) <= 12 * 12).nth(3).is_some()
    }) else { return };
    let wing: Vec<_> = available.into_iter().filter(|u| u.type_id == lead.type_id
        && distance_sq(u.cell, lead.cell) <= 12 * 12).collect();
    let Some(p) = profiles.get(lead.type_id) else { return };
    let fire = danger.fire_at(profiles, p);
    let aa: Vec<_> = danger.threats.iter().zip(&fire).filter_map(|(gun, &rate)| {
        (rate > 0).then(|| (gun.cell, gun.range(profiles).clamp(1, 64) + 2, rate))
    }).collect();
    let current = sim.entities().attack_target_of(lead.id).and_then(|t| t.object_id());
    let hp = wing.iter().map(|u| i64::from(u.hp.max(1))).sum::<i64>();
    let cost = i64::from(p.cost.max(1)) * wing.len() as i64;
    let mut choices: Vec<_> = view.seen.iter().filter_map(|e| {
        let target = profiles.get(e.type_id)?;
        if e.invulnerable || e.hp <= 0 || target.flies || target.underwater
            || (e.kind.building() && !legal(profiles,lead,e))
            || (!e.kind.building() && !e.kind.fights()) { return None; }
        let rate = if p.simple_deployer { i64::from(p.walking_vs[target.armor]) } else { p.rate_vs(target) };
        if rate <= 0 { return None; }
        let worth = if e.kind.building() { benefit(target,e.hp,false) } else { i64::from(target.cost) };
        let travel = isqrt(distance_sq(lead.cell, e.cell));
        let reach=if p.simple_deployer {p.mobile_range[target.armor]} else {p.ground_range};
        let at = toward(e.cell, lead.cell, reach.clamp(1,24).saturating_sub(1).min(travel));
        let incoming: i64 = aa.iter().filter(|&&(cell,r,_)| distance_sq(cell,at)<=r*r)
            .map(|&(_,_,rate)|rate).sum();
        // Allow time for the rear ranks to open fire and to break contact.
        let duration = 24 + i64::from(e.hp) * 1500 / (rate * wing.len() as i64).max(1);
        let damage = incoming.saturating_mul(duration) / 1000;
        let follow = if target.hits_air() && incoming > 0 {
            view.seen.iter().filter(|o| o.id!=e.id && distance_sq(e.cell,o.cell)<=81
                && legal(profiles,lead,o)).filter_map(|o|profiles.get(o.type_id))
                .map(|p| i64::from(p.cost)).max().unwrap_or(0).min(worth) / 2
        } else { 0 };
        let value = worth + follow - cost.saturating_mul(damage) / hp;
        if damage >= hp || value <= 0 { return None; }
        Some((Some(e.id) != current, Reverse(value / i64::from(12 + travel)), e.id, e, at, value, damage))
    }).collect();
    choices.sort_by_key(|&(stay, score, id, ..)| (stay, score, id));
    let frames = tile_time(p);
    for (_, _, _, target, at, value, damage) in choices.into_iter().take(8) {
        let Some(path) = flight(sim, Some(danger), &fire, lead, p, at) else { continue };
        // Terrain and AA can force a detour. Price the trip to weapon range,
        // not a flight through the point under attack.
        let next = path.next_from(lead.cell, 2).unwrap_or(at);
        let risk = wing.iter().map(|u| danger.lost_along(&fire, i64::from(u.hp), frames, u.cell, next)
            .unwrap_or(1000)).sum::<i64>() / wing.len() as i64;
        let lost = risk.max(path.lost) * 2 / wing.len() as i64;
        if lost * hp / 1000 + damage >= hp || cost * lost / 1000 >= value { continue; }
        if next == at {
            orders.attack(state, &wing, target);
        } else {
            orders.move_to(state, &wing, next);
        }
        for u in &wing { orders.hold(u.id); }
        return;
    }
}

// Price the actual route for a bounded shortlist and always include the
// current objective. It takes a material gain to divert a released bomber.
#[allow(clippy::too_many_arguments)]
pub(super) fn choose<'a>(
    sim: &Simulation,
    view: &'a View,
    profiles: &Profiles,
    danger: Option<&Dangers>,
    state: &ArmyState,
    u: &Own,
    current: Option<u64>,
    near: Option<i32>,
    ready_wing: Option<usize>,
) -> Option<&'a Seen> {
    let gun = profiles.get(u.type_id)?;
    let fire = danger.map(|d| d.fire_at(profiles, gun)).unwrap_or_default();
    let mut yards = std::collections::BTreeMap::new();
    for e in &view.seen {
        if profiles.get(e.type_id).is_some_and(|p| p.naval_factory) {
            *yards.entry(e.owner).or_insert(0) += 1;
        }
    }
    // Apply the release check before trimming the shortlist. A base with
    // many expensive defended buildings must not hide an exposed target.
    let screens: Vec<_> = view
        .contacts()
        .filter(|_| ready_wing.is_some())
        .filter_map(|a| {
            let p = profiles.get(a.type_id)?;
            p.hits_air().then_some((a.cell, p, p.value(a.hp)))
        })
        .collect();
    let committed = current.and_then(|id| view.contact(id));
    let mut choices = Vec::new();
    for e in &view.seen {
        let d = distance_sq(u.cell, e.cell);
        if committed.is_some_and(|goal| {
            // A diversion stays on the same front and never sends the
            // bomber back across the map in search of a bigger prize.
            let a = distance_sq(u.cell, goal.cell);
            goal.owner != e.owner
                || (e.id != goal.id && (d > a || distance_sq(e.cell, goal.cell) > a + d))
        }) || !legal(profiles, u, e)
            || near.is_some_and(|r| d > r * r)
            || (Some(e.id) != current
                && state
                    .sortie_progress
                    .get(&e.id)
                    .is_some_and(|q| q.2 > view.frame))
        {
            continue;
        }
        let p = profiles.get(e.type_id)?;
        let value = benefit(
            p,
            e.hp,
            p.naval_factory && yards.get(&e.owner).copied().unwrap_or(0) > 1,
        );
        let value = if Some(e.id) == current {
            value * 5 / 4
        } else {
            value
        };
        let blocked = ready_wing.is_some_and(|count| {
            barrage::needed(
                screens
                    .iter()
                    .filter(|(at, p, _)| barrage::covering(e.cell, *at, p))
                    .map(|(_, _, v)| *v)
                    .sum(),
            ) > count
        });
        let rank = if blocked { value / 6 } else { value };
        choices.push((rank * 1000 / (20 + i64::from(isqrt(d))), e, value, blocked));
    }
    choices.sort_by_key(|(score, e, ..)| (Some(e.id) != current, Reverse(*score), e.id));
    let mut best = None;
    for (bound, e, value, blocked) in choices.into_iter().take(16) {
        if best.as_ref().is_some_and(|(score, _, _)| *score > bound) {
            continue;
        }
        let Some(path) = flight(sim, danger, &fire, u, gun, e.cell) else {
            continue;
        };
        let mut cells = 0i64;
        let mut last = u.cell;
        for at in path.turns {
            cells += i64::from(isqrt(distance_sq(last, at)));
            last = at;
        }
        let risk = path.lost.max(terminal_loss(view, profiles, u, gun, e.cell));
        let value = if let Some(count)=ready_wing {
            proceeds(value,i64::from(gun.cost.max(1)),risk,count)
        } else {value};
        if value<=0 {continue;}
        let risk=risk.min(5000);
        let rank = if blocked { value / 6 } else { value };
        let score = rank * 1000 / (20 + cells) * 1000 / (1000 + 3 * risk);
        if best
            .as_ref()
            .is_none_or(|(s, d, _)| (score, Reverse(cells)) > (*s, Reverse(*d)))
        {
            best = Some((score, cells, e));
        }
    }
    best.map(|(_, _, e)| e)
}

// Reprice both remaining paths against the same live fire. The search
// estimates tile costs, while orders actually fly between the turns.
fn lane_cost(from: Cell, turns: &[Cell], danger: Option<&Dangers>, fire: &[i64],
             hp: i64, frames: i64) -> Option<i64> {
    let mut last = from;
    let mut cells = 0;
    let mut loss = 0;
    for &at in turns {
        cells += i64::from(isqrt(distance_sq(last, at)));
        if let Some(grid) = danger {
            loss += grid.lost_along(fire, hp, frames, last, at)?;
        }
        last = at;
    }
    Some((20 + cells) * (1000 + 3 * loss.clamp(0, 5000)))
}

fn change_lane(old: i64, new: i64, reversing: bool) -> bool {
    // A reversal wastes more flight time than a forward correction.
    new * 100 < old * if reversing { 70 } else { 85 }
}

#[test]
fn a_small_change_in_cover_does_not_reverse_a_bomber() {
    assert!(!change_lane(100, 95, false));
    assert!(change_lane(100, 80, false));
    assert!(!change_lane(100, 80, true));
    assert!(change_lane(100, 62, true));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn navigate<'a>(
    sim: &Simulation,
    view: &'a View,
    profiles: &Profiles,
    danger: Option<&Dangers>,
    state: &mut ArmyState,
    u: &Own,
    mut goal: &'a Seen,
) -> (&'a Seen, Option<Cell>) {
    let Some(p) = profiles.get(u.type_id) else {
        return (goal, None);
    };
    let arrival = distance_sq(u.cell, goal.cell) <= p.ground_range.clamp(1, 3).pow(2);
    let prior = state.bomb_runs.get(&u.id).filter(|r| r.building == goal.id);
    let review = prior.is_some_and(|r| view.frame.saturating_sub(r.checked) >= 180);
    if prior.is_none() || (review && !arrival) {
        let fire = danger.map(|d| d.fire_at(profiles, p)).unwrap_or_default();
        let lane = |at| flight(sim, danger, &fire, u, p, at).map(|mut way| {
            way.lost = way.lost.max(terminal_loss(view, profiles, u, p, at));
            way
        });
        let mut path = lane(goal.cell);
        let mut diverted = prior.is_some_and(|r| r.diverted);
        if review
            && !diverted
            && path.as_ref().is_none_or(|w| w.lost > 250)
            && let Some(better) = choose(
                sim,
                view,
                profiles,
                danger,
                state,
                u,
                Some(goal.id),
                None,
                None,
            )
            && better.id != goal.id
            && let Some(safer) = lane(better.cell)
            && path.as_ref().is_none_or(|w| safer.lost + 250 < w.lost)
        {
            diverted = true;
            goal = better;
            path = Some(safer);
        }
        // A missing route is not permission to fly straight across the map.
        let mut turns = path.map(|w| w.turns).unwrap_or_else(|| vec![u.cell]);
        if let Some(old) = prior.filter(|r| r.building == goal.id && r.turns.last() == Some(&goal.cell)) {
            let mut remaining = old.turns.as_slice();
            while remaining.len() > 1 && distance_sq(u.cell, remaining[0]) <= 4 {
                remaining = &remaining[1..];
            }
            let frames = tile_time(p);
            let cost = |lane: &[Cell]| lane_cost(u.cell, lane, danger, &fire, i64::from(u.hp.max(1)), frames);
            let direction = |at: Cell| (i64::from(at.0) - i64::from(u.cell.0),
                                        i64::from(at.1) - i64::from(u.cell.1));
            let (x, y) = direction(remaining[0]);
            if let Some(&next) = turns.first()
                && let Some(before) = cost(remaining)
                && let Some(after) = cost(&turns)
            {
                let (dx, dy) = direction(next);
                if turns.last() != Some(&goal.cell)
                    || !change_lane(before, after, x * dx + y * dy < 0)
                {
                    turns = remaining.to_vec();
                }
            }
        }
        state.bomb_runs.insert(
            u.id,
            BombRun {
                building: goal.id,
                turns,
                diverted,
                checked: view.frame,
                target_hp: goal.hp,
            },
        );
    }
    let r = state.bomb_runs.get_mut(&u.id).unwrap();
    while r.turns.len() > 1
        && r.turns
            .first()
            .is_some_and(|&at| distance_sq(u.cell, at) <= 4)
    {
        r.turns.remove(0);
    }
    (
        goal,
        r.turns
            .first()
            .copied()
            .filter(|&at| at != goal.cell && !arrival),
    )
}

// Do not abandon a local naval fight or a nearly finished building.
// A distant pursuit or a healthy shore target can wait when the ship
// can immediately engage the attacker of a passing bomber.
fn divert(
    under_fire: bool,
    reach: i32,
    distance: i32,
    old_distance: i32,
    building: bool,
    hp: i32,
    full: i32,
) -> bool {
    under_fire
        && distance <= (reach + 1).pow(2)
        && (old_distance > (reach + 3).pow(2) || (building && hp > full / 2))
}

#[test]
fn only_immediate_cover_interrupts_a_current_attack() {
    assert!(divert(true, 7, 25, 20, true, 1457, 1500));
    assert!(divert(true, 7, 64, 60 * 60, false, 290, 800));
    assert!(!divert(true, 7, 25, 20, true, 80, 1500));
    assert!(!divert(true, 7, 25, 20, false, 600, 600));
    assert!(!divert(false, 7, 25, 20, true, 1457, 1500));
    assert!(!divert(true, 7, 144, 20, true, 1457, 1500));
}

fn shooting_at(sim: &Simulation, ship: u64, victim: u64) -> bool {
    sim.entities()
        .attack_target_of(ship)
        .and_then(|t| t.object_id())
        == Some(victim)
}

// Cover the current leg before assigning uncommitted ships to the fleet.
pub(super) fn screen(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    naval: &mut Vec<&Own>,
) {
    for (&id, r) in &state.bomb_runs {
        if view.frame.saturating_sub(r.checked) > 240 {
            continue;
        }
        let Some(u) = view.unit(id) else { continue };
        let Some(bomber) = profiles.get(u.type_id) else {
            continue;
        };
        let Some(goal) = view.contact(r.building) else {
            continue;
        };
        let at = r.turns.first().copied().unwrap_or(goal.cell);
        let Some(enemy) = view
            .contacts()
            .filter(|e| {
                e.kind == Kind::Naval
                    && !e.invulnerable
                    && distance_sq(u.cell, e.cell) <= 36 * 36
                    && profiles.get(e.type_id).is_some_and(|p| {
                        p.hits_air()
                            && p.rate_vs(bomber) > 0
                            && distance_to_way_sq(e.cell, u.cell, at)
                                <= (p.air_range.clamp(1, 64) + 3).pow(2)
                    })
            })
            .min_by_key(|e| {
                (
                    !shooting_at(sim, e.id, id),
                    distance_sq(e.cell, u.cell),
                    e.id,
                )
            })
        else {
            continue;
        };
        let Some(target) = profiles.get(enemy.type_id) else {
            continue;
        };
        let mut ships: Vec<_> = naval
            .iter()
            .copied()
            .filter(|s| {
                let Some(g) = profiles.get(s.type_id) else {
                    return false;
                };
                let reach = g.ground_range.clamp(1, 64);
                if orders.held(s.id)
                    || s.docked
                    || s.hp <= g.hp / 2
                    || g.speed <= 0
                    || !g.hits_ships
                    || g.rate_vs(target) <= 0
                    || reach >= crate::sim::ai_tower_caps::SIEGE_RANGE
                    || distance_sq(s.cell, enemy.cell) > 24 * 24
                {
                    return false;
                }
                if let Some(other) = sim
                    .entities()
                    .attack_target_of(s.id)
                    .and_then(|t| t.object_id())
                    .filter(|&other| other != enemy.id)
                    .and_then(|other| view.contact(other))
                    && !divert(
                        shooting_at(sim, enemy.id, id),
                        reach,
                        distance_sq(s.cell, enemy.cell),
                        distance_sq(s.cell, other.cell),
                        other.kind.building(),
                        other.hp,
                        profiles.get(other.type_id).map_or(i32::MAX, |p| p.hp),
                    )
                {
                    return false;
                }
                let end = toward(enemy.cell, s.cell, reach - 1);
                !view.seen.iter().any(|e| {
                    e.kind.building()
                        && profiles.get(e.type_id).is_some_and(|p| {
                            p.rate_vs(g) > 0
                                && distance_to_way_sq(e.cell, s.cell, end)
                                    <= (p.ground_range.clamp(1, 64) + 1).pow(2)
                        })
                }) && counterbattery::same_sea(sim, s.cell, enemy.cell)
            })
            .collect();
        ships.sort_by_key(|s| (distance_sq(s.cell, enemy.cell), s.id));
        if ships.is_empty() {
            continue;
        }
        let defenders = &ships[..ships.len().min(2)];
        orders.attack(state, defenders, enemy);
        for s in defenders {
            orders.hold(s.id);
        }
        naval.retain(|s| !orders.held(s.id));
        break;
    }
}

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::super::tests::{engineer_at, huts_view};
    use super::*;
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};

    #[test]
    fn compare_a_near_duplicate_yard_with_the_island_economy() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let r = &retail.rules;
        let mut sim = rival_arena_with_size(r, 7, 192);
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        let ps = Profiles::new(sim.interner(), r);
        let key = |s| sim.interner().get(s).unwrap();
        let u = Own {
            kind: Kind::Air,
            type_id: key("ZEP"),
            hp: 2000,
            ..engineer_at(9999, (111, 65))
        };
        let mut view = huts_view(1000, vec![u.clone()], vec![]);
        let site = |name, id, cell| Seen {
            id,
            type_id: key(name),
            kind: Kind::Building,
            owner: key("Americans"),
            hp: ps.get(key(name)).unwrap().hp,
            cell,
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        };
        let s = ArmyState::default();
        let pick = |v: &View| {
            choose(&sim, v, &ps, None, &s, &u, None, None, Some(1))
                .unwrap()
                .id
        };
        let mut equivalent = r.object("NAYARD").unwrap().clone();
        equivalent.id = "SECOND_HARBOR".into();
        let harbor = Profile::of(&equivalent, r);
        assert!(harbor.naval_factory);
        assert!(benefit(&harbor, harbor.hp, true) < benefit(&harbor, harbor.hp, false));
        equivalent.naval = false;
        assert!(!Profile::of(&equivalent, r).naval_factory);
        let far = site("NAYARD", 8858, (156, 92));
        let near = site("NAYARD", 17405, (128, 76));
        view.seen = vec![far.clone(), near.clone()];
        assert_eq!(pick(&view), near.id);
        for name in ["NACNST", "NAWEAP", "NAREFN", "NATECH", "NANRCT"] {
            view.seen.push(site(name, 20000, (132, 88)));
            assert_eq!(pick(&view), 20000, "{name}");
            view.seen.pop();
        }
        let yard = site("NACNST", 982, (133, 98));
        view.seen.push(yard.clone());
        assert_eq!(pick(&view), yard.id);
        view.seen.push(Seen {
            kind: Kind::Defense,
            ..site("NAFLAK", 500, (134, 99))
        });
        view.seen.push(Seen {
            kind: Kind::Defense,
            ..site("NAFLAK", 501, (137, 97))
        });
        assert_eq!(pick(&view), near.id);
        let mut state = ArmyState::default();
        state.bomb_runs.insert(
            99999,
            BombRun {
                building: near.id,
                target_hp: near.hp,
                ..Default::default()
            },
        );
        observe(&view, &mut state);
        assert!(state.sortie_progress[&near.id].2 > view.frame);
        assert!(state.bomb_runs.is_empty());
    }

    #[test]
    fn airborne_gunners_need_a_cohesive_group_and_a_profitable_target() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
        let r = &retail.rules;
        let mut sim = rival_arena_with_size(r, 7, 96);
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        let ps = Profiles::new(sim.interner(), r);
        let key = |s| sim.interner().get(s).unwrap();
        let mut variant = r.object("SCHP").unwrap().clone();
        variant.id = "AlternateAirframe".into();
        assert!(Profile::of(&variant, r).sustained_raider());
        variant.speed = 0;
        assert!(!Profile::of(&variant, r).sustained_raider());
        assert!(!ps.get(key("ZEP")).unwrap().sustained_raider());
        let wing = (0..4).map(|i| Own {
            kind: Kind::Air,
            type_id: key("SCHP"),
            hp: 300,
            airborne: true,
            ..engineer_at(8000 + i, (28, 46 + i as u16))
        }).collect();
        let mut view = huts_view(1000, wing, vec![]);
        view.map_size = (96, 96);
        let goal = Seen {
            id: 20, type_id: key("GACNST"), kind: Kind::Building, owner: key("Americans"),
            hp: 1000, cell: (58, 46), cargo: vec![], invulnerable: false, on_bridge: false,
        };
        let run = |view: &View, n| {
            let mut memory = Memory::default();
            view.remember(&mut memory);
            let grid = Dangers::new(view, &memory, &ps, &[]);
            let mut state = ArmyState::default();
            let mut orders = Orders::new(view.owner, 0, view.frame);
            let units = view.own.iter().take(n).collect::<Vec<_>>();
            raid_opening(&sim, r, view, &ps, &grid, &mut state, &mut orders, &units);
            let held = units.iter().filter(|u| orders.held(u.id)).count();
            let attacks = orders.groups().iter().flatten().filter(|env|
                matches!(env.payload, Command::Attack { .. })).count();
            assert_eq!(attacks, held);
            held
        };
        view.seen = vec![goal.clone()];
        assert_eq!(run(&view, 3), 0);
        assert_eq!(run(&view, 4), 4);
        view.seen.push(Seen {
            id: 21, kind: Kind::Defense, type_id: key("NAFLAK"), cell: (55, 46), ..goal
        });
        assert_eq!(run(&view, 4), 0);
        // The same guns are worth finishing if one burst will silence them.
        view.seen[1].hp = 1;
        for u in &mut view.own {u.cell=(51,46);}
        assert_eq!(run(&view, 4), 4);

        let hull=key("BFRT");
        let pip=r.object("GGI").unwrap().pip();
        let rider=ps.air_rider(hull,pip).expect("visible AA passenger pip");
        let threat=route::Threat {cell:(40,40),type_id:hull,hp:600,defense:false,
            repulse:false,cargo:vec![rider;4]};
        let air=ps.get(key("JUMPJET")).unwrap();
        assert!(threat.rate_vs(&ps,air)>ps.get(hull).unwrap().rate_vs(air));
        assert!(ps.air_rider(key("MTNK"),pip).is_none());

    }

    #[test]
    fn detour_around_fixed_aa_and_finish_a_building_in_range() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let r = &retail.rules;
        let mut sim = rival_arena_with_size(r, 7, 96);
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        let ps = Profiles::new(sim.interner(), r);
        let key = |s| sim.interner().get(s).unwrap();
        let mut u = Own {
            kind: Kind::Air,
            type_id: key("ZEP"),
            hp: 2000,
            ..engineer_at(9999, (18, 46))
        };
        let mut view = huts_view(1000, vec![u.clone()], vec![]);
        view.map_size = (96, 96);
        let goal = Seen {
            id: 20,
            type_id: key("GACNST"),
            kind: Kind::Building,
            owner: key("Americans"),
            hp: 1000,
            cell: (78, 46),
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        };
        let tower = Seen {
            id: 21,
            kind: Kind::Defense,
            type_id: key("NAFLAK"),
            cell: (46, 46),
            ..goal.clone()
        };
        // A mobile gun just outside firing range can reach the release
        // point during a slow approach. A stationary one there cannot.
        let p = ps.get(u.type_id).unwrap();
        let mobile = ps.get(key("HTK")).unwrap();
        let cell = (goal.cell.0,goal.cell.1 + mobile.air_range as u16 + 2);
        view.seen = vec![Seen { type_id:key("HTK"), cell, kind: Kind::Vehicle, ..tower.clone() }];
        let exposed = terminal_loss(&view,&ps,&u,p,goal.cell);
        assert!(exposed > 0);
        view.seen[0].cell.1 += 12;
        assert_eq!(terminal_loss(&view,&ps,&u,p,goal.cell),0);
        view.seen[0].type_id = tower.type_id;
        view.seen[0].kind = Kind::Defense;
        view.seen[0].cell.1 = goal.cell.1 + ps.get(tower.type_id).unwrap().air_range as u16 + 2;
        assert_eq!(terminal_loss(&view,&ps,&u,p,goal.cell),0);
        view.seen = vec![goal.clone(), tower.clone()];
        let mut memory = Memory::default();
        view.remember(&mut memory);
        let grid = Dangers::new(&view, &memory, &ps, &[]);
        let mut s = ArmyState::default();
        let (e, next) = navigate(&sim, &view, &ps, Some(&grid), &mut s, &u, &goal);
        assert_eq!(e.id, goal.id);
        assert!(next.is_some());
        let mut last = u.cell;
        for at in s.bomb_runs[&u.id].turns.iter().copied() {
            assert!(
                distance_to_way_sq(tower.cell, last, at)
                    > ps.get(tower.type_id).unwrap().air_range.pow(2)
            );
            last = at;
        }
        // New coverage over the old objective can change the plan while
        // still en route. A bomber already in range should finish the job.
        let alternate = Seen {
            id: 22,
            cell: (20, 36),
            ..goal.clone()
        };
        view.seen.push(alternate.clone());
        view.seen.push(Seen {
            id: 23,
            cell: goal.cell,
            ..tower.clone()
        });
        view.remember(&mut memory);
        let grid = Dangers::new(&view, &memory, &ps, &[]);
        let mut en_route = s.clone();
        view.frame += 180;
        let (e, _) = navigate(&sim, &view, &ps, Some(&grid), &mut en_route, &u, &goal);
        assert_eq!(e.id, alternate.id);
        assert!(en_route.bomb_runs[&u.id].diverted);
        view.frame += 180;
        let (e, _) = navigate(&sim, &view, &ps, Some(&grid), &mut en_route, &u, &alternate);
        assert_eq!(e.id, alternate.id);
        u.cell = goal.cell;
        view.frame += 200;
        let (e, next) = navigate(&sim, &view, &ps, Some(&grid), &mut s, &u, &goal);
        assert_eq!((e.id, next), (goal.id, None));
    }

    #[test]
    fn screen_an_aa_ship_only_with_a_capable_ship_on_the_same_sea() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let r = &retail.rules;
        let mut sim = rival_arena_with_size(r, 7, 64);
        flood(
            &mut sim,
            r,
            64,
            (0..64).flat_map(|y| (0..64).filter(|&x| x != 32 && x != 33).map(move |x| (x, y))),
        );
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        let ps = Profiles::new(sim.interner(), r);
        let key = |s| sim.interner().get(s).unwrap();
        let u = Own {
            kind: Kind::Air,
            type_id: key("ZEP"),
            hp: 2000,
            ..engineer_at(9999, (20, 28))
        };
        let patrol = Own {
            kind: Kind::Naval,
            type_id: key("SUB"),
            hp: 600,
            ..engineer_at(11, (22, 25))
        };
        let isolated = Own {
            id: 12,
            cell: (35, 26),
            ..patrol.clone()
        };
        let mut view = huts_view(
            1000,
            vec![patrol.clone(), isolated.clone(), u.clone()],
            vec![],
        );
        let goal = Seen {
            id: 20,
            type_id: key("GACNST"),
            kind: Kind::Building,
            owner: key("Americans"),
            hp: 1000,
            cell: (42, 28),
            cargo: vec![],
            invulnerable: false,
            on_bridge: false,
        };
        for (name, expected) in [("HYD", true), ("AEGIS", true), ("DRED", false)] {
            view.seen = vec![
                goal.clone(),
                Seen {
                    id: 21,
                    kind: Kind::Naval,
                    type_id: key(name),
                    cell: (29, 28),
                    ..goal.clone()
                },
            ];
            let mut s = ArmyState::default();
            s.bomb_runs.insert(
                u.id,
                BombRun {
                    building: goal.id,
                    checked: view.frame,
                    ..Default::default()
                },
            );
            let mut orders = Orders::new(view.owner, 0, view.frame);
            screen(
                &sim,
                &view,
                &ps,
                &mut s,
                &mut orders,
                &mut vec![&patrol, &isolated],
            );
            assert_eq!(orders.held(patrol.id), expected, "{name}");
            assert!(!orders.held(isolated.id));
        }
    }
}
