//! Follow actual airfield passes separately from losses to air defenses.
use super::*;
use crate::sim::commander_state::{AirPass, MissedStrike};

const SETTLE: u32 = 90;
const TRACK_LIMIT: u32 = 450;
const MISSED: u32 = 2700;
const ESCAPED: u32 = MISSED / 2;

// Damage can make a partial strike worthwhile, but it does not make a
// target that dodged at this post any easier to hit on the next pass.
fn unchanged(miss: &MissedStrike, target: &Seen, frame: u32) -> bool {
    match miss.escaped_from {
        Some(at) => frame < miss.retry || distance_sq(at, target.cell) <= 12 * 12,
        None => frame < miss.retry && target.hp >= miss.hp,
    }
}

fn record(state: &mut ArmyState, pass: AirPass, frame: u32, delay: u32) {
    let miss = state
        .missed_strikes
        .entry(pass.target)
        .or_insert(MissedStrike {
            hp: pass.hp,
            retry: frame,
            escaped_from: None,
        });
    miss.retry = miss.retry.max(frame.saturating_add(delay));
    if pass.evaded {
        miss.escaped_from = Some(pass.cell);
    }
}

pub(super) fn pending(state: &ArmyState, target: &Seen) -> bool {
    state.air_passes.values()
        .any(|p| p.target == target.id && p.released.is_some() && target.hp >= p.hp)
}

/// Even on a first approach a moving unit or a free lookout may have
/// time to clear the blast. Price only the final approach, not the full
/// trip across the map. A point-blank diversion gives no such warning.
pub(super) fn estimate(
    sim: &Simulation, state: &ArmyState, target: &Seen, frame: u32,
    victim: &Profile, jet: &Profile, from: (u16, u16),
) -> i64 {
    let history = hit_percent(sim, state, target, frame, jet.splash);
    if history < 100 || victim.speed <= 0 || victim.kind.building() { return history; }
    let moving = sim.entities().get(target.id).is_some_and(|e| e.navigation.nav_com().is_some());
    let lookout = victim.detect_disguise && !victim.naval && !victim.flies
        && sim.entities().attack_target_of(target.id).is_none();
    if !moving && !lookout { return 100; }
    let warning = (isqrt(distance_sq(from, target.cell)) - jet.ground_range.clamp(1, 64)).clamp(0, 10);
    let ticks = i64::from(warning) * sorties::JET_TILE_FRAMES / 4;
    let pace = super::super::harvester_route::frames_per_cell(victim.speed).max(1);
    let clear = (ticks * 100 / pace - i64::from(jet.splash.max(0))).clamp(0, 4);
    100 - clear * if lookout { 10 } else { 5 }
}

fn previous_miss<'a>(state: &'a ArmyState, target: &Seen, frame: u32) -> Option<&'a MissedStrike> {
    state.missed_strikes.get(&target.id).filter(|m| unchanged(m, target, frame))
}

/// Estimated fraction of the payoff, in percent. A unit that got clear
/// of the last run is a harder shot than one that stood still. A wider
/// blast or a target that has stopped improves the next attempt. These
/// are planning weights, never a roll or a change to weapon accuracy.
pub(super) fn hit_percent(
    sim: &Simulation, state: &ArmyState, target: &Seen, frame: u32, splash: i32,
) -> i64 {
    let Some(miss) = previous_miss(state, target, frame) else { return 100 };
    let moving = sim.entities().get(target.id).is_some_and(|e| e.navigation.nav_com().is_some());
    let base = match (miss.escaped_from.is_some(), moving) {
        (true, true) => 15,
        (true, false) => 25,
        (false, true) => 40,
        (false, false) => 55,
    };
    base + 10 * i64::from(splash.clamp(0, 3))
}

// Observe the final attack order, including a direct retarget, before a
// returning aircraft loses its assignment. A route waypoint is not a shot.
pub(super) fn observe(
    v: &View,
    ps: &Profiles,
    state: &mut ArmyState,
    in_flight: impl Fn(u64, u64) -> bool,
) {
    let now = v.frame;
    state.missed_strikes.retain(|&id, miss| {
        // A guard can briefly disappear from contacts during a melee
        // attack. Keep a confirmed miss through that gap without ever
        // supplying a target to a pilot. Discard stale unseen entries.
        v.contact(id)
            .map_or(now < miss.retry, |e| e.hp > 0 && unchanged(miss, e, now))
    });
    let mut complete = Vec::new();
    state.air_passes.retain(|&pilot, pass| {
        let Some(e) = v.contact(pass.target) else {
            return false;
        };
        if e.hp <= 0 || e.hp < pass.hp || e.invulnerable {
            return false;
        }
        if pass.approached && distance_sq(e.cell, pass.cell) >= 9 {
            pass.evaded = true;
        }
        if let Some(fired) = pass.released {
            // Some loads land well after the expended jet turns around.
            let elapsed = now.saturating_sub(fired);
            if elapsed < SETTLE || (elapsed < TRACK_LIMIT && in_flight(pilot, e.id)) {
                return true;
            }
            if elapsed < TRACK_LIMIT {
                complete.push((*pass, MISSED));
            }
            return false;
        }
        let Some(u) = v.unit(pilot) else { return false };
        if !state
            .orders
            .get(&pilot)
            .is_some_and(|o| matches!(o.kind, ATTACK | STRIKE_ATTACK) && o.target == e.id)
        {
            return false;
        }
        // A guided payload can already be in flight while the engine still
        // reports a full rack. Never attribute that shot to a later diversion.
        if !u.ammo_full || in_flight(pilot, e.id) {
            pass.released = Some(now);
            return true;
        }
        if now.saturating_sub(pass.ordered) > 2700 {
            return false;
        }
        if u.airborne
            && ps.get(u.type_id).is_some_and(|p| {
                distance_sq(u.cell, e.cell) <= (p.ground_range.clamp(1, 64) + 6).pow(2)
            })
        {
            pass.approached = true;
        }
        if pass.approached && (u.mission == Some(MissionType::Enter) || !u.airborne) {
            // A mobile target escaped the final approach. A recall on the
            // outbound leg, or a plane still waiting to launch, teaches nothing.
            if distance_sq(e.cell, pass.cell) >= 9 {
                complete.push((*pass, ESCAPED));
            }
            return false;
        }
        true
    });
    for (pass, delay) in complete {
        record(state, pass, now, delay);
    }
}

// The route planner can divert a loaded aircraft before the engine ever
// enters its return mission. Account for the old target before overwriting it.
pub(super) fn diverted(v: &View, state: &mut ArmyState, pilot: u64, target: u64) {
    let Some(pass) = state.air_passes.get(&pilot) else {
        return;
    };
    if pass.target != target || pass.released.is_some() || !pass.approached {
        return;
    }
    let Some(e) = v.contact(target) else { return };
    if e.hp > 0 && e.hp >= pass.hp && !e.invulnerable && distance_sq(e.cell, pass.cell) >= 9 {
        record(
            state,
            AirPass {
                evaded: true,
                ..*pass
            },
            v.frame,
            ESCAPED,
        );
        state.air_passes.remove(&pilot);
    }
}

pub(super) fn remember(v: &View, ps: &Profiles, state: &mut ArmyState, strike: &[&Own]) {
    for u in strike {
        if !u.ammo_full
            || state
                .air_passes
                .get(&u.id)
                .is_some_and(|p| p.released.is_some())
        {
            continue;
        }
        let Some(order) = state
            .orders
            .get(&u.id)
            .filter(|o| o.frame == v.frame && matches!(o.kind, ATTACK | STRIKE_ATTACK))
        else {
            continue;
        };
        let Some(e) = v.contact(order.target) else {
            continue;
        };
        if e.kind.building()
            || e.hp <= 0
            || !ps.get(e.type_id).is_some_and(|p| p.speed > 0)
            || state
                .air_passes
                .get(&u.id)
                .is_some_and(|prev| prev.target == e.id && prev.released.is_none())
        {
            continue;
        }
        state.air_passes.insert(
            u.id,
            AirPass {
                target: e.id,
                hp: e.hp,
                cell: e.cell,
                ordered: v.frame,
                released: None,
                evaded: false,
                approached: u.airborne
                    && ps.get(u.type_id).is_some_and(|p| {
                        distance_sq(u.cell, e.cell) <= (p.ground_range.clamp(1, 64) + 6).pow(2)
                    }),
            },
        );
    }
}

// A missile that tracks its victim is too late to sidestep once fired.
// A mobile lookout can leave the approach before the pilot releases it.
// A live chase at an entrance takes precedence over leaving the post.
pub(in crate::sim::vera_commander) fn shelter(
    sim: &Simulation,
    v: &View,
    ps: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    watch: &spy_watch::Watch,
) {
    for (&id, &post) in watch.watchers.iter().zip(&watch.posts) {
        let Some(u) = v.unit(id) else { continue };
        if orders.held(id)
            || u.docked
            || u.deployed
            || u.invulnerable
            || sim.entities().attack_target_of(id).is_some()
        {
            continue;
        }
        if let Some(last) = state.orders.get(&id).filter(|o| o.kind == orders::DODGE)
            && v.frame.saturating_sub(last.frame) < 90
        {
            orders.hold(id);
            continue;
        }
        // Do not let a single chasing jet pull a lookout across the map.
        if distance_sq(u.cell, post) > 9 * 9 {
            continue;
        }
        let Some(p) = ps
            .get(u.type_id)
            .filter(|p| p.detect_disguise && p.speed > 0 && !p.flies && !p.naval)
        else {
            continue;
        };
        let threat = v
            .contacts()
            .filter(|e| {
                let Some(jet) = ps.get(e.type_id) else {
                    return false;
                };
                incoming(jet, p, u.hp, distance_sq(e.cell, u.cell))
                    && sim
                        .entities()
                        .attack_target_of(e.id)
                        .and_then(|t| t.object_id())
                        == Some(id)
                    && sim
                        .entities()
                        .get(e.id)
                        .and_then(|a| a.ammo())
                        .is_some_and(|a| a.current() > 0)
            })
            .min_by_key(|e| distance_sq(e.cell, u.cell));
        let Some(jet) = threat else { continue };
        let Some(zone) = reach_of(sim, ps, u) else {
            continue;
        };
        if let Some(to) = exit(u.cell, jet.cell, v.base_center, |c| {
            reaches(sim, zone, c, 0)
                && !orders.blocks_ground_cell(c, u.kind == Kind::Infantry)
                && !v.contacts().any(|e| {
                    ps.get(e.type_id).is_some_and(|gun| {
                        !gun.flies
                            && gun.rate_vs(p) > 0
                            && distance_sq(e.cell, c) <= gun.ground_range.clamp(1, 64).pow(2)
                    })
                })
        }) {
            orders.dodge(state, u, to);
            orders.hold(id);
        }
    }
}

fn incoming(jet: &Profile, guard: &Profile, hp: i32, d: i32) -> bool {
    jet.airport_bound
        && jet.flies
        && jet.rate_vs(guard) > 0
        && jet.direct_load[guard.armor] >= hp
        && d <= (jet.ground_range.clamp(1, 64) + 10).pow(2)
}

type Cell = (u16, u16);

fn exit(from: Cell, jet: Cell, home: Cell, legal: impl Fn(Cell) -> bool) -> Option<Cell> {
    // Favor opening distance. Break ties toward the base.
    [
        (6, 0),
        (5, 5),
        (0, 6),
        (-5, 5),
        (-6, 0),
        (-5, -5),
        (0, -6),
        (5, -5),
    ]
    .into_iter()
    .filter_map(|(x, y)| Some((from.0.checked_add_signed(x)?, from.1.checked_add_signed(y)?)))
    .filter(|&c| distance_sq(c, jet) > distance_sq(from, jet) && legal(c))
    .max_by_key(|&c| (distance_sq(c, jet), std::cmp::Reverse(distance_sq(c, home))))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_lookout_uses_a_legal_exit_away_from_the_plane_or_keeps_its_post() {
    let post = (105, 65);
    let jet = (116, 76);
    let home = (94, 60);
    assert_eq!(exit(post, jet, home, |_| true), Some((100, 60)));
    assert_eq!(exit(post, jet, home, |c| c.0 == 105), Some((105, 59)));
    assert_eq!(exit(post, jet, home, |_| false), None);
}
