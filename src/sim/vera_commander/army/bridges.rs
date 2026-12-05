use super::*;

/// The enemy's worth on a bridge's deck that it starts to fire on the
/// bridge for, and the worth it keeps firing for once it fires.
const BLOW_VALUE: i64 = 1500;
const BLOW_KEEP: i64 = 500;
/// The most cells of one bridge's deck it looks through.
const DECK_MOST: usize = 96;
/// Frames it fires on one bridge before it looks at it afresh.
const BLOW_FRAMES: u32 = 600;
/// Frames its engineers leave a bridge it broke broken, and how near that
/// bridge's deck cell a hut of it stands, in cells.
const BLOWN_FRAMES: u32 = 18000;
const BLOWN_HUT_CELLS: i32 = 16;
/// Cells about each deck cell that a way without the bridge keeps out of.
const DECK_SHUN: i32 = 3;

/// Whether `cell` is part of a bridge's deck.
fn deck_at(sim: &Simulation, cell: (u16, u16)) -> bool {
    sim.map
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .is_some_and(|cell| cell.bridge_facts.has_structural_bridge())
}

/// The deck cells joined to the deck cell `cell`: its bridge's deck.
fn deck_of(sim: &Simulation, cell: (u16, u16)) -> Vec<(u16, u16)> {
    let mut deck = vec![cell];
    let mut next = 0;
    while next < deck.len() && deck.len() < DECK_MOST {
        let (x, y) = deck[next];
        next += 1;
        for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (i32::from(x) + dx, i32::from(y) + dy);
            let (Ok(nx), Ok(ny)) = (u16::try_from(nx), u16::try_from(ny)) else {
                continue;
            };
            if !deck.contains(&(nx, ny)) && deck_at(sim, (nx, ny)) {
                deck.push((nx, ny));
            }
        }
    }
    deck
}

/// Whether its land army at `home` (of `reach`) reaches the enemy at `to`
/// as well without the bridge of `deck`: by a way at most half as long
/// again, or it reaches the enemy no way by land at all.
fn spare_bridge(
    sim: &Simulation,
    dangers: &Dangers,
    reach: Reach,
    home: (u16, u16),
    to: (u16, u16),
    deck: &[(u16, u16)],
) -> bool {
    let Some(with) = route::find(sim, dangers, &[], 1, Some(reach), home, to, &[]) else {
        return true;
    };
    let shun: Vec<((u16, u16), i32)> = deck.iter().map(|&cell| (cell, DECK_SHUN)).collect();
    route::find(sim, dangers, &[], 1, Some(reach), home, to, &shun)
        .is_some_and(|without| without.path.len() * 2 <= with.path.len() * 3)
}

/// Its units whose shells break bridges fire on the deck of a bridge that
/// enemy units worth [`BLOW_VALUE`] or more stand on, where they reach it,
/// so the bridge falls with them: one bridge at a time, at one deck cell,
/// while enemy units worth [`BLOW_KEEP`] or more stay on it, for at most
/// [`BLOW_FRAMES`], while none of its own units stands on it and its land
/// army reaches the enemy as well without it ([`spare_bridge`]). A bridge
/// that fell is remembered, so its engineers leave it broken.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn blow_bridges(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders,
    dangers: Option<&Dangers>,
    home_reach: Option<Reach>,
    enemy_home: Option<(u16, u16)>,
    units: &[&Own],
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    state
        .blown
        .retain(|&(_, at)| frame.saturating_sub(at) < BLOWN_FRAMES);
    if let Some((cell, from)) = state.blowing {
        if !deck_at(sim, cell) {
            log.push(format!(
                "the bridge at {:?} fell under its fire after {} frames",
                cell,
                frame.saturating_sub(from)
            ));
            state.blown.push((cell, frame));
            state.blowing = None;
        } else if frame.saturating_sub(from) > BLOW_FRAMES {
            stop_blowing(state, frame, "its time is up", log);
        }
    }
    // The enemy on each deck: the deck, its worth and where it stands.
    type Loaded = (Vec<(u16, u16)>, i64, Vec<(u16, u16)>);
    let mut bridges: Vec<Loaded> = Vec::new();
    for enemy in view
        .seen
        .iter()
        .filter(|enemy| enemy.on_bridge && enemy.kind.fights())
    {
        let Some(profile) = profiles.get(enemy.type_id) else {
            continue;
        };
        let worth = i64::from(profile.cost) * i64::from(enemy.hp.clamp(0, profile.hp))
            / i64::from(profile.hp.max(1));
        if let Some(bridge) = bridges
            .iter_mut()
            .find(|bridge| bridge.0.contains(&enemy.cell))
        {
            bridge.1 += worth;
            bridge.2.push(enemy.cell);
        } else if deck_at(sim, enemy.cell) {
            bridges.push((deck_of(sim, enemy.cell), worth, vec![enemy.cell]));
        }
    }
    bridges.sort_by(|a, b| b.1.cmp(&a.1).then(a.2[0].cmp(&b.2[0])));
    let (Some(dangers), Some(reach), Some(to)) = (dangers, home_reach, enemy_home) else {
        stop_blowing(state, frame, "it cannot weigh the ways", log);
        cease_fire(state, orders, units, &[]);
        return;
    };
    // Why it stops firing on the bridge it fired on, should it stop.
    let mut why = "no enemy it sees stands on it";
    for (deck, worth, cells) in bridges {
        // The deck cell it fires on already.
        let firing = state
            .blowing
            .map(|(cell, _)| cell)
            .filter(|cell| deck.contains(cell));
        let mut skip = |reason: &'static str| {
            if firing.is_some() {
                why = reason;
            }
        };
        if view
            .own
            .iter()
            .any(|own| own.on_bridge && deck.contains(&own.cell))
        {
            skip("its own units stand on it");
            continue;
        }
        if worth
            < if firing.is_some() {
                BLOW_KEEP
            } else {
                BLOW_VALUE
            }
        {
            skip("too little of the enemy stands on it");
            continue;
        }
        // Else the deck cell amid the enemy on it.
        let count = cells.len() as i64;
        let middle = (
            (cells.iter().map(|cell| i64::from(cell.0)).sum::<i64>() / count) as u16,
            (cells.iter().map(|cell| i64::from(cell.1)).sum::<i64>() / count) as u16,
        );
        let Some(target) = firing.or_else(|| {
            deck.iter()
                .copied()
                .min_by_key(|&cell| (distance_sq(cell, middle), cell))
        }) else {
            continue;
        };
        let shooters: Vec<&Own> = units
            .iter()
            .copied()
            .filter(|unit| !(unit.on_bridge && deck.contains(&unit.cell)))
            .filter(|unit| {
                profiles.get(unit.type_id).is_some_and(|profile| {
                    let reach = profile.ground_range + 2;
                    profile.bridge_blow > 0
                        && !profile.airport_bound
                        && distance_sq(unit.cell, target) <= reach * reach
                })
            })
            .collect();
        if shooters.is_empty() {
            skip("none of its units reach it");
            continue;
        }
        if !spare_bridge(sim, dangers, reach, view.base_center, to, &deck) {
            skip("its army needs the bridge");
            continue;
        }
        if firing.is_none() {
            stop_blowing(state, frame, why, log);
            log.push(format!(
                "fires on the bridge at {:?} with {} units: {} enemy units worth {} stand on it",
                target,
                shooters.len(),
                cells.len(),
                worth
            ));
            state.blowing = Some((target, frame));
        }
        cease_fire(state, orders, units, &shooters);
        orders.fire_at_cell(state, &shooters, target);
        return;
    }
    stop_blowing(state, frame, why, log);
    cease_fire(state, orders, units, &[]);
}

/// It no longer fires on the bridge it fired on, if any, for `why`.
fn stop_blowing(state: &mut ArmyState, frame: u32, why: &str, log: &mut Vec<String>) {
    if let Some((cell, from)) = state.blowing.take() {
        log.push(format!(
            "stops firing on the bridge at {:?} after {} frames: {}",
            cell,
            frame.saturating_sub(from),
            why
        ));
    }
}

/// Its units still firing on a bridge ([`blow_bridges`]) that are not in
/// `keep` stop and go back to the army's post: the engine keeps a unit
/// firing on a cell till it is told otherwise.
fn cease_fire(state: &mut ArmyState, orders: &mut Orders, units: &[&Own], keep: &[&Own]) {
    let firing: Vec<&Own> = units
        .iter()
        .copied()
        .filter(|unit| {
            state
                .orders
                .get(&unit.id)
                .is_some_and(|last| last.kind == FIRE_CELL)
                && !keep.iter().any(|kept| kept.id == unit.id)
        })
        .collect();
    if !firing.is_empty() {
        let post = state.rally;
        orders.move_to(state, &firing, post);
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn engineers(
    sim: &Simulation,
    profiles: &Profiles,
    view: &View,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    dangers: Option<&Dangers>,
    home_reach: Option<Reach>,
    log: &mut Vec<String>,
) {
    let safe = |cell: (u16, u16)| {
        !view.seen.iter().any(|enemy| {
            (enemy.kind.fights() && distance_sq(enemy.cell, cell) <= 64)
                || ((enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
                    && distance_sq(enemy.cell, cell) <= 100)
        })
    };
    let frame = view.frame;
    let cut_off = state.land_reach == Some(false);
    follow_hut_trips(state, view, log);
    // While the land army cannot reach the enemy, the broken bridges its
    // engineers cannot get to alive: the army clears the ground around the
    // one nearest its base.
    let mut blocked: Vec<(u16, u16)> = Vec::new();
    // Engineers on their way into a carrier are its repairers.
    let boarding: Vec<u64> = state.boarding.keys().copied().collect();
    let mut claimed_tech: Vec<u64> = Vec::new();
    for engineer in view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Engineer && !unit.in_team && !boarding.contains(&unit.id))
    {
        // A broken bridge first while the land army cannot reach the enemy:
        // mending it may open the way. Else a tech building, else any broken
        // bridge (`MendBridges=`): a mended bridge opens the way to ore and
        // to the enemy.
        let hut = view
            .huts
            .iter()
            .filter(|_| cut_off || tuning.mend_bridges)
            .filter(|hut| cut_off || !blew(state, hut.1))
            .filter(|hut| !hut_given_up(state, hut.0, frame))
            .filter(|hut| safe(hut.1) && unit_reaches(sim, profiles, engineer, hut.1, 2))
            .min_by_key(|hut| (distance_sq(hut.1, engineer.cell), hut.0));
        let tech_first = !cut_off && view.tech.iter().any(|tech| safe(tech.1));
        if let Some(&(id, cell)) = hut.filter(|_| !tech_first) {
            if state
                .hut_trips
                .get(&engineer.id)
                .is_none_or(|trip| trip.hut != id)
            {
                log.push(format!(
                    "engineer {} goes to mend the bridge at the hut at {:?} from {:?}",
                    engineer.id, cell, engineer.cell
                ));
                state.hut_trips.insert(
                    engineer.id,
                    HutTrip {
                        hut: id,
                        cell,
                        since: frame,
                        nearest: distance_sq(engineer.cell, cell),
                        nearer_at: frame,
                    },
                );
            }
            if !engineer_goes(sim, profiles, state, orders, dangers, engineer, id, cell) && cut_off
            {
                blocked.push(cell);
            }
            continue;
        }
        state.hut_trips.remove(&engineer.id);
        let target = if tuning.smart_macro {
            view.tech
                .iter()
                .filter(|tech| safe(tech.1) && !claimed_tech.contains(&tech.0))
                .min_by_key(|tech| (distance_sq(tech.1, engineer.cell), tech.0))
                .or_else(|| {
                    view.tech
                        .iter()
                        .filter(|tech| safe(tech.1))
                        .min_by_key(|tech| (distance_sq(tech.1, engineer.cell), tech.0))
                })
        } else {
            view.tech
                .iter()
                .filter(|tech| safe(tech.1))
                .min_by_key(|tech| distance_sq(tech.1, engineer.cell))
        };
        if let Some(&(id, cell)) = target {
            if engineer_goes(sim, profiles, state, orders, dangers, engineer, id, cell) {
                claimed_tech.push(id);
            }
        }
    }
    let mut escort = blocked
        .into_iter()
        .min_by_key(|&cell| (distance_sq(cell, view.base_center), cell));
    if cut_off && escort.is_none() {
        escort = view
            .huts
            .iter()
            .filter(|hut| !safe(hut.1))
            .filter(|hut| home_reach.is_some_and(|reach| reaches(sim, reach, hut.1, 3)))
            .min_by_key(|hut| (distance_sq(hut.1, view.base_center), hut.0))
            .map(|hut| hut.1);
    }
    let post = escort.and_then(|cell| home_reach.and_then(|reach| reach_cell(sim, reach, cell, 3)));
    if post.is_some() && post != state.escort {
        log.push(format!(
            "the army clears the ground at the broken bridge's hut near {:?} for an engineer",
            post
        ));
    }
    state.escort = post;
}

/// Frames an engineer on its way to a bridge repair hut may come no nearer
/// to it before it gives that hut up, and frames its engineers then leave
/// that hut.
pub(super) const HUT_STALL_FRAMES: u32 = 1800;
pub(super) const HUT_SHUN_FRAMES: u32 = 9000;

/// Ends its engineers' ways to bridge repair huts that are over: the
/// bridge is whole again (mended by the engineer, which went into the hut,
/// or by another), the engineer is gone, or it came no nearer to the hut
/// for [`HUT_STALL_FRAMES`]: its engineers leave that hut a while then.
pub(super) fn follow_hut_trips(state: &mut ArmyState, view: &View, log: &mut Vec<String>) {
    let frame = view.frame;
    state
        .hut_fails
        .retain(|&(_, at)| frame.saturating_sub(at) < HUT_SHUN_FRAMES);
    for (engineer, mut trip) in std::mem::take(&mut state.hut_trips) {
        let broken = view.huts.iter().any(|hut| hut.0 == trip.hut);
        let unit = view.own.iter().find(|unit| unit.id == engineer);
        let frames = frame.saturating_sub(trip.since);
        match (broken, unit) {
            // Taken for other work: its way there is over.
            (_, Some(unit)) if unit.in_team || state.boarding.contains_key(&unit.id) => {}
            (false, None) => log.push(format!(
                "engineer {} mended the bridge at the hut at {:?}, {} frames after it set out",
                engineer, trip.cell, frames
            )),
            (false, Some(_)) => log.push(format!(
                "the bridge at the hut at {:?} is whole again before engineer {} got there",
                trip.cell, engineer
            )),
            (true, None) => log.push(format!(
                "engineer {} on its way to the hut at {:?} is lost, {} frames after it set out",
                engineer, trip.cell, frames
            )),
            (true, Some(unit)) => {
                let near = distance_sq(unit.cell, trip.cell);
                if near < trip.nearest {
                    trip.nearest = near;
                    trip.nearer_at = frame;
                }
                if frame.saturating_sub(trip.nearer_at) > HUT_STALL_FRAMES {
                    log.push(format!(
                        "engineer {} gives up the hut at {:?}: at {:?} it came no nearer for {} frames",
                        engineer,
                        trip.cell,
                        unit.cell,
                        frame.saturating_sub(trip.nearer_at)
                    ));
                    state.hut_fails.push((trip.hut, frame));
                } else {
                    state.hut_trips.insert(engineer, trip);
                }
            }
        }
    }
}

/// Whether its engineers leave the bridge repair hut `hut` a while: one
/// gave it up lately ([`follow_hut_trips`]).
pub(crate) fn hut_given_up(state: &ArmyState, hut: u64, frame: u32) -> bool {
    state
        .hut_fails
        .iter()
        .any(|&(id, at)| id == hut && frame.saturating_sub(at) < HUT_SHUN_FRAMES)
}

/// Whether the bridge repair hut at `hut` stands by a bridge it broke
/// lately (`BlowBridges=`).
pub(crate) fn blew(state: &ArmyState, hut: (u16, u16)) -> bool {
    state
        .blown
        .iter()
        .any(|&(cell, _)| distance_sq(cell, hut) <= BLOWN_HUT_CELLS * BLOWN_HUT_CELLS)
}

/// An engineer goes into building `id` at `cell`; with ways around the
/// known fire, by the turns of a way it lives through, else not at all:
/// false then.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn engineer_goes(
    sim: &Simulation,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders,
    dangers: Option<&Dangers>,
    engineer: &Own,
    id: u64,
    cell: (u16, u16),
) -> bool {
    let Some(dangers) = dangers else {
        orders.capture(state, engineer, id);
        return true;
    };
    let Some(own) = profiles.get(engineer.type_id) else {
        return true;
    };
    let fire = dangers.fire_at(profiles, own);
    let reach = reach_of(sim, profiles, engineer);
    let Some(way) = route::find(
        sim,
        dangers,
        &fire,
        i64::from(engineer.hp),
        reach,
        engineer.cell,
        cell,
        &[],
    ) else {
        orders.capture(state, engineer, id);
        return true;
    };
    if way.lost >= ENGINEER_LOSS {
        return false;
    }
    let turn = (distance_sq(engineer.cell, cell) > ENGINEER_NEAR_CELLS * ENGINEER_NEAR_CELLS)
        .then(|| way.next_from(engineer.cell, ROUTE_NEAR))
        .flatten()
        .filter(|&turn| Some(&turn) != way.turns.last());
    match turn {
        Some(turn) => orders.move_to(state, &[engineer], turn),
        None => orders.capture(state, engineer, id),
    }
    true
}
