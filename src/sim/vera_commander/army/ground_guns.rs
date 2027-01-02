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

#[derive(Clone, Copy)]
pub(in super::super) struct ColumnMap<'a> {
    pub(in super::super) grid: Option<&'a ZoneGrid>,
    pub(in super::super) occupancy: &'a crate::sim::occupancy::OccupancyGrid,
    pub(in super::super) entities: &'a crate::sim::entity_store::EntityStore,
    pub(in super::super) frame: u32,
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
        map: ColumnMap<'_>,
        profiles: &Profiles,
        orders: &Orders<'_>,
        u: &Own,
        gun: Cell,
    ) -> Option<Cell> {
        if !self.covers(u.cell) {
            return None;
        }
        step(
            map.grid, map.occupancy, map.entities, map.frame,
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
        if fixed && let Some(back) = defenses.withdraw(
            ColumnMap { grid: sim.zone_grid(), occupancy: sim.occupancy(), entities: sim.entities(), frame: sim.session().binary_frame() },
            profiles, orders, u, state.rally,
        ) {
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
        if let Some(back) = defenses.withdraw(
            ColumnMap { grid: sim.zone_grid(), occupancy: sim.occupancy(), entities: sim.entities(), frame: sim.session().binary_frame() },
            profiles, orders, u, state.rally,
        ) {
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

// A battery already in position can cover the approach from either
// side of the coast. A nominal range advantage alone cannot delay a push.
fn standoff(u: &Own, gun: &Profile, post: &Seen, tower: &Profile) -> bool {
    let reach = gun.damaging_range[tower.armor].clamp(0, 64);
    let danger = tower.damaging_range[gun.armor].clamp(0, 64);
    let d = distance_sq(u.cell, post.cell);
    !u.docked && !u.deploy_transitioning && !gun.flies && gun.hits_land
        && matches!(u.kind, Kind::Vehicle | Kind::Naval)
        && gun.rate_vs(tower) > 0 && reach > danger && d <= reach * reach
        && d > (danger + i32::from(gun.naval && danger > 0)).pow(2)
}

pub(in super::super) fn suppress(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, assigned: &mut BTreeSet<u64>,
) {
    for post in view.contacts().filter(|e| e.kind.building() && !e.invulnerable && e.hp > 0) {
        let Some(tower) = profiles.get(post.type_id) else {continue};
        if !tower.hits_land || tower.ground_range <= 0 || state.stalled.contains(&post.id) {
            continue;
        }
        // Only divert ready weapons to guns that actually block friendly armor.
        if !view.army().any(|u| u.kind == Kind::Vehicle && !u.docked
            && !assigned.contains(&u.id) && fighting_profile(profiles,u).is_some_and(|p| {
                let r = tower.damaging_range[p.armor].clamp(0,64);
                let d = distance_sq(u.cell,post.cell);
                r > p.damaging_range[tower.armor] && p.rate_vs(tower)>0 && !p.flies
                    && (d <= r*r || d <= (r+2).pow(2) && forward(u.cell,state.step,post.cell))
            })) { continue; }
        for u in view.army() {
            if assigned.contains(&u.id) || orders.held(u.id) || u.invulnerable
                || matches!(u.mission,Some(MissionType::Enter | MissionType::Unload))
            { continue; }
            let Some(gun) = fighting_profile(profiles,u) else { continue };
            if !standoff(u,gun,post,tower) || u.hp <= gun.hp/2
                || !tactics::can_fire_now(sim,rules,u.id,post.id)
            {continue;}
            if view.contacts().any(|e| e.id!=post.id && profiles.get(e.type_id).is_some_and(|p| {
                let r=p.damaging_range[gun.armor].clamp(0,64);
                r>0 && (if gun.naval {p.hits_ships} else {p.hits_land})
                    && distance_sq(u.cell,e.cell)<=(r+i32::from(gun.naval)).pow(2) && p.rate_vs(gun)>0
            })) {continue;}
            if sim.entities().attack_target_of(u.id).and_then(|t|t.object_id()) != Some(post.id) {
                orders.attack(state,&[u],post);
            } else if !state.orders.get(&u.id).is_some_and(|o| o.kind==ATTACK && o.target==post.id) {
                // Adopt an automatic lock once, without restarting the weapon or
                // renewing the column's wait on every survey.
                state.orders.insert(u.id, LastOrder {kind:ATTACK, target:post.id, frame:view.frame});
            }
            orders.hold(u.id);
            assigned.insert(u.id);
        }
    }
}

// Walk around the outside of a broad firing arc. A single diagonal
// from the front of the arc can still cross it on the way to the far bank.
fn around(
    from: Cell, goal: Cell, post: Cell, radius: i32, threats: &[Threat],
    open: impl Fn(Cell) -> bool, free: impl Fn(Cell) -> bool,
) -> Option<(Cell, Cell)> {
    let distance = isqrt(distance_sq(from,goal));
    if !(3..=48).contains(&distance) {return None;}
    let safe = |at| open(at) && threats.iter().all(|t| distance_sq(at,t.at)>t.range.pow(2));
    if !safe(from) || !safe(goal) || distance_to_way_sq(post,from,goal)>radius*radius {
        return None;
    }
    let dx=i32::from(goal.0)-i32::from(from.0);
    let dy=i32::from(goal.1)-i32::from(from.1);
    let offset=|c:Cell,n:i32|Some((u16::try_from(i32::from(c.0)-dy*n/distance).ok()?,
        u16::try_from(i32::from(c.1)+dx*n/distance).ok()?));
    let mut best=None;
    for side in [-1,1] {
        for n in 1..=radius+3 {
            let (Some(a),Some(b))=(offset(from,n*side),offset(goal,n*side)) else {break};
            if a==from || !free(a) || !safe(a) || !safe(b) {continue;}
            if leg(from,a,safe) && leg(a,b,safe) && leg(b,goal,safe)
                && best.is_none_or(|old|(n,a,b)<old) {
                best=Some((n,a,b));
                break;
            }
        }
    }
    best.map(|(_,a,b)|(a,b))
}

#[test]
fn a_wide_battery_needs_a_clear_crossing_and_return_leg() {
    let fire=[Threat{at:(32,32),range:15}];
    let detour=|wall:Option<u16>|around((16,32),(48,32),(32,32),15,&fire,
        |(x,_)|Some(x)!=wall,|_|true);
    assert_eq!(detour(None),Some(((16,16),(48,16))));
    assert_eq!(detour(Some(36)),None);
    assert_eq!(around((17,32),(48,32),(32,32),15,&fire,|_|true,|_|true),None);
}

// Keep the way around the gun open to a whole column. One scout with a
// clear line or one free cell at the far end is not a route for the group.
fn bypass(
    grid: &ZoneGrid, view: &View, profiles: &Profiles, state: &mut ArmyState,
    orders: &mut Orders<'_>, team: &[&Own], post: &Seen,
) -> bool {
    if state.mode != Mode::Advance || state.target == Some(post.id) {return false;}
    let objective = state.via.unwrap_or(state.target_cell);
    if objective == (0,0) || state.route.len() > 16 {return false;}
    let fire=FixedFire::new(view,profiles);
    let Some(radius)=fire.0.iter().find(|t|t.at==post.cell).map(|t|t.range.clamp(1,64)) else {return false;};
    let Some(&lead)=team.iter().min_by_key(|u|(distance_sq(u.cell,post.cell),u.id)) else {return false;};
    let goal=if state.via.is_some() {objective} else {toward(objective,lead.cell,3)};
    // A shared turn may still be in front of the battery. Do not
    // reconsider a charge while the column has a clear leg to that turn.
    if state.via == Some(goal) && state.route.first()==Some(&goal) && state.step==goal
        && team.iter().all(|u| distance_to_way_sq(post.cell,u.cell,goal)>radius*radius)
    {return true;}
    if !forward(lead.cell,goal,post.cell) || distance_to_way_sq(post.cell,lead.cell,goal)>radius*radius
        || fire.covers(goal) {return false;}
    let Some(reach)=reach_in_grid(grid,profiles,lead) else {return false};
    let Some(map)=grid.map_for(reach.zone()) else {return false};
    let open=|c:Cell|reach.stands(map,c.0,c.1);
    let free=|c|!orders.blocks_ground_cell(c,false);
    let turns=if let Some(at)=flank(lead.cell,goal,None,&fire.0,open,free).filter(|&c|c!=goal) {
        vec![at]
    } else if let Some((a,b))=around(lead.cell,goal,post.cell,radius,&fire.0,open,free) {
        vec![a,b]
    } else {return false;};
    let first=turns[0];
    // March owns subsequent turns. Keep the same side for all members
    // and never replace an existing route to a different objective.
    if !team.iter().all(|u| {
        let Some(r)=reach_in_grid(grid,profiles,u) else {return false;};
        let Some(m)=grid.map_for(r.zone()) else {return false;};
        let pass=|c:Cell| r.stands(m,c.0,c.1) && !fire.covers(c);
        !fire.covers(u.cell) && leg(u.cell,first,pass)
            && turns.windows(2).all(|w|leg(w[0],w[1],pass))
            && leg(*turns.last().unwrap(),goal,pass)
    }) {return false;}
    state.route.splice(0..0,turns);
    state.via=Some(first);
    state.step=first;
    state.step_frame=view.frame;
    orders.move_to(state,team,first);
    for u in team {orders.hold(u.id);}
    true
}

// A screen cannot wait for a range advantage its guns do not have.
// Only commit a local column when it can afford the approach and the fight.
pub(in super::super) fn breach(
    grid: Option<&ZoneGrid>,
    entities: &crate::sim::entity_store::EntityStore,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
) {
    try_breach(grid, entities, view, profiles, state, orders, group, None);
}

/// A direct ray can hit an inlet or cliff even though a nearby firing
/// cell on this bank is reachable. Count only a short approach with a
/// continuous leg. Do not count fire from behind a long detour.
fn firing_steps(from: Cell, post: Cell, range: i32, open: impl Fn(Cell) -> bool) -> Option<i32> {
    let distance = isqrt(distance_sq(from, post));
    if distance_sq(from, post) <= range * range {
        return Some(0);
    }
    let steps = (distance - range + 1).max(1);
    let goal = toward(from, post, steps);
    if distance_sq(goal, post) <= range * range && leg(from, goal, &open) {
        return Some(steps);
    }
    let mut best = None;
    for dx in -4i16..=4 {
        for dy in -4i16..=4 {
            let (Some(x), Some(y)) = (goal.0.checked_add_signed(dx), goal.1.checked_add_signed(dy))
            else {
                continue;
            };
            let at = (x, y);
            if distance_sq(at, post) > range * range || !open(at) {
                continue;
            }
            let cost = isqrt(distance_sq(from, at)) + 1;
            if cost <= steps + 4 && best.is_none_or(|b| cost < b) && leg(from, at, &open) {
                best = Some(cost);
            }
        }
    }
    if best.is_some() {
        return best;
    }
    // The first few cells can be blocked by a corner even when the
    // formation has an easy way around it. Bound the extra travel.
    for offset in [1i16, 2, 4, 6] {
        for &(x, y) in &[(offset, 0), (-offset, 0), (0, offset), (0, -offset)] {
            for n in [steps / 3, steps * 2 / 3] {
                let mid = toward(from, goal, n);
                let (Some(a), Some(b)) = (mid.0.checked_add_signed(x), mid.1.checked_add_signed(y))
                else {
                    continue;
                };
                let via = (a, b);
                let end = toward(
                    via,
                    post,
                    (isqrt(distance_sq(via, post)) - range + 1).max(0),
                );
                let cost = isqrt(distance_sq(from, via)) + isqrt(distance_sq(via, end)) + 1;
                if cost <= steps + 5
                    && distance_sq(end, post) <= range * range
                    && best.is_none_or(|b| cost < b)
                    && leg(from, via, &open)
                    && leg(via, end, &open)
                {
                    best = Some(cost);
                }
            }
        }
    }
    best
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_column_can_fire_from_this_bank_but_cannot_count_tanks_across_an_inlet() {
    let steps = |open: fn(Cell) -> bool| firing_steps((10, 10), (20, 10), 5, open);
    assert!(steps(|at| at != (14, 10)).is_some());
    assert_eq!(steps(|at| at.0 < 14), None);
    assert_eq!(firing_steps((15, 10), (20, 10), 5, |_| false), Some(0));
}

#[allow(
    clippy::too_many_arguments,
    reason = "the active column, terrain and target under review"
)]
fn try_breach(
    grid: Option<&ZoneGrid>,
    entities: &crate::sim::entity_store::EntityStore,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    current: Option<u64>,
) {
    let Some(grid) = grid else { return };
    if group.len() < 3 {
        return;
    }
    for post in view
        .contacts()
        .filter(|e| e.kind.building() && !e.invulnerable && e.hp > 0)
    {
        if current.is_some_and(|id| id != post.id) {
            continue;
        }
        let Some(tower) = profiles.get(post.type_id) else {
            continue;
        };
        if !tower.hits_land || tower.occupy_fire || tower.ground_range <= 0 {
            continue;
        }
        let mut team = Vec::new();
        let mut arrival = 0i64;
        let mut retreat = 0i64;
        let mut hp = 0i64;
        let mut fire = 0i64;
        let mut committed = 0usize;
        let mut exposed = 0usize;
        let mut under_fire = false;
        let mut blocked = false;
        for &u in group {
            if u.kind != Kind::Vehicle
                || u.docked
                || u.deployed
                || u.deploy_transitioning
                || orders.held(u.id)
            {
                continue;
            }
            let Some(gun) = fighting_profile(profiles, u) else {
                continue;
            };
            let distance = isqrt(distance_sq(u.cell, post.cell));
            let range = gun.damaging_range[tower.armor];
            let danger = tower.damaging_range[gun.armor];
            if gun.flies
                || gun.naval
                || gun.repair_range > 0
                || gun.speed <= 0
                || gun.rate_vs(tower) <= 0
                || range <= 0
                || distance > danger.clamp(0, 64) + 8
            {
                continue;
            }
            if danger <= 0 {
                continue;
            }
            // A wounded unit can draw fire without being fit to lead
            // another charge. Its healthy escorts still see the threat.
            under_fire |= distance_sq(u.cell, post.cell) <= danger.saturating_pow(2)
                && entities.attack_target_of(post.id).and_then(|t| t.object_id()) == Some(u.id);
            // Leave standoff weapons to the battery controller. One such
            // gun cannot protect a column that is already taking fire.
            if range > danger || u.hp < gun.hp / 2 {
                continue;
            }
            let Some(reach) = reach_in_grid(grid, profiles, u) else {
                continue;
            };
            let Some(map) = grid.map_for(reach.zone()) else {
                continue;
            };
            let Some(steps) = firing_steps(u.cell, post.cell, range.min(64), |c| {
                reach.stands(map, c.0, c.1)
            }) else {
                continue;
            };
            let pace = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(gun.speed);
            if pace <= 0 {
                continue;
            }
            // Backing out also costs time under fire. Compare it with
            // pressing on when the front rank is already inside the arc.
            let exit = (danger.clamp(0, 64) + 1 - distance).max(0);
            retreat += i64::from(exit * 256 / pace) * gun.rate_vs(tower);
            arrival += i64::from(steps.saturating_mul(256) / pace) * gun.rate_vs(tower);
            hp += i64::from(u.hp);
            fire += gun.rate_vs(tower);
            // Decide at the same edge where screen_line would halt the
            // advance. Do not wait for a casualty before breaking through.
            let gap = distance_sq(u.cell, post.cell);
            let approach = (danger.clamp(0, 64) + 2).pow(2);
            blocked |= range < danger
                && (gap <= danger.saturating_pow(2)
                    || (gap <= approach && (forward(u.cell, state.step, post.cell)
                        || entities.get(u.id).and_then(|a| a.navigation.nav_com())
                            .is_some_and(|next| matches!(next,
                                crate::sim::components::NavTargetRef::Cell { rx, ry }
                                if crossing_fire(u.cell, Some((rx, ry)), post.cell, danger)))))
                    || entities
                        .attack_target_of(post.id)
                        .and_then(|t| t.object_id())
                        == Some(u.id));
            exposed += usize::from(gap <= danger.saturating_pow(2));
            committed += usize::from(state.orders.get(&u.id).is_some_and(|o|
                o.kind == ATTACK && o.target == post.id
                    && view.frame.saturating_sub(o.frame) <= 600));
            team.push(u);
        }
        // The first pass sees only last turn's attackers. If it lost
        // a few firing lanes, recheck with the full column under the
        // same continuation rules. One unrelated shot is not a charge.
        let pressing = committed >= 3;
        if !(blocked || current.is_some()) || team.len() < if pressing { 3 } else { 4 } {
            continue;
        }
        if !pressing {
            let covering = !state.stalled.contains(&post.id) && view.army().any(|u| {
                let Some(gun) = fighting_profile(profiles,u) else {return false};
                if !standoff(u,gun,post,tower) {return false;}
                let locked = entities.attack_target_of(u.id).and_then(|t|t.object_id()) == Some(post.id);
                state.orders.get(&u.id).is_some_and(|o| o.kind==ATTACK && o.target==post.id
                    && view.frame.saturating_sub(o.frame)<=450 && (locked || orders.held(u.id)))
            });
            // The existing screen and withdrawal passes keep the short guns
            // outside the arc while the long guns fire or the column turns.
            if covering || (exposed == 0 && bypass(grid,view,profiles,state,orders,&team,post)) {
                continue;
            }
        }
        // The leading ranks fire while later tanks close. Weight each
        // arrival by its contribution instead of waiting for the last tank.
        let closing = arrival / fire.max(1);
        let escape = retreat / fire.max(1);
        let hulls: Vec<_> = team
            .iter()
            .filter_map(|u| profiles.get(u.type_id))
            .collect();
        let mut incoming = 0i64;
        let mut leaving = 0i64;
        let mut batteries = 1usize;
        let duel = closing.min(60) + (i64::from(post.hp) * 1000 + fire - 1) / fire;
        for e in view.contacts() {
            let Some(enemy) = profiles.get(e.type_id) else {
                continue;
            };
            let Some(range) = staging::contact_range(e, profiles, true, false) else {
                continue;
            };
            let reach = (range + 2).clamp(1, 66);
            if !team
                .iter()
                .any(|u| distance_to_way_sq(e.cell, u.cell, post.cell) <= reach * reach)
            {
                continue;
            }
            let weapon = e
                .cargo
                .first()
                .filter(|_| enemy.gunner)
                .and_then(|&id| profiles.part(Part::Gunner(e.type_id, id)))
                .unwrap_or(enemy);
            let rate = hulls
                .iter()
                .map(|armor| {
                    let mut damage = weapon.rate_vs(armor);
                    if enemy.open_topped || enemy.occupy_fire {
                        damage += e
                            .cargo
                            .iter()
                            .filter_map(|&id| profiles.part(Part::Rider(e.type_id, id)))
                            .map(|p| p.rate_vs(armor))
                            .sum::<i64>();
                    }
                    damage
                })
                .max()
                .unwrap_or(0);
            // A second battery can cover the first through the whole charge.
            if e.id != post.id && e.kind.building() && range >= tower.ground_range - 2 && rate > 0 {
                batteries += 1;
            }
            if rate <= 0 {
                continue;
            }
            if e.id == post.id {
                leaving = rate.saturating_mul(escape);
            }
            // A short-range defender on one flank cannot fire on the
            // entire approach. Count its full rate during the duel and
            // for the fraction of the approach covered by its weapon.
            let arrival_shots = team
                .iter()
                .map(|u| {
                    let gap = isqrt(distance_sq(u.cell, post.cell));
                    let range = profiles
                        .get(u.type_id)
                        .map_or(0, |p| p.damaging_range[tower.armor]);
                    let leg = (gap - range).max(0);
                    (0..4)
                        .filter(|i| {
                            distance_sq(e.cell, toward(u.cell, post.cell, leg * (2 * i + 1) / 8))
                                <= reach * reach
                        })
                        .count() as i64
                })
                .sum::<i64>();
            let duration = duel + closing * arrival_shots / (4 * team.len() as i64);
            incoming = incoming.saturating_add(rate.saturating_mul(duration));
        }
        // Allow a concentrated column to break crossfire. Reserve enough
        // hulls for each firing arc before comparing damage during the run.
        if batteries > 1
            && team.len() < batteries * if pressing { 6 } else { 7 }
        {
            continue;
        }
        let budget = if pressing {
            550
        } else if batteries > 1 || under_fire && exposed * 2 >= team.len() {
            // Pulling half the column back through a live arc is costly.
            // A new target still needs the full assault strength.
            475
        } else {
            300
        };
        if incoming > hp * budget + leaving || incoming > hp * 650 {
            continue;
        }
        orders.attack(state, &team, post);
        for u in team {
            orders.hold(u.id);
        }
        // A second front may have a separate column. Held units cannot
        // count toward another assault.
        if current.is_some() { return; }
    }
}

/// The engine can continue an area-guard pursuit after the target has
/// moved away. Check the next few cells before following it into guns
/// this unit cannot answer. Explicit assault and delivery jobs own their
/// approach separately.
pub(in super::super) fn pursuit(
    map: ColumnMap<'_>,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    assigned: &mut BTreeSet<u64>,
) {
    let mut contacts = None;
    for u in view.army() {
        if !matches!(u.kind, Kind::Vehicle | Kind::Infantry)
            || u.docked
            || u.deployed
            || u.invulnerable
            || u.deploy_transitioning
            || u.airborne
            || assigned.contains(&u.id)
            || orders.held(u.id)
            || u.mission != Some(MissionType::AreaGuard)
        {
            continue;
        }
        let Some(unit) = map.entities.get(u.id) else {
            continue;
        };
        let target = map
            .entities
            .attack_target_of(u.id)
            .and_then(|t| view.contact(t.object_id()?));
        let next = target
            .map(|e| e.cell)
            .or_else(|| match unit.navigation.nav_com()? {
                crate::sim::components::NavTargetRef::Cell { rx, ry } => Some((rx, ry)),
                _ => None,
            });
        let Some(next) = next else { continue };
        let Some(gun) = fighting_profile(profiles, u) else {
            continue;
        };
        if gun.speed <= 0
            || !gun.hits_ground()
            || gun.flies
            || gun.naval
            || gun.parasite
            || gun.repairs()
            || gun.ground_range <= 0
            || target.is_some_and(|e| {
                e.kind.building()
                    || profiles.get(e.type_id).is_some_and(|p| {
                        gun.rate_vs(p) > 0
                            && distance_sq(u.cell, e.cell)
                                <= gun.damaging_range[p.armor].clamp(0, 64).pow(2)
                    })
            })
        {
            continue;
        }
        let step = toward(u.cell, next, isqrt(distance_sq(u.cell, next)).min(4));
        if step == u.cell {
            continue;
        }
        let (index, radius) = contacts.get_or_insert_with(|| {
            let mut max = 0;
            let index = super::super::super::view::ContactGrid::new(view.contacts().inspect(|e| {
                if let Some(p) = profiles.get(e.type_id) {
                    max = max.max(p.ground_range);
                }
            }));
            (index, max.clamp(1, 64) + 5)
        });
        let mut fire = Vec::new();
        for e in index.within(u.cell, *radius) {
            let Some(enemy) = profiles.get(e.type_id) else {
                continue;
            };
            let r = enemy.damaging_range[gun.armor].clamp(0, 64);
            if e.hp <= 0
                || r <= 0
                || enemy.rate_vs(gun) <= 0
                || enemy.flies
                || distance_sq(step, e.cell) >= distance_sq(u.cell, e.cell)
                || distance_sq(step, e.cell) > (r + 1) * (r + 1)
                || (!e.invulnerable
                    && gun.rate_vs(enemy) > 0
                    && gun.damaging_range[enemy.armor] >= r)
            {
                continue;
            }
            fire.push(Threat {
                at: e.cell,
                range: r + 4,
            });
        }
        if let Some(back) = FixedFire(fire).withdraw(map, profiles, orders, u, view.base_center) {
            orders.move_to_exact(state, u, back);
            orders.hold(u.id);
            assigned.insert(u.id);
        }
    }
}

/// Re-evaluate the units already attacking one defense before ordinary
/// staging can split the group. New attacks still need the full column.
pub(in super::super) fn sustain(
    grid: Option<&ZoneGrid>,
    entities: &crate::sim::entity_store::EntityStore,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    assigned: &mut BTreeSet<u64>,
) {
    let mut teams = BTreeMap::<u64, Vec<&Own>>::new();
    for u in view.army().filter(|u| {
        u.kind == Kind::Vehicle && !u.docked && !orders.held(u.id) && !assigned.contains(&u.id)
    }) {
        let Some(last) = state.orders.get(&u.id).filter(|o| o.kind == ATTACK) else {
            continue;
        };
        if view.frame.saturating_sub(last.frame) > 600
            || !view.contact(last.target).is_some_and(|e| {
                e.kind.building()
                    && profiles
                        .get(e.type_id)
                        .is_some_and(|p| p.hits_land && p.ground_range > 0)
            })
        {
            continue;
        }
        teams.entry(last.target).or_default().push(u);
    }
    for (site, team) in teams {
        if team.len() < 3 {
            continue;
        }
        try_breach(
            grid,
            entities,
            view,
            profiles,
            state,
            orders,
            &team,
            Some(site),
        );
        assigned.extend(team.iter().filter(|u| orders.held(u.id)).map(|u| u.id));
    }
}

// Do not drag a unit on a safe tangent back to the base. A unit
// inside the arc still needs help unless it is already opening the gap.
fn crossing_fire(from: Cell, next: Option<Cell>, post: Cell, range: i32) -> bool {
    let d = distance_sq(from, post);
    let Some(goal) = next.filter(|&c| c != from) else { return d <= range * range };
    let step = toward(from, goal, 3);
    let after = distance_sq(step, post);
    if d <= range * range {
        after <= d || distance_sq(goal, post) <= range * range
    } else {
        distance_to_way_sq(post, from, step) <= range * range
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn the_edge_of_a_firing_arc_does_not_interrupt_a_detour_or_a_withdrawal() {
    let gun = (20, 10);
    assert!(!crossing_fire((10,10), Some((6,10)), gun, 12));
    assert!(!crossing_fire((7,10), Some((7,18)), gun, 12));
    assert!(crossing_fire((7,10), Some((12,10)), gun, 12));
    assert!(crossing_fire((10,10), None, gun, 12));
    assert!(!crossing_fire((7,10), None, gun, 12));
}

/// Check live movement before a rally or an attack-move carries the front
/// rank into overlapping batteries. A delivery, recovery or explicit raid
/// keeps its existing owner.
pub(in super::super) fn approach(
    map: ColumnMap<'_>,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    assigned: &mut BTreeSet<u64>,
) {
    let posts: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            if !e.kind.building() || e.hp <= 0 || e.invulnerable {
                return None;
            }
            let tower = profiles.get(e.type_id)?;
            (tower.hits_land && !tower.occupy_fire && tower.ground_range > 0).then_some((e, tower))
        })
        .collect();
    if posts.is_empty() {
        return;
    }
    let mut exposed = Vec::new();
    let mut column = Vec::new();
    let mut leaving_arc = Vec::new();
    for u in view.army() {
        if u.kind != Kind::Vehicle
            || u.docked
            || u.deployed
            || u.deploy_transitioning
            || u.in_team
            || u.invulnerable
            || u.airborne
            || assigned.contains(&u.id)
            || orders.held(u.id)
            || !matches!(
                u.mission,
                Some(
                    MissionType::AttackMove
                        | MissionType::Attack
                        | MissionType::Move
                        | MissionType::AreaGuard
                        | MissionType::Guard
                )
            )
        {
            continue;
        }
        let Some(gun) = fighting_profile(profiles, u) else {
            continue;
        };
        if gun.speed <= 0
            || gun.naval
            || gun.flies
            || gun.repairs()
            || gun.parasite
            || gun.gunner
            || gun.passengers > 0 && !gun.open_topped
            || !gun.hits_ground()
        {
            continue;
        }
        let last = state.orders.get(&u.id);
        if last.is_some_and(|o| !matches!(o.kind, MOVE | ATTACK_MOVE | ATTACK)) {
            continue;
        }
        let next = map.entities.get(u.id).and_then(|actor| match actor.navigation.nav_com()? {
            crate::sim::components::NavTargetRef::Cell { rx, ry } => Some((rx, ry)),
            _ => None,
        });
        let mut leaving = false;
        let mut crossing = false;
        let mut arcs = Vec::new();
        for &(post, tower) in &posts {
            let r = tower.damaging_range[gun.armor].clamp(0, 64);
            let d = distance_sq(u.cell, post.cell);
            if r <= gun.damaging_range[tower.armor] || tower.rate_vs(gun) <= 0 || d > (r + 8).pow(2)
            {
                continue;
            }
            // A safe exit from one battery may enter another. Include
            // every arc reachable within the five-cell withdrawal.
            arcs.push(Threat { at: post.cell, range: r + 2 });
            if d <= (r + 2).pow(2) {
                if !crossing_fire(u.cell, next, post.cell, r) {
                    leaving |= next.is_some_and(|at| distance_sq(at, post.cell) > d);
                    continue;
                }
                crossing = true;
            }
        }
        if arcs.is_empty() {
            continue;
        }
        // Count retreating tanks when evaluating a new breakthrough.
        // Only keep them on their current route if the attack is rejected.
        column.push(u);
        if crossing {
            exposed.push((u, FixedFire(arcs)));
        } else if leaving && u.mission == Some(MissionType::Move) {
            leaving_arc.push(u);
        }
    }
    if !exposed.is_empty() {
        try_breach(
            map.grid,
            map.entities,
            view,
            profiles,
            state,
            orders,
            &column,
            None,
        );
    }
    for u in leaving_arc {
        if !orders.held(u.id) {
            orders.hold(u.id);
        }
    }
    assigned.extend(column.iter().filter(|u| orders.held(u.id)).map(|u| u.id));
    for (u, fire) in exposed {
        if orders.held(u.id) {
            continue;
        }
        // An approved assault already holds its shooters. If the group
        // broke off, do not strand the front rank in the same crossfire.
        if let Some(back) = fire.withdraw(map, profiles, orders, u, view.base_center) {
            orders.move_to_exact(state, u, back);
            orders.hold(u.id);
            assigned.insert(u.id);
        }
    }
}
