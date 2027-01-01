use super::*;
use crate::sim::vera_commander::production::buildable;

fn needs_ferry(p: &Profile) -> bool {
    p.speed > 0 && !p.flies && !super::super::production::crosses_water(p)
}

/// Whether unit `id` rides in `transport`.
fn aboard(sim: &Simulation, id: u64, transport: u64) -> bool {
    sim.entities()
        .get(id)
        .is_some_and(|entity| entity.passenger_role().inside_transport_id() == Some(transport))
}

// A crew can change both the weapon and the set of valid targets.
fn can_raid(profiles: &Profiles, unit: &Own, target: Option<&Profile>) -> bool {
    let usable = |p: &Profile| {
        !p.repairs() && p.hits_ground() && target.is_none_or(|b| p.rate_vs(b) > 0)
    };
    fighting_profile(profiles, unit).is_some_and(usable)
        || (profiles.get(unit.type_id).is_some_and(|p| p.open_topped && !p.gunner)
            && unit.cargo.iter().any(|&rider| {
                profiles.part(Part::Rider(unit.type_id, rider)).is_some_and(usable)
            }))
}

/// Landing can take several thinks. Hand each combat vehicle to the
/// existing raid as soon as it appears on the far shore, before service
/// runs and before the empty transport forgets its passenger IDs.
pub(in super::super) fn receive_landing(
    sim: &Simulation, view: &View, profiles: &Profiles, state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    // A warp spends several decisions on the source shore. The delay
    // field remembers a past obstruction, not whether this warp is live.
    state.raiders.retain(|&id, _| {
        if sim.entities().get(id).is_some_and(|e| e.chrono_warp_latch() || e.is_warping_in()) {
            orders.jobs.claim(id, jobs::Job::Raid);
            orders.hold(id);
            return true;
        }
        view.unit(id).is_some_and(|u| {
            u.kind == Kind::Infantry || (u.kind == Kind::Vehicle && !u.docked && !u.in_team && u.hp > 0
                && !near_base(view, u.cell) && can_raid(profiles, u, None))
        })
    });
    let (Some(at), Some(target)) = (state.landing, state.landing_target) else {
        return;
    };
    for trip in &mut state.trips {
        if trip.leg != Leg::Landing {
            continue;
        }
        trip.passengers.retain(|&id| {
            let Some(u) = view.unit(id) else { return true };
            if u.kind != Kind::Vehicle || u.in_team || u.docked || u.hp <= 0
                || aboard(sim, id, trip.transport) || near_base(view, u.cell)
                || distance_sq(at, u.cell) > 8 * 8
                || !can_raid(profiles, u, None)
            {
                return true;
            }
            state.raiders.entry(id).or_insert(target);
            false
        });
    }
}

fn departure(
    tuning: &BrainTuning,
    value: i64,
    all_ready: bool,
    boarding: bool,
    waited: u32,
) -> bool {
    let full = i64::from(tuning.min_attack_value);
    if !tuning.next_gen {
        return !boarding && (value >= full || all_ready || waited > 1800);
    }
    // A costly convoy can leave sooner. Give a partial load time to
    // assemble, with a bounded wait even after losing every other boat.
    let fraction = value.max(0).saturating_mul(100) / full.max(1);
    let need = 100 - fraction.min(100);
    let delay = need * need * 1800 / 10_000;
    (value >= full && (!boarding || waited >= 450))
        || (all_ready && i64::from(waited) >= delay)
        || waited > 1800
}

struct Crossing<'a> {
    sim: &'a Simulation,
    profiles: &'a Profiles,
    dangers: Dangers,
    grouped: Vec<((u16, u16), i32)>,
    home: (u16, u16),
    flank: bool,
    bases: Vec<(u16, u16)>,
}

// A water waypoint can be eight cells from home on each axis. Once
// inside that square, routing back to water can undo the last shore leg.
const HOME_APPROACH_SQ: i32 = 16 * 16;
fn use_water_waypoint(
    cell: (u16, u16),
    goal: (u16, u16),
    end: (u16, u16),
    returning: bool,
) -> bool {
    // Share the approach boundary with finishing_return. Otherwise a
    // one-cell turn can reopen a water leg after the ramp was selected.
    let near_home = distance_sq(cell, goal) <= HOME_APPROACH_SQ;
    distance_sq(cell, end) > 9 && !(returning && near_home)
}

// The last water on the way ashore.
fn shore_exit(
    path: &[(u16, u16)],
    water: impl Fn((u16, u16)) -> Option<(u16, u16)>,
) -> Option<(u16, u16)> {
    path.iter().rev().find_map(|&at| water(at))
}

fn ramp_near(rally: (u16, u16), usable: impl Fn((u16, u16)) -> bool) -> Option<(u16, u16)> {
    for radius in 0..=8i32 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius || dx * dx + dy * dy > 64 {
                    continue;
                }
                let (Ok(x), Ok(y)) = (u16::try_from(i32::from(rally.0) + dx),
                    u16::try_from(i32::from(rally.1) + dy)) else { continue };
                if usable((x, y)) {
                    return Some((x, y));
                }
            }
        }
    }
    None
}

impl Crossing<'_> {
    fn exposed(&self, at: (u16, u16)) -> bool {
        if self.grouped.iter().any(|&(cell, radius_sq)| distance_sq(at, cell) <= radius_sq) {
            return true;
        }
        self.dangers.threats.iter().any(|e| {
            self.profiles.get(e.type_id).is_some_and(|p| {
                let reach = if e.cargo.is_empty() {
                    p.ground_range
                } else {
                    p.ground_range.max(7)
                };
                reach > 0 && distance_sq(at, e.cell) <= (reach.min(64) + 3).pow(2)
            })
        })
    }

    // A covered beach does not close the entire island. Only change
    // the last leg, retaining both cargo reachability and a clear run in.
    fn alternate_ramp(&self, ship: &Own, goal: (u16, u16), orders: &Orders<'_>) -> Option<(u16, u16)> {
        let bank = reach_at(self.sim, MovementZone::Normal, goal)?;
        let foot = reach_at(self.sim, MovementZone::Infantry, goal)?;
        let hull = reach_of(self.sim, self.profiles, ship)?;
        ramp_near(goal, |at| {
            at != goal && reaches(self.sim, bank, at, 0) && reaches(self.sim, foot, at, 0)
                && reaches(self.sim, hull, at, 0) && !orders.blocks_ground_cell(at, false)
                && distance_sq(ship.cell, at) <= 12 * 12 && self.clear_leg(ship, at)
        })
    }

    fn clear_leg(&self, ship: &Own, to: (u16, u16)) -> bool {
        let from = ship.cell;
        let Some(hull) = self.profiles.get(ship.type_id) else { return false };
        // When a gun moves onto the current position, the route
        // necessarily starts inside its range. Permit a direct exit.
        let crosses = |at, r| {
            let closest = distance_to_way_sq(at, from, to);
            closest <= r && (distance_sq(at, to) <= r || closest < distance_sq(at, from))
        };
        !self.exposed(to)
            && !self.bases.iter().any(|&at| distance_to_way_sq(at, from, to) <= 25)
            && !self.grouped.iter().any(|&(at, r)| crosses(at, r))
            && !self.dangers.threats.iter().any(|e| {
                e.rate_vs(self.profiles, hull) > 0 && self.profiles.get(e.type_id).is_some_and(|p| {
                    let reach = if e.cargo.is_empty() { p.ground_range } else { p.ground_range.max(7) };
                    reach > 0 && crosses(e.cell, (reach.min(64) + 3).pow(2))
                })
            })
    }

    // The rally is an area. If its center is covered, look for a safe
    // ramp in the same home land component before routing out to sea.
    fn home_ramp(
        &self,
        ship: &Own,
        rally: (u16, u16),
        orders: &Orders<'_>,
        previous: Option<(u16, u16)>,
        delayed: bool,
    ) -> Option<(u16, u16)> {
        let land = reach_at(self.sim, MovementZone::Normal, rally)?;
        let reach = reach_of(self.sim, self.profiles, ship)?;
        let usable = |at| {
            reaches(self.sim, land, at, 0) && reaches(self.sim, reach, at, 0)
                && !orders.blocks_ground_cell(at, false)
        };
        let clear = |at| usable(at) && self.clear_leg(ship, at);
        if let Some(at) = previous.filter(|&at| clear(at)) {
            return Some(at);
        }
        // When the boat itself is under fire every segment starts in
        // danger. Check the remaining tiles before sending it back to sea.
        let hull = self.profiles.get(ship.type_id)?;
        let fire = self.dangers.fire_at(self.profiles, hull);
        let escape = |at, limit| {
            usable(at) && (limit > 0 || !self.exposed(at))
                && !self.bases.iter().any(|&b| distance_to_way_sq(b, ship.cell, at) <= 25)
                && self.dangers.lost_along(&fire, i64::from(ship.hp), 40, ship.cell, at).is_some_and(|lost| lost <= limit)
        };
        previous.filter(|&at| escape(at, 0))
            .or_else(|| ramp_near(rally, clear))
            .or_else(|| ramp_near(rally, |at| escape(at, 0)))
            // If every approach is covered, use the same damage budget
            // as an outbound crossing instead of circling under fire.
            .or_else(|| {
                if !delayed {
                    return None;
                }
                previous.filter(|&at| escape(at, 200))
                    .or_else(|| ramp_near(rally, |at| escape(at, 200)))
            })
    }

    fn shunned(&self, from: (u16, u16), to: (u16, u16)) -> Vec<((u16, u16), i32)> {
        self.bases.iter().copied()
            .filter(|&at| distance_sq(at, from) > 64 && distance_sq(at, to) > 64)
            .map(|at| (at, 5)).collect()
    }

    /// The way the hull itself takes to `to`, over water and land.
    fn drive(&self, ship: &Own, to: (u16, u16)) -> Option<route::Way> {
        let reach = reach_of(self.sim, self.profiles, ship)?;
        let fire = self.dangers.fire_at(self.profiles, self.profiles.get(ship.type_id)?);
        let start = reach_cell(self.sim, reach, ship.cell, 8)?;
        route::find(self.sim, &self.dangers, &fire, i64::from(ship.hp), Some(reach), start, to,
            &self.shunned(ship.cell, to))
    }

    /// The ramp this trip already heads for: the end of its course, once
    /// that lies ashore at home rather than at a water waypoint.
    fn chosen_ramp(&self, state: &ArmyState, ship: &Own, rally: (u16, u16), since: u32, frame: u32)
        -> Option<(u16, u16)> {
        let land = reach_at(self.sim, MovementZone::Normal, rally)?;
        // Rounding a headland takes the boat farther from its next turn
        // for a while. A boat that is stuck stays about where it was.
        let rounding = |c: &crate::sim::commander_state::Course| {
            ship.mission == Some(MissionType::Move) && c.turns.last().is_some_and(|&next|
                isqrt(distance_sq(ship.cell, next)) >= isqrt(c.remaining) + 3)
        };
        state.courses.get(&ship.id)
            .filter(|c| c.duty == Duty::ReturnToPort && c.goal == rally && c.started >= since
                && (frame.saturating_sub(c.progress) < 180 || rounding(c)))
            .and_then(|c| c.turns.first().copied())
            .filter(|&at| distance_sq(at, rally) <= 64 && reaches(self.sim, land, at, 0))
    }

    /// The shore leg to a home ramp, along the way the hull really takes.
    /// The straight line to a ramp crosses other ground on every bend, so
    /// it cannot tell whether the ramp already chosen is still good.
    fn shore_leg(
        &self,
        ship: &Own,
        rally: (u16, u16),
        orders: &Orders<'_>,
        previous: Option<(u16, u16)>,
        delayed: bool,
    ) -> Option<((u16, u16), Vec<(u16, u16)>)> {
        let leg = |at| {
            let way = self.drive(ship, at)?;
            let mut turns: Vec<_> = way.turns.iter().copied()
                .filter(|&turn| distance_sq(turn, at) > 16).collect();
            turns.push(at);
            // The danger grid leaves out the other members of a formation.
            let covered = way.path.iter().skip(1)
                .any(|&cell| self.grouped.iter().any(|&(e, r)| distance_sq(cell, e) <= r));
            Some(((covered, way.lost), turns))
        };
        let kept = previous
            .filter(|&at| !self.exposed(at) && !orders.blocks_ground_cell(at, false))
            .and_then(|at| leg(at).map(|(risk, turns)| (risk, at, turns)));
        if let Some(((false, 0), at, turns)) = kept {
            return Some((at, turns));
        }
        let fresh = self.home_ramp(ship, rally, orders, previous, delayed)?;
        // Another ramp has to be safer to reach, not merely another one.
        match (kept, leg(fresh)) {
            (Some((old, at, turns)), Some((new, _))) if old <= new => Some((at, turns)),
            (_, Some((_, turns))) => Some((fresh, turns)),
            (_, None) => Some((fresh, vec![fresh])),
        }
    }

    fn turn(&self, ship: &Own, goal: (u16, u16), returning: bool) -> Option<Vec<(u16, u16)>> {
        let reach = reach_of(self.sim, self.profiles, ship)?;
        let profile = self.profiles.get(ship.type_id)?;
        let fire = self.dangers.fire_at(self.profiles, profile);
        // Amphibious movers can otherwise shortcut across the defending base.
        // Aim at successive water cells until close enough to drive ashore.
        let water = zone_cell(self.sim, MovementZone::Water, ship.cell)
            .and_then(|start| reach_at(self.sim, MovementZone::Water, start))
            .and_then(|sea| {
                // The nearest water to port can lie below a cliff. Leave the
                // water where the drive home does, or the shore leg starts
                // by going all the way back around.
                let exit = || self.drive(ship, goal)
                    .and_then(|way| shore_exit(&way.path, |at| reach_cell(self.sim, sea, at, 2)));
                returning.then(exit).flatten()
                    .or_else(|| reach_cell(self.sim, sea, goal, if returning { 8 } else { 2 }))
                    .map(|end| (sea, end))
            });
        let (reach, end) = match water {
            Some((sea, end)) if use_water_waypoint(ship.cell, goal, end, returning) => (sea, end),
            _ => (reach, goal),
        };
        let shun = self.shunned(ship.cell, end);
        let start = reach_cell(self.sim, reach, ship.cell, 8)?;
        let way = route::find(
            self.sim,
            &self.dangers,
            &fire,
            i64::from(ship.hp),
            Some(reach),
            start,
            end,
            &shun,
        )?;
        if !returning && (way.lost > 200 || self.exposed(goal)) {
            return None;
        }
        let mut turns: Vec<_> = way.turns.iter().copied()
            .filter_map(|cell| reach_cell(self.sim, reach, cell, 2))
            .collect();
        if turns.last() != Some(&end) { turns.push(end); }
        let turn = turns.iter().copied().find(|&cell| distance_sq(ship.cell, cell) > 16)
            .unwrap_or(end);
        if shun.iter().any(|&(at, r)| distance_to_way_sq(at, ship.cell, turn) <= r * r) {
            return None;
        }
        Some(turns)
    }
}

// A berth belongs to one manifest until boarding ends. Keep an existing
// approach even if a walker briefly occupies its destination.
fn loading_spot(
    rally: (u16, u16),
    previous: Option<(u16, u16)>,
    reserved: &[(u16, u16)],
    usable: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    let spaced = |at| reserved.iter().all(|&other| distance_sq(at, other) >= 25);
    previous.filter(|&at| distance_sq(at, rally) <= 64 && spaced(at) && usable(at))
        .or_else(|| ramp_near(rally, |at| spaced(at) && usable(at)))
}

// Closing the manifest does not cancel Enter in the engine. Late riders
// otherwise board during the unload and restart recovery one by one.
fn close_boarding(view: &View, state: &mut ArmyState, orders: &mut Orders<'_>, index: usize) {
    let trip = &state.trips[index];
    if trip.leg != Leg::Boarding {
        return;
    }
    for &id in &trip.passengers {
        if !orders.held(id)
            && view.unit(id).is_some_and(|u| !u.in_team
                && matches!(u.mission, Some(MissionType::Enter | MissionType::Move)))
            && state.orders.get(&id).is_some_and(|o| o.kind == ENTER && o.target == trip.transport)
        {
            orders.during(Duty::Transport, |o| o.push([Command::Stop { entity_id: id }]));
            state.orders.remove(&id);
            orders.hold(id);
        }
    }
}

// A water building can be closest to a rock with no onward land
// route. Ground troops need a land objective. Ships can still raid yards.
fn land_objective(profiles: &Profiles, id: InternedId) -> bool {
    profiles.get(id).is_some_and(|p| p.kind.building() && !p.naval_factory)
}

/// Transports carry land units over the water to the enemy: each one at
/// home boards the strongest units that fit, they cross together once the
/// landing force is worth sending, unload at a landing place on the
/// target's shore with the fewest defenses near, and come back for more.
/// Returns the units boarding, which the army leaves to them.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn ferry(
    sim: &Simulation,
    _rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    walkers: &[&Own],
    transports: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    home_reaches: &[Reach],
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    let own = |id: u64| view.unit(id);
    // Trips of transports that are gone end; passengers that are gone leave.
    state.trips.retain(|trip| {
        transports
            .iter()
            .any(|transport| transport.id == trip.transport)
    });
    if transports.is_empty() && state.landing.is_none() && state.landing_target.is_none() {
        return Vec::new();
    }
    for trip in &mut state.trips {
        let transport = trip.transport;
        trip.passengers
            .retain(|&id| own(id).is_some() || aboard(sim, id, transport));
    }
    // A cancelled boarding order can finish after its trip was removed.
    // Recover the passengers instead of skipping that loaded boat forever.
    if tuning.next_gen {
        for ship in transports {
            if ship.passengers > 0
                && !ship.in_team
                && !orders.held(ship.id)
                && !state.trips.iter().any(|t| t.transport == ship.id)
                && !state.drops.iter().any(|d| d.lift == ship.id)
                && !profiles.get(ship.type_id).is_some_and(|p| p.no_manual_enter || p.flies)
                && !island_ore::aboard(sim, profiles, ship)
            {
                state.trips.push(Trip {
                    transport: ship.id,
                    passengers: Vec::new(),
                    leg: Leg::Returning,
                    frame,
                });
            }
        }
    }
    // Cross the water once all remaining targets are out of land reach.
    let over_land = |cell: (u16, u16)| {
        home_reaches.is_empty()
            || home_reaches
                .iter()
                .any(|&reach| reaches(sim, reach, cell, 5))
    };
    // A large ground army can spare one transport for a rear approach.
    let flank = tuning.next_gen && tuning.multi_tactics && state.naval_reach==Some(true)
        && buildings.iter().any(|(_,cell,_)| over_land(*cell))
        && (walkers.iter().filter(|u| profiles.get(u.type_id).is_some_and(needs_ferry)).count() >= 16
            || state.trips.iter().any(|t|t.leg!=Leg::Returning));
    let crossing = (tuning.next_gen && !transports.is_empty()).then(||Crossing{
        sim,profiles,dangers:Dangers::new(view,memory,profiles,&state.repulses),home:view.base_center,flank,
        bases: buildings.iter().map(|b| b.1).collect(),
        // Strategic sightings omit other members of a formation. Their
        // individual weapons can still cover the beach.
        grouped: view.formation_members().filter_map(|enemy| {
            let p = profiles.get(enemy.type_id)?;
            let reach = if enemy.cargo.is_empty() { p.ground_range } else { p.ground_range.max(7) };
            (enemy.kind.fights() && !p.airport_bound && reach > 0)
                .then_some((enemy.cell, (reach.min(64) + 3).pow(2)))
        }).collect(),
    });
    let safety = crossing.as_ref();
    let over_water: &[(u64, (u16, u16), InternedId)] =
        if flank || !buildings.is_empty() && !buildings.iter().any(|(_, cell, _)| over_land(*cell)) {
            buildings
        } else {
            &[]
        };
    // `RecheckTargets=`: not a building it leaves be a while and does not see.
    let mut targets: Vec<(i64, u64, (u16, u16))> = over_water
        .iter()
        .filter(|(_, _, ty)| !tuning.next_gen || land_objective(profiles, *ty))
        .filter(|(id, _, _)| !tuning.recheck_targets || !left_be_unseen(view, state, *id))
        .map(|&(id, cell, type_id)| {
            let defense = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
            let distance = i64::from(isqrt(distance_sq(cell, view.base_center)));
            let score = building_worth(profiles, type_id) * 1000 / (1000 + defense.value) * 100
                / (40 + distance);
            (score, id, cell)
        })
        .collect();
    targets.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    // A target disappearing in transit invalidates its beach only
    // when there is no other reachable land objective on that shore.
    if let (Some(_), Some(landing), Some(target)) = (safety, state.landing, state.landing_target)
        && !targets.iter().any(|&(_, id, _)| id == target)
        && let Some(land) = reach_at(sim, MovementZone::Normal, landing)
    {
        if let Some(&(_, id, _)) = targets.iter().find(|&&(_, _, goal)| reaches(sim, land, goal, 2)) {
            state.landing_target = Some(id);
        } else {
            state.landing = None;
            state.landing_target = None;
            finish_trips(view, state, orders, frame, safety);
            return Vec::new();
        }
    }
    // The target it goes for stays while it is one.
    if let Some(current) = state.landing_target
        && let Some(index) = targets.iter().position(|&(_, id, _)| id == current)
    {
        let kept = targets.remove(index);
        targets.insert(0, kept);
    }
    let Some(&(_, target_id, _)) = targets.first() else {
        // Nothing over the water: trips not yet under way end at home.
        if tuning.finish_crossings {
            // Those under way land where they were going and come home
            // (`FinishCrossings=`): the land army reaches the enemy now (a
            // bridge was mended behind them), but their passengers are out
            // on the water.
            finish_trips(view, state, orders, frame, safety);
            return Vec::new();
        }
        if safety.is_some() && !state.trips.is_empty() {
            state.landing = None;
            state.landing_target = None;
            finish_trips(view, state, orders, frame, safety);
            return Vec::new();
        }
        for index in 0..state.trips.len() {
            if safety.is_some() {
                close_boarding(view, state, orders, index);
            }
            let trip = &mut state.trips[index];
            if matches!(trip.leg, Leg::Boarding | Leg::Ready) {
                if own(trip.transport).is_some_and(|transport| transport.passengers > 0) {
                    orders.unload(trip.transport);
                }
                trip.leg = Leg::Returning;
                trip.frame = frame;
            }
        }
        state.trips.retain(|trip| trip.leg != Leg::Returning);
        state.landing = None;
        state.landing_target = None;
        return Vec::new();
    };
    if transports.is_empty() {
        return Vec::new();
    }
    // The landing place, chosen again for a new target, or every 900 frames
    // while no trip is under way: the first target with one. A target
    // without one keeps the place it had.
    let under_way = state
        .trips
        .iter()
        .any(|trip| matches!(trip.leg, Leg::Crossing | Leg::Landing));
    // Once a wave sails, a change of target must not reverse its heading.
    if (!under_way || safety.is_none()) && state.landing_target != Some(target_id)
        || state.landing.is_none()
        || (!under_way && frame % 900 < tuning.think_frames.max(1) as u32)
    {
        let carrier = transports
            .iter()
            .find_map(|transport| reach_of(sim, profiles, transport));
        let found = carrier.and_then(|carrier| {
            targets.iter().take(4).find_map(|&(_, id, cell)| {
                landing_cell(sim, memory, profiles, orders, cell, carrier, safety, None)
                    .map(|landing| (id, cell, landing))
            })
        });
        if let Some((id, cell, landing)) = found {
            if state.landing != Some(landing) {
                log.push(format!(
                    "ferry: {} at {:?} is over the water; landing at {:?}",
                    memory
                        .objects
                        .get(&id)
                        .map_or("the start place", |object| sim
                            .interner()
                            .resolve(object.type_id)),
                    cell,
                    landing
                ));
            }
            state.landing = Some(landing);
            state.landing_target = Some(id);
        } else if !targets
            .iter()
            .any(|&(_, id, _)| Some(id) == state.landing_target)
        {
            // The old target is gone or seen, and no new one has a landing.
            // With `FinishCrossings=`, wind down trips already out instead of
            // boarding new waves onto the stale shore.
            if tuning.finish_crossings {
                if !under_way {
                    state.landing = None;
                    state.landing_target = None;
                }
                finish_trips(view, state, orders, frame, safety);
                return Vec::new();
            }
            state.landing = None;
            state.landing_target = None;
        }
    }
    let Some(mut landing) = state.landing else {
        if (tuning.finish_crossings || safety.is_some()) && !state.trips.is_empty() {
            finish_trips(view, state, orders, frame, safety);
        }
        return Vec::new();
    };
    // If a patrol covers the beach during the voyage, try a different
    // approach on the same target island. Never split an unload in progress.
    if under_way && let Some(s) = safety && s.exposed(landing)
        && !state.trips.iter().any(|t| t.leg == Leg::Landing)
        && let Some(&(_, _, target)) = targets.iter().find(|t| Some(t.1) == state.landing_target)
    {
        let sailing = || state.trips.iter().filter(|t| t.leg == Leg::Crossing)
            .filter_map(|t| own(t.transport)).filter(|u| u.passengers > 0);
        if let Some(carrier) = sailing().find_map(|u| reach_of(sim, profiles, u))
            && let Some(at) = landing_cell(sim, memory, profiles, orders, target, carrier, safety, Some(landing))
            && sailing().all(|u| !s.exposed(u.cell)
                && state.courses.get(&u.id).is_some_and(|c| c.duty == Duty::Transport
                    && c.goal == landing && frame.saturating_sub(c.progress) < 180)
                && s.turn(u, at, false).is_some())
        {
            state.landing = Some(at);
            landing = at;
        }
    }
    // Transports at home without a trip board the strongest units that fit,
    // once half a load is there.
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let mut taken: Vec<u64> = state
        .trips
        .iter()
        .flat_map(|trip| trip.passengers.iter().copied())
        .collect();
    let mut candidates: Vec<&Own> = walkers
        .iter()
        .copied()
        // A unit that can cross the water under its own power stays
        // available for pickups and attacks. Save seats for land units.
        .filter(|u| profiles.get(u.type_id).is_some_and(needs_ferry))
        .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
        .collect();
    candidates.sort_by_key(|unit| {
        (
            std::cmp::Reverse(profiles.get(unit.type_id).map_or(0, |p| p.cost)),
            unit.id,
        )
    });
    for transport in transports {
        if flank && state.trips.iter().any(|trip| trip.leg != Leg::Returning) {
            break;
        }
        if state
            .trips
            .iter()
            .any(|trip| trip.transport == transport.id)
        {
            continue;
        }
        let Some(profile) = profiles.get(transport.type_id) else {
            continue;
        };
        if profile.no_manual_enter || (safety.is_some() && just_returned_loaded(state, transport.id, frame)) {
            continue;
        }
        if distance_sq(transport.cell, view.base_center) > home_radius * home_radius {
            orders.move_to(state, &[transport], state.rally);
            continue;
        }
        // Check the actual carrier before committing any passengers.
        // A beach reachable from a different boat may be unsafe from here.
        if safety.is_some() && (transport.passengers > 0 || transport.mission == Some(MissionType::Unload)) {
            continue;
        }
        let mut load = Vec::new();
        let mut used = 0;
        if safety.is_some() {
            candidates.sort_by_key(|u| (
                std::cmp::Reverse(profiles.get(u.type_id).map_or(0, |p| p.cost)),
                distance_sq(u.cell, transport.cell), u.id,
            ));
        }
        for unit in &candidates {
            if taken.contains(&unit.id) {
                continue;
            }
            let size = profiles.get(unit.type_id).map_or(1, |p| p.size);
            if size > profile.size_limit.max(1) || used + size > profile.passengers {
                continue;
            }
            used += size;
            load.push(unit.id);
        }
        if load.is_empty() || used * 2 < profile.passengers {
            continue;
        }
        if safety.is_some_and(|s| s.turn(transport, landing, false).is_none()) {
            continue;
        }
        taken.extend(load.iter().copied());
        state.trips.push(Trip {
            transport: transport.id,
            passengers: load,
            leg: Leg::Boarding,
            frame,
        });
    }
    // Boarding: the passengers walk in; those that take too long stay.
    let mut boarding = Vec::new();
    let mut berths: Vec<_> = state.trips.iter()
        .filter(|t| matches!(t.leg, Leg::Boarding | Leg::Ready))
        .filter_map(|t| own(t.transport))
        .filter(|ship| ship.passengers > 0)
        .map(|ship| ship.cell).collect();
    for index in 0..state.trips.len() {
        if state.trips[index].leg != Leg::Boarding {
            continue;
        }
        let transport = state.trips[index].transport;
        let mut outside: Vec<&Own> = state.trips[index]
            .passengers
            .iter()
            .filter_map(|&id| own(id))
            .collect();
        let inside = state.trips[index]
            .passengers
            .iter()
            .any(|&id| aboard(sim, id, transport));
        let late = frame.saturating_sub(state.trips[index].frame) > 900;
        if outside.is_empty() || late {
            if late && safety.is_some() {
                close_boarding(view, state, orders, index);
            }
            let trip = &mut state.trips[index];
            trip.passengers.retain(|&id| aboard(sim, id, transport));
            trip.leg = if inside { Leg::Ready } else { Leg::Returning };
            trip.frame = frame;
        } else {
            boarding.extend(outside.iter().map(|unit| unit.id));
            if let Some(carrier) = own(transport) {
                if let Some(s) = safety {
                    let age = frame.saturating_sub(state.trips[index].frame);
                    if !inside && carrier.passengers == 0 && age < 300
                        && let Some(land) = reach_at(sim, MovementZone::Normal, state.rally)
                        && let Some(hull) = reach_of(sim, profiles, carrier)
                    {
                        let old = state.orders.get(&transport)
                            .filter(|o| o.kind == MOVE && o.frame >= state.trips[index].frame)
                            .map(|o| decode_cell_key(o.target));
                        let preferred = old.or(Some(carrier.cell));
                        let spot = loading_spot(state.rally, preferred, &berths, |at| {
                            reaches(sim, land, at, 0) && reaches(sim, hull, at, 0)
                                && !orders.blocks_ground_cell(at, false) && !s.exposed(at)
                                && (at == carrier.cell || Some(at) == old
                                    || sim.occupancy().get(at.0, at.1).is_none_or(|occ|
                                        occ.iter_layer(MovementLayer::Ground).next().is_none()))
                        });
                        if let Some(at) = spot {
                            berths.push(at);
                            if distance_sq(carrier.cell, at) > 1 {
                                orders.during(Duty::Transport, |o| o.move_to_exact(state, carrier, at));
                                continue;
                            }
                        }
                    }
                    // Keep the manifest fixed, but only send a few riders
                    // toward each ramp at once. Do not redirect those en route.
                    outside.sort_by_key(|u| {
                        let assigned = state.orders.get(&u.id)
                            .is_some_and(|o| o.kind == ENTER && o.target == transport);
                        (!assigned, distance_sq(u.cell, carrier.cell), u.id)
                    });
                    outside.truncate(3);
                } else if distance_sq(carrier.cell, state.rally) > 16 {
                    orders.move_to(state, &[carrier], state.rally);
                }
            }
            orders.enter(state, &outside, transport);
        }
    }
    // Crossing together, once the landing force is worth sending, every
    // transport is loaded, or the first has waited long.
    let ready: Vec<usize> = (0..state.trips.len())
        .filter(|&index| state.trips[index].leg == Leg::Ready)
        .collect();
    let still_boarding = state.trips.iter().any(|trip| trip.leg == Leg::Boarding);
    let waited = ready
        .iter()
        .map(|&index| frame.saturating_sub(state.trips[index].frame))
        .max()
        .unwrap_or(0);
    // Loading takes time. If the entire wave lost its route in port,
    // look for another beach before sending anyone out or unloading.
    if !under_way && !ready.is_empty() && let Some(s) = safety {
        let boats = || ready.iter().filter_map(|&i| own(state.trips[i].transport));
        if !boats().any(|ship| s.turn(ship, landing, false).is_some()) {
            if let Some((id, at)) = targets.iter().take(4).find_map(|&(_, id, cell)| {
                let carrier = boats().find_map(|ship| reach_of(sim, profiles, ship))?;
                let at = landing_cell(sim, memory, profiles, orders, cell, carrier, safety, Some(landing))?;
                boats().any(|ship| s.turn(ship, at, false).is_some()).then_some((id, at))
            }) {
                state.landing_target = Some(id);
                state.landing = Some(at);
                landing = at;
            } else if waited < 1800 {
                sail(view, state, orders, Some(landing), frame, safety);
                return boarding;
            }
        }
    }
    let ready_value: i64 = ready
        .iter()
        .flat_map(|&index| state.trips[index].passengers.iter())
        .filter_map(|&id| sim.entities().get(id))
        .filter_map(|entity| profiles.get(entity.type_ref()))
        .map(|profile| i64::from(profile.cost))
        .sum();
    let all_loaded = transports.iter().all(|transport| {
        state.trips.iter().any(|trip| {
            trip.transport == transport.id && (!tuning.next_gen || trip.leg == Leg::Ready)
        })
    });
    // The landing force against what it knows near the landing: one too
    // weak to win there waits at home for more, or for the ships and
    // fliers to break the defenses there.
    let mut landing_force = Force::default();
    for &index in &ready {
        for &id in &state.trips[index].passengers {
            if let Some((entity, core)) = sim.entities().get_with_core(id)
                && let Some(profile) = profiles.get(entity.type_ref())
            {
                landing_force.add(entity.type_ref(), profile, core.health().current());
            }
        }
    }
    let defense = enemy_near(memory, profiles, landing, tuning.guard_radius, true);
    let odds = ratio(&landing_force, &defense, profiles);
    let strong = !tuning.ferry_odds || odds >= i64::from(tuning.attack_percent);
    // A returning or already departed boat cannot reinforce this landing.
    // Once a complete wave is ready, a late straggler need not pin it.
    if !ready.is_empty()
        && strong
        && departure(tuning, ready_value, all_loaded, still_boarding, waited)
    {
        log.push(format!(
            "ferry: {} transports carry units worth {} to {:?} (odds {}% against {} there)",
            ready.len(),
            ready_value,
            landing,
            odds,
            defense.value
        ));
        for &index in &ready {
            state.trips[index].leg = Leg::Crossing;
            state.trips[index].frame = frame;
        }
    }
    sail(view, state, orders, Some(landing), frame, safety);
    boarding
}

/// Wind down ferry trips when no active landing target remains (`FinishCrossings=`):
/// unload and drop home trips (`Boarding`/`Ready`), sail trips already out to
/// completion or back home, and clear the landing once no trips remain.
fn finish_trips(view: &View, state: &mut ArmyState, orders: &mut Orders<'_>, frame: u32, safety:Option<&Crossing<'_>>) {
    let own = |id: u64| view.unit(id);
    for index in 0..state.trips.len() {
        if safety.is_some() {
            close_boarding(view, state, orders, index);
        }
        let trip = &mut state.trips[index];
        if matches!(trip.leg, Leg::Boarding | Leg::Ready)
            && own(trip.transport).is_some_and(|transport| transport.passengers > 0)
        {
            if safety.is_none() {
                orders.unload(trip.transport);
            } else {
                trip.leg = Leg::Returning;
                trip.frame = frame;
                trip.passengers.clear();
            }
        }
    }
    state
        .trips
        .retain(|trip| !matches!(trip.leg, Leg::Boarding | Leg::Ready));
    if !state.trips.is_empty() {
        sail(view, state, orders, state.landing, frame, safety);
    }
    if state.trips.is_empty() {
        state.landing = None;
        state.landing_target = None;
    }
}

// A turn around the shipyard can carry the boat just outside the
// approach radius. Keep the same destination while the move is active.
fn finishing_return(state: &ArmyState, ship: &Own, rally: (u16, u16)) -> bool {
    distance_sq(ship.cell, rally) <= HOME_APPROACH_SQ
        || (ship.mission == Some(MissionType::Move)
            && state
                .orders
                .get(&ship.id)
                .is_some_and(|o| o.kind == MOVE && (o.target == cell_key(rally)
                    || (distance_sq(ship.cell, rally) <= 20 * 20
                        && distance_sq(decode_cell_key(o.target), rally) <= 64))))
}

/// Crossing to `landing`, landing and coming home; trips home again end.
fn sail(
    view: &View,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    landing: Option<(u16, u16)>,
    frame: u32,
    safety:Option<&Crossing<'_>>,
) {
    let rally=state.rally;
    let own = |id: u64| view.unit(id);
    let mut retry_cells = Vec::new();
    for index in 0..state.trips.len() {
        let trip = state.trips[index].clone();
        let Some(transport) = own(trip.transport) else {
            continue;
        };
        let landing = match (landing, safety) {
            (Some(goal), Some(s)) if trip.leg == Leg::Crossing && transport.passengers > 0
                && distance_sq(transport.cell, goal) <= 12 * 12 && s.exposed(goal) =>
                s.alternate_ramp(transport, goal, orders).or(Some(goal)),
            _ => landing,
        };
        // A short pathfinding detour may cross the approach boundary
        // while the hull has no Move mission. Keep the active shore leg.
        // A chosen ramp stays the destination however far the drive to it
        // bends away from home. Turning back at a fixed distance would
        // repeat the same bend.
        let chosen = safety.filter(|_| trip.leg == Leg::Returning)
            .and_then(|s| s.chosen_ramp(state, transport, rally, trip.frame, frame));
        let finishing = chosen.is_some() || finishing_return(state, transport, rally)
            || (distance_sq(transport.cell, rally) <= 20 * 20
                && state.courses.get(&transport.id).is_some_and(|c|
                    c.duty == Duty::ReturnToPort && c.goal == rally && c.started >= trip.frame
                    && frame.saturating_sub(c.progress) < 180
                    && c.turns.last().is_some_and(|&at| distance_sq(at, rally) <= 64)));
        let shore = safety.filter(|_| trip.leg == Leg::Returning && finishing
            && distance_sq(transport.cell, rally) > 64)
            .and_then(|s| s.shore_leg(transport, rally, orders, chosen,
                frame.saturating_sub(trip.frame) >= 600));
        let ramp = shore.as_ref().map(|(at, _)| *at);
        if safety.is_some() && trip.leg == Leg::Landing && transport.passengers > 0
            && transport.mission == Some(MissionType::Unload)
            && frame.saturating_sub(trip.frame) <= 3600
        {
            continue;
        }
        let closing = transport.mission == Some(MissionType::Move)
            && state.orders.get(&transport.id).is_some_and(|o| {
                o.kind == MOVE && o.frame >= trip.frame
                    && landing.is_some_and(|at| cell_key(at) == o.target)
            });
        let mut steer = |s: &Crossing<'_>, goal, duty, turns| {
            let reach = reach_of(s.sim, s.profiles, transport);
            lifecycle::follow(state, transport, duty, goal, frame, trip.frame, turns,
                |at| reach.is_some_and(|r| reaches(s.sim, r, at, 0))
                    && (duty != Duty::ReturnToPort || ramp.is_none() || ramp == Some(at) || ramp == chosen)
                    && s.clear_leg(transport, at))
        };
        let outbound = safety.zip(landing).filter(|_|matches!(trip.leg,Leg::Crossing|Leg::Landing)
            && transport.passengers>0).map(|(s,goal)| {
                let distance = distance_sq(transport.cell, goal);
                if s.exposed(goal) {
                    None
                } else if distance <= 9 || (distance <= if closing { 144 } else { 64 }
                    && s.clear_leg(transport, goal))
                {
                    Some(goal)
                } else {
                    s.turn(transport, goal, false).map(|turns| steer(s, goal, Duty::Transport, turns))
                }
            });
        let returning = if trip.leg == Leg::Returning {
            safety.and_then(|s| shore.map(|(_, turns)| turns).or_else(|| s.turn(transport,rally,true))
                .map(|turns| steer(s,rally,Duty::ReturnToPort,turns)))
        } else { None };
        let home = || returning.unwrap_or_else(|| {
            safety.and_then(|s| s.turn(transport, rally, true))
                .and_then(|v| v.into_iter().find(|&at| distance_sq(transport.cell,at)>16))
                .unwrap_or(rally)
        });
        if outbound == Some(None) {
            if let Some(s) = safety
                && trip.leg == Leg::Crossing && frame.saturating_sub(trip.frame) < 3000
                && let Some(c) = state.courses.get(&transport.id)
                && c.duty == Duty::Transport && c.started >= trip.frame && Some(c.goal) == landing
                && frame.saturating_sub(c.progress) < 210 && !s.exposed(c.goal)
                && let Some(&at) = c.turns.last()
                && distance_sq(transport.cell, at) > 16 && s.clear_leg(transport, at)
            {
                if transport.mission != Some(MissionType::Move)
                    || !state.orders.get(&transport.id).is_some_and(|o| o.kind == MOVE && o.target == cell_key(at))
                {
                    orders.during(Duty::Transport, |orders| orders.move_to_exact(state, transport, at));
                }
                continue;
            }
            // A temporarily blocked exit is not a failed landing. Keep the
            // cargo briefly and retry without resetting the trip clock.
            let departure = distance_sq(transport.cell, rally) <= 64
                && frame.saturating_sub(trip.frame) < 450;
            // A course can expire exactly when a detour fails. A safe
            // waiting position and the overall sailing deadline still apply.
            let shelter = safety.is_some_and(|s| !s.exposed(transport.cell))
                && frame.saturating_sub(trip.frame) < 3000;
            let paused = state.courses.get(&transport.id).is_some_and(|c| {
                c.duty == Duty::Transport && c.started >= trip.frame
                    && frame.saturating_sub(c.progress) < 210 && shelter
            }) || (shelter && !state.courses.contains_key(&transport.id)
                && frame.saturating_sub(trip.frame) < 450);
            if trip.leg == Leg::Crossing && (departure || paused)
            {
                if transport.mission == Some(MissionType::Move) {
                    orders.push([Command::Stop { entity_id: transport.id }]);
                    state.orders.remove(&transport.id);
                }
                continue;
            }
            // A single blocked ship cannot cancel another boat's route.
            if !state.trips.iter().any(|t| t.transport != transport.id
                && matches!(t.leg, Leg::Crossing | Leg::Landing))
            {
                state.landing = None;
            }
            state.trips[index].leg=Leg::Returning;
            state.trips[index].frame=frame;
            state.trips[index].passengers.clear();
            if transport.mission != Some(MissionType::Unload) {
                orders.during(Duty::ReturnToPort, |orders| orders.move_to(state, &[transport], home()));
            }
            continue;
        }
        match trip.leg {
            Leg::Crossing | Leg::Landing if landing.is_none() && safety.is_none() => {
                // FinishCrossings without the route planner keeps its original
                // deadline and can resume if a landing becomes available.
                if transport.passengers == 0 {
                    state.trips[index].leg = Leg::Returning;
                    state.trips[index].frame = frame;
                    state.trips[index].passengers.clear();
                } else if frame.saturating_sub(trip.frame) > 3000 {
                    state.trips[index].leg = Leg::Returning;
                    state.trips[index].passengers.clear();
                } else if distance_sq(transport.cell, rally) <= 64 {
                    orders.unload(transport.id);
                } else {
                    orders.during(Duty::ReturnToPort, |orders| orders.move_to(state, &[transport], home()));
                }
            }
            Leg::Crossing | Leg::Landing if landing.is_none() => {
                state.trips[index].leg = Leg::Returning;
                state.trips[index].frame = frame;
                state.trips[index].passengers.clear();
                if transport.mission != Some(MissionType::Unload) {
                    orders.during(Duty::ReturnToPort, |orders| orders.move_to(state, &[transport], home()));
                }
            }
            Leg::Crossing => {
                let landing = landing.expect("checked above");
                let elapsed = frame.saturating_sub(trip.frame);
                let there = distance_sq(transport.cell, landing) <= if safety.is_some(){1}else{9};
                if elapsed > 3000 {
                    state.trips[index].leg = Leg::Returning;
                    state.trips[index].frame = frame;
                    state.trips[index].passengers.clear();
                    if transport.passengers > 0 && distance_sq(transport.cell, state.rally) <= 64 {
                        unload_at_home(state, orders, transport, frame, safety.is_some());
                    } else {
                        orders.during(Duty::ReturnToPort, |orders| orders.move_to(state, &[transport], home()));
                    }
                } else {
                    let stuck = transport.mission.is_none_or(|mission| {
                        matches!(
                            mission,
                            MissionType::Guard | MissionType::Sleep | MissionType::Stop
                        )
                    }) && elapsed > 450
                        && distance_sq(transport.cell, landing) <= 15 * 15;
                    if there || (safety.is_none() && stuck) {
                        orders.unload(transport.id);
                        state.trips[index].leg = Leg::Landing;
                        // Keep `trip.frame` anchored at the crossing start so
                        // `Crossing <-> Landing` retries share one overall deadline.
                    } else {
                        let turn=outbound.flatten().unwrap_or(landing);
                        if safety.is_some() {
                            orders.during(Duty::Transport, |orders| orders.move_to_exact(state, transport, turn));
                        } else {
                            orders.during(Duty::Transport, |orders| orders.move_to(state, &[transport], turn));
                        }
                    }
                }
            }
            Leg::Landing => {
                let landing = landing.expect("checked above");
                let elapsed = frame.saturating_sub(trip.frame);
                if transport.passengers == 0 {
                    state.trips[index].leg = Leg::Returning;
                    state.trips[index].frame = frame;
                    state.trips[index].passengers.clear();
                } else if elapsed > 3600
                    || (elapsed > 3000 && transport.mission != Some(MissionType::Unload))
                {
                    state.trips[index].leg = Leg::Returning;
                    state.trips[index].frame = frame;
                    state.trips[index].passengers.clear();
                    if distance_sq(transport.cell, state.rally) <= 64 {
                        unload_at_home(state, orders, transport, frame, safety.is_some());
                    } else {
                        orders.during(Duty::ReturnToPort, |orders| orders.move_to(state, &[transport], home()));
                    }
                } else if transport.mission != Some(MissionType::Unload) {
                    // It stopped short of the landing place, out on the
                    // water: drive on to unload there without resetting
                    // `trip.frame` so a blocked shore still times out.
                    if distance_sq(transport.cell, landing) > if safety.is_some(){1}else{9} {
                        state.trips[index].leg = Leg::Crossing;
                        let turn=outbound.flatten().unwrap_or(landing);
                        if safety.is_some() {
                            orders.during(Duty::Transport, |orders| orders.move_to_exact(state, transport, turn));
                        } else {
                            orders.during(Duty::Transport, |orders| orders.move_to(state, &[transport], turn));
                        }
                    } else {
                        orders.unload(transport.id);
                    }
                }
            }
            Leg::Returning if safety.is_none() => {
                if transport.passengers > 0 && distance_sq(transport.cell, rally) <= 64 {
                    orders.unload(transport.id);
                } else {
                    orders.during(Duty::ReturnToPort, |orders| orders.move_to(state, &[transport], home()));
                }
            }
            Leg::Returning => {
                let active = transport.mission == Some(MissionType::Unload);
                let distance = distance_sq(transport.cell, rally);
                // Keep the delay after the last passenger steps off. A final
                // move here would overwrite it on the very same turn.
                if transport.passengers == 0 && (active || distance <= 64) {
                    if let Some(order) = state.orders.get_mut(&transport.id)
                        && order.kind == ABORTED_FERRY && order.target > 0
                    {
                        order.frame = frame;
                        order.target = 0;
                    }
                    continue;
                }
                let same_load = unloading_same_load(state, transport);
                let stalled = same_load && frame.saturating_sub(trip.frame) >= 300;
                if distance > 64 && (!active || stalled) {
                    orders.during(Duty::ReturnToPort, |orders| orders.move_to(state, &[transport], home()));
                } else if stalled
                    && let Some(at) = safety.and_then(|s| {
                        retry_cell(s, view, orders, transport, rally, &retry_cells)
                    })
                {
                    orders.move_to_exact(state, transport, at);
                    retry_cells.push(at);
                    state.trips[index].frame = frame;
                } else if transport.mission != Some(MissionType::Move) || distance <= 1
                    || (distance <= 64 && !same_load && safety.is_some_and(|s| {
                        reach_at(s.sim, MovementZone::Normal, rally)
                            .is_some_and(|land| reaches(s.sim, land, transport.cell, 0))
                    }))
                {
                    // Start the timer at the first attempt, then extend it
                    // only when a passenger gets off. A long voyage or a
                    // repeated command is not evidence of a blocked ramp.
                    if !same_load {
                        state.trips[index].frame = frame;
                    }
                    unload_at_home(state, orders, transport, frame, true);
                }
            }
            Leg::Boarding | Leg::Ready => {}
        }
    }
    state.trips.retain(|trip| {
        trip.leg != Leg::Returning
            || own(trip.transport).is_some_and(|transport| {
                (transport.passengers > 0 || distance_sq(transport.cell, state.rally) > 64)
                    && (frame.saturating_sub(trip.frame) < 3000
                        || (safety.is_some() && transport.passengers > 0))
            })
    });
}

// Only a failed crossing that brought passengers back needs a pause.
// Empty returning ships and other boats can still take the next wave.
const ABORTED_FERRY: u8 = 30;

fn retry_cell(
    s: &Crossing<'_>,
    view: &View,
    orders: &Orders<'_>,
    transport: &Own,
    rally: (u16, u16),
    reserved: &[(u16, u16)],
) -> Option<(u16, u16)> {
    let reach = reach_of(s.sim, s.profiles, transport)?;
    let land = reach_at(s.sim, MovementZone::Normal, rally)?;
    [(0, 0), (3, 0), (0, 3), (-3, 0), (0, -3)]
        .into_iter()
        .filter_map(|(x, y)| {
            Some((
                rally.0.checked_add_signed(x)?,
                rally.1.checked_add_signed(y)?,
            ))
        })
        .find(|&at| {
            at != transport.cell
                && !reserved.contains(&at)
                && !s.exposed(at)
                && reaches(s.sim, land, at, 0)
                && reaches(s.sim, reach, at, 0)
                && !orders.blocks_ground_cell(at, false)
                && !view.own.iter().any(|u| u.cell == at)
                && !view.allies.iter().any(|u| u.cell == at)
                && !view.contacts().any(|u| u.cell == at)
        })
}

// The order records the remaining load so a slow ramp is distinguishable
// from a stuck one, including on the first decision after reloading a save.
fn unloading_same_load(state: &ArmyState, ship: &Own) -> bool {
    state
        .orders
        .get(&ship.id)
        .is_some_and(|last| last.kind == ABORTED_FERRY && last.target == u64::from(ship.passengers))
}

fn unload_at_home(
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    ship: &Own,
    frame: u32,
    retry: bool,
) {
    if !retry {
        orders.unload(ship.id);
        return;
    }
    let active = ship.mission == Some(MissionType::Unload);
    if unloading_same_load(state, ship)
        && (active
            || state
                .orders
                .get(&ship.id)
                .is_some_and(|last| frame.saturating_sub(last.frame) < 150))
    {
        return;
    }
    if !active {
        orders.unload(ship.id);
    }
    state.orders.insert(
        ship.id,
        LastOrder {
            kind: ABORTED_FERRY,
            frame,
            target: u64::from(ship.passengers),
        },
    );
}

fn just_returned_loaded(state: &ArmyState, id: u64, frame: u32) -> bool {
    state
        .orders
        .get(&id)
        .is_some_and(|o| o.kind == ABORTED_FERRY && frame.saturating_sub(o.frame) < 1800)
}

/// Where transports land for `target`: land that reaches the target, that
/// a transport of `carrier` reach gets to, with the fewest enemy defenses
/// and units near, the nearer the better.
fn landing_cell(
    sim: &Simulation,
    memory: &Memory,
    profiles: &Profiles,
    orders: &Orders<'_>,
    target: (u16, u16),
    carrier: Reach,
    safety:Option<&Crossing<'_>>,
    blocked: Option<(u16,u16)>,
) -> Option<(u16, u16)> {
    let land = zone_cell(sim, MovementZone::Normal, target)
        .and_then(|cell| reach_at(sim, MovementZone::Normal, cell))?;
    let grid = sim.zone_grid()?;
    let land_map = grid.map_for(land.zone)?;
    let carrier_map = grid.map_for(carrier.zone)?;
    let mut best: Option<(i64, (u16, u16))> = None;
    for r in 4..=30i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(target.0) + dx;
                let y = i32::from(target.1) + dy;
                if x < 1 || y < 1 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                    continue;
                }
                let cell = (x as u16, y as u16);
                if land_map.zone_at(cell.0, cell.1, MovementLayer::Ground) != land.component
                    || carrier_map.zone_at(cell.0, cell.1, MovementLayer::Ground)
                        != carrier.component
                    || blocked.is_some_and(|old| distance_sq(old, cell) <= 100)
                    || orders.blocks_ground_cell(cell, true)
                {
                    continue;
                }
                if let Some(s)=safety {
                    // Unload at the water's edge. A flank must be off the main line of advance.
                    if !(-2..=2).any(|i|(-2..=2).any(|j| {
                        let p=(cell.0.saturating_add_signed(i),cell.1.saturating_add_signed(j));
                        grid.map_for(MovementZone::Water).is_some_and(|m|
                            m.zone_at(p.0,p.1,MovementLayer::Ground)!=0)
                    })) || s.exposed(cell) || (s.flank && distance_to_way_sq(cell,s.home,target)<12*12) {
                        continue;
                    }
                }
                let danger = enemy_near(memory, profiles, cell, 10, true).value;
                let score = danger * 100 + i64::from(r);
                if best.is_none_or(|(s, _)| score < s) {
                    best = Some((score, cell));
                }
            }
        }
        if best.is_some_and(|(score, _)| score < 100) {
            break;
        }
    }
    best.map(|(_, cell)| cell)
}

/// Drops (`AirDrops=`): target squadron size (3 Nighthawks in one coordinated
/// wave); the share of a lift's health, per mille, its way to the landing may
/// cost; how near the target it lands, in cells; how long the team's combined
/// load may take to break the target, in frames; how many targets a drop team
/// weighs; how long a leg may last; how long loaded lifts wait for teammates
/// to finish boarding or building; how near its building a raider looks for
/// the next one, in cells; and how often the army weighs building more lifts.
const LIFTS_MOST: usize = 3;
const MIN_TEAM_LIFTS: usize = 2;
const DROP_LOSS: i64 = 500;
const DROP_NEAR: i32 = 16;
const DROP_KILL_FRAMES: i64 = 1200;
const DROP_TARGETS: usize = 10;
const DROP_LEG_FRAMES: u32 = 1800;
const DROP_STAGE_WAIT_FRAMES: u32 = 1800;
const DROP_START_FRAMES: u32 = 7500;
const DROP_MIN_ARMY: i64 = 8500;
const DROP_FINISH_ARMY: i64 = 6500;
const DROP_MIN_BUILDINGS: usize = 3;
const DROP_BUILD_MONEY: i32 = 1000;
const DROP_FINISH_MONEY: i32 = 400;
const DROP_DEFENSE_RADIUS: i32 = 10;
const DROP_MAX_DEFENSE: i64 = 2600;
const DROP_WINDOW_FRAMES: u32 = 4500;
const DROP_CHANCE_PERCENT: u32 = 50;
const DROP_DIRECT_PENALTY: i64 = 80;
const DROP_FAIL_LIMIT: usize = 2;
const DROP_ROLL_SALT: u64 = 0x4E48_4452;
const RAID_CELLS: i32 = 14;
const LIFT_CHECK_FRAMES: u32 = 300;
/// How long a landing a drop failed at stays shunned, in frames, and how
/// near it a landing counts as the same, in cells (`DropLessons=`).
/// Minimum per-1000-frame building DPS required for non-C4 combat drop
/// infantry (`AirDrops=`). Excludes low-building-damage snipers (`SNIPE`=8,
/// `VIRUS`=12) and dogs (`ADOG`=0) while keeping GIs, GGIs, SEALs, Tanya,
/// Chrono Legionnaires, Flak Troopers, Initiates, and Brutes.
pub(crate) const DROP_MIN_BUILDING_RATE: i64 = 50;
pub(super) const DROP_FAIL_FRAMES: u32 = 5400;
pub(super) const DROP_FAIL_CELLS: i32 = 8;

/// Deterministic per-window roll in `0..100` deciding whether the commander
/// initiates a Nighthawk combat drop in this window.
pub(super) fn drop_roll(lean: u32, frame: u32) -> u32 {
    (lean_hash(lean.wrapping_add(frame / DROP_WINDOW_FRAMES), DROP_ROLL_SALT) % 100) as u32
}

/// Effective damage per 1000 frames a combat infantry unit brings against
/// target building `their`, accounting for instant `C4=yes` sabotage on
/// `CanC4=yes` structures. Engineers, spies, dogs, and snipers return 0.
fn drop_building_rate(profile: &Profile, their: &Profile) -> i64 {
    if profile.kind != Kind::Infantry || profile.spy {
        return 0;
    }
    if profile.c4 && their.can_c4 {
        i64::from(their.hp.max(1)) * 1000 / 150
    } else if profile.rate_vs_buildings() >= DROP_MIN_BUILDING_RATE {
        profile.rate_vs(their)
    } else {
        0
    }
}

/// Whether an infantry profile is eligible for combat Nighthawk drops
/// (combat infantry only — never engineers, spies, dogs, or snipers).
fn is_combat_drop_infantry(profile: &Profile, size_limit: i32) -> bool {
    profile.kind == Kind::Infantry
        && !profile.spy
        && profile.size <= size_limit.max(1)
        && (profile.rate_vs_buildings() >= DROP_MIN_BUILDING_RATE || profile.c4)
}

/// Spaced, non-overlapping walkable rally pads around `rally` for up to 3
/// Nighthawks, assigned deterministically by sorted lift index (0, 1, 2) so
/// two helicopters never collide on the same boarding cell.
fn home_pad_cell(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    rally: (u16, u16),
    slot: usize,
    exclude: &[(u16, u16)],
) -> (u16, u16) {
    let shift = match slot % LIFTS_MOST {
        0 => -4i32,
        1 => 0i32,
        _ => 4i32,
    };
    let max_x = i32::from(view.map_size.0.saturating_sub(2)).max(1);
    let max_y = i32::from(view.map_size.1.saturating_sub(2)).max(1);
    let anchor = (
        (i32::from(rally.0) + shift).clamp(1, max_x) as u16,
        rally.1.clamp(1, max_y as u16),
    );
    let Some(map) = sim
        .zone_grid()
        .and_then(|z| z.map_for(MovementZone::Infantry))
    else {
        return anchor;
    };
    let want_comp = zone_cell(sim, MovementZone::Infantry, rally)
        .and_then(|cell| reach_at(sim, MovementZone::Infantry, cell))
        .map(|r| r.component);
    let own_buildings: Vec<((u16, u16), (i32, i32))> = view
        .own
        .iter()
        .filter(|unit| matches!(unit.kind, Kind::Building | Kind::Defense))
        .filter(|unit| distance_sq(unit.cell, anchor) <= 12 * 12)
        .map(|unit| {
            let size = sim
                .interner()
                .object_type(unit.type_id, rules)
                .map_or((2, 2), |ty| ty.foundation.dimensions());
            (unit.cell, (i32::from(size.0), i32::from(size.1)))
        })
        .collect();
    let blocked = |cell: (u16, u16)| {
        exclude.iter().any(|&other| distance_sq(other, cell) < 4)
            || own_buildings.iter().any(|&(at, (w, h))| {
                let dx = i32::from(cell.0) - i32::from(at.0);
                let dy = i32::from(cell.1) - i32::from(at.1);
                dx >= -w && dx <= w && dy >= -h && dy <= h
            })
    };
    for r in 0..=6i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if r > 0 && dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(anchor.0) + dx;
                let y = i32::from(anchor.1) + dy;
                if x < 1 || y < 1 || x > max_x || y > max_y {
                    continue;
                }
                let cell = (x as u16, y as u16);
                let comp = map.zone_at(cell.0, cell.1, MovementLayer::Ground);
                if comp != 0 && want_comp.is_none_or(|c| c == comp) && !blocked(cell) {
                    return cell;
                }
            }
        }
    }
    anchor
}

/// Currently visible enemy fighting-unit value so Nighthawks don't divert War
/// Factory capacity when actively outnumbered on the battlefield.
fn seen_enemy_army_value(view: &View, profiles: &Profiles) -> i64 {
    let mut force = Force::default();
    for enemy in &view.seen {
        if enemy.kind.fights()
            && let Some(p) = profiles.get(enemy.type_id)
        {
            force.add(enemy.type_id, p, enemy.hp);
        }
    }
    force.value
}

/// Playable map-edge flank waypoint perpendicular to `from -> landing` on side
/// `sign` (`-1` or `+1`), staying inside [`Simulation::playfield_bounds`] so
/// Nighthawks swing wide around the central front line into the enemy's rear.
fn flank_waypoint(
    sim: &Simulation,
    map_size: (u16, u16),
    from: (u16, u16),
    landing: (u16, u16),
    sign: i32,
) -> Option<(u16, u16)> {
    let dx = i32::from(landing.0) - i32::from(from.0);
    let dy = i32::from(landing.1) - i32::from(from.1);
    let dist = isqrt(dx * dx + dy * dy);
    if dist < 16 {
        return None;
    }
    let mid_x = (i32::from(from.0) + i32::from(landing.0)) / 2;
    let mid_y = (i32::from(from.1) + i32::from(landing.1)) / 2;
    let px = -dy * sign;
    let py = dx * sign;
    let bounds = sim.playfield_bounds();
    let max_x = i32::from(map_size.0.saturating_sub(4)).max(4);
    let max_y = i32::from(map_size.1.saturating_sub(4)).max(4);
    let max_push = (dist * 45 / 100).clamp(16, 40);
    let mut last_valid = None;
    let mut prev_valid = None;
    let mut step = 8i32;
    while step <= max_push {
        let cx = mid_x + px * step / dist;
        let cy = mid_y + py * step / dist;
        if cx < 4 || cy < 4 || cx > max_x || cy > max_y {
            break;
        }
        if bounds.is_some_and(|b| !b.contains_geometry_packed(cx, cy)) {
            break;
        }
        prev_valid = last_valid;
        last_valid = Some((cx as u16, cy as u16));
        step += 4;
    }
    // Step 4 cells back from the absolute boundary so the Nighthawk stays
    // cleanly inside the playable diamond.
    prev_valid.or(last_valid)
}

/// Optional center-front shun circle around visible enemy combat units near
/// the midpoint so Nighthawks naturally steer away from the enemy's main army.
fn enemy_front_shun(view: &View, from: (u16, u16), landing: (u16, u16)) -> Option<((u16, u16), i32)> {
    let (mut sx, mut sy, mut count) = (0i64, 0i64, 0i64);
    for enemy in &view.seen {
        if enemy.kind.fights()
            && distance_sq(enemy.cell, from) > 14 * 14
            && distance_sq(enemy.cell, landing) > 14 * 14
        {
            sx += i64::from(enemy.cell.0);
            sy += i64::from(enemy.cell.1);
            count += 1;
        }
    }
    if count < 3 {
        return None;
    }
    let center = ((sx / count) as u16, (sy / count) as u16);
    if distance_sq(center, from) <= 12 * 12 || distance_sq(center, landing) <= 12 * 12 {
        return None;
    }
    Some((center, 10))
}

/// Speed-adjusted effective HP passed to [`route::find`], whose `TILE_FRAMES`
/// constant (`40`) is calibrated for a Speed-6 ground tank. A Speed-14
/// Nighthawk crosses each 4-cell tile ~2.3x faster and therefore takes
/// proportionally less AA fire per tile.
fn lift_route_hp(lift: &Profile) -> i64 {
    i64::from(lift.hp.max(1)) * i64::from(lift.speed.max(6)) / 6
}

/// Plans an AA-avoiding route from `from` to `landing`, preferring wide
/// map-edge flanks over flying straight across the center front line.
#[allow(
    clippy::too_many_arguments,
    reason = "flank route inputs, kept explicit"
)]
fn plan_flank_route(
    sim: &Simulation,
    view: &View,
    dangers: &Dangers,
    fire: &[i64],
    hp: i64,
    from: (u16, u16),
    landing: (u16, u16),
    fails: &[((u16, u16), u32)],
) -> Option<(Vec<(u16, u16)>, i64)> {
    let mut shun: Vec<((u16, u16), i32)> = fails
        .iter()
        .map(|&(cell, _)| (cell, DROP_FAIL_CELLS))
        .collect();
    if let Some(front) = enemy_front_shun(view, from, landing) {
        shun.push(front);
    }
    let mut best: Option<(i64, Vec<(u16, u16)>, i64)> = None;
    for sign in [-1, 1] {
        let Some(flank) = flank_waypoint(sim, view.map_size, from, landing, sign) else {
            continue;
        };
        let Some(leg1) = route::find(sim, dangers, fire, hp, None, from, flank, &shun) else {
            continue;
        };
        if leg1.lost > DROP_LOSS {
            continue;
        }
        let Some(leg2) = route::find(sim, dangers, fire, hp, None, flank, landing, &shun) else {
            continue;
        };
        let lost = leg1.lost + leg2.lost;
        if lost > DROP_LOSS {
            continue;
        }
        let mut turns = leg1.turns;
        if turns.last() == leg2.turns.first() {
            turns.pop();
        }
        turns.extend(leg2.turns);
        if turns.is_empty() {
            turns.push(landing);
        }
        if best.as_ref().is_none_or(|(rank, _, _)| lost < *rank) {
            best = Some((lost, turns, lost));
        }
    }
    if let Some(direct) = route::find(sim, dangers, fire, hp, None, from, landing, &shun)
        && direct.lost <= DROP_LOSS
    {
        let rank = direct.lost + DROP_DIRECT_PENALTY;
        if best.as_ref().is_none_or(|(top, _, _)| rank < *top) {
            best = Some((rank, direct.turns, direct.lost));
        }
    }
    best.map(|(_, turns, lost)| (turns, lost))
}

/// Open seats across staged/wanted flying transports that need combat drop
/// infantry trained at the Barracks (`AirDrops=`). Only triggers once at least
/// one Nighthawk is already at home, drops are not locked out by AA failures or
/// an active home raid, and a scouted enemy land base exists.
pub(super) fn lift_seats_needed(
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> i64 {
    if !tuning.air_drops || tuning.turtle {
        return 0;
    }
    if (tuning.drop_lessons && state.drop_fails.len() >= DROP_FAIL_LIMIT)
        || (state.raid > 0 && view.frame.saturating_sub(state.raid_frame) < 300)
    {
        return 0;
    }
    let land_buildings = memory
        .objects
        .values()
        .filter(|obj| {
            obj.building
                && profiles
                    .get(obj.type_id)
                    .is_some_and(|p| !p.naval && !p.mobile_refinery)
        })
        .count();
    if land_buildings < DROP_MIN_BUILDINGS {
        return 0;
    }
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let at_home =
        |cell: (u16, u16)| distance_sq(cell, view.base_center) <= home_radius * home_radius;
    let lifts_at_home: Vec<&Own> = view
        .own
        .iter()
        .filter(|unit| unit.kind == Kind::Transport && !unit.in_team)
        .filter(|unit| {
            profiles
                .get(unit.type_id)
                .is_some_and(|p| p.flies && !p.no_manual_enter)
        })
        .filter(|lift| {
            !state.drops.iter().any(|drop| {
                drop.lift == lift.id && matches!(drop.leg, Leg::Crossing | Leg::Landing)
            })
        })
        .collect();
    if lifts_at_home.is_empty() || (lifts_at_home.len() < MIN_TEAM_LIFTS && !state.lift_wanted) {
        return 0;
    }
    let lift_profile = lifts_at_home
        .first()
        .and_then(|lift| profiles.get(lift.type_id))
        .or_else(|| profiles.lifts().next().map(|(_, p)| p));
    let Some(lift_profile) = lift_profile else {
        return 0;
    };
    if lift_profile.no_manual_enter {
        return 0;
    }
    let seats_per_lift = i64::from(lift_profile.passengers.max(0));
    if seats_per_lift <= 0 {
        return 0;
    }
    let desired_lifts = (lifts_at_home.len() as i64 + i64::from(state.lift_wanted))
        .min(LIFTS_MOST as i64);
    let mut already_aboard: i64 = 0;
    for lift in &lifts_at_home {
        already_aboard += i64::from(lift.passengers);
    }
    let combat_infantry_home: i64 = view
        .own
        .iter()
        .filter(|unit| {
            !unit.in_team
                && !unit.docked
                && at_home(unit.cell)
                && !state.boarding.contains_key(&unit.id)
                && !state.raiders.contains_key(&unit.id)
                && profiles
                    .get(unit.type_id)
                    .is_some_and(|p| is_combat_drop_infantry(p, lift_profile.size_limit))
        })
        .filter_map(|unit| profiles.get(unit.type_id))
        .map(|p| i64::from(p.size.max(1)))
        .sum();
    let total_target = desired_lifts * seats_per_lift;
    (total_target - already_aboard - combat_infantry_home).max(0)
}

/// One coordinated target + spaced landing + AA-avoiding route for a team of
/// Nighthawks.
struct TeamMission {
    target: u64,
    target_type: InternedId,
    landings: Vec<(u16, u16)>,
    routes: Vec<Vec<(u16, u16)>>,
    odds: i64,
    defense: i64,
    worst_lost: i64,
}

/// Candidate enemy land buildings ordered by behind-enemy-lines drop value:
/// prefers undefended high-value non-defense base structures further back in
/// the enemy base, skipping Naval Yards and mobile refineries (`YAREFN`).
fn ranked_drop_targets(
    _sim: &Simulation,
    _rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    buildings: &[(u64, (u16, u16), InternedId)],
) -> Vec<(i64, u64, (u16, u16), InternedId)> {
    let has_non_defense = buildings.iter().any(|&(_, _, type_id)| {
        profiles
            .get(type_id)
            .is_some_and(|p| p.kind != Kind::Defense && !p.mobile_refinery && !p.naval)
    });
    let nearest_dist = buildings
        .iter()
        .map(|&(_, cell, _)| isqrt(distance_sq(cell, view.base_center)))
        .min()
        .unwrap_or(0);
    let mut targets: Vec<(i64, u64, (u16, u16), InternedId)> = buildings
        .iter()
        .filter_map(|&(id, cell, type_id)| {
            let profile = profiles.get(type_id)?;
            if profile.mobile_refinery || profile.naval {
                return None;
            }
            if has_non_defense && profile.kind == Kind::Defense {
                return None;
            }
            let worth = building_worth(profiles, type_id);
            if worth <= 0 {
                return None;
            }
            let defense = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
            let dist = isqrt(distance_sq(cell, view.base_center));
            let rear_bonus = if dist > nearest_dist + 6 { 125 } else { 100 };
            let score = worth * rear_bonus / 100 * 1000 / (1000 + defense.value);
            Some((score, id, cell, type_id))
        })
        .collect();
    targets.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    targets
}

/// First ranked enemy land building that passes landing, `drop_fails`, local
/// defense, and AA-safe flank-route checks — shared by build gating and
/// boarding target selection so boarding never picks an unvalidated target.
#[allow(
    clippy::too_many_arguments,
    reason = "the drop's inputs, kept explicit"
)]
fn first_viable_drop_target(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    lift: &Profile,
    from: (u16, u16),
    buildings: &[(u64, (u16, u16), InternedId)],
    fails: &[((u16, u16), u32)],
    count: usize,
) -> Option<(u64, (u16, u16), InternedId, Vec<(u16, u16)>)> {
    if buildings.is_empty() || lift.passengers <= 0 {
        return None;
    }
    let targets = ranked_drop_targets(sim, rules, view, memory, profiles, tuning, buildings);
    let fire = dangers.map(|dangers| dangers.fire_at(profiles, lift));
    for &(_, id, cell, type_id) in targets.iter().take(DROP_TARGETS) {
        let Some(pads) = squad_pads(count, |used| drop_landing_excluding(
            sim,
            view,
            rules,
            memory,
            profiles,
            cell,
            tuning.next_gen.then_some(&[]),
            used,
        )) else {
            continue;
        };
        let landing = pads[0];
        if fails
            .iter()
            .any(|&(failed, _)| distance_sq(failed, landing) <= DROP_FAIL_CELLS * DROP_FAIL_CELLS)
        {
            continue;
        }
        let defense = enemy_near(memory, profiles, landing, DROP_DEFENSE_RADIUS, true);
        if defense.value > DROP_MAX_DEFENSE {
            continue;
        }
        let safe_way = match (dangers, fire.as_ref()) {
            (Some(dangers), Some(fire)) => plan_flank_route(
                sim,
                view,
                dangers,
                fire,
                lift_route_hp(lift),
                from,
                landing,
                fails,
            )
            .is_some_and(|(path,_)| clear_route(view, profiles, from, &path, landing)),
            _ => clear_leg(view, profiles, from, landing),
        };
        if safe_way {
            return Some((id, cell, type_id, pads));
        }
    }
    None
}

/// Plans a coordinated drop mission (shared rear-base land target, distinct
/// spaced land landings, and AA-avoiding routes) for a loaded team of
/// `lift_origins` Nighthawks carrying combined combat infantry `team_riders`.
#[allow(
    clippy::too_many_arguments,
    reason = "the team drop's inputs, kept explicit"
)]
fn choose_team_mission(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    lift_profile: &Profile,
    lift_origins: &[(u16, u16)],
    team_riders: &[(&Profile, i32, InternedId)],
    buildings: &[(u64, (u16, u16), InternedId)],
    fails: &[((u16, u16), u32)],
    distracted: bool,
) -> Option<TeamMission> {
    if lift_origins.is_empty() || team_riders.is_empty() || buildings.is_empty() {
        return None;
    }
    let targets = ranked_drop_targets(sim, rules, view, memory, profiles, tuning, buildings);
    let fire = dangers.map(|dangers| dangers.fire_at(profiles, lift_profile));
    let armor: Vec<_> = team_riders.iter().map(|(p, _, _)| p.armor).collect();
    let mut team_force = Force::default();
    for &(profile, hp, type_id) in team_riders {
        team_force.add(type_id, profile, hp);
    }
    let need_odds = if distracted { 90 } else { 115 };
    let mut best: Option<(i64, TeamMission)> = None;
    for &(score, id, cell, type_id) in targets.iter().take(DROP_TARGETS) {
        let Some(their) = profiles.get(type_id) else {
            continue;
        };
        let hp = i64::from(
            memory
                .objects
                .get(&id)
                .map_or(their.hp, |object| object.hp)
                .max(1),
        );
        let rate: i64 = team_riders
            .iter()
            .map(|&(profile, _, _)| drop_building_rate(profile, their))
            .sum();
        if rate * DROP_KILL_FRAMES / 1000 < hp {
            continue;
        }
        // Nighthawks always unload onto land (`MovementZone::Infantry`) even
        // when mixed teams include amphibious SEALs/Tanya alongside GIs/GGIs.
        let Some(landings) = squad_pads(lift_origins.len(), |used| drop_landing_excluding(
            sim, view, rules, memory, profiles, cell, tuning.next_gen.then_some(&armor), used,
        )) else { continue };
        if landings.iter().any(|&landing| {
            fails.iter().any(|&(failed, _)| {
                distance_sq(failed, landing) <= DROP_FAIL_CELLS * DROP_FAIL_CELLS
            })
        }) {
            continue;
        }
        let primary_landing = landings[0];
        let defense = enemy_near(memory, profiles, primary_landing, DROP_DEFENSE_RADIUS, true);
        let odds = ratio(&team_force, &defense, profiles);
        if odds < need_odds {
            continue;
        }
        // Route each Nighthawk around known AA and wide along the quiet map edge
        // to its assigned landing cell.
        let mut routes = Vec::with_capacity(lift_origins.len());
        let mut worst_lost = 0i64;
        let mut route_ok = true;
        for (&from, &landing) in lift_origins.iter().zip(landings.iter()) {
            match (dangers, fire.as_ref()) {
                (Some(dangers), Some(fire)) => {
                    match plan_flank_route(
                        sim,
                        view,
                        dangers,
                        fire,
                        lift_route_hp(lift_profile),
                        from,
                        landing,
                        fails,
                    ) {
                        Some((turns, lost)) if clear_route(view, profiles, from, &turns, landing) => {
                            worst_lost = worst_lost.max(lost);
                            routes.push(turns);
                        }
                        _ => {
                            route_ok = false;
                            break;
                        }
                    }
                }
                _ if clear_leg(view, profiles, from, landing) => routes.push(vec![landing]),
                _ => { route_ok = false; break; }
            }
        }
        if !route_ok {
            continue;
        }
        let final_score = score * (1000 - worst_lost) / 1000;
        if best.as_ref().is_none_or(|(top, _)| final_score > *top) {
            best = Some((
                final_score,
                TeamMission {
                    target: id,
                    target_type: type_id,
                    landings,
                    routes,
                    odds,
                    defense: defense.value,
                    worst_lost,
                },
            ));
        }
    }
    best.map(|(_, mission)| mission)
}

// A low expected loss on a long route can hide one fatal crossing.
// Validate the exact segments the lift will fly, including shortcuts.
pub(super) fn clear_leg(view: &View, profiles: &Profiles, from: (u16,u16), to: (u16,u16)) -> bool {
    !view.contacts().any(|e| staging::contact_range(e,profiles,false,true)
        .is_some_and(|r| r>0 && distance_to_way_sq(e.cell, from, to) <= (r.min(64)+3).pow(2)))
}

// An ambush can start on top of the lift. Then allow an escape leg
// only if it opens distance immediately and crosses no new screen.
pub(super) fn return_leg(view:&View, profiles:&Profiles, from:(u16,u16), to:(u16,u16)) -> bool {
    view.contacts().all(|e| {
        let Some(r) = staging::contact_range(e,profiles,false,true).filter(|&r|r>0) else {return true};
        let d = distance_sq(e.cell,from);
        let near = distance_to_way_sq(e.cell,from,to);
        near > (r.min(64)+3).pow(2) || (near >= d && distance_sq(e.cell,to) > d)
    })
}

/// For a short shuttle flight, validate both legs before committing to a
/// turn. Keep the current turn while it still works. An approaching screen
/// may already cover the lift, in which case the first leg must lead out.
pub(super) fn shuttle_leg(
    sim: &Simulation, view: &View, profiles: &Profiles, from: (u16, u16),
    to: (u16, u16), previous: Option<(u16, u16)>,
) -> Option<(u16, u16)> {
    if !clear_leg(view, profiles, to, to) {
        return None;
    }
    if return_leg(view, profiles, from, to) {
        return Some(to);
    }
    let safe = |&turn: &(u16,u16)| {
        distance_sq(from, turn) > 4
            && return_leg(view, profiles, from, turn)
            && clear_leg(view, profiles, turn, to)
    };
    previous.filter(safe).or_else(|| {
        [-1, 1].into_iter()
            .filter_map(|sign| flank_waypoint(sim, view.map_size, from, to, sign))
            .filter(safe)
            .min_by_key(|&c| distance_sq(from, c) + distance_sq(c, to))
    })
}

fn clear_route(view: &View, profiles: &Profiles, mut from: (u16,u16), turns: &[(u16,u16)], end: (u16,u16)) -> bool {
    turns.iter().chain([&end]).all(|&to| {
        let clear = clear_leg(view, profiles, from, to);
        from = to;
        clear
    })
}


/// Live enemy anti-aircraft DPS visible near `cell` (fair vision only).
fn live_aa_near(view: &View, profiles: &Profiles, lift_profile: &Profile, cell: (u16, u16)) -> i64 {
    view.seen
        .iter()
        .filter(|enemy| distance_sq(enemy.cell, cell) <= 9 * 9)
        .filter_map(|enemy| profiles.get(enemy.type_id))
        .map(|their| their.rate_vs(lift_profile))
        .sum()
}

/// Flying transports (Nighthawks: [`Kind::Transport`] that fly) stage combat
/// infantry (GIs, Guardian GIs, SEALs, Tanya — never engineers) into teams of
/// preferably 3 helicopters, launch together along an AA-avoiding route to
/// spaced rear-base landings, unload simultaneously, and return home.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn air_drops(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    free: &[&Own],
    lifts: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    barracks: bool,
    raided: bool,
    army_value: i64,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    if !tuning.air_drops && !tuning.multi_tactics && (!tuning.next_gen || state.raiders.is_empty()) {
        state.drops.clear();
        state.raiders.clear();
        state.lift_wanted = false;
        return Vec::new();
    }
    let own = |id: u64| view.unit(id);
    // Raiders from air drops, amphibious landings or the Chronosphere go
    // for their building (C4 commandos plant C4 on CanC4= structures), then
    // the next one near; with none left they rejoin the army.
    let abilities_claimed = module_claims(
        sim.houses(),
        sim.ext_modules(),
        view.owner,
        vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
    );
    // Transfer each passenger before the free army is computed, even
    // while the rest of the squad is still unloading.
    if tuning.next_gen && tuning.air_drops {
        for drop in state.drops.iter_mut().filter(|d| d.leg == Leg::Landing) {
            drop.passengers.retain(|&id| {
                if own(id).is_some_and(|u| distance_sq(u.cell, drop.landing) <= 6 * 6)
                    && !aboard(sim, id, drop.lift)
                {
                    state.raiders.insert(id, drop.target);
                    false
                } else {
                    true
                }
            });
        }
    }
    let raiders = std::mem::take(&mut state.raiders);
    for (id, target) in raiders {
        if tuning.next_gen && orders.held(id) {
            state.raiders.insert(id, target);
            continue;
        }
        let Some(unit) = own(id) else {
            continue;
        };
        let viable = |type_id| !tuning.next_gen || unit.kind == Kind::Infantry
            || (unit.kind == Kind::Vehicle
                && profiles.get(type_id).is_some_and(|p| can_raid(profiles, unit, Some(p))));
        let is_c4 = profiles.get(unit.type_id).is_some_and(|p| p.c4);
        let next = if memory
            .objects
            .get(&target)
            .is_some_and(|object| object.building && viable(object.type_id) && (!tuning.next_gen
                || unit.kind != Kind::Vehicle || sim.zone_grid().is_none()
                || unit_reaches(sim, profiles, unit, object.cell, 4)))
        {
            Some(target)
        } else {
            buildings
                .iter()
                .filter(|&&(_, cell, type_id)| {
                    distance_sq(cell, unit.cell) <= RAID_CELLS * RAID_CELLS
                        && viable(type_id)
                        && building_worth(profiles, type_id) > 0
                        && profiles.get(type_id).is_some_and(|p| !p.naval)
                        && (sim.zone_grid().is_none() || unit_reaches(sim, profiles, unit, cell, 4))
                })
                .min_by_key(|&&(other, cell, type_id)| {
                    let c4_pref = !(is_c4 && profiles.get(type_id).is_some_and(|p| p.can_c4));
                    (c4_pref, distance_sq(cell, unit.cell), other)
                })
                .map(|&(other, _, _)| other)
        };
        if let Some(next) = next {
            let can_c4_target = is_c4
                && !abilities_claimed
                && memory
                    .objects
                    .get(&next)
                    .and_then(|object| profiles.get(object.type_id))
                    .is_some_and(|p| p.can_c4);
            if can_c4_target && view.contact(next).is_some() {
                orders.plant_c4(state, unit, next);
            } else if let Some(contact) = view.contact(next) {
                orders.attack(state, &[unit], contact);
            } else if let Some(last) = memory.objects.get(&next) {
                // A raid's own approach is part of the engagement, even
                // while the main army is returning to base.
                orders.during(Duty::Engage, |o| o.attack_move(state, &[unit], last.cell));
            }
            state.raiders.insert(id, next);
        }
    }
    let mut taken: Vec<u64> = state.raiders.keys().copied().collect();
    if !tuning.air_drops {
        state.drops.clear();
        state.lift_wanted = false;
        return taken;
    }
    let name = |id: u64| {
        memory
            .objects
            .get(&id)
            .map_or("?", |object| sim.interner().resolve(object.type_id))
    };
    let names = |ids: &[u64]| {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for unit in ids.iter().filter_map(|&id| own(id)) {
            *counts
                .entry(sim.interner().resolve(unit.type_id))
                .or_default() += 1;
        }
        counts
            .iter()
            .map(|(type_name, count)| format!("{count}x{type_name}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    // Drops of lifts that are gone end; passengers that are gone leave. A
    // lift lost on its way out marks its landing as one that fails
    // (`DropLessons=`), as does one that does not get there.
    state
        .drop_fails
        .retain(|&(_, at)| frame.saturating_sub(at) < DROP_FAIL_FRAMES);
    if !tuning.drop_lessons && !tuning.air_lessons {
        state.drop_fails.clear();
    }
    let mut shot_down = Vec::new();
    state.drops.retain(|drop| {
        let alive = lifts.iter().any(|lift| lift.id == drop.lift);
        if !alive && matches!(drop.leg, Leg::Crossing | Leg::Landing) {
            shot_down.push((drop.lift, drop.landing));
        }
        alive
    });
    for (lift, landing) in shot_down {
        log.push(format!(
            "drop: lift {} was lost on its way to {:?}",
            lift, landing
        ));
        if tuning.drop_lessons {
            state.drop_fails.push((landing, frame));
        }
    }
    for drop in &mut state.drops {
        let lift = drop.lift;
        drop.passengers
            .retain(|&id| own(id).is_some() || aboard(sim, id, lift));
    }

    // Assign each owned Nighthawk a unique, non-colliding walkable home pad by
    // sorted entity ID so 3-lift squadrons never stack on the same boarding cell.
    let mut sorted_lift_ids: Vec<u64> = lifts.iter().map(|lift| lift.id).collect();
    sorted_lift_ids.sort_unstable();
    let mut home_pads: BTreeMap<u64, (u16, u16)> = BTreeMap::new();
    let mut used_pads: Vec<(u16, u16)> = Vec::with_capacity(sorted_lift_ids.len());
    for (slot, &lift_id) in sorted_lift_ids.iter().enumerate() {
        let pad = home_pad_cell(sim, rules, view, state.rally, slot, &used_pads);
        used_pads.push(pad);
        home_pads.insert(lift_id, pad);
    }
    let rally = state.rally;
    let pad_for = |lift_id: u64| home_pads.get(&lift_id).copied().unwrap_or(rally);

    // Emergency home defense: if our base is being overrun while staged drops
    // are still sitting at home, unload them so those troops defend our base.
    let home_emergency = raided && army_value < 3000;

    // Advance active drops (Boarding -> Ready; Crossing -> Landing -> Returning).
    for index in 0..state.drops.len() {
        let drop = state.drops[index].clone();
        let Some(lift) = own(drop.lift) else {
            continue;
        };
        let since = frame.saturating_sub(drop.frame);
        let mut leg = drop.leg;
        let spot = pad_for(lift.id);
        match drop.leg {
            Leg::Boarding => {
                if home_emergency {
                    // Release walking troops immediately so they defend the base.
                    state.drops[index]
                        .passengers
                        .retain(|&id| aboard(sim, id, lift.id));
                    if lift.passengers > 0 && distance_sq(lift.cell, spot) <= 4 {
                        orders.unload(lift.id);
                    }
                    leg = Leg::Returning;
                } else {
                    let outside: Vec<&Own> =
                        drop.passengers.iter().filter_map(|&id| own(id)).collect();
                    let passengers: Vec<u64> = drop
                        .passengers
                        .iter()
                        .copied()
                        .filter(|&id| aboard(sim, id, lift.id))
                        .collect();
                    let cap = profiles.get(lift.type_id).map_or(5, |p| p.passengers);
                    let min_ready = ((cap + 1) / 2).max(2) as usize;
                    if outside.is_empty() || since > BOARD_FRAMES {
                        if passengers.len() >= min_ready.min(drop.passengers.len().max(1))
                            && !passengers.is_empty()
                        {
                            log.push(format!(
                                "drop: {} {} loaded {} troops and holds ready for team launch",
                                sim.interner().resolve(lift.type_id),
                                lift.id,
                                passengers.len()
                            ));
                            leg = Leg::Ready;
                        } else {
                            if lift.passengers > 0 && distance_sq(lift.cell, spot) <= 4 {
                                orders.unload(lift.id);
                            }
                            leg = Leg::Returning;
                        }
                        state.drops[index].passengers = passengers;
                    } else {
                        // Deployed GIs/GGIs must fold sandbags before entering a Nighthawk;
                        // never re-toggle while a deploy transition or recent toggle is active.
                        let mut walking = Vec::with_capacity(outside.len());
                        for unit in outside {
                            if unit.deploy_transitioning {
                                continue;
                            }
                            if unit.deployed {
                                let recent = state.orders.get(&unit.id).is_some_and(|last| {
                                    last.kind == DEPLOY && frame.saturating_sub(last.frame) < 90
                                });
                                if !recent {
                                    orders.deploy(state, unit);
                                }
                            } else {
                                walking.push(unit);
                            }
                        }
                        if !walking.is_empty() {
                            orders.enter(state, &walking, lift.id);
                        }
                        if passengers.is_empty() && since > 240 && distance_sq(lift.cell, spot) > 4
                        {
                            if return_leg(view, profiles, lift.cell, spot) {
                                orders.move_to_exact(state, lift, spot);
                            }
                        } else {
                            orders.hold(lift.id);
                        }
                    }
                }
            }
            Leg::Ready => {
                if home_emergency || lift.passengers == 0 {
                    if lift.passengers > 0 && distance_sq(lift.cell, spot) <= 4 {
                        orders.unload(lift.id);
                    }
                    leg = Leg::Returning;
                } else {
                    orders.hold(lift.id);
                }
            }
            Leg::Crossing => {
                let landing_dist_sq = distance_sq(lift.cell, drop.landing);
                let fatal_landing_aa = landing_dist_sq > 4 * 4
                    && landing_dist_sq <= 14 * 14
                    && profiles.get(lift.type_id).is_some_and(|lift_p| {
                        live_aa_near(view, profiles, lift_p, drop.landing) * 120 / 1000
                            >= i64::from(lift.hp.max(1))
                    });
                let fatal_ambush_aa = landing_dist_sq > 6 * 6
                    && profiles.get(lift.type_id).is_some_and(|lift_p| {
                        live_aa_near(view, profiles, lift_p, lift.cell) * 90 / 1000
                            >= i64::from(lift.hp.max(1))
                    });
                let closing = tuning.next_gen && landing_dist_sq <= 4
                    && memory.objects.get(&drop.target).is_none_or(|goal| {
                        let armor: Vec<_> = lift.cargo.iter()
                            .filter_map(|&id| profiles.get(id).map(|p| p.armor)).collect();
                        let guns = view.contacts().filter_map(|e| ground_cover(profiles, e, &armor));
                        approach_cost(lift.cell, goal.cell, guns).is_none()
                    });
                let unsafe_pad = closing || !clear_leg(view, profiles, drop.landing, drop.landing)
                    || view.contacts().any(|e| staging::contact_range(e,profiles,true,false).is_some_and(|r|
                        r > 0 && distance_sq(e.cell, drop.landing) <= (r.min(64)+3).pow(2)));
                if unsafe_pad || fatal_landing_aa || fatal_ambush_aa {
                    let aa_spot = if fatal_landing_aa {
                        drop.landing
                    } else {
                        lift.cell
                    };
                    log.push(format!(
                        "drop: {} {} finds unsafe approach at {:?} and returns home",
                        sim.interner().resolve(lift.type_id),
                        lift.id,
                        aa_spot
                    ));
                    if tuning.drop_lessons {
                        state.drop_fails.push((aa_spot, frame));
                    }
                    leg = Leg::Returning;
                } else if landing_dist_sq <= 4 {
                    orders.unload(lift.id);
                    leg = Leg::Landing;
                } else if since > DROP_LEG_FRAMES {
                    log.push(format!(
                        "drop: {} {} did not get to {:?}; it brings its load home",
                        sim.interner().resolve(lift.type_id),
                        lift.id,
                        drop.landing
                    ));
                    if tuning.drop_lessons {
                        state.drop_fails.push((drop.landing, frame));
                    }
                    leg = Leg::Returning;
                } else {
                    let mut turns = drop.turns.clone();
                    let mut reached = false;
                    if tuning.drop_lessons {
                        while turns.len() > 1
                            && distance_sq(lift.cell, turns[0]) <= ROUTE_NEAR * ROUTE_NEAR
                        {
                            turns.remove(0);
                            reached = true;
                        }
                    }
                    let turn = if tuning.drop_lessons {
                        turns.first().copied().unwrap_or(drop.landing)
                    } else {
                        let way = Way {
                            turns: drop.turns.clone(),
                            ..Way::default()
                        };
                        way.next_from(lift.cell, ROUTE_NEAR).unwrap_or(drop.landing)
                    };
                    if reached {
                        state.drops[index].turns = turns;
                        state.drops[index].frame = frame;
                    }
                    if clear_leg(view, profiles, lift.cell, turn) {
                        orders.move_to_exact(state, lift, turn);
                    } else {
                        leg = Leg::Returning;
                    }
                }
            }
            Leg::Landing => {
                if lift.passengers == 0 {
                    for &id in &drop.passengers {
                        state.raiders.insert(id, drop.target);
                        taken.push(id);
                    }
                    log.push(format!(
                        "drop: {} {} finished unloading at {:?} for {}",
                        sim.interner().resolve(lift.type_id),
                        lift.id,
                        lift.cell,
                        name(drop.target)
                    ));
                    state.drops[index].passengers.clear();
                    leg = Leg::Returning;
                } else if since > DROP_LEG_FRAMES / 2 {
                    if tuning.drop_lessons {
                        state.drop_fails.push((drop.landing, frame));
                    }
                    leg = Leg::Returning;
                } else if since > 0 && since % 150 < tuning.think_frames.max(1) as u32 {
                    orders.unload(lift.id);
                }
            }
            Leg::Returning => {
                // Always fly to the lift's walkable home pad before unloading
                // so a loaded Nighthawk never tries to unload over buildings or
                // stalls when `spot` is > 8 cells from `state.rally`.
                if lift.passengers > 0 && distance_sq(lift.cell, spot) <= 4 {
                    if since == 0 || since % 150 < tuning.think_frames.max(1) as u32 {
                        orders.unload(lift.id);
                    }
                } else {
                    if return_leg(view, profiles, lift.cell, spot) {
                        orders.move_to_exact(state, lift, spot);
                    } else if let (Some(grid), Some(ty)) = (dangers, profiles.get(lift.type_id)) {
                        let fire = grid.fire_at(profiles, ty);
                        if let Some(way) = route::find(sim, grid, &fire, i64::from(lift.hp), None, lift.cell, spot, &[]) {
                            let turn = way.next_from(lift.cell, 2).unwrap_or(spot);
                            if return_leg(view, profiles, lift.cell, turn) {
                                orders.move_to_exact(state, lift, turn);
                            }
                        }
                    }
                }
            }
        }
        if leg == Leg::Returning && drop.leg == Leg::Crossing {
            // Cancel the outgoing move immediately, even if home is blocked.
            if return_leg(view, profiles, lift.cell, spot) {
                orders.move_to_exact(state, lift, spot);
            } else {
                orders.push([Command::Stop { entity_id: lift.id }]);
                state.orders.remove(&lift.id);
            }
        }
        if leg != drop.leg {
            state.drops[index].leg = leg;
            state.drops[index].frame = frame;
        }
    }
    // A drop ends home, empty (at either its assigned walkable pad or rally).
    state.drops.retain(|drop| {
        drop.leg != Leg::Returning
            || own(drop.lift).is_none_or(|lift| {
                let spot = pad_for(lift.id);
                lift.passengers > 0
                    || (distance_sq(lift.cell, spot) > 9
                        && distance_sq(lift.cell, state.rally) > 81)
            })
    });
    taken.extend(
        state
            .drops
            .iter()
            .flat_map(|drop| drop.passengers.iter().copied()),
    );

    // Busy lifts and orders count towards the production cap. Only
    // the free lifts supplied by the tactical planner may actually fly.
    let is_lift = |id| {
        profiles
            .get(id)
            .is_some_and(|p| p.kind == Kind::Transport && p.flies && !p.no_manual_enter)
    };
    let lifts_building = super::super::supply::pending(sim, view)
        .filter(|&id| is_lift(id))
        .count();
    let total_lifts = lifts_building + view.own.iter().filter(|u| is_lift(u.type_id)).count();
    let in_flight = state
        .drops
        .iter()
        .any(|drop| matches!(drop.leg, Leg::Crossing | Leg::Landing));
    let staged_drops = state
        .drops
        .iter()
        .any(|drop| matches!(drop.leg, Leg::Boarding | Leg::Ready));
    let money = crate::sim::credit_income::available_money(sim.houses(), view.owner);
    let fails = if tuning.drop_lessons {
        state.drop_fails.clone()
    } else {
        Vec::new()
    };
    let lift_type = profiles.lifts().find(|&(type_id, _)| {
        sim.interner()
            .object_type(type_id, rules)
            .is_some_and(|object| buildable(sim, rules, view.owner, object))
    });

    // `RecheckTargets=`: drops go for no building it leaves be a while and
    // does not see.
    let kept: Vec<(u64, (u16, u16), InternedId)>;
    let buildings = if tuning.recheck_targets && !state.avoid.is_empty() {
        kept = buildings
            .iter()
            .filter(|(id, _, _)| !left_be_unseen(view, state, *id))
            .copied()
            .collect();
        &kept[..]
    } else {
        buildings
    };
    // Decide whether we want to build another Nighthawk (up to LIFTS_MOST = 3):
    // - From 0 lifts: wait for a stable mid/late-game economy, scouted enemy
    //   base, competitive ground army, and a deterministic random roll
    //   (`drop_roll`) so some matches/phases commit to a 3-Nighthawk raid and
    //   others stick to standard ground/air play.
    // - Once committed (1..2 lifts owned): finish assembling the 3-helicopter
    //   squadron while a viable AA-safe flank route exists and we haven't just
    //   fed lifts into an AA wall (`drop_fails.len() < DROP_FAIL_LIMIT`).
    let enemy_army = seen_enemy_army_value(view, profiles);
    let rolled_yes = drop_roll(state.lean, frame) < DROP_CHANCE_PERCENT;
    let land_buildings = buildings
        .iter()
        .filter(|&&(_, _, type_id)| {
            profiles
                .get(type_id)
                .is_some_and(|p| !p.naval && !p.mobile_refinery)
        })
        .count();
    let scouted_base = land_buildings >= DROP_MIN_BUILDINGS;
    let build_blocked = !barracks
        || raided
        || in_flight
        || !scouted_base
        || (tuning.drop_lessons && state.drop_fails.len() >= DROP_FAIL_LIMIT);
    if total_lifts >= LIFTS_MOST || build_blocked {
        state.lift_wanted = false;
    } else if frame % LIFT_CHECK_FRAMES < tuning.think_frames.max(1) as u32 || total_lifts > 0 {
        state.lift_wanted = lift_type.is_some_and(|(_, profile)| {
            if total_lifts == 0 {
                frame >= DROP_START_FRAMES
                    && army_value >= DROP_MIN_ARMY
                    && army_value * 100 >= enemy_army * 75
                    && money >= DROP_BUILD_MONEY
                    && rolled_yes
                    && first_viable_drop_target(
                        sim,
                        rules,
                        view,
                        memory,
                        profiles,
                        tuning,
                        dangers,
                        profile,
                        state.rally,
                        buildings,
                        &fails,
                        MIN_TEAM_LIFTS,
                    )
                    .is_some()
            } else {
                army_value >= DROP_FINISH_ARMY
                    && army_value * 100 >= enemy_army * 70
                    && money >= DROP_FINISH_MONEY
                    && first_viable_drop_target(
                        sim,
                        rules,
                        view,
                        memory,
                        profiles,
                        tuning,
                        dangers,
                        profile,
                        state.rally,
                        buildings,
                        &fails,
                        MIN_TEAM_LIFTS,
                    )
                    .is_some()
            }
        });
    }

    // Idle lifts at home: wait until our full 3-Nighthawk squadron is home
    // (or >= 2 if we aren't building a 3rd) BEFORE locking combat infantry in
    // Leg::Boarding, so all helicopters fill together and launch in 1 go!
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let at_home =
        |cell: (u16, u16)| distance_sq(cell, view.base_center) <= home_radius * home_radius;
    let mut candidates: Vec<&Own> = free
        .iter()
        .copied()
        .filter(|unit| {
            unit.kind == Kind::Infantry
                && !unit.docked
                && at_home(unit.cell)
                && !taken.contains(&unit.id)
                && !state.boarding.contains_key(&unit.id)
                && !orders.held(unit.id)
                && profiles.get(unit.type_id).is_some_and(|p| !p.spy)
        })
        .collect();
    let idle: Vec<&Own> = lifts
        .iter()
        .copied()
        .filter(|lift| !state.drops.iter().any(|drop| drop.lift == lift.id))
        .collect();
    let idle_at_home: Vec<&Own> = idle
        .iter()
        .copied()
        .filter(|lift| {
            at_home(lift.cell)
                && profiles
                    .get(lift.type_id)
                    .is_some_and(|p| !p.no_manual_enter)
        })
        .collect();

    let staged_count = state
        .drops
        .iter()
        .filter(|d| matches!(d.leg, Leg::Boarding | Leg::Ready))
        .count();
    let squadron_ready_to_board = if staged_drops {
        !idle_at_home.is_empty() && staged_count < LIFTS_MOST
    } else {
        idle_at_home.len() >= LIFTS_MOST
            || (idle_at_home.len() >= MIN_TEAM_LIFTS
                && lifts_building == 0
                && !state.lift_wanted)
    };
    let viable_target = if squadron_ready_to_board {
        idle_at_home
            .first()
            .and_then(|lift| profiles.get(lift.type_id))
            .and_then(|lift_p| {
                first_viable_drop_target(
                    sim,
                    rules,
                    view,
                    memory,
                    profiles,
                    tuning,
                    dangers,
                    lift_p,
                    state.rally,
                    buildings,
                    &fails,
                    (staged_count + idle_at_home.len()).clamp(MIN_TEAM_LIFTS, LIFTS_MOST),
                )
            })
    } else {
        None
    };
    let may_board = !home_emergency
        && !raided
        && !in_flight
        && scouted_base
        && viable_target.is_some()
        && (staged_drops || army_value >= DROP_FINISH_ARMY);
    if may_board
        && let Some((target_id, target_cell, target_type, pads)) = viable_target
        && let Some(their) = profiles.get(target_type)
    {
        // Sort eligible combat drop infantry: C4 commandos first, then
        // standing troops closest to the Nighthawks, then highest building DPS.
        let mut pool: Vec<(&Own, &Profile)> = candidates
            .iter()
            .copied()
            .filter_map(|unit| Some((unit, profiles.get(unit.type_id)?)))
            .filter(|(_, profile)| drop_building_rate(profile, their) > 0)
            .collect();
        pool.sort_by_key(|(unit, profile)| {
            (
                std::cmp::Reverse(profile.c4 && their.can_c4),
                unit.deployed,
                distance_sq(unit.cell, state.rally) / 16,
                std::cmp::Reverse(drop_building_rate(profile, their)),
                std::cmp::Reverse(profile.cost),
                unit.id,
            )
        });

        // Fill each idle Nighthawk round-robin so C4 commandos and combat
        // troops spread across the 3-chopper squadron. Only begin boarding
        // if enough combat infantry are home to fill at least MIN_TEAM_LIFTS
        // helicopters (preferring all 3 at once!).
        let max_board = LIFTS_MOST.saturating_sub(staged_count);
        let to_fill: Vec<&Own> = idle_at_home.iter().copied().take(max_board).collect();
        let mut loads: Vec<(Vec<u64>, i32, i32)> = to_fill
            .iter()
            .map(|lift| {
                let cap = profiles.get(lift.type_id).map_or(0, |p| p.passengers);
                (Vec::new(), 0, cap)
            })
            .collect();
        let mut cursor = 0usize;
        for (unit, profile) in pool {
            let sz = profile.size.max(1);
            for offset in 0..to_fill.len() {
                let idx = (cursor + offset) % to_fill.len();
                let size_limit = profiles
                    .get(to_fill[idx].type_id)
                    .map_or(1, |p| p.size_limit.max(1));
                if profile.size <= size_limit && loads[idx].1 + sz <= loads[idx].2 {
                    loads[idx].0.push(unit.id);
                    loads[idx].1 += sz;
                    cursor = (idx + 1) % to_fill.len();
                    break;
                }
            }
            if loads.iter().all(|(_, used, cap)| *used >= *cap) {
                break;
            }
        }

        let inf_value: i64 = view
            .own
            .iter()
            .filter(|u| u.kind == Kind::Infantry && !u.in_team)
            .filter_map(|u| profiles.get(u.type_id))
            .map(|p| i64::from(p.cost))
            .sum();
        let infantry_capped = army_value > 0 && inf_value * 100 >= army_value * 45;
        let can_train_more = barracks && money >= 300 && !infantry_capped;
        let min_fill_for = |cap: i32| {
            if can_train_more {
                (cap * 4 + 4) / 5
            } else {
                (cap + 1) / 2
            }
        };
        let filled_count = loads
            .iter()
            .filter(|(_, used, cap)| *cap > 0 && *used >= min_fill_for(*cap).max(1))
            .count();
        let need_filled = if staged_drops {
            1
        } else {
            to_fill.len().min(LIFTS_MOST).max(MIN_TEAM_LIFTS)
        };
        if filled_count >= need_filled {
            let mut pads = pads.into_iter().skip(staged_count);
            for (lift, (load, used, cap)) in to_fill.into_iter().zip(loads.into_iter()) {
                if cap <= 0 || used < min_fill_for(cap).max(1) {
                    continue;
                }
                let Some(landing) = pads.next() else { break };
                log.push(format!(
                    "drop: {} {} boards {} for {} at {:?}",
                    sim.interner().resolve(lift.type_id),
                    lift.id,
                    names(&load),
                    sim.interner().resolve(target_type),
                    target_cell
                ));
                candidates.retain(|unit| !load.contains(&unit.id));
                taken.extend(load.iter().copied());
                state.drops.push(Drop {
                    lift: lift.id,
                    passengers: load,
                    target: target_id,
                    landing,
                    turns: vec![landing],
                    leg: Leg::Boarding,
                    frame,
                });
            }
        } else if !staged_drops && can_train_more {
            // Squadron is home and Barracks is actively training the last few
            // combat troops: reserve the combat infantry already home (so
            // Mode::Advance reinforcements don't march them away) and stage
            // them right beside the Nighthawks at state.rally!
            let mut staging: Vec<&Own> = Vec::new();
            for (load, _, _) in &loads {
                for &uid in load {
                    if let Some(unit) = own(uid) {
                        taken.push(uid);
                        if !unit.deployed
                            && !unit.deploy_transitioning
                            && distance_sq(unit.cell, state.rally) > 25
                        {
                            staging.push(unit);
                        }
                    }
                }
            }
            if !staging.is_empty() {
                orders.move_to(state, &staging, state.rally);
            }
        }
    }

    // Idle lifts wait on separate landing pads.
    for lift in &idle {
        if state.drops.iter().any(|drop| drop.lift == lift.id) {
            continue;
        }
        let spot = pad_for(lift.id);
        if distance_sq(lift.cell, spot) > 4 {
            if return_leg(view, profiles, lift.cell, spot) {
                orders.move_to_exact(state, lift, spot);
            }
        }
    }

    // Synchronized team launch: once our Nighthawk squadron (preferably all 3,
    // minimum MIN_TEAM_LIFTS = 2) is loaded in Leg::Ready, pick the fresh best
    // rear-base target, spaced landings, and map-edge AA-avoiding flank routes,
    // and launch ALL of them together on the same frame!
    let ready_lifts: Vec<(usize, (u16, u16))> = state
        .drops
        .iter()
        .enumerate()
        .filter(|(_, drop)| drop.leg == Leg::Ready)
        .filter_map(|(i, drop)| Some((i, own(drop.lift)?.cell)))
        .collect();
    if !ready_lifts.is_empty() && !in_flight {
        let any_boarding = state
            .drops
            .iter()
            .any(|d| d.leg == Leg::Boarding && frame.saturating_sub(d.frame) <= BOARD_FRAMES);
        let max_ready_wait = ready_lifts
            .iter()
            .map(|&(i, _)| frame.saturating_sub(state.drops[i].frame))
            .max()
            .unwrap_or(0);

        if !any_boarding {
            if ready_lifts.len() < MIN_TEAM_LIFTS {
                // Never suicide a lone helicopter into enemy AA: unload at home
                // and stage cleanly with the full squadron.
                for &(i, cell) in &ready_lifts {
                    let lift_id = state.drops[i].lift;
                    if distance_sq(cell, pad_for(lift_id)) <= 4 {
                        orders.unload(lift_id);
                    }
                    state.drops[i].leg = Leg::Returning;
                    state.drops[i].frame = frame;
                }
            } else {
                let origins: Vec<(u16, u16)> = ready_lifts.iter().map(|&(_, cell)| cell).collect();
                let mut team_riders = Vec::new();
                let mut lift_profile_opt = None;
                for &(i, _) in &ready_lifts {
                    if lift_profile_opt.is_none()
                        && let Some(lift) = own(state.drops[i].lift)
                    {
                        lift_profile_opt = profiles.get(lift.type_id);
                    }
                    for &pid in &state.drops[i].passengers {
                        if let Some((entity, core)) = sim.entities().get_with_core(pid)
                            && let Some(profile) = profiles.get(entity.type_ref())
                        {
                            team_riders.push((
                                profile,
                                core.health().current().max(1),
                                entity.type_ref(),
                            ));
                        }
                    }
                }
                let distracted = state.mode == Mode::Advance;
                let mission = lift_profile_opt.and_then(|lift_profile| {
                    choose_team_mission(
                        sim,
                        rules,
                        view,
                        memory,
                        profiles,
                        tuning,
                        dangers,
                        lift_profile,
                        &origins,
                        &team_riders,
                        buildings,
                        &fails,
                        distracted,
                    )
                });
                if let Some(mission) = mission {
                    let troop_count = team_riders.len();
                    log.push(format!(
                        "drop: team of {} lifts ({} combat troops) launches together for {} at {:?} (odds {}% against {}; worst AA route loss {} per mille)",
                        ready_lifts.len(),
                        troop_count,
                        sim.interner().resolve(mission.target_type),
                        mission.landings[0],
                        mission.odds,
                        mission.defense,
                        mission.worst_lost
                    ));
                    for (slot, &(i, _)) in ready_lifts.iter().enumerate() {
                        state.drops[i].target = mission.target;
                        state.drops[i].landing = mission.landings[slot];
                        state.drops[i].turns = mission.routes[slot].clone();
                        state.drops[i].leg = Leg::Crossing;
                        state.drops[i].frame = frame;
                    }
                } else if max_ready_wait >= DROP_STAGE_WAIT_FRAMES || buildings.is_empty() {
                    log.push(format!(
                        "drop: no safe AA route/target for {} ready lifts; unloading at home",
                        ready_lifts.len()
                    ));
                    if tuning.drop_lessons
                        && let Some(&(first_i, _)) = ready_lifts.first()
                    {
                        let failed_landing = state.drops[first_i].landing;
                        if !state.drop_fails.iter().any(|&(c, _)| {
                            distance_sq(c, failed_landing) <= DROP_FAIL_CELLS * DROP_FAIL_CELLS
                        }) {
                            state.drop_fails.push((failed_landing, frame));
                        }
                    }
                    for &(i, cell) in &ready_lifts {
                        let lift_id = state.drops[i].lift;
                        if distance_sq(cell, pad_for(lift_id)) <= 4 {
                            orders.unload(lift_id);
                        }
                        state.drops[i].leg = Leg::Returning;
                        state.drops[i].frame = frame;
                    }
                }
            }
        }
    }
    taken
}

// Pick the entire squad's sites before assigning anyone to board.
fn squad_pads(
    count: usize,
    mut next: impl FnMut(&[(u16, u16)]) -> Option<(u16, u16)>,
) -> Option<Vec<(u16, u16)>> {
    let mut pads = Vec::with_capacity(count);
    for _ in 0..count {
        pads.push(next(&pads)?);
    }
    (!pads.is_empty()).then_some(pads)
}

fn ground_cover(profiles: &Profiles, e: &Seen, armor: &[usize]) -> Option<((u16, u16), i32)> {
    let hull = profiles.get(e.type_id)?;
    let primary = e.cargo.first().filter(|_| hull.gunner)
        .and_then(|&id| profiles.part(Part::Gunner(e.type_id, id))).unwrap_or(hull);
    let riders = e.cargo.iter().filter(|_| hull.open_topped || hull.occupy_fire)
        .filter_map(|&id| profiles.part(Part::Rider(e.type_id, id)));
    let range = std::iter::once(primary).chain(riders).map(|gun| {
        armor.iter().map(|&a| gun.damaging_range[a]).max().unwrap_or(gun.ground_range)
    }).max()?.min(64);
    (range > 0).then_some((e.cell, (range + 1).pow(2)))
}

// A quiet landing can still strand infantry on the wrong side of a
// firing line. Compare approaches up to the last few cells of the target.
// One exposed approach is a fallback. Overlapping fields of fire are not.
fn approach_cost(
    landing: (u16, u16),
    target: (u16, u16),
    guns: impl Iterator<Item = ((u16, u16), i32)>,
) -> Option<i64> {
    let end = toward(target, landing, 3);
    let mut cost = 0;
    for (at, range_sq) in guns {
        if distance_to_way_sq(at, landing, end) <= range_sq {
            if cost > 0 { return None; }
            cost = i64::from(2 * DROP_NEAR);
        }
    }
    Some(cost)
}


/// Where a lift sets infantry down for `target`: ground within
/// `DROP_NEAR` cells from which they walk to it, off the buildings it knows
/// of, spaced at least 2 cells from `exclude` (other Nighthawks in the team),
/// with the fewest enemy units and defenses near, the nearer the better.
fn drop_landing_excluding(
    sim: &Simulation,
    view: &View,
    rules: &RuleSet,
    memory: &Memory,
    profiles: &Profiles,
    target: (u16, u16),
    riders: Option<&[usize]>,
    exclude: &[(u16, u16)],
) -> Option<(u16, u16)> {
    let zone = MovementZone::Infantry;
    let reach = zone_cell(sim, zone, target).and_then(|cell| reach_at(sim, zone, cell))?;
    let map = sim.zone_grid()?.map_for(zone)?;
    // The cells the buildings it knows stand on, with a cell around them.
    let blocked: Vec<((u16, u16), (i32, i32))> = memory
        .objects
        .values()
        .filter(|object| {
            object.building && distance_sq(object.cell, target) <= (DROP_NEAR + 6) * (DROP_NEAR + 6)
        })
        .map(|object| {
            let size = sim
                .interner()
                .object_type(object.type_id, rules)
                .map_or((1, 1), |ty| ty.foundation.dimensions());
            (object.cell, (i32::from(size.0), i32::from(size.1)))
        })
        .collect();
    let on_building = |cell: (u16, u16)| {
        blocked.iter().any(|&(at, (w, h))| {
            let (dx, dy) = (
                i32::from(cell.0) - i32::from(at.0),
                i32::from(cell.1) - i32::from(at.1),
            );
            dx >= -w && dx <= w && dy >= -h && dy <= h
        })
    };
    let cover: Vec<_> = view.contacts()
        .filter_map(|e| ground_cover(profiles, e, riders?))
        .filter(|&(cell, range)| distance_sq(cell, target) <= (isqrt(range) + 2 * DROP_NEAR).pow(2))
        .collect();
    // Check the disembarking squad as well as its lift. Cache nearby
    // weapons once per search, including members of grouped contacts.
    let guns: Vec<_> = view.contacts().filter_map(|e| {
        let ground = riders.and_then(|armor| ground_cover(profiles, e, armor));
        let r = staging::contact_range(e, profiles, riders.is_none(), true)?
            .max(ground.map_or(0, |(_, r2)| isqrt(r2) - 1)).min(64);
        if r<=0 { return None; }
        let r = r+3;
        (r > 0 && distance_sq(e.cell, target) <= (r + 2 * DROP_NEAR).pow(2))
            .then_some((e.cell, r * r))
    }).collect();
    let mut best: Option<(i64, (u16, u16))> = None;
    for r in 2..=DROP_NEAR {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(target.0) + dx;
                let y = i32::from(target.1) + dy;
                if x < 1 || y < 1 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                    continue;
                }
                let cell = (x as u16, y as u16);
                if map.zone_at(cell.0, cell.1, MovementLayer::Ground) != reach.component
                    || on_building(cell)
                    || guns.iter().any(|&(at,r2)| distance_sq(cell,at) <= r2)
                    || exclude.iter().any(|&other| distance_sq(other, cell) < 4)
                {
                    continue;
                }
                let danger = enemy_near(memory, profiles, cell, 6, true).value;
                let Some(risk) = approach_cost(cell, target, cover.iter().copied()) else { continue };
                // Same connected component can still mean a lengthy hike
                // back around a channel. Demand an open approach to the door.
                if riders.is_some() && (1..isqrt(distance_sq(cell, target)) - 2).any(|n| {
                    let (x, y) = toward(cell, target, n);
                    map.zone_at(x, y, MovementLayer::Ground) != reach.component
                }) {
                    continue;
                }
                let score = danger * 100 + i64::from(r) + risk;
                if best.is_none_or(|(top, _)| score < top) {
                    best = Some((score, cell));
                }
            }
        }
    }
    best.map(|(_, cell)| cell)
}

#[cfg(all(test, tests_sim_commander))]
mod departure_tests {
    use super::*;

    #[test]
    fn a_clear_pad_cannot_send_infantry_through_a_firing_line() {
        assert_eq!(squad_pads(2, |used| used.is_empty().then_some((12, 20))), None);
        let guns = [((21, 17), 16), ((22, 23), 16)];
        let target = (30, 20);
        assert_eq!(approach_cost((14, 20), target, guns.into_iter()), None);
        assert_eq!(approach_cost((40, 20), target, guns.into_iter()), Some(0));
        assert!(approach_cost((14, 20), target, guns[..1].iter().copied()).unwrap() > 0);
    }

    #[test]
    fn loading_spots_stay_separate_and_do_not_move_when_a_closer_tile_opens() {
        let rally = (20, 20);
        let first = loading_spot(rally, None, &[], |_| true).unwrap();
        let second = loading_spot(rally, Some(first), &[first], |_| true).unwrap();
        assert!(distance_sq(first, second) >= 25);
        assert_eq!(loading_spot(rally, Some(second), &[], |_| true), Some(second));
        assert_eq!(loading_spot(rally, None, &[first], |at| at == first), None);
    }

    #[test]
    fn closing_boarding_only_stops_riders_still_heading_for_this_boat() {
        use super::super::tests::{engineer_at, huts_view};

        let riders = (1..=5).map(|id| {
            let mut rider = engineer_at(id, (6, 5));
            rider.mission = Some(match id {
                1 => MissionType::Move,
                5 => MissionType::Attack,
                _ => MissionType::Enter,
            });
            rider
        }).collect();
        let view = huts_view(950, riders, vec![]);
        let mut orders = Orders::new(view.owner, 0, view.frame);
        let mut state = ArmyState::default();
        state.trips.push(Trip {
            transport: 42,
            passengers: (1..=6).collect(),
            leg: Leg::Boarding,
            frame: 1,
        });
        for id in 1..=6 {
            let target = if id == 3 { 43 } else { 42 };
            state.orders.insert(id, LastOrder { kind: ENTER, target, frame: 920 });
        }
        orders.hold(4);
        close_boarding(&view, &mut state, &mut orders, 0);
        let stopped: Vec<_> = orders.groups().iter().flatten().filter_map(|o| match o.payload {
            Command::Stop { entity_id } => Some(entity_id),
            _ => None,
        }).collect();
        assert_eq!(stopped, [1, 2]);
        for id in 1..=6 {
            assert_eq!(state.orders.contains_key(&id), id > 2);
        }
    }

    #[test]
    fn next_gen_ferries_give_partial_loads_time_but_release_a_ready_wave() {
        let t = BrainTuning {
            next_gen: true,
            min_attack_value: 6000,
            ..Default::default()
        };
        assert!(!departure(&t, 300, true, false, 30));
        assert!(departure(&t, 4500, true, false, 150));
        assert!(!departure(&t, 4500, false, false, 150));
        assert!(departure(&t, 6100, false, true, 600));
        assert!(departure(&t, 300, false, true, 1801));
        let old = BrainTuning {
            next_gen: false,
            ..t
        };
        assert!(departure(&old, 300, true, false, 30));
        assert!(!departure(&old, 6100, false, true, 600));
    }

    #[test]
    fn naval_structures_never_anchor_ground_landings() {
        for (water, expected) in [("yes", false), ("no", true)] {
            let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
                "[BuildingTypes]\n0=ALTERNATE\n[ALTERNATE]\nStrength=800\nNaval={water}\n"
            ))).unwrap();
            let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 5, 32);
            sim.intern_rule_type_ids(&rules);
            let profiles = Profiles::new(sim.interner(), &rules);
            assert_eq!(land_objective(&profiles, sim.interner().get("ALTERNATE").unwrap()), expected);
        }
    }

    #[test]
    fn ferry_clears_stale_landing_when_transports_are_gone_and_finish_crossings_is_on() {
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 5, 32);
        let owner = sim.interner().get("Russians").unwrap();
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_base_center_for_test(Some((10, 10)));
        let profiles = Profiles::new(sim.interner(), &rules);
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let memory = Memory::default();
        let tuning = BrainTuning {
            finish_crossings: true,
            ..Default::default()
        };
        let mut state = ArmyState {
            landing: Some((20, 20)),
            landing_target: Some(99),
            ..Default::default()
        };
        let mut orders = Orders::new(owner, 0, 300);
        let mut log = Vec::new();
        let reserved = ferry(
            &sim,
            &rules,
            &view,
            &memory,
            &profiles,
            &tuning,
            &mut state,
            &mut orders,
            &[],
            &[],
            &[],
            &[],
            &mut log,
        );
        assert!(reserved.is_empty());
        assert_eq!(state.landing, None);
        assert_eq!(state.landing_target, None);
    }

    #[test]
    fn a_blocked_rally_uses_a_stable_ramp_inside_the_unloading_radius() {
        let home = (134, 83);
        assert_eq!(ramp_near(home, |_| true), Some(home));
        let ramp = ramp_near(home, |at| at == (130, 79) || at == (134, 90));
        assert_eq!(ramp, Some((130, 79)));
        assert_eq!(ramp_near(home, |at| at == (142, 84)), None);
        assert_eq!(ramp_near((0, 0), |at| at == (0, 8)), Some((0, 8)));
    }

    #[test]
    fn switching_course_requires_a_material_saving() {
        let from = (75, 46);
        let home = (81, 58);
        assert!(!change_course(from, (80, 56), (79, 60), home));
        assert!(change_course(from, (86, 34), (79, 60), home));
        assert!(!change_course(from, (79, 60), (86, 34), home));
    }

    #[test]
    fn returning_transport_stays_on_the_shore_leg_after_leaving_the_water_waypoint() {
        let home = (20, 20);
        let water = (28, 28);
        assert!(use_water_waypoint((40, 40), home, water, true));
        assert!(use_water_waypoint((25, 25), home, water, false));
        assert!(!use_water_waypoint((27, 28), home, water, false));
        // At the edge of the routing search, a diagonal water waypoint
        // is still outside the eight-cell circular unloading radius.
        for at in [(32, 25), (33, 24), (31, 28), (28, 28), (26, 26), (25, 25)] {
            assert!(!use_water_waypoint(at, home, water, true));
        }
    }

    #[test]
    fn blocked_shore_crossing_times_out_returns_home_unloads_and_clears_landing() {
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
        let sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 5, 48);
        let owner = sim.interner().get("Russians").unwrap();
        let type_id = InternedId::from_index(1);
        let rally = (6, 6);
        let landing = (30, 30);
        let shore_stuck = (25, 25); // outside distance_sq <= 9 of landing, inside 15*15
        let make_view = |cell: (u16, u16), passengers: u32, frame: u32| View {
            owner,
            frame,
            base_center: rally,
            map_size: (48, 48),
            enemies: Vec::new(),
            allies: Vec::new(),
            own: vec![Own {
                id: 42,
                type_id,
                category: crate::map::entities::EntityCategory::Unit,
                kind: Kind::Transport,
                cell,
                hp: 200,
                mission: Some(MissionType::Guard),
                passengers,
                in_team: false,
                ammo_full: true,
                airborne: false,
                on_bridge: false,
                cargo: Vec::new(),
                docked: false,
                deployed: false,
                deploy_transitioning: false,
                disguised_as_enemy: false,
                invulnerable: false,
            }],
            seen: Vec::new(),
            huts: Vec::new(),
            tech: Vec::new(),
            neutral_garrisons: Vec::new(),
            formation: Default::default(),
            starts: Vec::new(),
        };

        let mut state = ArmyState {
            rally,
            landing: Some(landing),
            landing_target: Some(99),
            trips: vec![Trip {
                transport: 42,
                passengers: vec![101, 102],
                leg: Leg::Crossing,
                frame: 100,
            }],
            ..Default::default()
        };

        // A temporary obstruction at departure must not dump the load or
        // strand a second ship which already has a route to the beach.
        let home = make_view(rally, 2, 130);
        let profiles = Profiles::new(sim.interner(), &rules);
        let safety = Crossing {
            sim: &sim,
            profiles: &profiles,
            home: rally,
            flank: false,
            bases: vec![],
            dangers: Dangers::new(&home, &Memory::default(), &profiles, &[]),
            grouped: vec![(landing, 4)],
        };
        // A new threat after the first passenger gets off must not
        // take the rest of that load back to the original island.
        let mut unloading = state.clone();
        unloading.trips[0].leg = Leg::Landing;
        let mut ashore = make_view(landing, 1, 550);
        ashore.own[0].mission = Some(MissionType::Unload);
        let mut orders = Orders::new(owner, 0, 550);
        sail(&ashore, &mut unloading, &mut orders, Some(landing), 550, Some(&safety));
        assert_eq!(unloading.trips[0].leg, Leg::Landing);
        assert!(orders.groups().is_empty());

        let mut retry = state.clone();
        for frame in [130, 160, 520, 550] {
            let mut orders = Orders::new(owner, 0, frame);
            sail(
                &home,
                &mut retry,
                &mut orders,
                Some(landing),
                frame,
                Some(&safety),
            );
            if frame < 550 {
                assert!(orders.groups().is_empty());
                assert_eq!(retry.trips[0].leg, Leg::Crossing);
                assert_eq!(retry.trips[0].passengers, vec![101, 102]);
            } else {
                assert_eq!(retry.trips[0].leg, Leg::Returning);
            }
        }

        let mut rounding = state.clone();
        let mut boat = home.own[0].clone();
        boat.cell = (16, 19);
        boat.mission = Some(MissionType::Move);
        assert!(!finishing_return(&rounding, &boat, rally));
        Orders::new(owner, 0, 550).move_to(&mut rounding, &[&boat], rally);
        assert!(finishing_return(&rounding, &boat, rally));
        assert!(!finishing_return(&rounding, &boat, (2, 2)));
        boat.cell = (91, 77);
        let port = (85, 62);
        Orders::new(owner, 0, 610).move_to(&mut rounding, &[&boat], (82, 65));
        assert!(finishing_return(&rounding, &boat, port));
        boat.cell = (91, 76);
        assert!(finishing_return(&rounding, &boat, port));
        let mut home_trip = retry.clone();
        let mut orders = Orders::new(owner, 0, 580);
        sail(&home, &mut home_trip, &mut orders, None, 580, Some(&safety));
        assert!(just_returned_loaded(&home_trip, 42, 610));
        assert!(!just_returned_loaded(&home_trip, 43, 610));
        assert!(!just_returned_loaded(&home_trip, 42, 2380));

        // The ship remains loaded while a blocked unloading cell clears.
        // Do not reissue the order on every decision or erase the cooldown
        // with a final move once the last passenger steps off.
        let mut waiting = Orders::new(owner, 0, 610);
        sail(
            &home,
            &mut home_trip,
            &mut waiting,
            None,
            610,
            Some(&safety),
        );
        assert!(waiting.groups().is_empty());
        let mut retry_ramp = Orders::new(owner, 0, 730);
        sail(
            &home,
            &mut home_trip,
            &mut retry_ramp,
            None,
            730,
            Some(&safety),
        );
        assert!(
            retry_ramp
                .groups()
                .iter()
                .flatten()
                .any(|env| matches!(env.payload, Command::UnloadPassengers { transport_id: 42 }))
        );
        let empty = make_view((10, 6), 0, 760);
        let mut done = Orders::new(owner, 0, 760);
        sail(&empty, &mut home_trip, &mut done, None, 760, Some(&safety));
        assert!(done.groups().is_empty());
        assert!(home_trip.trips.is_empty());
        assert!(just_returned_loaded(&home_trip, 42, 760));
        assert!(just_returned_loaded(&home_trip, 42, 2530));
        assert!(!just_returned_loaded(&home_trip, 42, 2560));

        let mut convoy = state.clone();
        convoy.trips.push(Trip {
            transport: 43,
            ..state.trips[0].clone()
        });
        let mut pair = make_view(rally, 2, 550);
        pair.own.push(Own {
            id: 43,
            cell: landing,
            ..pair.own[0].clone()
        });
        let mut route = safety;
        route.grouped.clear();
        let mut orders = Orders::new(owner, 0, 550);
        sail(
            &pair,
            &mut convoy,
            &mut orders,
            Some(landing),
            550,
            Some(&route),
        );
        assert_eq!(convoy.landing, Some(landing));
        assert_eq!(convoy.trips[0].leg, Leg::Returning);
        assert_eq!(convoy.trips[1].leg, Leg::Landing);
        let safety = route;

        let mut unloading = make_view(rally, 2, 4000);
        unloading.own[0].mission = Some(MissionType::Unload);
        let mut orders = Orders::new(owner, 0, 4000);
        finish_trips(&unloading, &mut retry, &mut orders, 4000, Some(&safety));
        assert!(orders.groups().is_empty());
        assert_eq!(retry.trips.len(), 1);
        unloading.own[0].mission = Some(MissionType::Guard);
        finish_trips(&unloading, &mut retry, &mut orders, 4150, Some(&safety));
        assert!(!orders.groups().is_empty());
        assert_eq!(retry.trips.len(), 1);

        // Simulate repeated blocked-shore Crossing <-> Landing retries every 350 frames.
        for step in 1..=9 {
            let frame = 100 + step * 350;
            let view = make_view(shore_stuck, 2, frame);
            let mut orders = Orders::new(owner, 0, frame);
            finish_trips(&view, &mut state, &mut orders, frame, None);
        }
        // Past 3000 frames total (frame 3250, start 100 -> elapsed 3150 > 3000),
        // the transport must have broken out of Crossing <-> Landing into Returning.
        assert_eq!(state.trips.len(), 1);
        assert_eq!(
            state.trips[0].leg,
            Leg::Returning,
            "blocked shore must transition to Leg::Returning instead of looping forever"
        );

        // Once back at rally with passengers still aboard, Returning issues unload
        // and keeps the trip until passengers disembark.
        let at_rally_loaded = make_view(rally, 2, 3600);
        let mut orders = Orders::new(owner, 0, 3600);
        finish_trips(&at_rally_loaded, &mut state, &mut orders, 3600, None);
        assert_eq!(state.trips.len(), 1);
        assert!(
            orders
                .groups()
                .iter()
                .flatten()
                .any(|env| matches!(env.payload, Command::UnloadPassengers { transport_id: 42 })),
            "Returning transport at rally with cargo must issue unload"
        );

        // Once passengers disembark at rally, finish_trips drops the trip and
        // clears state.landing / state.landing_target.
        let at_rally_empty = make_view(rally, 0, 3650);
        let mut orders = Orders::new(owner, 0, 3650);
        finish_trips(&at_rally_empty, &mut state, &mut orders, 3650, None);
        assert!(state.trips.is_empty());
        assert_eq!(state.landing, None);
        assert_eq!(state.landing_target, None);
    }

    #[test]
    fn a_returning_boat_keeps_its_ramp_while_it_rounds_a_headland() {
        use super::super::tests::{engineer_at, huts_view};
        use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};

        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=HULL\n\
             [HULL]\nStrength=300\nSpeed=7\nNaval=yes\nPassengers=5\nMovementZone=Amphibious\nSpeedType=Hover\n",
        )).unwrap();
        let mut sim = rival_arena_with_size(&rules, 5, 80);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        flood(&mut sim, &rules, 80, (30..80).flat_map(|y| (0..80).map(move |x| (x, y))));
        let profiles = Profiles::new(sim.interner(), &rules);
        let hull = sim.interner().get("HULL").unwrap();
        let rally = (40, 24);
        let boat = |cell| Own {
            type_id: hull,
            kind: Kind::Transport,
            hp: 300,
            passengers: 2,
            mission: Some(MissionType::Move),
            ..engineer_at(42, cell)
        };
        let crossing = |view: &View, grouped| Crossing {
            sim: &sim,
            profiles: &profiles,
            home: rally,
            flank: false,
            bases: vec![],
            dangers: Dangers::new(view, &Memory::default(), &profiles, &[]),
            grouped,
        };
        let mut view = huts_view(100, vec![boat((40, 46))], vec![]);
        view.map_size = (80, 80);
        // The outward run can leave newly arrived fire, but cannot
        // cross it or accept an unsafe beach on another component.
        let shore = crossing(&view, vec![((40, 26), 4)]);
        let ship = boat((40, 28));
        assert!(shore.clear_leg(&ship, (40, 33)));
        assert!(!shore.clear_leg(&ship, (40, 21)));
        let orders = Orders::new(view.owner, 0, view.frame);
        let other = shore.alternate_ramp(&boat((40, 34)), (40, 26), &orders).unwrap();
        assert!(other.1 < 30 && !shore.exposed(other));
        let mut state = ArmyState {
            rally,
            trips: vec![Trip { transport: 42, passengers: vec![], leg: Leg::Returning, frame: 90 }],
            ..Default::default()
        };
        // The shore leg was chosen near home. The drive to it then bends
        // away past every distance limit, and the boat briefly gets no
        // closer in a straight line.
        let ramp = (44, 24);
        state.courses.insert(42, crate::sim::commander_state::Course {
            goal: rally,
            turns: vec![ramp],
            duty: Duty::ReturnToPort,
            started: 95,
            progress: 95,
            remaining: 340,
        });
        for (frame, cell) in [(130, (40, 45)), (190, (36, 48)), (280, (33, 52)), (310, (38, 47))] {
            view.frame = frame;
            view.own = vec![boat(cell)];
            assert!(distance_sq(cell, rally) > 20 * 20);
            let safety = crossing(&view, vec![]);
            // Without the course it would head for a water waypoint again.
            let water = safety.turn(&view.own[0], rally, true).unwrap();
            assert!(water.last().is_some_and(|at| at.1 >= 30), "{water:?}");
            let mut orders = Orders::new(view.owner, 0, frame);
            sail(&view, &mut state, &mut orders, None, frame, Some(&safety));
            assert_eq!(state.courses[&42].turns.first(), Some(&ramp), "{frame}");
        }
        // One that makes no headway at all gives its ramp up in time.
        let boat_at = |remaining| {
            let mut state = state.clone();
            state.courses.get_mut(&42).unwrap().remaining = remaining;
            crossing(&view, vec![]).chosen_ramp(&state, &view.own[0], rally, 90, 500)
        };
        assert_eq!(boat_at(distance_sq((38, 47), ramp)), None);
        assert_eq!(boat_at(100), Some(ramp));
        // Fire on the ramp itself is a reason to choose another one.
        view.frame = 340;
        let safety = crossing(&view, vec![(ramp, 9)]);
        let mut orders = Orders::new(view.owner, 0, 340);
        sail(&view, &mut state, &mut orders, None, 340, Some(&safety));
        assert_ne!(state.courses[&42].turns.first(), Some(&ramp));
        // A water waypoint is not a ramp, so it never pins the shore leg.
        state.courses.get_mut(&42).unwrap().turns = vec![(40, 31)];
        let ship = view.own[0].clone();
        assert_eq!(safety.chosen_ramp(&state, &ship, rally, 90, 340), None);
    }

    #[test]
    fn the_water_exit_follows_the_drive_ashore_not_the_nearest_water() {
        let path = [(10, 30), (14, 26), (18, 22), (22, 18), (26, 14)];
        let sea = |at: (u16, u16)| (at.0 <= 18).then_some(at);
        assert_eq!(shore_exit(&path, sea), Some((18, 22)));
        assert_eq!(shore_exit(&path, |_| None), None);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn ferry_seats_follow_water_crossing_capability() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    let profiles = Profiles::new(sim.interner(), rules);
    let get = |name| profiles.get(sim.interner().get(name).unwrap()).unwrap();
    let mut tank = get("MTNK").clone();
    assert!(needs_ferry(&tank));
    let mut amphibian = get("ROBO").clone();
    assert!(!needs_ferry(&amphibian));
    std::mem::swap(&mut tank.zone, &mut amphibian.zone);
    assert!(!needs_ferry(&tank));
    assert!(needs_ferry(&amphibian));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_raid_survives_the_decision_between_launch_and_arrival() {
    use crate::sim::superweapon::chronosphere_tests::{
        SOURCE, charge_chronosphere, click, retail_world, step,
    };
    let Some((rules, mut sim, owner)) = retail_world() else { return };
    let id = sim.spawn_object("MTNK", "Americans", SOURCE.0, SOURCE.1, 0, &rules).unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut state = ArmyState::default();
    state.raiders.insert(id, 99);
    charge_chronosphere(&mut sim, owner);
    click(&mut sim, &rules, owner, "ChronoSphereSpecial", SOURCE);
    step(&mut sim, &rules);
    click(&mut sim, &rules, owner, "ChronoWarpSpecial", (40, 40));
    for frame in 1..=80 {
        step(&mut sim, &rules);
        if !matches!(frame, 30 | 80) { continue; }
        let mut view = View::read(&sim, &rules, &profiles, owner, true, true).unwrap();
        view.base_center = SOURCE;
        let mut orders = Orders::new(owner, 0, frame);
        receive_landing(&sim, &view, &profiles, &mut state, &mut orders);
        orders.begin_jobs(&state, &view);
        assert_eq!(state.raiders.get(&id), Some(&99));
        assert_eq!(orders.held(id), frame == 30);
        assert_eq!(view.unit(id).unwrap().cell, if frame == 30 { SOURCE } else { (40, 40) });
        orders.start_tasks(&mut state, &view, false);
        assert!(!orders.available_for(id, Duty::Service));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn raid_fire_checks_the_matching_armor_and_the_current_crew() {
    use crate::rules::ini_parser::IniFile;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=Platform\n1=Scout\n[Platform]\nStrength=250\nSpeed=6\nPassengers=2\nSizeLimit=2\nOpenTopped=yes\n\
         [Scout]\nStrength=150\nSpeed=5\nPrimary=LightGun\n\
         [InfantryTypes]\n0=Rider\n[Rider]\nStrength=100\nSpeed=4\nPrimary=HeavyGun\n\
         [BuildingTypes]\n0=Site\n[Site]\nStrength=500\nArmor=steel\n\
         [Warheads]\n0=Heavy\n1=Light\n[Heavy]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Light]\nVerses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [Shell]\nAG=yes\n[HeavyGun]\nDamage=30\nROF=15\nRange=5\nProjectile=Shell\nWarhead=Heavy\n\
         [LightGun]\nDamage=30\nROF=15\nRange=5\nProjectile=Shell\nWarhead=Light\n",
    )).unwrap();
    let mut names = crate::sim::intern::StringInterner::new();
    let platform = names.intern("Platform");
    let scout = names.intern("Scout");
    let rider = names.intern("Rider");
    let site = names.intern("Site");
    let profiles = Profiles::new(&names, &rules);
    let mut u = super::tests::engineer_at(80, (20, 20));
    u.kind = Kind::Vehicle;
    u.type_id = scout;
    let building = profiles.get(site).unwrap();
    assert!(can_raid(&profiles, &u, None));
    assert!(!can_raid(&profiles, &u, Some(building)));
    u.type_id = platform;
    u.cargo.push(rider);
    assert!(can_raid(&profiles, &u, Some(building)));
    u.cargo.clear();
    u.kind = profiles.get(platform).unwrap().field_kind(&profiles, platform, &u.cargo);
    assert_ne!(u.kind, Kind::Vehicle);
    assert!(!can_raid(&profiles, &u, Some(building)));
    let sim = Simulation::with_seed(9);
    let mut state = ArmyState::default();
    state.raiders.insert(u.id, 42);
    let view = super::tests::huts_view(0, vec![u], vec![]);
    let mut orders = Orders::new(view.owner, 0, 0);
    receive_landing(&sim, &view, &profiles, &mut state, &mut orders);
    assert!(state.raiders.is_empty());
}
