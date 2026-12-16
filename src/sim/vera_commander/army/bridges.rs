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
    sim.resolved_terrain()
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
    orders: &mut Orders<'_>,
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
        orders.move_to(state, &firing, post);
    }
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
    let safe = |cell: (u16, u16)| {
        !view.seen.iter().any(|enemy| {
            (enemy.kind.fights() && distance_sq(enemy.cell, cell) <= 64)
                || ((enemy.kind == Kind::Defense || !enemy.cargo.is_empty())
                    && distance_sq(enemy.cell, cell) <= 100)
        })
    };
    let frame = view.frame;
    let cut_off = state.land_reach == Some(false);
    let fog_of_war = sim.session().game_options().fog_of_war;
    follow_engineer_trips(sim, profiles, state, view, mends, log);
    // While the land army cannot reach the enemy, the broken bridges its
    // engineers cannot get to alive: the army clears the ground around the
    // one nearest its base.
    let mut blocked: Vec<(u16, u16)> = Vec::new();
    // Engineers on their way into a carrier are its repairers.
    let boarding: Vec<u64> = state.boarding.keys().copied().collect();
    let mut claimed_huts: Vec<u64> = Vec::new();
    let mut claimed_tech: Vec<u64> = Vec::new();
    let mut claimed_looks: Vec<(u16, u16)> = Vec::new();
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
                && !boarding.contains(&unit.id)
        })
        .collect();
    free_engineers.sort_by_key(|unit| (!state.hut_trips.contains_key(&unit.id), unit.id));
    for engineer in free_engineers {
        let current_trip = state.hut_trips.get(&engineer.id).map(|trip| trip.hut);
        // A broken bridge first while the land army cannot reach the enemy:
        // mending it may open the way. Else a tech building, else any broken
        // bridge (`MendBridges=`): a mended bridge opens the way to ore and
        // to the enemy.
        let mut hut_candidates: Vec<(u64, (u16, u16))> = view
            .huts
            .iter()
            .copied()
            .filter(|_| cut_off || tuning.mend_bridges)
            .filter(|hut| !claimed_huts.contains(&hut.0))
            .filter(|hut| cut_off || !blew(state, hut.1))
            .filter(|hut| !hut_given_up(state, hut.0, frame))
            .filter(|hut| safe(hut.1) && engineer_reaches(sim, profiles, engineer, hut.1, 2))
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
                    && safe(tech.1)
                    && engineer_reaches(sim, profiles, engineer, tech.1, 3)
            })
            .collect();
        tech_candidates.sort_by_key(|tech| {
            (
                current_trip != Some(tech.0),
                distance_sq(tech.1, engineer.cell),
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

        let try_fogged_trip = |state: &mut ArmyState,
                               orders: &mut Orders<'_>,
                               claimed_tech: &mut Vec<u64>,
                               claimed_huts: &mut Vec<u64>|
         -> bool {
            // Under Fog of War, a passing scout may leave the target cell after
            // an engineer already set out; move safely toward it (never issuing
            // `CaptureBuilding` on an unseen target) until the engineer sees it.
            if !fog_of_war {
                return false;
            }
            let Some(trip) = state.hut_trips.get(&engineer.id).cloned() else {
                return false;
            };
            if (trip.hut & LOOK_TRIP_TAG) != 0
                || view.sight.sees(trip.cell)
                || claimed_tech.contains(&trip.hut)
                || claimed_huts.contains(&trip.hut)
                || hut_given_up(state, trip.hut, frame)
                || !safe(trip.cell)
                || !engineer_reaches(sim, profiles, engineer, trip.cell, 3)
            {
                return false;
            }
            if engineer_moves_toward(sim, profiles, state, orders, dangers, engineer, trip.cell) {
                claimed_tech.push(trip.hut);
                claimed_huts.push(trip.hut);
                return true;
            }
            false
        };

        // A bridge that joins its home to ore goes before a tech building
        // too (`MendRoutes=`).
        if cut_off || route_hut {
            let (sent_hut, hut_blocked) =
                try_huts(state, orders, &mut claimed_huts, &mut blocked, log);
            if sent_hut || hut_blocked {
                continue;
            }
            if try_fogged_trip(state, orders, &mut claimed_tech, &mut claimed_huts) {
                continue;
            }
            if try_tech(state, orders, &mut claimed_tech, log) {
                continue;
            }
        } else {
            if try_fogged_trip(state, orders, &mut claimed_tech, &mut claimed_huts) {
                continue;
            }
            if try_tech(state, orders, &mut claimed_tech, log) {
                continue;
            }
            let (sent_hut, _) = try_huts(state, orders, &mut claimed_huts, &mut blocked, log);
            if sent_hut {
                continue;
            }
        }
        // A broken bridge on the way to the enemy whose hut it has not seen:
        // the engineer goes to look for the hut (`MendRoutes=`), tracked in
        // `hut_trips` so a stalled scout times out and shuns the target.
        let mut looks: Vec<(u16, u16)> = mends
            .look
            .iter()
            .copied()
            .filter(|&cell| {
                !claimed_looks.contains(&cell)
                    && !hut_given_up(state, look_trip_id(cell), frame)
                    && safe(cell)
                    && engineer_reaches(sim, profiles, engineer, cell, 3)
            })
            .collect();
        looks.sort_by_key(|&cell| {
            (
                current_trip != Some(look_trip_id(cell)),
                distance_sq(cell, engineer.cell),
                cell,
            )
        });
        if let Some(look) = looks.into_iter().find(|&cell| {
            let step = mends.look_step(cell);
            engineer_moves_toward(sim, profiles, state, orders, dangers, engineer, step)
        }) {
            claimed_looks.push(look);
            let trip_id = look_trip_id(look);
            if state
                .hut_trips
                .get(&engineer.id)
                .is_none_or(|trip| trip.hut != trip_id)
            {
                log.push(format!(
                    "engineer {} goes to look for the repair hut of the broken bridge at {:?}",
                    engineer.id, look
                ));
                state.hut_trips.insert(
                    engineer.id,
                    HutTrip {
                        hut: trip_id,
                        cell: look,
                        since: frame,
                        nearest: distance_sq(engineer.cell, look),
                        nearer_at: frame,
                    },
                );
            }
            continue;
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
                        let eng_repairable = if rules.ares() {
                            obj.building_type_ext().engineer_repairable(obj.repairable)
                        } else {
                            obj.repairable
                        };
                        !obj.naval && !obj.is_1x1_with_undeploy() && eng_repairable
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

/// High bit distinguishing synthetic bridge-hut scouting trips stored in
/// `ArmyState::hut_trips` / `hut_fails` from entity stable IDs.
const LOOK_TRIP_TAG: u64 = 1u64 << 63;

/// Deterministic trip/shun identifier for scouting a bridge bank at `cell`.
pub(crate) fn look_trip_id(cell: (u16, u16)) -> u64 {
    LOOK_TRIP_TAG | (u64::from(cell.0) << 16) | u64::from(cell.1)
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
    follow_trips(
        state,
        view,
        false,
        &super::reach::Mends::default(),
        |_| false,
        |_| false,
        |_, _| false,
        log,
    );
}

fn follow_engineer_trips(
    sim: &Simulation,
    profiles: &Profiles,
    state: &mut ArmyState,
    view: &View,
    mends: &super::reach::Mends,
    log: &mut Vec<String>,
) {
    let fog_of_war = sim.session().game_options().fog_of_war;
    follow_trips(
        state,
        view,
        fog_of_war,
        mends,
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
        |target_id, cell| {
            // Only consulted when the engineer is already dead/consumed under
            // Fog of War to distinguish mission success vs loss in logs.
            sim.entities()
                .get_with_hot(target_id)
                .is_some_and(|(entity, hot)| {
                    hot.is_alive()
                        && !hot.status().in_limbo()
                        && profiles.get(entity.type_ref()).is_some_and(|profile| {
                        (profile.capturable_tech
                            && !sim.house_alliances().is_allied(
                                sim.interner(),
                                view.owner,
                                entity.owner(),
                            ))
                            || (profile.bridge_hut
                                && crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(
                                    sim, cell,
                                ))
                    })
            })
        },
        log,
    );
}

fn follow_trips(
    state: &mut ArmyState,
    view: &View,
    fog_of_war: bool,
    mends: &super::reach::Mends,
    is_tech_target: impl Fn(u64) -> bool,
    is_active_repair: impl Fn(u64) -> bool,
    fog_still_open_when_gone: impl Fn(u64, (u16, u16)) -> bool,
    log: &mut Vec<String>,
) {
    let frame = view.frame;
    state
        .hut_fails
        .retain(|&(_, at)| frame.saturating_sub(at) < HUT_SHUN_FRAMES);
    for (engineer, mut trip) in std::mem::take(&mut state.hut_trips) {
        let is_look = (trip.hut & LOOK_TRIP_TAG) != 0;
        let active_look = is_look && mends.look.contains(&trip.cell);
        let active_hut = !is_look && view.huts.iter().any(|hut| hut.0 == trip.hut);
        let active_tech = !is_look && view.tech.iter().any(|tech| tech.0 == trip.hut);
        let active_repair = !is_look && !active_hut && !active_tech && is_active_repair(trip.hut);
        let is_tech =
            !is_look && (active_tech || (!active_hut && !active_repair && is_tech_target(trip.hut)));
        let is_own_building = !is_look
            && (active_repair
                || (!active_hut
                    && !is_tech
                    && view
                        .own
                        .iter()
                        .any(|b| b.id == trip.hut && b.kind.building())));
        let unit = view.own.iter().find(|unit| unit.id == engineer);
        let fogged_trip = !is_look
            && fog_of_war
            && !active_hut
            && !active_tech
            && !is_own_building
            && !view.sight.sees(trip.cell);
        let active = active_look
            || active_hut
            || active_tech
            || active_repair
            || (fogged_trip
                && (unit.is_some() || fog_still_open_when_gone(trip.hut, trip.cell)));
        let frames = frame.saturating_sub(trip.since);
        match (active, unit) {
            // Taken for other work: its way there is over.
            (_, Some(unit)) if unit.in_team || state.boarding.contains_key(&unit.id) => {}
            (false, None) => {
                if is_look {
                    log.push(format!(
                        "engineer {} looking for a repair hut at {:?} is gone, {} frames after it set out",
                        engineer, trip.cell, frames
                    ));
                } else if is_own_building {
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
                if is_look {
                    log.push(format!(
                        "engineer {} finished looking for a repair hut at {:?}",
                        engineer, trip.cell
                    ));
                } else if is_own_building {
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
                if is_look {
                    log.push(format!(
                        "engineer {} on its way to look for a repair hut at {:?} is lost, {} frames after it set out",
                        engineer, trip.cell, frames
                    ));
                } else if is_own_building {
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
                    if is_look {
                        log.push(format!(
                            "engineer {} gives up looking for a repair hut at {:?}: at {:?} it came no nearer for {} frames",
                            engineer,
                            trip.cell,
                            unit.cell,
                            frame.saturating_sub(trip.nearer_at)
                        ));
                    } else if is_own_building {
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

/// Moves `engineer` safely toward `cell` (never issuing `CaptureBuilding`),
/// returning whether a survivable way exists.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn engineer_moves_toward(
    sim: &Simulation,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    dangers: Option<&Dangers>,
    engineer: &Own,
    cell: (u16, u16),
) -> bool {
    let dest = if sim.zone_grid().is_some() {
        let Some(reach) = reach_of(sim, profiles, engineer) else {
            return false;
        };
        let Some(spot) = reach_cell(sim, reach, cell, 3) else {
            return false;
        };
        spot
    } else {
        cell
    };
    let Some(dangers) = dangers else {
        orders.move_to(state, &[engineer], dest);
        return true;
    };
    let Some(own) = profiles.get(engineer.type_id) else {
        return false;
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
        dest,
        &[],
    ) else {
        return false;
    };
    if way.lost >= ENGINEER_LOSS {
        return false;
    }
    let step = way.next_from(engineer.cell, ROUTE_NEAR).unwrap_or(dest);
    orders.move_to(state, &[engineer], step);
    true
}
