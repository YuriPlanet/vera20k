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
const ORBIT: u8 = 61;
const RECALLED: u8 = 62;

pub(super) fn waiting(state: &ArmyState, unit: &Own) -> bool {
    unit.airborne && unit.ammo_full && state.orders.get(&unit.id).is_some_and(|o| o.kind == ORBIT)
}

// Stage only a healthy, fully armed flight when there is a real target
// for one load. Both legs of the orbit and the way home must be clear.
pub(super) fn stage(sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, grid: &Dangers,
    state: &mut ArmyState, orders: &mut Orders<'_>, ready: &[&Own]) {
    let Some(lead) = ready.first() else { return };
    let Some(p) = profiles.get(lead.type_id) else { return };
    let home = airfield(sim, view, lead);
    let fire = grid.fire_at(profiles,p);
    if !fire.iter().any(|&d| d>0) && !ready.iter().any(|jet| waiting(state,jet)) {return;}
    let goal = view.seen.iter().filter_map(|e| {
        if bridges::spare_site(sim,rules,view,profiles,state,e)
            || crate::sim::commander_bridge::strike_sheltered(sim,rules,e.id) {return None;}
        let t = profiles.get(e.type_id)?;
        if e.invulnerable || !e.kind.building() || t.is_wall || t.is_insignificant
            || distance_sq(e.cell,home) < 32*32 {return None;}
        let damage:i64 = ready.iter().filter(|u|u.type_id==lead.type_id && u.hp>=p.hp).filter_map(|u| profiles.get(u.type_id))
            .map(|a|a.sortie_vs(t)).sum();
        (damage>=i64::from(e.hp.max(1))).then_some((t.building_worth * 100 /
            i64::from(20+isqrt(distance_sq(e.cell,home))), e.cell,e.hp,p.sortie_vs(t)))
    }).max();
    let clear = |a,b| grid.lost_along(&fire, 1, JET_TILE_FRAMES, a,b)==Some(0)
        && grid.threats.iter().zip(&fire).all(|(t,&rate)| rate==0
            || distance_sq(t.cell,b)>(t.range(profiles).clamp(1,64)+6).pow(2));
    let lane = goal.and_then(|(_,goal,hp,load)| (16..=32).step_by(4).find_map(|d| {
        let near = toward(goal,home,d);
        let far = toward(goal,home,d+10);
        let pilots=ready.iter().filter(|jet| jet.type_id==lead.type_id && jet.hp>=p.hp
            && clear(jet.cell,near) && clear(jet.cell,far)
            && clear(near,airfield(sim,view,jet))).count() as i64;
        (pilots*load>=i64::from(hp) && distance_sq(home,far)>8*8 && clear(home,near)
            && clear(near,far)).then_some((near,far))
    }));
    for &jet in ready {
        let active = waiting(state,jet);
        if let Some((near,far)) = lane
            && jet.type_id == lead.type_id && jet.hp>=p.hp && clear(jet.cell,near)
            && clear(jet.cell,far) && clear(near,airfield(sim,view,jet))
        {
            let previous = state.orders.get(&jet.id).filter(|_| active).map(|o|decode_cell_key(o.target));
            let next = match previous {
                Some(at) if (at==far || at==near) && distance_sq(jet.cell,at)>8*8 => at,
                Some(at) if at==near => far,
                _ => near,
            };
            orders.move_with_kind(state,&[jet],ORBIT,next);
        } else if active {
            let turn=Ways::default().next(sim,grid,profiles,jet,airfield(sim,view,jet));
            orders.move_with_kind(state,&[jet],RECALLED,turn);
        }
    }
}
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
            || (tuning.next_gen && bridges::spare_site(sim,rules,view,profiles,state,object))
            || (tuning.next_gen && crate::sim::commander_bridge::strike_sheltered(sim, rules, object.id))
        {
            continue;
        }
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if matches!(profile.kind, Kind::Other) || object.invulnerable {
            continue;
        }
        if tuning.air_lessons && strikes::strike_spared(view, object.cell, splash, marks) {
            continue;
        }
        let sortie: i64 = ready
            .iter()
            .filter_map(|unit| Some(profiles.get(unit.type_id)?.sortie_vs(profile)))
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
        let hp = i64::from(object.hp.max(1));
        let whole = broken(worth, sortie, hp);
        let distance = i64::from(isqrt(distance_sq(object.cell, from)));
        let rank = strikes::priority(
            profile,
            sim.interner().object_type(object.type_id, rules),
            sortie,
            hp,
            whole * 100 / (60 + distance),
        );
        options.push((rank, object, worth, sortie, profile));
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
    for &(_, object, worth, sortie, profile) in options.iter().take(PLAN_TARGETS) {
        let around = || {
            route::find_paced(
                sim,
                dangers,
                &fire,
                air_hp,
                None,
                JET_TILE_FRAMES,
                from,
                object.cell,
                &[],
            )
        };
        let way = if object.kind.building() {
            around()
        } else {
            // A unit moves: the strike is sent straight at it where nothing
            // fires on the way, else around the fire where a way is found.
            // Each turn aims at where the unit is by then.
            let straight = dangers
                .lost_along(&fire, air_hp, JET_TILE_FRAMES, from, object.cell)
                .map(|lost| Way {
                    turns: vec![object.cell],
                    lost,
                    ..Way::default()
                });
            if tuning.next_gen && straight.as_ref().is_some_and(|way| way.lost > 0) {
                around().or(straight)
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
            object.cell,
            tuning.air_lessons,
        );
        let hp = i64::from(object.hp.max(1));
        let over = if tuning.next_gen {
            let local = dangers.threats.iter().zip(&fire).filter(|(g,_)|
                distance_sq(g.cell,object.cell) <= (g.range(profiles).clamp(1,64)+1).pow(2))
                .map(|(_,rate)| *rate).sum::<i64>();
            over.max(local * DWELL_FRAMES / air_hp)
        } else { over };
        let (gain, loss, damage) = weigh(worth, sortie, hp, air.value, way.lost, over);
        let required = loss.saturating_mul(1 + marks.len() as i64);
        if gain <= required {
            if marks.is_empty() && profile.kind==Kind::Defense && profile.hits_ground()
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
pub(super) fn weigh(worth: i64, sortie: i64, hp: i64, value: i64, there: i64, over: i64) -> (i64, i64, i64) {
    let lost = (there * 2 + over).min(1000);
    let arrive = 1000 - there.min(1000);
    let damage = sortie * arrive / 1000;
    let gain = broken(worth, damage, hp.max(1));
    let loss = value * lost / 1000;
    (gain, loss, damage)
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
    for &unit in strike.iter().filter(|unit| unit.airborne) {
        if tuning.next_gen && let Some(last)=state.orders.get(&unit.id)
            && matches!(last.kind,ORBIT|RECALLED) {
            let home=airfield(sim,view,unit);
            let safe=last.kind==ORBIT && unit.ammo_full && profiles.get(unit.type_id).is_some_and(|p| {
                let fire=dangers.fire_at(profiles,p);
                let next=decode_cell_key(last.target);
                unit.hp>=p.hp && [next,home].into_iter().all(|at| dangers.lost_along(
                    &fire,1,JET_TILE_FRAMES,unit.cell,at)==Some(0))
            });
            if !safe {
                let next=ways.next(sim,dangers,profiles,unit,home);
                orders.move_with_kind(state,&[unit],RECALLED,next);
                orders.hold(unit.id);
            }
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
        let redirect = recall && matches!(now, FlightLeg::Out | FlightLeg::Attacking);
        if recall {
            if target == state.strike_target {
                // Recall the remaining jets still following this detour too.
                recalled_shared = state.strike_target.take();
            }
            now = FlightLeg::CalledOff;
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
            .and_then(|way| way.next_from(unit.cell, TURN_NEAR))
            .unwrap_or(to)
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "sorties_tests.rs"]
mod tests;
