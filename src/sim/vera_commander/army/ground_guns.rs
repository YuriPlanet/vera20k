//! Local fire and movement for a mobile ground battery in an advancing column.
use super::*;
use crate::sim::combat::{TargetKind, fire_error::FireError};

type Cell = (u16, u16);

fn forward(from: Cell, goal: Cell, at: Cell) -> bool {
    if goal == (0, 0) {
        return false;
    }
    let dx = i64::from(goal.0) - i64::from(from.0);
    let dy = i64::from(goal.1) - i64::from(from.1);
    let x = i64::from(at.0) - i64::from(from.0);
    let y = i64::from(at.1) - i64::from(from.1);
    dx * x + dy * y > (dx * y - dy * x).abs()
}

struct Threat {
    at: Cell,
    range: i32,
}

/// The screen intercepts moving attackers. Emplacements and occupied
/// structures are the battery's job. Check all overlapping fields of fire.
pub(in super::super) struct FixedFire(Vec<Threat>);

impl FixedFire {
    pub(in super::super) fn new(view: &View, profiles: &Profiles) -> Self {
        Self(
            view.contacts()
                .filter_map(|e| {
                    if e.hp <= 0 || !e.kind.building() {
                        return None;
                    }
                    let range = staging::contact_range(e, profiles, true, false)?;
                    (range > 0).then_some(Threat { at: e.cell, range })
                })
                .collect(),
        )
    }

    pub(in super::super) fn covers(&self, cell: Cell) -> bool {
        exposure(cell, &self.0) > 0
    }

    pub(in super::super) fn withdraw(
        &self,
        sim: &Simulation,
        profiles: &Profiles,
        orders: &Orders<'_>,
        u: &Own,
        gun: Cell,
    ) -> Option<Cell> {
        if !self.covers(u.cell) {
            return None;
        }
        step(
            sim.zone_grid(), sim.occupancy(), sim.entities(), sim.session().binary_frame(),
            profiles, orders, u, gun, 0, &self.0, Step::Withdraw,
        )
    }
}

// A visible Gunner= vehicle can change weapons. Its passengers are not
// surveyed. Read the selected slot, just as combat does, without guessing
// the crew from the empty vehicle's profile.
fn gunner_range(sim: &Simulation, rules: &RuleSet, e: &Seen, gun: &Profile) -> Option<i32> {
    let actor = sim.entities().get(e.id)?;
    let ty = sim.interner().object_type(e.type_id, rules)?;
    let w = crate::sim::combat::combat_weapon::weapon_for_index(
        ty,
        actor.veterancy.rank(),
        actor.current_weapon_number(),
    )?
    .weapon(rules)?;
    if w.damage <= 0
        || w.never_use
        || w.projectile
            .as_deref()
            .and_then(|p| rules.projectile(p))
            .is_some_and(|p| !p.ag)
        || rules
            .weapon_warhead(w)?
            .verses_f64
            .get(gun.armor)
            .is_none_or(|v| *v <= 0.0)
    {
        return Some(0);
    }
    Some(if w.range_leptons < 0 {
        64
    } else {
        w.range_leptons / 256
    })
}

fn exposure(at: Cell, threats: &[Threat]) -> i32 {
    threats
        .iter()
        .map(|t| (t.range + 1 - isqrt(distance_sq(at, t.at))).max(0))
        .sum()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Advance,
    Withdraw,
    Reposition,
}

// Take a short, reachable step. A retreat must reduce exposure, and a
// forward step must not open fire for a new defender. Prefer a firing
// position over a longer withdrawal that also loses our own shot.
#[allow(
    clippy::too_many_arguments,
    reason = "one local movement decision and its terrain"
)]
fn step(
    grid: Option<&ZoneGrid>,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    frame: u32,
    profiles: &Profiles,
    orders: &Orders<'_>,
    unit: &Own,
    target: Cell,
    range: i32,
    threats: &[Threat],
    movement: Step,
) -> Option<Cell> {
    let grid = grid?;
    let reach = reach_in_grid(grid, profiles, unit)?;
    let map = grid.map_for(reach.zone())?;
    let start = exposure(unit.cell, threats);
    let ready = entities
        .rearm_timer(unit.id)
        .is_none_or(|timer| timer.remaining(frame as i32) == 0);
    let gap = distance_sq(unit.cell, target);
    let mut best = None;
    for dx in -5i16..=5 {
        for dy in -5i16..=5 {
            let travel = i32::from(dx).pow(2) + i32::from(dy).pow(2);
            if travel == 0 || travel > 25 {
                continue;
            }
            let (Some(x), Some(y)) = (
                unit.cell.0.checked_add_signed(dx),
                unit.cell.1.checked_add_signed(dy),
            ) else {
                continue;
            };
            let cell = (x, y);
            let risk = exposure(cell, threats);
            let d = distance_sq(cell, target);
            // With equal reach there is no safe firing ring. Permit just
            // the final step into a duel, never into overlapping fire.
            let duel = movement == Step::Advance
                && ready
                && risk > 0
                && d <= range.saturating_pow(2)
                && threats.iter().all(|t| {
                    (t.at == target && t.range <= range)
                        || distance_sq(cell, t.at) > t.range.saturating_pow(2)
                });
            match movement {
                Step::Withdraw if risk >= start => continue,
                Step::Advance if (!duel && risk != 0) || d >= gap => continue,
                Step::Reposition if risk != 0 || d <= gap || d > range.saturating_pow(2) => {
                    continue;
                }
                _ => {}
            }
            if !reach.stands(map, x, y)
                || orders.blocks_ground_cell(cell, false)
                || occupancy.has_ground_and_deck_objects(x, y).0
            {
                continue;
            }
            let margin = if movement == Step::Reposition {
                range.saturating_pow(2) - d
            } else {
                d.saturating_sub(range.saturating_pow(2)).max(0)
            };
            let key = (
                if movement == Step::Advance && margin > 0 {
                    i32::MAX
                } else {
                    risk
                },
                margin,
                travel,
                cell,
            );
            if best.is_none_or(|old| key < old) {
                best = Some(key);
            }
        }
    }
    best.map(|(_, _, _, cell)| cell)
}

#[allow(
    clippy::too_many_arguments,
    reason = "the firing unit, contacts, terrain and current assignments"
)]
pub(super) fn direct(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    unit: &Own,
    gun: &Profile,
    goal: Option<Cell>,
) -> Option<tactics::Siege> {
    use tactics::Siege;
    let mut threats = Vec::new();
    let mut incoming = None;
    let mut interceptor = None;
    // A threat wins even when it is a building. Otherwise choose a unit,
    // then the shortest distance, with the stable ID breaking ties.
    type Priority = (bool, bool, i32, u64);
    let mut shot: Option<(Priority, &Seen, FireError, bool)> = None;
    let mut next = None;
    let mut blocked = None;
    let mut covered = false;
    let mut fixed = false;
    let range = gun.ground_range;
    let near = (range.saturating_add(6)).saturating_pow(2);
    for e in view.contacts() {
        if e.hp <= 0 {
            continue;
        }
        let Some(p) = profiles.get(e.type_id) else {
            continue;
        };
        let d = distance_sq(e.cell, unit.cell);
        let occupied = p.occupy_fire && !e.cargo.is_empty();
        let range_against_us = |profile: &Profile| {
            if profile.rate_vs(gun) > 0 {
                profile.ground_range
            } else {
                0
            }
        };
        let mut their_range = if p.gunner {
            gunner_range(sim, rules, e, gun).unwrap_or_else(|| range_against_us(p))
        } else {
            range_against_us(p)
        };
        let mut riders = 0;
        if p.occupy_fire || p.open_topped {
            for &rider in &e.cargo {
                if let Some(profile) = profiles.part(Part::Rider(e.type_id, rider)) {
                    riders = riders.max(range_against_us(profile));
                }
            }
            their_range = their_range.max(riders);
        }
        let mut danger = false;
        if their_range > 0 && d <= their_range.saturating_add(6).saturating_pow(2) {
            let active = !matches!(
                sim.selected_weapon_fire_error(rules, e.id, TargetKind::Entity(unit.id), true),
                FireError::Illegal | FireError::Cant | FireError::Cloaked
            );
            if active || riders > 0 {
                threats.push(Threat {
                    at: e.cell,
                    range: if active { their_range } else { riders },
                });
            }
            danger = (riders > 0 && d <= riders.saturating_pow(2))
                || (active && tactics::can_fire_now(sim, rules, e.id, unit.id));
            if danger {
                let key = (d, e.cell);
                if incoming.is_none_or(|old| key < old) {
                    incoming = Some(key);
                }
                if !e.kind.building() && interceptor.is_none_or(|old| key < old) {
                    interceptor = Some(key);
                }
            }
        }
        if e.invulnerable || d > near || gun.rate_vs(p) <= 0 {
            continue;
        }
        // The escort can wear different armor. A tower that cannot hurt
        // this gun can still kill a tank ordered past it.
        let emplacement = e.kind.building() && (occupied || p.ground_range > 0)
            || emplacement(sim,profiles,e).is_some();
        fixed |= emplacement;
        let err = sim.selected_weapon_fire_error(rules, unit.id, TargetKind::Entity(e.id), true);
        let in_position = tactics::can_fire_now(sim, rules, unit.id, e.id);
        if !in_position {
            if emplacement
                && d <= range.saturating_pow(2)
                && blocked.is_none_or(|old| (d, e.cell) < old)
            {
                blocked = Some((d, e.cell));
            }
            if d > range.saturating_pow(2)
                && goal.is_some_and(|goal| forward(unit.cell, goal, e.cell))
                && orders.needs_fire(e)
                && !matches!(
                    err,
                    FireError::Illegal | FireError::Cant | FireError::Cloaked
                )
                && next.is_none_or(|old| (d, e.cell) < old)
            {
                next = Some((d, e.cell));
            }
            continue;
        }
        if !matches!(
            err,
            FireError::Ok
                | FireError::Facing
                | FireError::Rotating
                | FireError::Moving
                | FireError::Rearm
        ) {
            continue;
        }
        if !orders.needs_fire(e) {
            covered = true;
            continue;
        }
        let key = (!danger, e.kind.building(), d, e.id);
        if shot.is_none_or(|(old, ..)| key < old) {
            shot = Some((key, e, err, occupied));
        }
    }
    // A ready gun gets the first shot. During rearm, or when the threatening
    // unit cannot be hit, use that time to get behind the screen.
    if let Some((_, at)) = incoming
        && shot.is_none_or(|(key, _, err, _)| key.0 || err == FireError::Rearm)
        && let Some(cell) = step(
            sim.zone_grid(),
            sim.occupancy(),
            sim.entities(),
            sim.session().binary_frame(),
            profiles,
            orders,
            unit,
            at,
            range,
            &threats,
            Step::Withdraw,
        )
    {
        orders.move_to_exact(state, unit, cell);
        orders.hold(unit.id);
        return Some(interceptor.map_or(Siege::Bombarding, |(_, at)| Siege::Screen(at)));
    }
    if let Some((_, enemy, _, occupied)) = shot {
        orders.attack(state, &[unit], enemy);
        tactics::record_siege_damage(sim, profiles, orders, unit, gun, enemy);
        orders.hold(unit.id);
        return Some(if let Some((_, at)) = interceptor {
            Siege::Screen(at)
        } else if fixed || occupied {
            Siege::Bombarding
        } else {
            Siege::Firing
        });
    }
    // An explicit attack can chase after a contact leaves range. Drop
    // it without reserving the gun against a fresh alarm or march.
    if goal.is_none()
        && blocked.is_none()
        && incoming.is_none()
        && !covered
        && state
            .orders
            .get(&unit.id)
            .is_some_and(|last| last.kind == ATTACK)
    {
        orders.push([Command::Stop { entity_id: unit.id }]);
        state.orders.remove(&unit.id);
    }
    // Inside the minimum range, wait behind cover if no reachable
    // withdrawal tile exists. Never send the escort in as a substitute.
    if let Some((_, at)) = blocked
        && incoming.is_none()
        && !covered
        && let Some(cell) = step(
            sim.zone_grid(),
            sim.occupancy(),
            sim.entities(),
            sim.session().binary_frame(),
            profiles,
            orders,
            unit,
            at,
            range,
            &threats,
            Step::Reposition,
        )
    {
        orders.move_to_exact(state, unit, cell);
        orders.hold(unit.id);
        return Some(Siege::Bombarding);
    }
    covered |= blocked.is_some() || incoming.is_some();
    if !covered && let Some((_, at)) = next {
        if let Some(cell) = step(
            sim.zone_grid(),
            sim.occupancy(),
            sim.entities(),
            sim.session().binary_frame(),
            profiles,
            orders,
            unit,
            at,
            range,
            &threats,
            Step::Advance,
        ) {
            orders.move_to_exact(state, unit, cell);
            orders.hold(unit.id);
            // Approach a fixed position with the gun. Do not release a
            // third of its screen to march past it into the defenders.
            return Some(if fixed {
                Siege::Bombarding
            } else {
                Siege::Approach
            });
        }
        covered = true;
    }
    if covered {
        if matches!(unit.mission, Some(MissionType::Move | MissionType::Attack))
            || state
                .orders
                .get(&unit.id)
                .is_some_and(|o| matches!(o.kind, MOVE | ATTACK_MOVE | ATTACK))
        {
            orders.push([Command::Stop { entity_id: unit.id }]);
            state.orders.remove(&unit.id);
        }
        orders.hold(unit.id);
        return Some(if fixed {
            Siege::Bombarding
        } else {
            Siege::Firing
        });
    }
    None
}

// Intercept a short weapon's pursuit before it walks into a defended
// channel. Keep real return shots and routes that already lead away.
pub(in super::super) fn screen_line(sim:&Simulation, rules:&RuleSet, view:&View, profiles:&Profiles,
    state:&mut ArmyState, orders:&mut Orders<'_>, group:&[&Own], goal:Cell) {
    let posts:Vec<_>=view.contacts().filter_map(|e|Some((e,emplacement(sim,profiles,e)?))).collect();
    if posts.len()<2 {return;}
    for &u in group {
        if u.kind!=Kind::Vehicle || u.docked || u.invulnerable || orders.held(u.id) {continue;}
        let Some(g)=fighting_profile(profiles,u) else {continue};
        if g.naval || escorts::battery(g) || g.repair_range>0 || g.speed<=0 {continue;}
        let mut line=Vec::new();
        for &(e,r) in &posts {
            let Some(enemy)=profiles.get(e.type_id) else {continue};
            if enemy.deployed_vs[g.armor]>0 && distance_sq(u.cell,e.cell)<=(r+2).pow(2)
                && g.damaging_range[enemy.armor]<r {line.push(Threat{at:e.cell,range:r});}
        }
        if line.is_empty() {continue;}
        if let Some(enemy)=view.contacts().filter(|o|o.hp>0 && !o.invulnerable
            && distance_sq(o.cell,u.cell)<=g.ground_range.clamp(0,64).pow(2)
            && profiles.get(o.type_id).is_some_and(|p|p.rate_vs(g)>0 && g.damaging_range[p.armor]>0)
            && tactics::can_fire_now(sim,rules,u.id,o.id))
            .min_by_key(|o|(distance_sq(o.cell,u.cell),o.id)) {
            orders.attack(state,&[u],enemy);
            orders.hold(u.id);
            continue;
        }
        let next=state.orders.get(&u.id).and_then(|o|match o.kind {
            MOVE|ATTACK_MOVE=>Some(decode_cell_key(o.target)),
            ATTACK=>view.contact(o.target).map(|e|e.cell),
            _=>None,
        }).unwrap_or(goal);
        let advancing=|at|line.iter().any(|t|distance_sq(toward(u.cell,at,2),t.at)<distance_sq(u.cell,t.at));
        let unsafe_order=advancing(next);
        if !unsafe_order && !advancing(goal) {continue;}
        if let Some(back)=FixedFire(line).withdraw(sim,profiles,orders,u,state.rally) {
            orders.move_to_exact(state,u,back);
        } else if unsafe_order && matches!(u.mission,Some(MissionType::Move|MissionType::AttackMove|MissionType::Attack)) {
            orders.push([Command::Stop{entity_id:u.id}]);
            state.orders.remove(&u.id);
        }
        orders.hold(u.id);
    }
}
