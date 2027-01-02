//! Local fire and movement for a mobile ground battery in an advancing column.
use super::*;
use crate::sim::combat::{TargetKind, fire_error::FireError};

type Cell = (u16, u16);

// A different barrel may supply the unit's maximum reach. Use the
// damaging weapon against this armor for an approach to a building.
fn approach_range(maximum: i32, against: i32, building: bool) -> i32 {
    if building && against > 0 { against.min(maximum) } else { maximum }
}

fn battery_step(from: Cell, to: Cell, target: Cell, range: i32, open: impl Fn(Cell) -> bool) -> bool {
    // A short move must yield a firing position on this bank. A cell
    // across a bend can be in the same zone but require a long detour.
    distance_sq(to, target) <= range.saturating_pow(2) && leg(from, to, open)
}

#[test]
fn a_local_battery_step_must_reach_the_correct_weapon_ring_on_this_bank() {
    let r = approach_range(12, 10, true);
    assert_eq!(approach_range(12, 10, false), 12);
    assert!(!battery_step((10, 12), (10, 11), (10, 0), r, |_| true));
    assert!(battery_step((10, 12), (10, 10), (10, 0), r, |_| true));
    assert!(!battery_step((10, 12), (10, 10), (10, 0), r, |(_, y)| y != 11));
}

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
                Step::Advance if (!duel && risk != 0) || d >= gap
                    || !battery_step(unit.cell, cell, target, range, |(x, y)| reach.stands(map, x, y)) => continue,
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
            let key = (risk, margin, travel, cell);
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
            let r = approach_range(range, gun.damaging_range[p.armor], e.kind.building());
            let short = d > r.saturating_pow(2);
            if emplacement && !short
                && d <= range.saturating_pow(2)
                && blocked.is_none_or(|old| (d, e.cell) < old)
            {
                blocked = Some((d, e.cell));
            }
            // An idle gun can take a safe short step to a fixed target
            // even while the rest of the column is still assembling.
            let local = e.kind.building() && d <= r.saturating_add(3).saturating_pow(2)
                && matches!(unit.mission, Some(MissionType::Guard | MissionType::AreaGuard));
            if short && (local || goal.is_some_and(|goal| forward(unit.cell, goal, e.cell)))
                && orders.needs_fire(e)
                && !matches!(
                    err,
                    FireError::Illegal | FireError::Cant | FireError::Cloaked
                )
                && next.is_none_or(|old| (d, e.cell, r) < old)
            {
                next = Some((d, e.cell, r));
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
    if !covered && let Some((_, at, range)) = next {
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
        // No local shot. Let the column use its route to a bridge or
        // ramp instead of freezing the escorts at a dead end.
        // Stay put during a reload at the edge of a duel. A weapon
        // elsewhere on this bank does not by itself block the march.
        if sim.zone_grid().is_some() && !threats.iter().any(|t|
            distance_sq(t.at, unit.cell) <= (t.range + 2).saturating_pow(2))
        {
            return None;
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

// Check the short leg on the unit's own movement layer, including bridges.
// The engine still owns pathfinding. A connected region alone does not
// imply that a direct approach across an inlet is possible.
fn leg(from: Cell, to: Cell, open: impl Fn(Cell) -> bool) -> bool {
    let n = isqrt(distance_sq(from, to));
    (1..=n).all(|i| open(toward(from, to, i)))
}

// Try a short flank only if both legs to the current march waypoint are
// clear. A reachable cell on the far shore is not a safe route to it.
fn flank(
    from: Cell,
    goal: Cell,
    previous: Option<Cell>,
    threats: &[Threat],
    open: impl Fn(Cell) -> bool,
    free: impl Fn(Cell) -> bool,
) -> Option<Cell> {
    if goal == (0, 0) || distance_sq(from, goal) > 24 * 24 || exposure(from, threats) > 0 {
        return None;
    }
    // Check each cell against the squared weapon radius. Rounding a
    // diagonal down to whole cells can close a valid narrow passage.
    let safe = |at| {
        open(at)
            && threats
                .iter()
                .all(|t| distance_sq(at, t.at) > t.range.pow(2))
    };
    if !safe(goal) {
        return None;
    }
    if leg(from, goal, safe) {
        return free(goal).then_some(goal);
    }
    let usable = |at| at != from && free(at) && leg(from, at, safe) && leg(at, goal, safe);
    if let Some(at) = previous
        && distance_sq(from, at) <= 18 * 18
        && usable(at)
    {
        return Some(at);
    }
    let mut best = None;
    for n in [4i16, 8, 12, 16] {
        for dx in [-n, -n / 2, 0, n / 2, n] {
            for dy in [-n, -n / 2, 0, n / 2, n] {
                let (Some(x), Some(y)) =
                    (from.0.checked_add_signed(dx), from.1.checked_add_signed(dy))
                else {
                    continue;
                };
                let at = (x, y);
                if dx.abs().max(dy.abs()) != n || distance_sq(from, at) > 18 * 18 || !usable(at) {
                    continue;
                }
                let cost = isqrt(distance_sq(from, at)) + isqrt(distance_sq(at, goal));
                if best.is_none_or(|old| (cost, at) < old) {
                    best = Some((cost, at));
                }
            }
        }
    }
    best.map(|(_, at)| at)
}

#[cfg(all(test, tests_sim_commander))]
mod channel_tests {
    use super::*;
    #[test]
    fn use_the_open_bank_only_if_the_whole_detour_is_safe() {
        let start = (10, 10);
        let goal = (26, 10);
        let open = |p: Cell| p.0 != 18 || p.1 >= 17;
        let mut fire = vec![Threat {
            at: (18, 10),
            range: 6,
        }];
        assert!(!leg(start, goal, open));
        let via = flank(start, goal, None, &fire, open, |_| true).unwrap();
        assert!(via.1 >= 17);
        assert_eq!(
            flank(start, goal, Some(via), &fire, open, |_| true),
            Some(via)
        );
        fire.push(Threat {
            at: (18, 18),
            range: 6,
        });
        assert_eq!(flank(start, goal, None, &fire, open, |_| true), None);
        assert_eq!(
            flank(start, goal, None, &[], |_| true, |_| true),
            Some(goal)
        );
        assert_eq!(
            flank(start, goal, None, &[], |at| at.0 != 18, |_| true),
            None
        );
    }
}

// Intercept a short weapon's pursuit before it walks into a defended
// channel. Keep real return shots and routes that already lead away.
pub(in super::super) fn screen_line(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    goal: Cell,
) {
    let Some(grid) = sim.zone_grid() else {
        return;
    };
    let contacts: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            if e.hp <= 0 || p.flies || p.naval || !p.hits_land || p.only_submerged {
                return None;
            }
            let deployed = emplacement(sim, profiles, e);
            let reach = deployed.unwrap_or(p.ground_range).clamp(0, 64);
            (reach > 0).then_some((e, p, deployed, reach))
        })
        .collect();
    if contacts.is_empty() {
        return;
    }
    let posts = contacts
        .iter()
        .filter(|(_, _, deployed, _)| deployed.is_some())
        .take(2)
        .count();
    for &u in group {
        if u.kind != Kind::Vehicle || u.docked || u.invulnerable || orders.held(u.id) {
            continue;
        }
        let Some(g) = fighting_profile(profiles, u) else {
            continue;
        };
        if g.naval || escorts::battery(g) || g.repair_range > 0 || g.speed <= 0 {
            continue;
        }
        let Some(reach) = reach_in_grid(grid, profiles, u) else {
            continue;
        };
        let Some(map) = grid.map_for(reach.zone()) else {
            continue;
        };
        let open = |at: Cell| reach.stands(map, at.0, at.1);
        let mut line = Vec::new();
        let mut channel = false;
        let mut fixed = false;
        for &(e, enemy, deployed, max) in &contacts {
            let d = distance_sq(u.cell, e.cell);
            if d > (max + 2).pow(2) {
                continue;
            }
            let r = match deployed {
                Some(r) if enemy.deployed_vs[g.armor] > 0 => r,
                None if enemy.rate_vs(g) > 0 => enemy.damaging_range[g.armor].min(max),
                _ => continue,
            };
            if r <= g.damaging_range[enemy.armor] || d > (r + 2).pow(2) {
                continue;
            }
            let gap = !leg(u.cell, e.cell, |at| at == e.cell || open(at));
            // A profitable breach has already claimed its assault group.
            // Other short-range vehicles must stay clear even on open land.
            let outgunned = e.kind.building() && !enemy.occupy_fire;
            if gap || deployed.is_some() || outgunned {
                fixed |= outgunned;
                channel |= gap;
                line.push(Threat {
                    at: e.cell,
                    range: r,
                });
            }
        }
        if line.is_empty() || (!fixed && !channel && posts < 2) {
            continue;
        }
        let defenses = FixedFire(line);
        if fixed && let Some(back) = defenses.withdraw(sim, profiles, orders, u, state.rally) {
            orders.move_to_exact(state, u, back);
            orders.hold(u.id);
            continue;
        }
        if let Some(enemy) = view
            .contacts()
            .filter(|o| {
                o.hp > 0
                    && !o.invulnerable
                    && distance_sq(o.cell, u.cell) <= g.ground_range.clamp(0, 64).pow(2)
                    && profiles
                        .get(o.type_id)
                        .is_some_and(|p| p.rate_vs(g) > 0 && g.damaging_range[p.armor] > 0)
                    && tactics::can_fire_now(sim, rules, u.id, o.id)
            })
            .min_by_key(|o| (distance_sq(o.cell, u.cell), o.id))
        {
            orders.attack(state, &[u], enemy);
            orders.hold(u.id);
            continue;
        }
        let next = state
            .orders
            .get(&u.id)
            .and_then(|o| match o.kind {
                MOVE | ATTACK_MOVE => Some(decode_cell_key(o.target)),
                ATTACK => view.contact(o.target).map(|e| e.cell),
                _ => None,
            })
            .unwrap_or(goal);
        let advancing = |at| {
            defenses.0.iter()
                .any(|t| distance_sq(toward(u.cell, at, 2), t.at) < distance_sq(u.cell, t.at))
        };
        let unsafe_order = advancing(next);
        if !unsafe_order && !advancing(goal) {
            continue;
        }
        if channel && !defenses.covers(u.cell) {
            // Include other nearby weapons when checking the flank, even
            // if they have shorter reach or are on our side of the gap.
            let mut fire = Vec::new();
            for &(e, p, deployed, max) in &contacts {
                if distance_sq(u.cell, e.cell) > (24 + max).pow(2) {
                    continue;
                }
                let r = match deployed {
                    Some(r) if p.deployed_vs[g.armor] > 0 => r,
                    None if p.rate_vs(g) > 0 => p.damaging_range[g.armor].min(max),
                    _ => continue,
                };
                if r > 0 {
                    fire.push(Threat {
                        at: e.cell,
                        range: r,
                    });
                }
            }
            let previous = state
                .orders
                .get(&u.id)
                .filter(|o| o.kind == MOVE)
                .map(|o| decode_cell_key(o.target));
            if let Some(via) = flank(u.cell, goal, previous, &fire, open, |at| {
                !orders.blocks_ground_cell(at, false)
                    && !sim.occupancy().has_ground_and_deck_objects(at.0, at.1).0
            }) {
                if via != u.cell {
                    orders.move_to_exact(state, u, via);
                }
                orders.hold(u.id);
                continue;
            }
        }
        if let Some(back) = defenses.withdraw(sim, profiles, orders, u, state.rally) {
            orders.move_to_exact(state, u, back);
        } else if unsafe_order
            && matches!(
                u.mission,
                Some(MissionType::Move | MissionType::AttackMove | MissionType::Attack)
            )
        {
            orders.push([Command::Stop { entity_id: u.id }]);
            state.orders.remove(&u.id);
        }
        orders.hold(u.id);
    }
}

// A screen cannot wait for a range advantage its guns do not have.
// Only commit a local column when it can afford the approach and the fight.
pub(in super::super) fn breach(
    sim: &Simulation, view: &View, profiles: &Profiles, state: &mut ArmyState,
    orders: &mut Orders<'_>, group: &[&Own],
) {
    let Some(grid) = sim.zone_grid() else { return };
    if group.len() < 3 { return; }
    for post in view.contacts().filter(|e| e.kind.building() && !e.invulnerable && e.hp > 0) {
        let Some(tower) = profiles.get(post.type_id) else { continue };
        if !tower.hits_land || tower.occupy_fire || tower.ground_range <= 0 { continue; }
        let mut team = Vec::new();
        let mut closing = 0;
        let mut hp = 0i64;
        let mut fire = 0i64;
        let mut committed = false;
        let mut blocked = false;
        for &u in group {
            if u.kind != Kind::Vehicle || u.docked || u.deployed || u.deploy_transitioning
                || orders.held(u.id) { continue; }
            let Some(gun) = fighting_profile(profiles, u) else { continue };
            let distance = isqrt(distance_sq(u.cell, post.cell));
            let range = gun.damaging_range[tower.armor];
            let danger = tower.damaging_range[gun.armor];
            if gun.flies || gun.naval || gun.repair_range > 0 || gun.speed <= 0
                || gun.rate_vs(tower) <= 0 || range <= 0 || distance > danger.clamp(0,64) + 5
            { continue; }
            if danger <= 0 { continue; }
            // Leave standoff weapons to the battery controller. One such
            // gun cannot protect a column that is already taking fire.
            if range > danger || escorts::battery(gun) || u.hp < gun.hp / 2 { continue; }
            let Some(reach) = reach_in_grid(grid, profiles, u) else { continue };
            let Some(map) = grid.map_for(reach.zone()) else { continue };
            let steps = (distance - range + 1).max(0);
            let at = toward(u.cell, post.cell, steps);
            if !leg(u.cell, at, |c| reach.stands(map, c.0, c.1)) { continue; }
            let pace = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(gun.speed);
            if pace <= 0 { continue; }
            closing = closing.max(steps.saturating_mul(256) / pace);
            hp += i64::from(u.hp);
            fire += gun.rate_vs(tower);
            // Decide at the same edge where screen_line would halt the
            // advance. Do not wait for a casualty before breaking through.
            let gap = distance_sq(u.cell, post.cell);
            let approach = (danger.clamp(0, 64) + 2).pow(2);
            blocked |= range < danger && (gap <= danger.saturating_pow(2)
                || (gap <= approach && forward(u.cell, state.step, post.cell))
                || sim.entities().attack_target_of(post.id).and_then(|t| t.object_id()) == Some(u.id));
            committed |= state.orders.get(&u.id).is_some_and(|o| o.kind == ATTACK && o.target == post.id);
            team.push(u);
        }
        if !blocked || team.len() < if committed { 3 } else { 4 } { continue; }
        let hulls: Vec<_> = team.iter().filter_map(|u| profiles.get(u.type_id)).collect();
        let mut incoming = 0i64;
        for e in view.contacts() {
            let Some(enemy) = profiles.get(e.type_id) else { continue };
            let Some(range) = staging::contact_range(e, profiles, true, false) else { continue };
            let reach = (range + 2).clamp(1, 66);
            if !team.iter().any(|u| distance_to_way_sq(e.cell,u.cell,post.cell) <= reach*reach) {continue;}
            let weapon = e.cargo.first().filter(|_| enemy.gunner)
                .and_then(|&id| profiles.part(Part::Gunner(e.type_id,id))).unwrap_or(enemy);
            let rate = hulls.iter().map(|armor| {
                let mut damage = weapon.rate_vs(armor);
                if enemy.open_topped || enemy.occupy_fire {
                    damage += e.cargo.iter().filter_map(|&id| profiles.part(Part::Rider(e.type_id,id)))
                        .map(|p| p.rate_vs(armor)).sum::<i64>();
                }
                damage
            }).max().unwrap_or(0);
            // A second battery can cover the first through the whole charge.
            if e.id != post.id && e.kind.building() && range >= tower.ground_range - 2 && rate > 0 {
                incoming = i64::MAX;
                break;
            }
            incoming = incoming.saturating_add(rate.max(0));
        }
        let frames = i64::from(closing) + 60 + (i64::from(post.hp)*1000 + fire - 1) / fire;
        if incoming.saturating_mul(frames) > hp * 300 { continue; }
        orders.attack(state, &team, post);
        for u in team { orders.hold(u.id); }
        return;
    }
}
