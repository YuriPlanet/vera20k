//! Airfield strikes that weigh what they win against what they lose, and fly
//! around the anti-aircraft fire the commander knows of, out and home
//! (`AirRoutes=`, docs/en/vera-ai.md).
//!
//! A Harrier or Black Eagle sent to attack flies straight at its target and,
//! once it has fired, straight home: over every anti-aircraft gun on the
//! way. A player picks the target its bombs pay for and sets waypoints
//! around the guns, out and back. The commander does the same with what it
//! has seen: [`plan`] weighs each target's expected gain (what the strike
//! that gets there breaks of it) against the expected loss (the aircraft the
//! anti-aircraft fire on the way there, over it and back is counted to
//! take), and [`fly`] sends each aircraft in the air on to the next turn of
//! the cheapest way through that fire ([`route::find_paced`]), out to the
//! target and, once it has fired, home to its airfield, by plain move
//! orders as a player gives.
//!
//! It keeps no record of a flight. Where an aircraft in the air is going
//! follows from what the save already holds: the strike's target
//! ([`ArmyState::strike_target`]), the aircraft's ammunition, mission and
//! last order, and its airfield. Each think finds the way again from where
//! the aircraft is, so a loaded game flies on as the saved one would.

use super::*;

/// Cells from a turn at which an aircraft counts it reached: a little more
/// than the about 7 cells a jet flies between two thinks (4.5 frames a
/// cell, 30 frames a think).
const TURN_NEAR: i32 = 8;
/// Cells from its target at which an aircraft on its way out is sent at it.
const STRIKE_NEAR: i32 = 10;
/// The frames an airfield aircraft is counted to take to cross a tile of
/// the danger grid (4 cells at the 4.5 frames a cell Harriers and Black
/// Eagles were measured to fly home at), and to stay over its target.
pub(super) const JET_TILE_FRAMES: i64 = 18;
const DWELL_FRAMES: i64 = 90;
/// The most targets one plan finds ways to, ranked first by likely kills, then by gain.
const PLAN_TARGETS: usize = 10;

/// A strike [`plan`] chose: its target and the way out.
pub(super) struct StrikePlan<'a> {
    pub target: &'a Seen,
    pub way: Way,
    pub gain: i64,
    pub loss: i64,
    pub lethal: bool,
}

// Estimate where a moving engineer will meet a flight. Only use observed
// heading and a nearby capture opportunity, never the enemy's orders.
fn intercept_point(
    sim: &Simulation, view: &View, from: (u16,u16), target: &Seen, p: &Profile,
) -> Option<(u16,u16)> {
    if target.kind != Kind::Engineer || p.flies || p.teleport_move || p.speed <= 0
        || sim.entities().get(target.id)?.navigation.nav_com().is_none() {
        return None;
    }
    let facing = sim.entities().body_facing_byte(target.id, sim.session().binary_frame())?;
    let (dx,dy) = vera20k_util::util::direction::delta_from_facing(facing);
    let ticks = i64::from(isqrt(distance_sq(from, target.cell))) * JET_TILE_FRAMES / 4;
    let pace = super::super::harvester_route::frames_per_cell(p.speed);
    let steps = (ticks * 100 / pace.max(1)).min(16) as i32;
    let ahead = (target.cell.0.checked_add_signed((dx * steps) as i16)?,
                 target.cell.1.checked_add_signed((dy * steps) as i16)?);
    let at = toward(target.cell, ahead, steps);
    let closer = view.tech.iter().any(|&(_, site)| {
        let d = distance_sq(target.cell, site);
        d <= 40 * 40 && distance_sq(at,site) < d
    });
    (steps >= 3 && closer && distance_sq(at,from) < distance_sq(target.cell,from)
        && reach_at(sim, MovementZone::Infantry, target.cell)
            .is_some_and(|r| reaches(sim, r, at, 0))).then_some(at)
}

/// The target of the strike `ready` makes from where they stand that pays
/// best within its priority group: what it breaks, counting only the aircraft that live to fire, less
/// the worth of the aircraft the anti-aircraft fire it knows of takes on the
/// way there, over the target and home. None when nothing pays.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn plan<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &'a View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
    dangers: &Dangers,
    ready: &[&Own],
    intruders: &[&Seen],
    marks: &[(u16, u16)],
    claimed: &std::collections::BTreeSet<u64>,
) -> Option<StrikePlan<'a>> {
    let lead = profiles.get(ready.first()?.type_id)?;
    let air = force_of(ready, profiles);
    let from = centroid(ready)?;
    let fire = dangers.fire_at(profiles, lead);
    let air_hp = air.hp.max(1);
    // How near its own buildings its strikes' splash may fall (`AirLessons=`).
    let splash = ready
        .iter()
        .filter_map(|unit| profiles.get(unit.type_id))
        .map(|profile| profile.splash)
        .max()
        .unwrap_or(0)
        + strikes::SPLASH_MARGIN;
    // Every target, by what a strike that gets there whole would win.
    let mut options = Vec::new();
    for object in &view.seen {
        if claimed.contains(&object.id)
            || (tuning.next_gen && air_pass::pending(state, object))
            || (tuning.next_gen && bridges::spare_site(sim,rules,view,profiles,state,object))
            || (tuning.next_gen && crate::sim::commander_bridge::strike_sheltered(sim, rules, object.id))
        {
            continue;
        }
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        // A distant teleporter can vanish several times before a jet
        // reaches weapon range. Intercept it locally instead.
        if tuning.next_gen && out_of_reach(profile, lead, from, object.cell)
        {
            continue;
        }
        if matches!(profile.kind, Kind::Other) || object.invulnerable {
            continue;
        }
        if tuning.air_lessons && strikes::strike_spared(view, object.cell, splash, marks) {
            continue;
        }
        let sortie: i64 = ready
            .iter()
            .filter_map(|unit| {
                let p = profiles.get(unit.type_id)?;
                Some(if tuning.next_gen { strikes::payload(p, profile) } else { p.sortie_vs(profile) })
            })
            .sum();
        if sortie <= 0 {
            continue;
        }
        let raider = intruders.iter().any(|enemy| enemy.id == object.id);
        let mut worth = match profile.kind {
            Kind::Defense | Kind::Building => building_worth(profiles, object.type_id) / 2,
            _ => i64::from(profile.cost),
        } * if raider { 4 } else { 1 };
        if tuning.multi_tactics
            && state.mode == Mode::Advance
            && (profile.kind == Kind::Defense || profile.power > 0)
            && distance_sq(object.cell, state.target_cell) <= 16 * 16
        {
            worth = worth * 3 / 2;
        }
        let hp = if tuning.next_gen {
            let first = ready.first().and_then(|u| profiles.get(u.type_id))
                .map_or(0, |p| i64::from(p.direct_hit[profile.armor]));
            super::super::national::strike_health(sim, rules, object, first)
        } else { i64::from(object.hp.max(1)) };
        let chance = if tuning.next_gen {
            air_pass::estimate(sim, state, object, view.frame, profile, lead, from)
        } else { 100 };
        worth = worth * chance / 100;
        let whole = broken(worth, sortie, hp);
        let distance = i64::from(isqrt(distance_sq(object.cell, from)));
        let rank = strikes::priority(
            profile,
            sim.interner().object_type(object.type_id, rules),
            sortie,
            hp,
            whole * 100 / (60 + distance),
        );
        let rank = if tuning.next_gen && rank.1 > 0
            && blocks_advance(view, profiles, object, profile, sortie) {
            (4, rank.1)
        } else { rank };
        options.push((rank, object, worth, sortie, profile, chance));
    }
    options.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    // Pre-collect remembered anti-aircraft objects once instead of scanning
    // all enemy memory per candidate target.
    let anti_air: Vec<((u16, u16), InternedId, &Profile, i32)> = memory
        .objects
        .values()
        .filter_map(|other| {
            let profile = profiles.get(other.type_id)?;
            profile
                .hits_air()
                .then_some((other.cell, other.type_id, profile, other.hp))
        })
        .collect();
    let mut best: Option<((u8, i64), StrikePlan<'a>)> = None;
    let mut support_strike: Option<StrikePlan<'a>> = None;
    let push = support::Push::current(view,state,profiles,tuning);
    for &(_, object, worth, sortie, profile, chance) in options.iter().take(PLAN_TARGETS) {
        let meet = if tuning.next_gen {
            intercept_point(sim, view, from, object, profile)
                .filter(|&at| !strikes::strike_spared(view, at, splash, marks))
                .unwrap_or(object.cell)
        } else { object.cell };
        let around = || {
            route::find_paced(
                sim,
                dangers,
                &fire,
                air_hp,
                None,
                JET_TILE_FRAMES,
                from,
                meet,
                &[],
            ).map(|mut way| {
                // The prediction is for pricing the flight. The final
                // order must still track the unit, not attack a map cell.
                if let Some(end) = way.turns.last_mut() { *end = object.cell; }
                way
            })
        };
        let way = if object.kind.building() {
            around()
        } else {
            // A unit moves: the strike is sent straight at it where nothing
            // fires on the way, else around the fire where a way is found.
            // Each turn aims at where the unit is by then.
            let straight = dangers
                .lost_along(&fire, air_hp, JET_TILE_FRAMES, from, meet)
                .map(|lost| Way {
                    turns: vec![object.cell],
                    lost,
                    ..Way::default()
                });
            if tuning.next_gen && straight.as_ref().is_some_and(|way| way.lost > 0) {
                if meet == object.cell {
                    around().or(straight)
                } else {
                    straight.into_iter().chain(around()).min_by_key(|w| w.lost)
                }
            } else {
                straight
            }
        };
        let Some(way) = way else {
            continue;
        };
        let over = over_target(
            &anti_air,
            profiles,
            &air,
            air_hp,
            meet,
            tuning.air_lessons,
        );
        let hp = if tuning.next_gen {
            let first = ready.first().and_then(|u| profiles.get(u.type_id))
                .map_or(0, |p| i64::from(p.direct_hit[profile.armor]));
            super::super::national::strike_health(sim, rules, object, first)
        } else { i64::from(object.hp.max(1)) };
        // Use the same mobile AA and garrison survey on the runway and
        // over the target. Remembered static cover can only raise the risk.
        let over = if tuning.next_gen {
            over.max(terminal_fire(dangers, profiles, &fire, air_hp, meet))
        } else {
            over
        };
        let (gain, loss, damage) = weigh(worth, sortie, hp, air.value, way.lost, over);
        // A priority bonus can rank profitable strikes. It cannot pay
        // for a lost airframe, especially on a partial hit.
        if tuning.next_gen && !pays(profile.cost, damage, hp, loss.saturating_mul(100) / chance) {
            continue;
        }
        let required = loss.saturating_mul(1 + marks.len() as i64);
        if gain <= required {
            if marks.is_empty() && profile.kind.building() && profile.hits_ground()
                && support::breach(gain,loss,air.value,damage>=hp)
                && let Some(push)=&push
            {
                let mut previous=from;
                let mut distance=0i64;
                for &point in way.turns.iter().chain([&object.cell]){
                    distance+=i64::from(isqrt(distance_sq(previous,point)));
                    previous=point;
                }
                if push.overlaps(object.cell,distance*JET_TILE_FRAMES/4)
                    && support_strike.as_ref().is_none_or(|p| gain-loss>p.gain-p.loss)
                {
                    support_strike=Some(StrikePlan{target:object,way,gain,loss,lethal:true});
                }
            }
            continue;
        }
        let distance = i64::from(isqrt(distance_sq(object.cell, from)));
        let net = (gain - loss) * 100 / (60 + distance);
        let net = strikes::priority(
            profile,
            sim.interner().object_type(object.type_id, rules),
            damage,
            hp,
            net,
        );
        let net = if tuning.next_gen && net.1 > 0
            && blocks_advance(view, profiles, object, profile, damage) {
            (4, net.1)
        } else { net };
        if best
            .as_ref()
            .is_none_or(|(top, plan)| net > *top || net == *top && object.id < plan.target.id)
        {
            best = Some((
                net,
                StrikePlan {
                    target: object,
                    way,
                    gain,
                    loss,
                    lethal: damage >= hp,
                },
            ));
        }
    }
    best.map(|(_, plan)| plan).or(support_strike)
}

/// A strike's gain, loss and damage on arrival: `there`, the per mille of its health the fire
/// on the way out takes, and `over`, what the fire over the target takes;
/// the way home is counted as the way out. The gain counts only the share
/// of the strike that gets there; the loss is the aircraft's `value` lost.
fn weigh(worth: i64, sortie: i64, hp: i64, value: i64, there: i64, over: i64) -> (i64, i64, i64) {
    let lost = (there * 2 + over).min(1000);
    let arrive = 1000 - there.min(1000);
    let damage = sortie * arrive / 1000;
    let gain = broken(worth, damage, hp.max(1));
    let loss = value * lost / 1000;
    (gain, loss, damage)
}

fn pays(cost: i32, damage: i64, hp: i64, loss: i64) -> bool {
    damage > 0 && (loss == 0 || i64::from(cost.max(0)).saturating_mul(damage.min(hp)) / hp.max(1) > loss)
}

#[test]
fn priority_does_not_pay_for_lost_airframes() {
    assert!(!pays(2000, 0, 500, 0));
    assert!(pays(2000, 500, 500, 1200));
    assert!(!pays(2000, 200, 500, 1200));
    assert!(!pays(500, 1000, 200, 600));
}

pub(super) fn out_of_reach(p: &Profile, jet: &Profile, from: (u16,u16), cell: (u16,u16)) -> bool {
    p.teleport_move && p.speed > 0
        && distance_sq(from, cell) > (jet.ground_range.clamp(0, 64) + TURN_NEAR).pow(2)
}

/// A gun engaging the column can be worth a second pass. A
/// lone jet still needs a realistic finish within those two passes.
pub(super) fn blocks_advance(view: &View, profiles: &Profiles, target: &Seen, gun: &Profile, damage: i64) -> bool {
    damage.saturating_mul(2) >= i64::from(target.hp)
        && super::super::national::blocks_column(view, profiles, target, gun)
}

fn terminal_fire(dangers: &Dangers, profiles: &Profiles, fire: &[i64], hp: i64, cell: (u16, u16)) -> i64 {
    dangers
        .threats
        .iter()
        .zip(fire)
        .filter(|(threat, _)| {
            let reach = if threat.cargo.is_empty() {
                profiles.get(threat.type_id).map_or(0, |p| p.air_range)
            } else { threat.range(profiles) };
            reach > 0 && distance_sq(threat.cell, cell) <= (reach.min(64) + 1).pow(2)
        })
        .map(|(_, rate)| *rate)
        .sum::<i64>()
        * DWELL_FRAMES
        / hp.max(1)
}

// A diversion or a shot for a spy has to work in one pass. Price
// both legs against the same weapon coverage as the main flight.
pub(super) struct DirectRun<'a> {
    dangers: &'a Dangers,
    profiles: &'a Profiles,
    jet: &'a Profile,
    fire: Vec<i64>,
    hp: i64,
    from: (u16, u16),
    home: (u16, u16),
}

impl<'a> DirectRun<'a> {
    pub(super) fn new(
        dangers: &'a Dangers, profiles: &'a Profiles, jet: &'a Profile,
        pilot: &Own, home: (u16, u16),
    ) -> Self {
        Self {
            dangers, profiles, jet, home, from: pilot.cell,
            hp: i64::from(pilot.hp.max(1)), fire: dangers.fire_at(profiles, jet),
        }
    }

    pub(super) fn net(&self, target: &Seen, victim: &Profile) -> Option<i64> {
        let risk = |a, b| self.dangers.lost_along(&self.fire, self.hp, JET_TILE_FRAMES, a, b);
        let outbound = risk(self.from, target.cell)?;
        let damage = i64::from(self.jet.direct_load[victim.armor]) * (1000 - outbound.min(1000)) / 1000;
        if target.hp <= 0 || damage < i64::from(target.hp) { return None; }
        let over = terminal_fire(self.dangers, self.profiles, &self.fire, self.hp, target.cell);
        let inbound = risk(target.cell, self.home)?;
        let loss = i64::from(self.jet.cost.max(0)) * (outbound + over + inbound).min(1000) / 1000;
        let gain = i64::from(victim.cost.max(1)) - loss;
        (gain > 0).then_some(gain)
    }
}

fn bound_for(order: Option<&LastOrder>, shared: Option<u64>, target: u64) -> bool {
    order.is_some_and(|o| match o.kind {
        ATTACK | STRIKE_ATTACK => o.target == target,
        MOVE | STRIKE_MOVE => shared == Some(target),
        _ => false,
    })
}

#[test]
fn nearby_flights_only_share_their_payload_on_the_same_run() {
    let order = |kind| LastOrder { kind, target: 11, frame: 90 };
    assert!(bound_for(Some(&order(STRIKE_ATTACK)), Some(12), 11));
    assert!(!bound_for(Some(&order(STRIKE_ATTACK)), Some(12), 12));
    assert!(bound_for(Some(&order(STRIKE_MOVE)), Some(12), 12));
    assert!(!bound_for(Some(&order(STRIKE_MOVE)), None, 11));
    assert!(!bound_for(None, Some(12), 12));
}

/// Mobile AA can converge after takeoff. Count armed jets on this run
/// that can arrive together, including each one's remaining health.
fn costly_run(
    dangers: &Dangers, profiles: &Profiles, state: &ArmyState,
    unit: &Own, target: &Seen, group: &[&Own],
) -> bool {
    let (Some(jet), Some(victim)) = (profiles.get(unit.type_id), profiles.get(target.type_id)) else {
        return false;
    };
    let mut hp = i64::from(unit.hp.max(1));
    let mut nearby = 1;
    for &j in group {
        if j.id != unit.id && j.airborne && j.ammo_full && j.type_id == unit.type_id
            && distance_sq(j.cell, unit.cell) <= 10 * 10
            && bound_for(state.orders.get(&j.id), state.strike_target, target.id)
        {
            hp += i64::from(j.hp.max(1));
            nearby += 1;
        }
    }
    let fire = dangers.fire_at(profiles, jet);
    let there = dangers.lost_along(&fire, hp, JET_TILE_FRAMES, unit.cell, target.cell).unwrap_or(0);
    let over = terminal_fire(dangers, profiles, &fire, hp, target.cell);
    let (_, loss, damage) = weigh(
        i64::from(victim.cost),
        strikes::payload(jet, victim) * nearby,
        i64::from(target.hp),
        i64::from(jet.cost) * nearby,
        there,
        over,
    );
    !pays(victim.cost, damage, i64::from(target.hp), loss)
}

/// What a strike that deals `sortie` breaks of a target worth `worth` with
/// `hp` health: the share of its health, all of its worth and half again
/// when it destroys it.
fn broken(worth: i64, sortie: i64, hp: i64) -> i64 {
    let taken = worth * (sortie * 100 / hp.max(1)).min(100) / 100;
    if sortie >= hp { taken * 3 / 2 } else { taken }
}

/// The per mille of the health `air_hp` of the strike `air` that every
/// anti-aircraft gun it remembers in reach of `to` takes while the strike
/// stays over it.
fn over_target(
    anti_air: &[((u16, u16), InternedId, &Profile, i32)],
    profiles: &Profiles,
    air: &Force,
    air_hp: i64,
    to: (u16, u16),
    air_lessons: bool,
) -> i64 {
    const COVER_RADIUS_MAX: i32 = 512;
    let mut cover = Force::default();
    for &(cell, type_id, profile, hp) in anti_air {
        let range = if air_lessons {
            profile.air_range
        } else {
            profile.range
        };
        let reach = range.clamp(0, COVER_RADIUS_MAX) + 1;
        if distance_sq(cell, to) <= reach * reach {
            cover.add(type_id, profile, hp);
        }
    }
    cover.anti_air_vs(air, profiles) * DWELL_FRAMES / air_hp.max(1)
}

/// Sends `ready` on the strike `plan` chose: at the target when the way
/// runs straight there, else to the way's first turn.
pub(super) fn launch(
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    ready: &[&Own],
    plan: &StrikePlan<'_>,
) {
    state.strike_target = Some(plan.target.id);
    match plan.way.turns.first().copied() {
        Some(turn) if turn != plan.target.cell => {
            if tuning.air_lessons {
                orders.strike_move(state, ready, turn);
            } else {
                orders.move_to(state, ready, turn);
            }
        }
        _ if tuning.air_lessons => orders.strike(state, ready, plan.target),
        _ => orders.attack(state, ready, plan.target),
    }
}

/// What an airfield aircraft in the air does next, from what the save
/// holds ([`fly`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FlightLeg {
    /// The engine leads it: on its attack run.
    Attacking,
    /// On its way to the strike's target.
    Out,
    /// On its way home: it has fired, or there is no strike to fly.
    Home,
    /// The strike is called off (its target is lost, or it was sent at it
    /// and is no longer attacking with its ammunition whole): home, and no
    /// one else flies it on.
    CalledOff,
}

/// The leg of `unit`, in the air, given the strike's `target` and whether
/// it is known where that is.
pub(super) fn leg(state: &ArmyState, unit: &Own, target: Option<u64>, known: bool) -> FlightLeg {
    if unit.mission == Some(MissionType::Attack) {
        return FlightLeg::Attacking;
    }
    if !unit.ammo_full {
        return FlightLeg::Home;
    }
    let Some(target) = target else {
        return FlightLeg::Home;
    };
    let sent_at = state
        .orders
        .get(&unit.id)
        .is_some_and(|last| matches!(last.kind, ATTACK | STRIKE_ATTACK) && last.target == target);
    if !known || sent_at {
        return FlightLeg::CalledOff;
    }
    FlightLeg::Out
}

/// Leads the airfield aircraft in the air: out by the turns of the way to
/// the strike's target until near it, at it, and once they have fired home
/// to their airfield by the cheapest way through the fire it knows of. At
/// the last turn before home it lets the aircraft be: the engine lands it.
/// A target no longer known, or one a jet near it may not attack (a unit
/// out of sight: a player cannot click it), calls the strike off.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn fly(
    sim: &Simulation,
    rules: &RuleSet,
    dangers: &Dangers,
    profiles: &Profiles,
    view: &View,
    memory: &Memory,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    strike: &[&Own],
) {
    // Clear stale strike orders once a jet has returned to the ground so a
    // later airfield death is not counted as an in-flight strike loss.
    for &unit in strike.iter().filter(|unit| !unit.airborne) {
        if state.orders.get(&unit.id).is_some_and(|last| {
            matches!(last.kind, STRIKE_MOVE | STRIKE_ATTACK)
                && (!unit.ammo_full
                    || (view.frame.saturating_sub(last.frame) >= 60
                        && !matches!(unit.mission, Some(MissionType::Attack | MissionType::Move))))
        }) {
            state.orders.remove(&unit.id);
        }
    }
    let mut ways = Ways::default();
    let mut recalled_shared = None;
    let mut diverted = std::collections::BTreeSet::new();
    for &unit in strike.iter().filter(|unit| unit.airborne) {
        // The engine can spend ammunition after it spawns the missile.
        // Leave the pilot alone until the ammunition and mission catch up.
        if tuning.next_gen && unit.ammo_full
            && state.air_passes.get(&unit.id).is_some_and(|p| p.released.is_some())
        {
            continue;
        }
        // Where the target is now: in sight, else where it was last seen
        // while it is not known to have moved off. It is attacked only in
        // sight or, a building, where it stands.
        let personal = state
            .orders
            .get(&unit.id)
            .filter(|order| tuning.next_gen && matches!(order.kind, ATTACK | STRIKE_ATTACK))
            .map(|order| order.target);
        let target = personal.or(state.strike_target).or(recalled_shared);
        let seen = target
            .and_then(|id| view.contact(id))
            .map(|enemy| enemy.cell);
        let remembered = target
            .and_then(|id| memory.objects.get(&id))
            .filter(|object| object.building || !object.lost);
        let cell = seen.or_else(|| remembered.map(|object| object.cell));
        let strikable = seen.is_some() || remembered.is_some_and(|object| object.building);
        let mut now = leg(state, unit, target, cell.is_some());
        // Use the usual cancellation path so a split flight keeps its own
        // assignment instead of inheriting another flight's active target.
        let recall = tuning.next_gen && unit.ammo_full && seen.is_some()
            && target.is_some_and(|id| crate::sim::commander_bridge::strike_sheltered(sim, rules, id)
                || view.contact(id).is_some_and(|site| bridges::spare_site(sim,rules,view,profiles,state,site)));
        let protected = recall;
        let recall = recall || (tuning.next_gen && unit.ammo_full
            && matches!(now, FlightLeg::Out | FlightLeg::Attacking)
            && target.and_then(|id| view.contact(id)).is_some_and(|e| {
                let d = distance_sq(unit.cell, e.cell);
                profiles.get(e.type_id).zip(profiles.get(unit.type_id))
                    .is_some_and(|(p, jet)| out_of_reach(p, jet, unit.cell, e.cell))
                    || (d > 3 * 3 && d <= STRIKE_NEAR * STRIKE_NEAR
                        && costly_run(dangers, profiles, state, unit, e, strike))
            }));
        let redirect = recall && matches!(now, FlightLeg::Out | FlightLeg::Attacking);
        if recall {
            if target == state.strike_target {
                // Recall the remaining jets still following this detour too.
                recalled_shared = state.strike_target.take();
            }
            now = FlightLeg::CalledOff;
        }
        // An aborted run gets one local alternative. Keep the existing
        // return route if there is no clear, unclaimed one-pass kill.
        // A moving ship can still be visible after the engine has dropped
        // the attack and sent a loaded jet home. A live target lock or
        // an unrelated return order must not be interrupted.
        let returning = now == FlightLeg::CalledOff
            && unit.mission == Some(MissionType::Enter)
            && (cell.is_none() || (personal.is_some()
                && sim.entities().attack_target_of(unit.id).is_none()));
        if tuning.next_gen && unit.ammo_full && !protected && (redirect || returning)
            && let Some(id) = personal
        {
            air_pass::diverted(view, state, unit.id, id);
        }
        if tuning.next_gen && unit.ammo_full && !protected
            && (redirect || returning)
            && let Some(jet) = profiles.get(unit.type_id)
            && unit.hp >= jet.hp
        {
            let run = DirectRun::new(dangers, profiles, jet, unit, airfield(sim, view, unit));
            let reach = jet.ground_range.clamp(1, 64) + TURN_NEAR;
            let margin = (jet.splash.clamp(0, 64) + strikes::SPLASH_MARGIN).pow(2);
            let alternative = view.seen.iter().filter_map(|e| {
                let distance = distance_sq(unit.cell, e.cell);
                if Some(e.id) == target || e.invulnerable || e.hp <= 0
                    || distance > reach * reach || diverted.contains(&e.id)
                    || strike.iter().any(|other| other.airborne && other.ammo_full
                        && state.orders.get(&other.id).is_some_and(|o|
                            matches!(o.kind, ATTACK | STRIKE_ATTACK) && o.target == e.id))
                {
                    return None;
                }
                let p = profiles.get(e.type_id)?;
                if (p.teleport_move && p.speed > 0) || p.kind == Kind::Other || p.flies
                    || air_pass::pending(state, e)
                    || jet.rate_vs(p) <= 0 || jet.direct_load[p.armor] < e.hp
                    || crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
                    || bridges::spare_site(sim, rules, view, profiles, state, e)
                    || view.own.iter().any(|u| u.id != unit.id && !u.airborne
                        && distance_sq(u.cell, e.cell) <= margin)
                    || view.allies.iter().any(|u| distance_sq(u.cell, e.cell) <= margin)
                    || strikes::air_marks(state, view.frame).any(|c|
                        distance_sq(c, e.cell) <= DROP_FAIL_CELLS * DROP_FAIL_CELLS)
                { return None; }
                let chance = air_pass::estimate(sim, state, e, view.frame, p, jet, unit.cell);
                let net = run.net(e, p)? - i64::from(p.cost.max(1)) * (100 - chance) / 100;
                (net > 0).then_some((std::cmp::Reverse(net), distance, e.id))
            }).min();
            if let Some((_, _, id)) = alternative {
                if tuning.air_lessons {
                    orders.issue_strike(state, &[unit], id);
                } else {
                    orders.issue_attack(state, &[unit], id);
                }
                diverted.insert(id);
                continue;
            }
        }
        if now == FlightLeg::Out
            && let (Some(target), Some(cell)) = (target, cell)
        {
            let building = remembered.is_some_and(|object| object.building)
                || view
                    .contact(target)
                    .is_some_and(|enemy| enemy.kind.building());
            let turn = if (!building && !tuning.next_gen) || distance_sq(unit.cell, cell) <= STRIKE_NEAR * STRIKE_NEAR {
                cell
            } else {
                ways.next(sim, dangers, profiles, unit, cell)
            };
            if turn != cell {
                send_on(state, orders, unit, turn, tuning.air_lessons);
                continue;
            }
            if strikable {
                if tuning.air_lessons {
                    orders.issue_strike(state, &[unit], target);
                } else {
                    orders.issue_attack(state, &[unit], target);
                }
                continue;
            }
            now = FlightLeg::CalledOff;
        }
        match now {
            FlightLeg::Attacking | FlightLeg::Out => {}
            FlightLeg::Home | FlightLeg::CalledOff => {
                if now == FlightLeg::CalledOff && personal.is_none() {
                    state.strike_target = None;
                }
                let home = airfield(sim, view, unit);
                let turn = ways.next(sim, dangers, profiles, unit, home);
                // The last turn is home: from there the engine lands it.
                if turn != home || redirect {
                    let strike_move = !recall && tuning.air_lessons && state.strike_target.is_some();
                    // A return turn is temporary. Preserve a direct flight's
                    // assignment for cancellation and loss attribution.
                    let assignment = personal.and_then(|_| state.orders.get(&unit.id).copied());
                    send_on(state, orders, unit, turn, strike_move);
                    if let Some(order) = assignment {
                        state.orders.insert(unit.id, order);
                    }
                }
                if recall {
                    orders.hold(unit.id);
                }
            }
        }
    }
}

/// Sends `unit` to `turn`. A jet whose move ended between two thinks
/// heads for its airfield: the same move is sent again, not taken for one
/// under way.
fn send_on(
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    unit: &Own,
    turn: (u16, u16),
    strike_move: bool,
) {
    if unit.mission != Some(MissionType::Move) {
        state.orders.remove(&unit.id);
    }
    if strike_move {
        orders.strike_move(state, &[unit], turn);
    } else {
        orders.move_to(state, &[unit], turn);
    }
}

/// Where `unit` lands: its airfield, else the middle of the base.
pub(super) fn airfield(sim: &Simulation, view: &View, unit: &Own) -> (u16, u16) {
    sim.entities()
        .get(unit.id)
        .and_then(|entity| entity.ammo()?.dock())
        .and_then(|dock| view.unit(dock))
        .map_or(view.base_center, |dock| dock.cell)
}

/// The ways found this think, by the aircraft type, the tile it starts
/// from and where it goes: the jets of one strike fly the same way.
#[derive(Default)]
struct Ways {
    found: BTreeMap<WayKey, Option<Way>>,
}

/// An aircraft type, the tile its way starts from, and where it ends.
type WayKey = (InternedId, (u16, u16), (u16, u16));

impl Ways {
    /// The turn `unit` goes to next on the cheapest way to `to` through
    /// the fire it knows of, counted at its type's full health: `to` itself
    /// when it finds no way or the way runs straight there.
    fn next(
        &mut self,
        sim: &Simulation,
        dangers: &Dangers,
        profiles: &Profiles,
        unit: &Own,
        to: (u16, u16),
    ) -> (u16, u16) {
        let tile = (
            unit.cell.0 / route::TILE as u16,
            unit.cell.1 / route::TILE as u16,
        );
        self.found
            .entry((unit.type_id, tile, to))
            .or_insert_with(|| {
                let own = profiles.get(unit.type_id)?;
                route::find_paced(
                    sim,
                    dangers,
                    &dangers.fire_at(profiles, own),
                    i64::from(own.hp.max(1)),
                    None,
                    JET_TILE_FRAMES,
                    unit.cell,
                    to,
                    &[],
                )
            })
            .as_ref()
            .and_then(|way| {
                let turn = way.next_from(unit.cell, TURN_NEAR)?;
                // Skipping a nearby waypoint can cut across a gun the
                // planned path avoided, especially on the way home.
                if way.turns.first().is_some_and(|&first| first != turn)
                    && let Some(p) = profiles.get(unit.type_id)
                    && dangers.lost_along(&dangers.fire_at(profiles,p), i64::from(unit.hp.max(1)),
                        JET_TILE_FRAMES, unit.cell, turn).is_some_and(|loss| loss > way.lost)
                {
                    return way.next_from(unit.cell, 3);
                }
                Some(turn)
            })
            .unwrap_or(to)
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "sorties_tests.rs"]
mod tests;
