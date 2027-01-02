use super::*;

/// The enemy's worth on a bridge's deck that it starts to fire on the
/// bridge for, and the worth it keeps firing for once it fires.
const BLOW_VALUE: i64 = 1500;
const BLOW_KEEP: i64 = 500;
/// The most cells of one bridge's deck it looks through.
const DECK_MOST: usize = 96;
/// Frames it fires on one bridge before it looks at it afresh.
const BLOW_FRAMES: u32 = 600;
// An approach can consume most of the deck ambush window. Ordinary
// bridges roll against BridgeStrength on every hit, so allow a sustained salvo.
const CHANNEL_FRAMES: u32 = 2400;
/// Frames its engineers leave a bridge it broke broken, and how near that
/// bridge's deck cell a hut of it stands, in cells.
const BLOWN_FRAMES: u32 = 18000;
const BLOWN_HUT_CELLS: i32 = 16;
/// Cells about each deck cell that a way without the bridge keeps out of.
const DECK_SHUN: i32 = 3;

/// Whether `cell` is part of a bridge's deck.
pub(super) fn deck_at(sim: &Simulation, cell: (u16, u16)) -> bool {
    sim.resolved_terrain()
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .is_some_and(|cell| cell.bridge_facts.has_structural_bridge())
}

/// The deck cells joined to the deck cell `cell`: its bridge's deck.
fn deck_of(sim: &Simulation, cell: (u16, u16)) -> Vec<(u16, u16)> {
    let spans = sim.resolved_terrain().and_then(|t| t.bridge_spans());
    let bridge = spans
        .and_then(|s| s.decks(cell).next_back())
        .map(|d| d.section.span);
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
            if let Some(s) = spans
                && match bridge {
                    Some(id) => s.deck((nx, ny), id).is_none(),
                    None => !s.column((nx, ny)).is_empty(),
                }
            {
                continue;
            }
            if !deck.contains(&(nx, ny)) && deck_at(sim, (nx, ny)) {
                deck.push((nx, ny));
            }
        }
    }
    deck
}

// A high bridge has a separate deck. Only a solid low span between
// distinct water components can open a new sea route.
pub(super) fn low_span(sim: &Simulation, cell: (u16, u16)) -> bool {
    // The direction metadata survives collapse. Read the live overlay,
    // just as the damage dispatcher does for both ordinary bridge families.
    let overlay = sim.overlay_grid().and_then(|grid| grid.cell(cell.0, cell.1).overlay_id);
    standing_span(overlay)
}

fn standing_span(overlay: Option<u16>) -> bool {
    use crate::sim::bridge_state::{ordinary, ramp_repair::Family};
    overlay.is_some_and(|id| ordinary::standing(i32::from(id), Family::Low)
        || ordinary::standing(i32::from(id), Family::High))
}

#[test]
fn collapsed_wood_and_concrete_overlays_end_the_breach() {
    for (standing, collapsed) in [(80,100),(89,101),(211,231),(220,232)] {
        assert!(standing_span(Some(standing)));
        assert!(!standing_span(Some(collapsed)));
    }
    assert!(!standing_span(None));
}

fn joins_water(here: ZoneId, a: ZoneId, b: ZoneId) -> Option<ZoneId> {
    if a == ZONE_INVALID || b == ZONE_INVALID || a == b { return None; }
    if here == a { Some(b) } else if here == b { Some(a) } else { None }
}

#[test]
fn a_channel_requires_two_separate_seas_including_the_ships_own() {
    assert_eq!(joins_water(1,1,2), Some(2));
    assert_eq!(joins_water(2,1,2), Some(1));
    assert_eq!(joins_water(1,1,1), None);
    assert_eq!(joins_water(3,1,2), None);
    assert_eq!(joins_water(1,1,ZONE_INVALID), None);
}

// Take the first commander turn after each 180-frame boundary. A shorter
// fixed window can fall between every pair of turns for a slower commander.
fn channel_scan_due(frame: u32, think_frames: i32) -> bool {
    frame % 180 < think_frames.max(1) as u32
}

#[test]
fn naval_scans_cannot_miss_the_window_between_turns() {
    for interval in [1u32, 17, 30, 45, 60, 77, 180, 240] {
        for offset in 0..interval {
            for frame in (offset..1080).step_by(interval as usize) {
                let crossed = frame < interval || (frame - interval) / 180 != frame / 180;
                assert_eq!(channel_scan_due(frame, interval as i32), crossed);
            }
        }
    }
    let scans: Vec<_> = (32..540).step_by(60).filter(|&f| channel_scan_due(f, 60)).collect();
    assert_eq!(scans, [32, 212, 392]);
}

fn bridge_station(
    from: (u16, u16),
    span: (u16, u16),
    range: i32,
    safe_water: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    if distance_sq(from, span) <= range * range && safe_water(from) {
        return Some(from);
    }
    strikes::firing_water(from, span, range, |cell| {
        distance_sq(cell, span) >= 3 * 3 && safe_water(cell)
    })
}

#[test]
fn a_guarded_bridge_has_to_offer_a_safe_firing_position() {
    let span = (108, 104);
    let position = bridge_station((117, 99), span, 6, |cell| {
        cell.1 < span.1 && distance_sq(cell, (107, 104)) > 6 * 6
    }).unwrap();
    assert!(position.0 > 108);
    assert_eq!(bridge_station((117, 99), span, 6, |_| false), None);
    assert_eq!(bridge_station(position, span, 6, |_| true), Some(position));
}

// A naval passage is independent of shelling a crowded bridge deck.
// Search once per nearby fleet, then verify only the chosen span on later thinks.
fn channel(
    sim: &Simulation,
    profiles: &Profiles,
    ships: &[&Own],
    view: &View,
    goal: (u16, u16),
    current: Option<(u16, u16)>,
) -> Option<((u16, u16), u64, (u16, u16))> {
    if !sim.session().game_options().bridges_destroyable {
        return None;
    }
    let water = sim.zone_grid()?.map_for(MovementZone::Water)?;
    let mut searched = Vec::new();
    let mut best = None;
    for &ship in ships.iter().filter(|u| u.kind == Kind::Naval) {
        let Some(gun) = profiles.get(ship.type_id) else {
            continue;
        };
        if gun.underwater || !gun.hits_land || gun.bridge_blow <= 0 || !gun.hits_ground() {
            continue;
        }
        let Some(sea) = reach_at(sim, MovementZone::Water, ship.cell) else {
            continue;
        };
        if current.is_none() {
            if searched.iter().any(|&(zone, cell)| {
                zone == sea.component() && distance_sq(ship.cell, cell) < 16 * 16
            }) {
                continue;
            }
            if searched.len() >= 6 {
                break;
            }
            searched.push((sea.component(), ship.cell));
        }
        let r = gun.ground_range.clamp(1, 24);
        let center = current.unwrap_or(ship.cell);
        let scan: i16 = if current.is_some() { 0 } else { 36 };
        for dx in -scan..=scan {
            for dy in -scan..=scan {
                let at = (
                    center.0.saturating_add_signed(dx),
                    center.1.saturating_add_signed(dy),
                );
                let dist = distance_sq(ship.cell, at);
                if dist > 40 * 40 || !low_span(sim, at) {
                    continue;
                }
                for (x, y) in [(1i16, 0i16), (0, 1)] {
                    let offset = |d: i16| {
                        (
                            at.0.saturating_add_signed(x * d),
                            at.1.saturating_add_signed(y * d),
                        )
                    };
                    if !low_span(sim, offset(-1)) || !low_span(sim, offset(1)) {
                        continue;
                    }
                    let side = |d| {
                        let cell = offset(d);
                        water.zone_at(cell.0, cell.1, MovementLayer::Ground)
                    };
                    let Some(other) = joins_water(sea.component(), side(-2), side(2)) else {
                        continue;
                    };
                    let far = Reach::new(MovementZone::Water, other);
                    let opens = |cell| !reaches(sim, sea, cell, r) && reaches(sim, far, cell, r);
                    let threat = view.contacts().any(|e| {
                        e.kind == Kind::Naval
                            && water.zone_at(e.cell.0, e.cell.1, MovementLayer::Ground) == other
                            && distance_sq(e.cell, view.base_center) <= 40 * 40
                    });
                    if !threat
                        && !opens(goal)
                        && !view.seen.iter().any(|e| {
                            e.kind.building() && distance_sq(e.cell, at) <= 64 * 64 && opens(e.cell)
                        })
                    {
                        continue;
                    }
                    let safe = |cell| {
                        !strikes::shore_blocked(view, profiles, gun, ship.cell, cell)
                            && !view.contacts().any(|e| {
                                profiles.get(e.type_id).is_some_and(|p| {
                                        p.rate_vs(gun) > 0
                                        && p.ground_range > 0
                                        && distance_sq(e.cell, cell)
                                            <= p.ground_range
                                                .min(if p.underwater { 8 } else { 32 })
                                            .pow(2)
                                })
                            })
                    };
                    // The same shore batteries that would drive a ship
                    // off station must also veto the approach. Look along
                    // the bank for an oblique shot if the center is covered.
                    let Some(pos) = bridge_station(ship.cell, at, r, |c| {
                        water.zone_at(c.0, c.1, MovementLayer::Ground) == sea.component()
                            && safe(c)
                    }) else {
                        continue;
                    };
                    let key = (!threat, ship.cell != pos, dist, at, ship.id, pos);
                    best = Some(best.map_or(key, |old| std::cmp::min(old, key)));
                }
            }
        }
    }
    best.map(|(_, _, _, at, id, pos)| (at, id, pos))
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
    orders: &mut Orders<'_>,
    dangers: Option<&Dangers>,
    home_reach: Option<Reach>,
    enemy_home: Option<(u16, u16)>,
    units: &[&Own],
    tuning: &BrainTuning,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    let loaded_decks = tuning.blow_bridges;
    state
        .blown
        .retain(|&(_, at)| frame.saturating_sub(at) < BLOWN_FRAMES);
    if let Some((cell, from)) = state.blowing {
        if !low_span(sim, cell) && (!loaded_decks || !deck_at(sim, cell)) {
            log.push(format!(
                "the bridge at {:?} fell under its fire after {} frames",
                cell,
                frame.saturating_sub(from)
            ));
            state.blown.push((cell, frame));
            state.blowing = None;
        }
    }
    // The enemy on each deck: the deck, its worth and where it stands.
    type Loaded = (Vec<(u16, u16)>, i64, Vec<(u16, u16)>);
    let mut bridges: Vec<Loaded> = Vec::new();
    for enemy in view
        .seen
        .iter()
        .filter(|enemy| loaded_decks && enemy.on_bridge && enemy.kind.fights())
    {
        let Some(profile) = profiles.get(enemy.type_id) else {
            continue;
        };
        let worth = profile.value(enemy.hp);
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
    let channel = if bridges.is_empty() && (state.blowing.is_some() || channel_scan_due(frame, tuning.think_frames)) {
        channel(sim, profiles, units, view, to, state.blowing.map(|b| b.0))
    } else {
        None
    };
    // A fleet can be opening a channel even when deck attacks are enabled.
    let budget = if channel.is_some() { CHANNEL_FRAMES } else { BLOW_FRAMES };
    if state.blowing.is_some_and(|(_, from)| frame.saturating_sub(from) > budget) {
        stop_blowing(state, frame, "its time is up", log);
        if channel.is_some() {
            cease_fire(state, orders, units, &[]);
            return;
        }
    }
    if let Some((cell, _, _)) = channel {
        bridges.push((deck_of(sim, cell), 0, vec![cell]));
    }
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
        let passage = channel.map(|c| c.0).filter(|at| deck.contains(at));
        if let Some(at) = passage
            && (view
                .own
                .iter()
                .any(|u| u.kind != Kind::Naval && distance_sq(u.cell, at) <= 16)
                || view.allies.iter().any(|u| distance_sq(u.cell, at) <= 16))
        {
            continue;
        }
        if passage.is_none()
            && worth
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
        let Some(target) = passage.or(firing).or_else(|| {
            deck.iter()
                .copied()
                .min_by_key(|&cell| (distance_sq(cell, middle), cell))
        }) else {
            continue;
        };
        if let Some((at, id, pos)) = channel {
            let Some(ship) = units.iter().copied().find(|u| u.id == id) else {
                continue;
            };
            if !spare_bridge(sim, dangers, reach, view.base_center, to, &deck) {
                continue;
            }
            state.blowing.get_or_insert((at, frame));
            if ship.cell != pos {
                cease_fire(state, orders, units, &[]);
                orders.move_to_exact(state, ship, pos);
            } else {
                cease_fire(state, orders, units, &[ship]);
                orders.fire_at_cell(state, &[ship], at);
            }
            orders.hold(id);
            return;
        }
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
        for ship in shooters.iter().filter(|u| u.kind == Kind::Naval) {
            orders.hold(ship.id);
        }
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
fn cease_fire(state: &mut ArmyState, orders: &mut Orders<'_>, units: &[&Own], keep: &[&Own]) {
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
        for unit in &firing {
            if unit.kind == Kind::Naval {
                orders.push([Command::Stop { entity_id: unit.id }]);
                state.orders.remove(&unit.id);
            } else {
                orders.move_to(state, &[*unit], post);
            }
        }
    }
}

/// Apply the same safety and retry policy before buying the engineer and
/// when assigning the repair. The caller checks reach from the actual origin.
pub(crate) fn usable_hut(
    view: &View,
    state: &ArmyState,
    tuning: &BrainTuning,
    id: u64,
    cell: (u16, u16),
) -> bool {
    let cut_off = state.land_reach == Some(false);
    (cut_off || tuning.mend_bridges && !blew(state, cell))
        && !hut_given_up(state, id, view.frame)
        && super::super::safe_for_engineer(view, tuning.next_gen, cell)
}

/// Whether `engineer` can reach within `radius` cells of `cell` on the map's
/// zone grid (always true when no zone grid is loaded, as in bare tests).
fn engineer_reaches(
    sim: &Simulation,
    profiles: &Profiles,
    engineer: &Own,
    cell: (u16, u16),
    radius: i32,
) -> bool {
    if sim.zone_grid().is_none() {
        return true;
    }
    unit_reaches(sim, profiles, engineer, cell, radius)
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn engineers(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    dangers: Option<&Dangers>,
    home_reach: Option<Reach>,
    mends: &super::reach::Mends,
    log: &mut Vec<String>,
) {
    let safe = |cell| super::super::safe_for_engineer(view, tuning.next_gen, cell);
    let frame = view.frame;
    let cut_off = state.land_reach == Some(false);
    if tuning.next_gen {
        for (&id, trip) in &state.hut_trips {
            if view.unit(id).is_some_and(|u| !u.in_team && !u.docked && u.kind == Kind::Engineer)
                && !state.boarding.contains_key(&id)
                && view.contact(trip.hut).is_some_and(|e|
                    view.enemies.contains(&e.owner) && profiles.get(e.type_id).is_some_and(|p| p.tech_site == Some(TechSite::Outpost)))
            {
                orders.push([Command::Stop { entity_id: id }]);
            }
        }
    }
    follow_engineer_trips(sim, profiles, state, view, log);
    // While the land army cannot reach the enemy, the broken bridges its
    // engineers cannot get to alive: the army clears the ground around the
    // one nearest its base.
    let mut blocked: Vec<(u16, u16)> = Vec::new();
    // Engineers on their way into a carrier are its repairers.
    let boarding: Vec<u64> = state.boarding.keys().copied().collect();
    let mut claimed_huts: Vec<u64> = Vec::new();
    // The passenger can step ashore and start a capture on this very turn.
    let mut claimed_tech: Vec<u64> = state.tech_ride.iter().filter(|r| !r.returning).map(|r| r.target)
        .chain(state.hut_trips.iter().filter(|(id, _)| orders.held(**id)).map(|(_, t)| t.hut))
        .collect();
    let mut claimed_repairs: Vec<u64> = Vec::new();
    // Engineers already mid-trip keep first pick so two engineers do not swap
    // targets mid-walk when another spawns.
    let mut free_engineers: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| {
            unit.kind == Kind::Engineer
                && !unit.in_team
                && !unit.docked
                && !orders.held(unit.id)
                && !boarding.contains(&unit.id)
        })
        .collect();
    free_engineers.sort_by_key(|unit| (!state.hut_trips.contains_key(&unit.id), unit.id));
    for engineer in free_engineers {
        let current_trip = state.hut_trips.get(&engineer.id).map(|trip| trip.hut).or_else(|| {
            // An engineer just unloaded at a tech site may already have a
            // capture order before the walking trip has been registered.
            state.orders.get(&engineer.id).filter(|o| tuning.next_gen && o.kind == CAPTURE
                && frame.saturating_sub(o.frame) < 180).map(|o| o.target)
        });
        // A broken bridge first while the land army cannot reach the enemy:
        // mending it may open the way. Else a tech building, else any broken
        // bridge (`MendBridges=`): a mended bridge opens the way to ore and
        // to the enemy.
        let mut hut_candidates: Vec<(u64, (u16, u16))> = view
            .huts
            .iter()
            .copied()
            .filter(|hut| !claimed_huts.contains(&hut.0))
            .filter(|hut| usable_hut(view, state, tuning, hut.0, hut.1))
            .filter(|hut| !tuning.next_gen || !tuning.mend_routes || current_trip==Some(hut.0)
                || mends.worthwhile(sim, view, profiles, hut.0))
            .filter(|hut| engineer_reaches(sim, profiles, engineer, hut.1, 2))
            .collect();
        // The bridge that opens the most first (`MendRoutes=`): the way to
        // the enemy, then a way to ore.
        hut_candidates.sort_by_key(|hut| {
            (
                current_trip != Some(hut.0),
                mends.rank(hut.0),
                distance_sq(hut.1, engineer.cell),
                hut.0,
            )
        });
        let route_hut = hut_candidates
            .iter()
            .any(|hut| mends.rank(hut.0) < 2);
        let mut tech_candidates: Vec<(u64, (u16, u16))> = view
            .tech
            .iter()
            .copied()
            .filter(|tech| {
                !claimed_tech.contains(&tech.0)
                    && !hut_given_up(state, tech.0, frame)
                    && (safe(tech.1)
                        // A passing aircraft must not send a committed
                        // engineer back to a different bridge at the door.
                        || tuning.next_gen && current_trip == Some(tech.0)
                            && distance_sq(engineer.cell, tech.1) <= 12 * 12
                            && !view.contacts().any(|e| e.kind != Kind::Air
                                && (e.kind.fights() || e.kind == Kind::Defense || !e.cargo.is_empty())
                                && distance_sq(e.cell, tech.1) <= 100))
                    && tech_rides::can_walk_to_site(sim, profiles, engineer, tech.1)
            })
            .collect();
        tech_candidates.sort_by_cached_key(|tech| {
            let distance = distance_sq(tech.1, engineer.cell);
            (
                current_trip != Some(tech.0),
                !(tuning.next_gen && super::super::prefers_tech_power(
                    sim, rules, view.owner, tech.0, distance,
                )),
                tuning.next_gen && view.contact(tech.0).is_some_and(|o| view.enemies.contains(&o.owner)),
                distance,
                tech.0,
            )
        });

        let try_huts = |state: &mut ArmyState,
                        orders: &mut Orders<'_>,
                        claimed_huts: &mut Vec<u64>,
                        blocked: &mut Vec<(u16, u16)>,
                        log: &mut Vec<String>|
         -> (bool, bool) {
            let mut first_blocked_hut: Option<(u16, u16)> = None;
            for &(id, cell) in &hut_candidates {
                if engineer_goes(sim, profiles, state, orders, dangers, engineer, id, cell) {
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
                    claimed_huts.push(id);
                    return (true, false);
                } else if cut_off && first_blocked_hut.is_none() {
                    first_blocked_hut = Some(cell);
                }
            }
            if let Some(cell) = first_blocked_hut {
                blocked.push(cell);
                return (false, true);
            }
            (false, false)
        };
        let try_tech = |state: &mut ArmyState,
                        orders: &mut Orders<'_>,
                        claimed_tech: &mut Vec<u64>,
                        log: &mut Vec<String>|
         -> bool {
            for &(id, cell) in &tech_candidates {
                if engineer_goes(sim, profiles, state, orders, dangers, engineer, id, cell) {
                    if state
                        .hut_trips
                        .get(&engineer.id)
                        .is_none_or(|trip| trip.hut != id)
                    {
                        log.push(format!(
                            "engineer {} goes to capture the tech building at {:?} from {:?}",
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
                    claimed_tech.push(id);
                    return true;
                }
            }
            false
        };

        // Stay on a reachable power capture. Its entrance can open while
        // this engineer is approaching a bridge on the same route.
        let completing = tuning.next_gen && tech_candidates.first().is_some_and(|&(id, cell)| {
            let d = distance_sq(engineer.cell,cell);
            (Some(id) == current_trip && d <= 12*12)
                || super::super::prefers_tech_power(sim,rules,view.owner,id,d)
        });
        if !completing && (cut_off || route_hut) {
            let (sent_hut, hut_blocked) =
                try_huts(state, orders, &mut claimed_huts, &mut blocked, log);
            if sent_hut || hut_blocked {
                continue;
            }
            if try_tech(state, orders, &mut claimed_tech, log) {
                continue;
            }
        } else {
            if try_tech(state, orders, &mut claimed_tech, log) {
                continue;
            }
            let (sent_hut, _) = try_huts(state, orders, &mut claimed_huts, &mut blocked, log);
            if sent_hut {
                continue;
            }
        }
        // Fallback 1: repair a severely damaged valuable own building instead
        // of leaving a surplus engineer standing idle.
        let mut repair_candidates: Vec<(i32, u64, (u16, u16))> = view
            .own
            .iter()
            .filter(|b| b.kind.building() && !claimed_repairs.contains(&b.id))
            .filter(|b| !hut_given_up(state, b.id, frame))
            .filter(|b| safe(b.cell) && engineer_reaches(sim, profiles, engineer, b.cell, 3))
            .filter_map(|b| {
                let profile = profiles.get(b.type_id)?;
                if profile.capturable_tech
                    || profile.hp <= 0
                    || profile.cost < 500
                    || b.hp * 2 > profile.hp
                {
                    return None;
                }
                let repairable = sim
                    .interner()
                    .object_type(b.type_id, rules)
                    .is_some_and(|obj| {
                        !obj.naval
                            && !obj.is_1x1_with_undeploy()
                            && obj.is_engineer_repairable(rules.ares())
                    });
                repairable.then_some((profile.cost, b.id, b.cell))
            })
            .collect();
        repair_candidates.sort_by_key(|&(cost, id, cell)| {
            (
                current_trip != Some(id),
                std::cmp::Reverse(cost),
                distance_sq(cell, engineer.cell),
                id,
            )
        });
        let mut sent_repair = false;
        for (_, id, cell) in repair_candidates {
            if engineer_goes(sim, profiles, state, orders, dangers, engineer, id, cell) {
                if state
                    .hut_trips
                    .get(&engineer.id)
                    .is_none_or(|trip| trip.hut != id)
                {
                    log.push(format!(
                        "engineer {} goes to repair the building at {:?} from {:?}",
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
                claimed_repairs.push(id);
                sent_repair = true;
                break;
            }
        }
        if sent_repair {
            continue;
        }
        let had_trip = state.hut_trips.remove(&engineer.id).is_some();
        if had_trip {
            state.orders.remove(&engineer.id);
        }
        // Fallback 2: recall stranded surplus engineers back near base where
        // they stay safe and within boarding reach of empty Repair IFVs.
        let mut recalled = false;
        if distance_sq(engineer.cell, view.base_center) > 12 * 12 {
            let home = if sim.zone_grid().is_some() {
                reach_of(sim, profiles, engineer)
                    .and_then(|reach| reach_cell(sim, reach, view.base_center, 6))
            } else {
                Some(view.base_center)
            };
            if let Some(home) = home
                && distance_sq(engineer.cell, home) > 6 * 6
            {
                if let Some(dangers) = dangers {
                    if let Some(own) = profiles.get(engineer.type_id) {
                        let fire = dangers.fire_at(profiles, own);
                        let reach = reach_of(sim, profiles, engineer);
                        if let Some(way) = route::find(
                            sim,
                            dangers,
                            &fire,
                            i64::from(engineer.hp),
                            reach,
                            engineer.cell,
                            home,
                            &[],
                        ) && way.lost < ENGINEER_LOSS
                        {
                            let step = way
                                .next_from(engineer.cell, ROUTE_NEAR)
                                .unwrap_or(home);
                            orders.move_to(state, &[engineer], step);
                            recalled = true;
                        }
                    }
                } else {
                    orders.move_to(state, &[engineer], home);
                    recalled = true;
                }
            }
        }
        // If a near-base engineer just lost or gave up its capture/repair trip
        // while still executing a stale Capture mission, halt it cleanly.
        if !recalled
            && engineer.mission == Some(crate::sim::mission::MissionType::Capture)
        {
            orders.move_to(state, &[engineer], engineer.cell);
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

/// Frames an engineer on its way to a bridge repair hut or tech building may
/// come no nearer to it before it gives that building up, and frames its
/// engineers then leave that building.
pub(super) const HUT_STALL_FRAMES: u32 = 1800;
pub(super) const HUT_SHUN_FRAMES: u32 = 9000;

/// Ends its engineers' ways to bridge repair huts (and tech buildings) that
/// are over: the bridge is whole again / building captured, the engineer is
/// gone, or it came no nearer for [`HUT_STALL_FRAMES`].
#[cfg(all(test, tests_sim_commander))]
pub(super) fn follow_hut_trips(state: &mut ArmyState, view: &View, log: &mut Vec<String>) {
    follow_trips(state, view, |_| false, |_| false, log);
}

fn follow_engineer_trips(
    sim: &Simulation,
    profiles: &Profiles,
    state: &mut ArmyState,
    view: &View,
    log: &mut Vec<String>,
) {
    follow_trips(
        state,
        view,
        |target_id| {
            sim.entities()
                .get(target_id)
                .and_then(|entity| profiles.get(entity.type_ref()))
                .is_some_and(|profile| profile.capturable_tech && !profile.bridge_hut)
        },
        |target_id| {
            view.own.iter().any(|b| {
                b.id == target_id
                    && b.kind.building()
                    && profiles.get(b.type_id).is_some_and(|p| {
                        !p.capturable_tech && p.hp > 0 && p.cost >= 500 && b.hp * 2 <= p.hp
                    })
            })
        },
        log,
    );
}

fn follow_trips(
    state: &mut ArmyState,
    view: &View,
    is_tech_target: impl Fn(u64) -> bool,
    is_active_repair: impl Fn(u64) -> bool,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    state
        .hut_fails
        .retain(|&(_, at)| frame.saturating_sub(at) < HUT_SHUN_FRAMES);
    for (engineer, mut trip) in std::mem::take(&mut state.hut_trips) {
        // Older saves can have a trip to scout an empty bridge bank.
        if trip.hut & (1u64 << 63) != 0 {
            state.orders.remove(&engineer);
            continue;
        }
        let active_hut = view.huts.iter().any(|hut| hut.0 == trip.hut);
        let active_tech = view.tech.iter().any(|tech| tech.0 == trip.hut);
        let active_repair = !active_hut && !active_tech && is_active_repair(trip.hut);
        let is_tech = active_tech || (!active_hut && !active_repair && is_tech_target(trip.hut));
        let is_own_building = active_repair
            || (!active_hut
                && !is_tech
                && view
                    .own
                    .iter()
                    .any(|b| b.id == trip.hut && b.kind.building()));
        let unit = view.unit(engineer);
        let active = active_hut || active_tech || active_repair;
        let frames = frame.saturating_sub(trip.since);
        match (active, unit) {
            // Taken for other work: its way there is over.
            (_, Some(unit)) if unit.in_team || state.boarding.contains_key(&unit.id) => {}
            (false, None) => {
                if is_own_building {
                    log.push(format!(
                        "engineer {} repaired the building at {:?}, {} frames after it set out",
                        engineer, trip.cell, frames
                    ));
                } else if is_tech {
                    log.push(format!(
                        "engineer {} captured the tech building at {:?}, {} frames after it set out",
                        engineer, trip.cell, frames
                    ));
                } else {
                    log.push(format!(
                        "engineer {} mended the bridge at the hut at {:?}, {} frames after it set out",
                        engineer, trip.cell, frames
                    ));
                }
            }
            (false, Some(_)) => {
                state.orders.remove(&engineer);
                if is_own_building {
                    log.push(format!(
                        "the building at {:?} no longer needs engineer {}",
                        trip.cell, engineer
                    ));
                } else if is_tech {
                    log.push(format!(
                        "the tech building at {:?} is no longer open before engineer {} got there",
                        trip.cell, engineer
                    ));
                } else {
                    log.push(format!(
                        "the bridge at the hut at {:?} is whole again before engineer {} got there",
                        trip.cell, engineer
                    ));
                }
            }
            (true, None) => {
                if is_own_building {
                    log.push(format!(
                        "engineer {} on its way to repair at {:?} is lost, {} frames after it set out",
                        engineer, trip.cell, frames
                    ));
                } else if is_tech {
                    log.push(format!(
                        "engineer {} on its way to the tech building at {:?} is lost, {} frames after it set out",
                        engineer, trip.cell, frames
                    ));
                } else {
                    log.push(format!(
                        "engineer {} on its way to the hut at {:?} is lost, {} frames after it set out",
                        engineer, trip.cell, frames
                    ));
                }
            }
            (true, Some(unit)) => {
                let near = distance_sq(unit.cell, trip.cell);
                if near < trip.nearest {
                    trip.nearest = near;
                    trip.nearer_at = frame;
                }
                if frame.saturating_sub(trip.nearer_at) > HUT_STALL_FRAMES {
                    state.orders.remove(&engineer);
                    if is_own_building {
                        log.push(format!(
                            "engineer {} gives up repairing at {:?}: at {:?} it came no nearer for {} frames",
                            engineer,
                            trip.cell,
                            unit.cell,
                            frame.saturating_sub(trip.nearer_at)
                        ));
                    } else if is_tech {
                        log.push(format!(
                            "engineer {} gives up the tech building at {:?}: at {:?} it came no nearer for {} frames",
                            engineer,
                            trip.cell,
                            unit.cell,
                            frame.saturating_sub(trip.nearer_at)
                        ));
                    } else {
                        log.push(format!(
                            "engineer {} gives up the hut at {:?}: at {:?} it came no nearer for {} frames",
                            engineer,
                            trip.cell,
                            unit.cell,
                            frame.saturating_sub(trip.nearer_at)
                        ));
                    }
                    state.hut_fails.push((trip.hut, frame));
                } else {
                    state.hut_trips.insert(engineer, trip);
                }
            }
        }
    }
}

/// Whether its engineers leave the bridge repair hut or tech building `hut` a
/// while: one gave it up lately ([`follow_hut_trips`]).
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
    orders: &mut Orders<'_>,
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
        return false;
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

// The passenger is absent from the army view while in transit. The convoy
// still reserves the building until it abandons the trip or unloads.
fn pursuing_capture(sim: &Simulation, profiles: &Profiles, view: &View, state: &ArmyState, site: &Seen) -> bool {
    state
        .tech_ride
        .is_some_and(|ride| !ride.returning && ride.target == site.id)
        || state.hut_trips.values().any(|trip| trip.hut == site.id)
        || view.own.iter().any(|u| {
            if u.kind != Kind::Engineer || u.in_team || u.docked {
                return false;
            }
            if let Some(order) = state.orders.get(&u.id).filter(|order| order.kind == CAPTURE) {
                return order.target == site.id;
            }
            !state.boarding.contains_key(&u.id)
                && !state.hut_trips.contains_key(&u.id)
                && !insertion::reserved(state,u.id)
                && state.tech_ride.is_none_or(|r| r.engineer != u.id)
                && distance_sq(u.cell,site.cell) <= 12*12
                && tech_rides::can_walk_to_site(sim,profiles,u,site.cell)
        })
}

/// A distant gun must not detonate a building on nearby friendly units.
/// Apply this check both to new targets and to missions already in flight.
pub(super) fn spare_site(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, state: &ArmyState, site: &Seen,
) -> bool {
    let Some(role) = profiles.get(site.type_id).and_then(|p|p.tech_site) else {return false};
    if role == TechSite::Support && pursuing_capture(sim,profiles,view,state,site) {
        return true;
    }
    let blast = sim.interner().object_type(site.type_id,rules)
        .filter(|ty|ty.explodes)
        .and_then(|ty|ty.death_weapon.as_deref())
        .and_then(|name|rules.weapon(name))
        .and_then(|weapon|rules.weapon_warhead(weapon))
        .map_or(0,|wh|wh.cell_spread_f64.clamp(0.0,64.0).ceil() as i32);
    blast > 0 && (view.own.iter().any(|u| !u.airborne && distance_sq(u.cell,site.cell)<=blast*blast)
        || view.allies.iter().any(|u|distance_sq(u.cell,site.cell)<=blast*blast))
}

/// An earlier attack can continue between salvos even without a new order.
/// Check after engineers have picked their sites, including trips begun now.
pub(super) fn protect_recapture(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, state: &mut ArmyState, orders: &mut Orders<'_>,
) {
    let protected: BTreeSet<_> = view.seen.iter()
        .filter(|site| spare_site(sim,rules,view,profiles,state,site))
        .map(|site| site.id)
        .collect();
    if protected.is_empty() {
        return;
    }
    for unit in view.army() {
        if !unit.docked && !(unit.airborne && (orders.held(unit.id) || !unit.ammo_full))
            && state.orders.get(&unit.id)
            .is_some_and(|order| matches!(order.kind, ATTACK | STRIKE_ATTACK) && protected.contains(&order.target))
        {
            orders.push([Command::Stop { entity_id: unit.id }]);
            state.orders.remove(&unit.id);
        }
    }
}

pub(super) fn deny_enemy_tech(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, state: &mut ArmyState, orders: &mut Orders<'_>,
) {
    for site in view.contacts().filter(|e| !e.invulnerable && view.enemies.contains(&e.owner)) {
        let Some(target) = profiles.get(site.type_id) else { continue };
        let Some(role) = target.tech_site else { continue };
        let outpost = role == TechSite::Outpost;
        if spare_site(sim,rules,view,profiles,state,site) {continue;}
        let defended = view.contacts().any(|e| (e.kind.fights() || e.kind == Kind::Defense)
            && distance_sq(e.cell, site.cell) <= 64
            && profiles.get(e.type_id).is_some_and(|p| p.hits_ground()));
        // A reachable engineer can still walk to an unguarded site. Without
        // one, do not require a failed capture before returning fire.
        let continuing = |u: &Own| state.orders.get(&u.id)
            .is_some_and(|o| o.kind == ATTACK && o.target == site.id);
        let can_send = || view.own.iter().any(|u| u.kind == Kind::Engineer
            && !u.in_team && !u.docked && !orders.held(u.id)
            && !state.boarding.contains_key(&u.id) && !state.hut_trips.contains_key(&u.id)
            && !insertion::reserved(state,u.id) && state.tech_ride.is_none_or(|r| r.engineer != u.id)
            && u.mission != Some(MissionType::Capture)
            && distance_sq(u.cell,site.cell) <= 30*30
            && tech_rides::can_walk_to_site(sim, profiles, u, site.cell));
        let start = outpost || hut_given_up(state, site.id, view.frame) || defended || !can_send();

        let mut candidates: Vec<_> = view.army().filter(|u| (start && u.mission != Some(MissionType::Attack)) || continuing(u)).collect();
        candidates.sort_by_key(|u| (!continuing(u), u.kind != Kind::Naval, u.id));
        for u in candidates {
            // An attack under way keeps its guns: a site it passes can wait.
            if u.docked || orders.held(u.id) || u.in_team || insertion::reserved(state,u.id)
                || out_with_attack(state, u.id)
                || state.boarding.values().any(|&(car,_)|car==u.id)
                || state.boarding.contains_key(&u.id) || tech_rides::committed_to_trip(view,state,u)
                || !matches!(u.kind, Kind::Naval | Kind::Vehicle | Kind::Infantry) {
                continue;
            }
            let Some(gun) = fighting_profile(profiles,u) else { continue };
            let d = distance_sq(u.cell, site.cell);
            let damage = objective::damage_in_reach(sim,u,gun,site,target,d);
            if gun.flies || gun.repairs() || damage <= 0
                || view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|p|
                    p.rate_vs(gun) > 0 && distance_sq(u.cell, e.cell) <= (p.ground_range.clamp(0, 64) + 2).pow(2)))
            { continue; }
            if !orders.needs_fire(site) {break;}
            orders.attack(state, &[u], site);
            orders.hold(u.id);
            orders.assign_damage(site,damage);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn recapture_and_denial_use_the_benefits_of_renamed_sites() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use super::tests::{engineer_at, huts_view};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=RIG\n1=WORKSHOP\n2=CLINIC\n3=STRIP\n4=PORT\n5=CAOILD\n6=HOME\n7=HUT\n8=AASHOP\n9=BLAST\n[BLAST]\nCapturable=yes\nNeedsEngineer=yes\nProduceCashAmount=20\nExplodes=yes\nDeathWeapon=Boom\n[Boom]\nDamage=600\nWarhead=Splash\n[Splash]\nCellSpread=4\n\
         [RIG]\nCapturable=yes\nNeedsEngineer=yes\nProduceCashAmount=20\n\
         [WORKSHOP]\nCapturable=yes\nNeedsEngineer=yes\nUnitsGainSelfHeal=1\n\
         [CLINIC]\nCapturable=yes\nNeedsEngineer=yes\nInfantryGainSelfHeal=1\n\
         [STRIP]\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon2=Drop\n\
         [AASHOP]\nCapturable=yes\nNeedsEngineer=yes\nUnitRepair=yes\nPrimary=AirGun\n\
         [AirGun]\nRange=8\nDamage=60\nROF=20\nWarhead=AP\nProjectile=Flak\n\
         [Flak]\nAA=yes\nAG=no\n\
         [PORT]\nCapturable=yes\nNeedsEngineer=yes\nUnitRepair=yes\nPrimary=Gun\n\
         [CAOILD]\nCapturable=yes\nNeedsEngineer=yes\n\
         [HOME]\nCapturable=yes\nUnitRepair=yes\nPrimary=Gun\n\
         [HUT]\nCapturable=yes\nNeedsEngineer=yes\nBridgeRepairHut=yes\nProduceCashAmount=5\n\
         [SuperWeaponTypes]\n0=Drop\n[Drop]\nType=ParaDrop\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nStrength=400\nSpeed=6\nPrimary=Gun\n\
         [Gun]\nRange=8\nDamage=60\nROF=20\nWarhead=AP\n\
         [Warheads]\n0=AP\n1=Splash\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 5, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let key = |name| sim.interner().get(name).unwrap();
    let role = |name| profiles.get(key(name)).unwrap().tech_site;
    for name in ["RIG", "WORKSHOP", "CLINIC", "STRIP", "AASHOP"] {
        assert_eq!(role(name), Some(TechSite::Support), "{name}");
    }
    assert_eq!(role("PORT"), Some(TechSite::Outpost));
    for name in ["CAOILD", "HOME", "HUT"] {
        assert_eq!(role(name), None, "{name}");
    }

    let tank = Own {
        type_id: key("TANK"),
        kind: Kind::Vehicle,
        category: crate::map::entities::EntityCategory::Unit,
        ..engineer_at(1, (12, 10))
    };
    let mut view = huts_view(300, vec![tank], vec![]);
    let enemy = key("Americans");
    view.enemies.push(enemy);
    view.seen.push(Seen {
        id: 3, owner: enemy, type_id: key("RIG"), kind: Kind::Building,
        cell: (18, 10), hp: 500, on_bridge: false, cargo: vec![], invulnerable: false,
    });
    let mut state = ArmyState::default();
    // No available engineer and no earlier failed capture. Both guns can
    // contribute, including the one next to the building.
    view.own.push(Own {id:4,cell:(16,10),..view.own[0].clone()});
    view.seen[0].hp=5000;
    let mut orders = Orders::new(view.owner, 300, 300);
    deny_enemy_tech(&sim, &rules, &view, &profiles, &mut state, &mut orders);
    assert_eq!(state.orders[&1].target, 3);
    assert_eq!(state.orders[&4].target, 3);
    let mut marching = ArmyState {
        mode: Mode::Advance,
        ..Default::default()
    };
    marching.wave.push(1);
    let mut orders = Orders::new(view.owner, 300, 300);
    deny_enemy_tech(&sim, &rules, &view, &profiles, &mut marching, &mut orders);
    assert!(!orders.held(1), "the wave keeps its tank");
    assert!(orders.held(4));
    let mut dangerous=ArmyState::default();
    view.seen[0].type_id=key("BLAST");
    let mut salvo=Orders::new(view.owner,300,300);
    deny_enemy_tech(&sim,&rules,&view,&profiles,&mut dangerous,&mut salvo);
    assert!(!salvo.held(1) && !salvo.held(4));
    view.own[1].cell=(5,10);
    deny_enemy_tech(&sim,&rules,&view,&profiles,&mut dangerous,&mut salvo);
    assert!(salvo.held(1) && !salvo.held(4));
    view.own[1].cell=(16,10);
    view.seen[0].type_id=key("RIG");
    // The engineer may be inside a transport and absent from the visible army.
    state.tech_ride = Some(crate::sim::commander_state::TechRide {
        carrier: 12,
        engineer: 2,
        target: 3,
        since: 300,
        loaded: true,
        returning: false,
    });
    state.orders.get_mut(&4).unwrap().kind=STRIKE_ATTACK;
    assert!(spare_site(&sim,&rules,&view,&profiles,&state,&view.seen[0]));
    let mut aboard = Orders::new(view.owner, 301, 301);
    protect_recapture(&sim, &rules, &view, &profiles, &mut state, &mut aboard);
    assert!(!state.orders.contains_key(&1) && !state.orders.contains_key(&4));
    assert!(aboard.groups().iter().flatten().any(|o|matches!(o.payload, Command::Stop {entity_id:4})));
    assert!(aboard.into_groups().into_iter().flatten().any(|order|
        matches!(order.payload, Command::Stop { entity_id: 1 })
    ));
    let mut reserved = Orders::new(view.owner, 302, 302);
    deny_enemy_tech(&sim, &rules, &view, &profiles, &mut state, &mut reserved);
    assert!(!state.orders.contains_key(&1));
    state.tech_ride.as_mut().unwrap().returning = true;
    deny_enemy_tech(&sim, &rules, &view, &profiles, &mut state, &mut reserved);
    assert_eq!(state.orders[&1].target, 3);
    state.tech_ride = None;
    view.own.push(Own {type_id:key("TANK"), ..engineer_at(2, (17, 10))});
    let mut orders = Orders::new(view.owner, 303, 303);
    protect_recapture(&sim, &rules, &view, &profiles, &mut state, &mut orders);
    assert!(!state.orders.contains_key(&1));
    assert!(orders.into_groups().into_iter().flatten().any(|order|
        matches!(order.payload, Command::Stop { entity_id: 1 })
    ));
}
