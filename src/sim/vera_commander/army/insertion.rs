//! Small raids use ordinary boarding, movement, unloading and capture commands.
use super::*;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::commander_state::Insertion;
type Cell = (u16, u16);

// A defender can sell before capture. Count the economic loss of a forced
// sale separately from the refund we might receive after a capture.
fn margin(price: i64, their_refund: i64, our_refund: i64, delay: i64,
          engineer: i64, ride: i64, exposure: i64) -> i64 {
    let denial = (price - their_refund).max(0) + delay;
    // Do not budget both refunds. A threatened driver can also be lost.
    let return_on_capture = our_refund.max(0) + delay;
    (if their_refund > 0 { denial.min(return_on_capture) } else { denial }) - engineer - ride * exposure.clamp(0, 1000) / 1000
}

fn capture_value(sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, e: &Seen,
    rider: InternedId, car: InternedId, loss: i64) -> i64 {
    let Some(target) = p.get(e.type_id) else { return 0 };
    let Some(ty) = sim.interner().object_type(e.type_id, rules) else { return 0 };
    let Some(us) = sim.houses().get(&v.owner) else { return 0 };
    let Some(them) = sim.houses().get(&e.owner) else { return 0 };
    let sellable = !ty.unsellable && sim.can_sell_building(rules, e.id);
    let refund = |house| if sellable {
        i64::from(crate::sim::production::prospective_refund(rules, ty, house, sim.session().rule_policy()))
    } else { 0 };
    let price = i64::from(sim.cost_of(e.owner, ty, rules).max(0));
    let other = v.contacts().any(|b| b.owner == e.owner && b.id != e.id && b.hp > 0
        && b.kind.building() && p.get(b.type_id).is_some_and(|q| {
            if target.construction_yard { q.construction_yard }
            else if target.is_tech_building { b.type_id == e.type_id }
            else if target.refinery { q.refinery }
            else { target.factory.is_some() && q.factory == target.factory && q.naval_factory == target.naval_factory }
        }));
    let delay = if other { 0 }
        else if target.construction_yard || target.is_tech_building { price / 2 }
        else if target.factory.is_some() || target.refinery { price / 3 }
        else { 0 };
    let cost = |id| sim.interner().object_type(id, rules)
        .map_or(0, |t| i64::from(sim.cost_of(v.owner, t, rules).max(0)));
    // If a sale is illegal the defender gets no refund. The captured
    // factory still denies production even if we cannot cash it in.
    margin(price, refund(them), refund(us), delay, cost(rider), cost(car), loss)
}

// The order cursor admits infiltrators, including engineers, during
// a sale. Actual building entry rejects an engineer then. A multi-engineer
// damage action also cannot fund a capture-and-sell raid.
fn capture_open(sim: &Simulation, rules: &RuleSet, id: u64, strength: i32) -> bool {
    if sim.entities().mission(id).is_some_and(|m| m.current().known() == Some(MissionType::Selling))
        || sim.entities().is_warped_out(id)
    {
        return false;
    }
    rules.ares() || sim.session().uses_campaign_world() || !sim.session().game_options().multi_engineer
        || sim.entities().health(id).is_some_and(|hp|
            hp.compare_ratio(strength, rules.general.condition_red)
                != vera20k_util::util::native_x87::MaskedX87Ordering::Greater)
}

// Ares uses its own damage and capture thresholds. Ask the engine
// once we have an actual passenger rather than guessing during production.
fn can_take(sim: &Simulation, rules: &RuleSet, owner: InternedId, rider: u64, site: u64) -> bool {
    !rules.ares() || sim.module_seat_engineer_building_action(owner, rider, site, rules)
        == Some(crate::sim::world::EngineerBuildingAction::Capture)
}

fn prize(sim: &Simulation, rules: &RuleSet, profiles: &Profiles, e: &Seen) -> bool {
    e.kind.building()
        && e.hp > 0 && !e.invulnerable
        && sim
            .interner()
            .object_type(e.type_id, rules)
            .is_some_and(|ty| ty.capturable && ty.is_engineer_repairable(rules.ares())
                && !ty.is_1x1_with_undeploy() && capture_open(sim, rules, e.id, ty.strength))
        && profiles.get(e.type_id).is_some_and(|p| {
            !p.capturable_tech
                && !p.bridge_hut
                && (p.construction_yard
                    || p.factory.is_some()
                    || p.refinery
                    || p.is_tech_building
                    || p.cost >= 1500)
        })
}

pub(super) fn reserved(state: &ArmyState, id: u64) -> bool {
    state
        .insertions
        .iter()
        .any(|r| (r.passenger == id && (r.target != 0 || r.released.is_none()))
            || (r.released.is_none() && r.carrier == id))
}

// The coarse route can turn inside a building footprint. Never ask
// the driver to reach that cell, even if its movement zone is connected.
fn ground_turn(way: &route::Way, from: Cell, goal: Cell, blocked: impl Fn(Cell) -> bool) -> Option<Cell> {
    way.turns.iter().copied()
        .find(|&at| distance_sq(at, from) > 4 && !blocked(at))
        .or_else(|| (!blocked(goal)).then_some(goal))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_ground_raid_skips_turns_inside_a_foundation() {
    let way = route::Way { turns: vec![(12, 8), (10, 5), (8, 1)], ..Default::default() };
    for start in [(10, 10), (11, 10)] {
        assert_eq!(ground_turn(&way, start, (8, 1), |c| c == (12, 8)), Some((10, 5)));
        assert_eq!(ground_turn(&way, start, (8, 1), |_| true), None);
    }
}

// A raid belongs to the passenger once the doors open. The carrier may
// already be gone by the time the passenger can receive a legal order.
fn finish_drop(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles,
    s: &mut ArmyState, o: &mut Orders<'_>, mut raid: Insertion, rider: &Own,
) {
    let Some(e) = v.contact(raid.target) else { return };
    if o.held(rider.id) || !v.enemies.contains(&e.owner) || e.invulnerable
        || !unit_reaches(sim, p, rider, e.cell, 3) { return; }
    if raid.spy {
        let Some(spy) = p.get(rider.type_id) else { return };
        if !rider.disguised_as_enemy || !p.get(e.type_id).is_some_and(|t| t.spyable)
            || sim.interner().object_type(e.type_id, rules)
                .is_none_or(|ty| rewards::score(sim, rules, v.owner, e.owner, ty, 0).is_none())
            || v.enemies.iter().any(|&h| sim.fog().detects_disguise_for_house(h, e.cell.0, e.cell.1))
            || !dash_except(sim, v, p, rider.cell, entrance(p, e, rider.cell), None, spy.speed)
        { return; }
    } else {
        if !prize(sim, rules, p, e) || !can_take(sim, rules, v.owner, rider.id, e.id) { return; }
        raid.captor = sim.interner().type_array_index(rider.type_id,
            crate::rules::object_type::ObjectCategory::Infantry, rules).filter(|&i| i >= 0);
    }
    o.capture(s, rider, raid.target);
    o.hold(rider.id);
    raid.released = Some(v.frame);
    s.insertions.push(raid);
}

// Consume the last few cells of an approach as soon as the driver
// arrives. A normal think interval can cost a stationary car its life.
fn at_door(sim: &Simulation, owner: InternedId, s: &ArmyState, r: &Insertion) -> bool {
    let Some(car) = sim.entities().get(r.carrier) else { return false };
    let cell = (car.position.rx(), car.position.ry());
    car.owner() == owner
        && s.orders.get(&r.carrier).is_some_and(|o| o.kind == MOVE && o.target == cell_key(cell))
        && sim.entities().get(r.target).is_some_and(|e|
            distance_sq(cell, (e.position.rx(), e.position.ry())) <= 6 * 6)
        && car.passenger_role().cargo().is_some_and(|c| c.passengers().contains(&r.passenger))
}

// Wake the owning commander for the first legal order after an unload.
// The normal raid handler still validates the actual exit and the reward.
pub(in super::super) fn just_delivered(sim: &Simulation, owner: InternedId, s: &ArmyState) -> bool {
    s.insertions.iter().any(|r| {
        r.boarded && r.released.is_none() && r.target != 0
            && (at_door(sim, owner, s, r)
                || sim.entities().get(r.passenger).is_some_and(|e| e.owner() == owner
                    && !sim.entities().in_limbo(r.passenger))
                && (!sim.entities().is_alive(r.carrier)
                    || sim.entities().get(r.carrier).is_some_and(|e| e.owner() == owner
                        && e.passenger_role().cargo().is_some_and(|c| !c.passengers().contains(&r.passenger)))
                    && sim.entities().mission(r.carrier)
                        .is_some_and(|m| m.current().known() == Some(MissionType::Unload))))
    })
}

fn available(v: &View, p: &Profiles, s: &ArmyState, u: &Own, spy: bool) -> bool {
    !u.docked
        && !u.in_team
        && !u.deployed
        && !u.deploy_transitioning
        && u.passengers == 0
        && !matches!(u.mission, Some(MissionType::Attack | MissionType::Unload))
        && !out_with_attack(s, u.id)
        && s.tech_ride.is_none_or(|ride| ride.carrier != u.id)
        && !tech_rides::committed_to_trip(v, s, u)
        && !s.boarding.values().any(|&(id, _)| id == u.id)
        && !s.guard.contains(&u.id)
        && !s.pickets.iter().any(|&(id, _)| id == u.id)
        && !s.raiders.contains_key(&u.id)
        && !s
            .hunt
            .as_ref()
            .is_some_and(|hunt| hunt.units.contains(&u.id))
        && s.scout != Some(u.id)
        && !reserved(s, u.id)
        && p.get(u.type_id).is_some_and(|ty| carrier(ty, u.kind, spy))
}

fn carrier(ty: &Profile, kind: Kind, spy: bool) -> bool {
    ty.passengers > 0
        && !ty.no_manual_enter
        && !ty.naval
        && ty.speed > 0
        && if ty.flies {
            spy && !ty.airport_bound && kind == Kind::Transport
        } else {
            (kind == Kind::Vehicle || (kind == Kind::Transport && !tech_rides::crosses(ty)))
                && (!spy || ty.gunner || ty.passengers == 1)
        }
}

// Both repair bays and producers have a radio link. Only the latter
// supplies a new empty seat.
fn spare_spy_car(sim: &Simulation, v: &View, p: &Profiles, s: &ArmyState, u: &Own) -> bool {
    u.passengers == 0 && (super::super::supply::leaving(sim, v, p, u)
        || available(v, p, s, u, true))
}

// Include the drive to the agent and the time to board, turn and
// disembark. Short walks and an agent already at the door stay on foot.
fn faster_ride(walk: i32, pickup: i32, foot: i32, wheels: i32) -> bool {
    use vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame as pace;
    let (a, b) = (pace(foot), pace(wheels));
    walk > 8 && a > 0 && b > a
        && walk * 256 / a > (walk + pickup) * 256 / b + 90
}

fn needs_seat(v: &View, p: &Profiles, s: &ArmyState, spy: &Own) -> bool {
    spy.mission != Some(MissionType::Capture)
        || s.spy_goals.get(&spy.id).and_then(|&id| v.contact(id)).is_some_and(|e| {
            distance_sq(spy.cell, e.cell) > 8 * 8
                && p.get(e.type_id).is_some_and(|g| g.spyable)
        })
}

// An existing car may intercept a walking spy. Only count that
// spy toward a new purchase for a guarded or failed trip near home.
pub(crate) fn needs_new_ride(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, s: &ArmyState, spy: &Own,
) -> bool {
    spy.mission != Some(MissionType::Capture)
        || distance_sq(spy.cell, v.base_center) <= 18 * 18
            && s.spy_goals.get(&spy.id).and_then(|&id| v.contact(id)).is_some_and(|e|
                distance_sq(spy.cell, e.cell) > 24 * 24
                    && (guarded(sim, rules, v, p, e) || retry_by_car(v, s, e.id)))
}

#[test]
fn a_short_walk_beats_boarding_and_a_distant_empty_car() {
    assert!(!faster_ride(8, 0, 4, 10));
    assert!(!faster_ride(20, 40, 4, 10));
    assert!(!faster_ride(60, 2, 7, 7));
    assert!(faster_ride(60, 4, 4, 10));
}

// Keep a long pickup alive while the booked vehicle is actually
// approaching. Even a moving vehicle cannot keep a failed job forever.
fn pickup_expired(age: u32, driving: bool, speed: i32) -> bool {
    let pace = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed.max(0));
    let deadline = if driving && pace > 0 {
        (48 * 256 / pace + 150).clamp(450, 1050) as u32
    } else { 450 };
    age > deadline
}

#[test]
fn only_an_active_long_pickup_can_exceed_the_ordinary_wait() {
    assert!(pickup_expired(451, false, 6));
    assert!(!pickup_expired(451, true, 6));
    assert!(pickup_expired(1051, true, 6));
}

// A staged spy may have left home before its ride is built.
fn pickup(sim: &Simulation, v: &View, p: &Profiles, car: &Own, spy: &Own) -> bool {
    let d = distance_sq(car.cell, spy.cell);
    let Some(hull) = p.get(car.type_id) else { return false };
    if d > 48 * 48 || control_risk(v, p, hull, car.cell, spy.cell) { return false; }
    d <= 18 * 18 || (!hull.flies && unit_reaches(sim, p, car, spy.cell, 1)
        && !v.contacts().any(|e| exposure(p, e, hull, car.cell, spy.cell) > 0))
}

// Keep the last two failed foot assignments per still-useful upgrade.
// A spy in cargo, under another owner's control, or between tasks is alive.
// Entity IDs are unique, so revisiting the same loss cannot increment it.
pub(super) fn remember_walks(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles,
    state: &mut ArmyState, previous: &BTreeMap<u64, u64>,
) {
    for (&agent, &site) in previous {
        if v.unit(agent).is_some() || sim.entities().is_alive(agent)
            || state.insertions.iter().any(|r| r.passenger == agent)
            || retry_by_car(v, state, site)
        {
            continue;
        }
        let Some(e) = v.contact(site) else { continue };
        if v.enemies.contains(&e.owner)
            && p.get(e.type_id).is_some_and(|ty| ty.spyable)
            && let Some(ty) = sim.interner().object_type(e.type_id, rules)
            && let Some((kind, _)) = rewards::offer(sim, rules, v.owner, e.owner, ty, 0)
            && kind != rewards::Reward::Cash
        {
            state.spy_goals.insert(agent, site);
        }
    }
}

pub(crate) fn retry_by_car(v: &View, state: &ArmyState, site: u64) -> bool {
    state.spy_goals.iter().filter(|&(&id, &at)| at == site && v.unit(id).is_none())
        .nth(1).is_some()
}

// A covered passenger can outrun a melee detector. A vulnerable
// carrier crossing a control weapon's range can lose the whole crew.
fn control_risk(v: &View, p: &Profiles, hull: &Profile, from: Cell, to: Cell) -> bool {
    if hull.immune_psionics || hull.flies { return false; }
    v.contacts().any(|e| {
        uniform::guns(p, e).any(|g| {
            let r = g.control_range[hull.armor].min(64);
            r > 0 && distance_to_way_sq(e.cell, from, to) <= (r + 1).pow(2)
        })
    })
}

pub(super) fn safe_approach(v: &View, p: &Profiles, hull: &Profile, mut from: Cell, turns: &[Cell]) -> bool {
    for &to in turns {
        if control_risk(v, p, hull, from, to) { return false; }
        from = to;
    }
    true
}

// Unarmed infiltrators are outside the combat roster. Check them
// before a rendezvous can stop them or an idle order can leave them
// within a moving controller's next command interval.
pub(super) fn capture_radius(p: &Profiles, source: &Seen, body: &Profile) -> i32 {
    if body.immune_psionics || body.flies { return 0; }
    uniform::guns(p, source)
        .map(|g| g.control_range[body.armor].clamp(0, 64))
        .max().unwrap_or(0)
}

fn escape_capture(
    sim: &Simulation, v: &View, p: &Profiles, state: &mut ArmyState, orders: &mut Orders<'_>,
) {
    for u in v.own.iter().filter(|u| !u.in_team && !u.docked && !u.invulnerable) {
        let Some(body) = p.get(u.type_id).filter(|g| g.spy && g.speed > 0) else { continue };
        if orders.held(u.id) { continue; }
        let guards: Vec<_> = v.contacts().filter_map(|e| {
            let r = capture_radius(p, e, body);
            if r == 0 || distance_sq(e.cell, u.cell) > (r + 16).pow(2) { return None; }
            let speed = p.get(e.type_id).map_or(0, |g| g.speed);
            let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed);
            let lead = (step.saturating_mul(30).saturating_add(255) / 256).clamp(0, 4);
            Some((e.cell, r + 1 + lead))
        }).collect();
        let margin = |at| guards.iter().map(|&(pos, r)| isqrt(distance_sq(at, pos)) - r)
            .min().unwrap_or(i32::MAX);
        let gap = margin(u.cell);
        if gap > 0 { continue; }
        let Some(foot) = reach_of(sim, p, u) else { continue };
        let safe = |at| {
            margin(at) > gap && !orders.blocks_ground_cell(at, true)
                && !bridges::transit(sim, at)
                && guards.iter().all(|&(pos, r)| distance_to_way_sq(pos, u.cell, at)
                    >= distance_sq(pos, u.cell).min(r*r))
                && v.contacts().all(|e| !p.get(e.type_id).is_some_and(|g|
                    g.crusher && !g.naval && !g.flies && distance_to_way_sq(e.cell, u.cell, at)
                        < distance_sq(e.cell, u.cell).min(4)))
                && (1..=isqrt(distance_sq(u.cell, at))).all(|step| {
                    let cell = toward(u.cell, at, step);
                    reaches(sim, foot, cell, 0) && !orders.blocks_ground_cell(cell, true)
                        && !v.contacts().any(|e| e.kind.building() && entrance(p, e, cell) == cell)
                })
        };
        if u.mission == Some(MissionType::Move)
            && state.orders.get(&u.id).is_some_and(|last| last.kind == MOVE
                && safe(decode_cell_key(last.target)) && margin(decode_cell_key(last.target)) > 1)
        {
            orders.hold(u.id);
            continue;
        }
        let post = [3i16, 5, 8].into_iter().flat_map(|n| {
            [(n,0),(-n,0),(0,n),(0,-n),(n,n),(-n,n),(n,-n),(-n,-n)]
        }).filter_map(|(x,y)| Some((u.cell.0.checked_add_signed(x)?, u.cell.1.checked_add_signed(y)?)))
            .filter(|&at| safe(at))
            .max_by_key(|&at| (margin(at).min(5), -distance_sq(at, v.base_center), -distance_sq(at, u.cell)));
        if let Some(at) = post {
            orders.move_to_exact(state, u, at);
            orders.hold(u.id);
        }
    }
}

fn guarded(sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, e: &Seen) -> bool {
    v.contacts().any(|d| {
        p.get(d.type_id).is_some_and(|t| t.detect_disguise)
            && distance_sq(d.cell, e.cell) <= tactics::patrol_range(sim, rules, d).pow(2)
    })
}

pub(super) fn pickup_post(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, s: &ArmyState, spy: &Own,
) -> Option<Cell> {
    // Only the booked driver can recall an agent. A queued vehicle or an
    // empty seat may still be needed by a mechanic or another passenger.
    let ride = s.insertions.iter().find(|r| r.spy && r.passenger == spy.id
        && !r.boarded && r.released.is_none() && v.contact(r.target).is_some())?;
    let u = v.unit(ride.carrier)?;
    (u.passengers == 0 && !u.docked && !u.in_team
        && p.get(u.type_id).is_some_and(|h| !h.flies && carrier(h, u.kind, true))
        && tech_rides::fits(sim, rules, u, spy) && pickup(sim, v, p, u, spy))
        .then_some(u.cell)
}

pub(super) fn car_on_order(sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, spy: &Own) -> bool {
    super::super::supply::orders(sim, v.owner).any(|(id, _)| {
        p.get(id).is_some_and(|t| !t.flies && !t.open_topped && carrier(t, t.kind, true))
            && tech_rides::accepts(sim, rules, id, spy.type_id)
    })
}

// Only request a new ride if both halves of the trip can be built.
// Reuse the launch survey. In particular, an island alone never warrants a lift.
#[cfg(all(test, tests_sim_commander))]
pub(crate) fn request_carrier(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    s: &ArmyState,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    spy: bool,
) -> Option<InternedId> {
    book_carrier(sim, rules, v, p, s, roster, spy, None)
}

// No persistent vehicle tag. A dead agent, an occupied vehicle, a lost
// target or a completed upgrade releases the slot on the next survey.
pub(super) fn pickup_pool(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, s: &ArmyState,
    o: &Orders<'_>, tuning: &BrainTuning, resting: &BTreeSet<u64>,
) -> BTreeSet<u64> {
    let mut pool = BTreeSet::new();
    if !tuning.next_gen || !tuning.multi_tactics || tuning.turtle || s.mode == Mode::Retreat
        || s.spy_goals.is_empty() || module_claims(sim.houses(), sim.ext_modules(), v.owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES)
    { return pool; }
    let preserve = repair_need(v, p, tuning, s).filter(|n| n.more > 0
        && !v.army().any(|u| fighting_profile(p, u).is_some_and(Profile::repairs)))
        .map(|n| n.carrier);
    let mut mechanic = None;
    for (&agent, &goal) in &s.spy_goals {
        let Some(spy) = v.unit(agent).filter(|u| !u.docked && !u.in_team
            && u.disguised_as_enemy && !reserved(s, agent) && !o.held(agent)
            && needs_seat(v, p, s, u)
            && p.get(u.type_id).is_some_and(|h| h.spy)) else { continue };
        let Some(site) = v.contact(goal).filter(|e| e.hp > 0 && !e.invulnerable
            && v.enemies.contains(&e.owner)) else { continue };
        let rush = guarded(sim, rules, v, p, site) || retry_by_car(v, s, goal);
        let walk = isqrt(distance_sq(spy.cell, site.cell));
        if walk <= 5 || sim.interner().object_type(site.type_id, rules).is_none_or(|ty|
                rewards::offer(sim, rules, v.owner, site.owner, ty, 0).is_none())
        { continue; }
        let mut cars: Vec<_> = v.own.iter().filter(|u| {
            !pool.contains(&u.id) && !resting.contains(&u.id) && !o.held(u.id)
                && Some(u.id) != mechanic && (distance_sq(u.cell, v.base_center) <= 24 * 24
                    || distance_sq(u.cell, spy.cell) <= 12 * 12)
                && p.get(u.type_id).is_some_and(|h| !h.flies && !h.open_topped)
                && (rush || p.get(spy.type_id).zip(p.get(u.type_id)).is_some_and(|(foot, hull)|
                    faster_ride(walk, isqrt(distance_sq(u.cell, spy.cell)), foot.speed, hull.speed)))
                && unit_reaches(sim, p, u, site.cell, 5)
                && available(v, p, s, u, true) && tech_rides::fits(sim, rules, u, spy)
                && pickup(sim, v, p, u, spy) && unit_reaches(sim, p, spy, u.cell, 1)
        }).collect();
        cars.sort_by_key(|u| (distance_sq(u.cell, spy.cell), u.id));
        for car in cars {
            if mechanic.is_none() && preserve == Some(car.type_id) {
                mechanic = Some(car.id);
                continue;
            }
            pool.insert(car.id);
            break;
        }
        if pool.len() == 2 { break; }
    }
    pool
}

fn seats_needed(agents: usize, repair: bool) -> usize {
    agents.clamp(1, 2) + usize::from(repair)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn repair_and_spy_orders_need_separate_hulls() {
    assert_eq!(seats_needed(1, true), 2);
    assert_eq!(seats_needed(2, false), 2);
    assert_eq!(seats_needed(8, true), 3);
}

pub(crate) fn book_carrier(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    s: &ArmyState,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    spy: bool,
    mechanic: Option<InternedId>,
) -> Option<InternedId> {
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    use crate::sim::commander_bridge::owns_or_ordered;
    let zones = sim.zone_grid()?;
    let house = sim.houses().get(&v.owner)?;
    let money = crate::sim::credit_income::available_money(sim.houses(), v.owner);
    let foot = infantry_reach_near(sim, v.base_center)?;
    // The ordinary infantry order picks the first legal type. A cheaper
    // alternative cannot make an incompatible carrier a useful purchase.
    let (rider, fare) = p
        .production_candidates(UnitChoiceKind::Infantry)
        .iter()
        .find_map(|&(_, id, idx)| {
            let ty = p.profile_at(idx);
            let eligible = if spy {
                ty.spy
            } else {
                ty.kind == Kind::Engineer
            };
            if !eligible {
                return None;
            }
            let object = sim.interner().object_type(id, rules)?;
            (!super::super::national::skip(rules, object, ty)
                && roster.can_build(sim, rules, object))
            .then(|| (id, sim.cost_of(v.owner, object, rules)))
        })?;
    // Once the rider exists, only the transport and an operating reserve
    // need funding. Do not charge for a second spy.
    let reserve = if spy && v.own.iter().any(|u| u.type_id == rider && !reserved(s, u.id)) {
        fare / 2
    } else {
        fare.max(1000)
    };
    let mut best = None;
    for &(_, id, idx) in p.production_candidates(UnitChoiceKind::Unit) {
        let ty = p.profile_at(idx);
        if !carrier(ty, ty.kind, spy) || ty.open_topped {
            continue;
        }
        let Some(obj) = sim.interner().object_type(id, rules) else {
            continue;
        };
        if super::super::national::skip(rules, obj, ty)
            || !tech_rides::accepts(sim, rules, id, rider)
        {
            continue;
        }
        let price = sim.cost_of(v.owner, obj, rules);
        let owned = owns_or_ordered(house, sim.production(), obj, id);
        if !owned
            && (money.saturating_sub(price) < reserve || !roster.can_build(sim, rules, obj))
        {
            continue;
        }
        let reach = if ty.flies {
            None
        } else {
            let Some(at) = zone_cell(sim, ty.zone, v.base_center) else {
                continue;
            };
            let Some(reach) = reach_at(sim, ty.zone, at) else {
                continue;
            };
            Some(reach)
        };
        for e in &v.seen {
            if !v.enemies.contains(&e.owner)
                || !e.kind.building()
                || e.invulnerable
                || s.insertions.iter().any(|r| r.target == e.id && !(spy && r.spy))
            {
                continue;
            }
            let distant = distance_sq(e.cell, v.base_center) > 15 * 15;
            let mut rush = false;
            let mut cash = false;
            if spy {
                let Some(target) = sim.interner().object_type(e.type_id, rules) else {
                    continue;
                };
                if !p.get(e.type_id).is_some_and(|t| t.spyable) { continue; }
                let Some((reward, _)) = rewards::offer(sim, rules, v.owner, e.owner, target, 0)
                    else { continue };
                cash = reward == rewards::Reward::Cash;
                let patrol = guarded(sim, rules, v, p, e);
                let walk = reaches(sim, foot, e.cell, 4);
                // A time saving alone can reserve a free car. It never
                // justifies buying one while the spy is already walking.
                rush = walk && (patrol || retry_by_car(v, s, e.id));
                if patrol && ty.flies
                    || walk && !rush && (!distant || !screened(v, p, v.base_center, e.cell))
                    || !walk && !ty.flies
                    || rush && !patrol && s.insertions.iter().any(|r| r.spy && r.target == e.id)
                {
                    continue;
                }
            } else if !distant || !prize(sim, rules, p, e)
                || capture_value(sim, rules, v, p, e, rider, id, 0) <= 0 {
                continue;
            }
            let ramp = reach.and_then(|road| {
                ramps(sim, v, p, e, v.base_center, road, spy.then_some(p.get(rider)?.speed), None)
                    .into_iter().find(|&at| !control_risk(v, p, ty, at, at))
            });
            let Some(at) = ramp.or_else(|| drop_site(zones, v, p, v.base_center, e, reach)) else { continue };
            if !ty.flies && control_risk(v, p, ty, at, at) {
                continue;
            }
            // A loaded escort, mechanic or transport on another trip
            // cannot board a spy. Count orders and vehicles at the exit.
            let ready = if spy {
                let waiting = if rush && !ty.flies {
                    s.spy_goals.iter().filter(|&(&agent, &site)| {
                        !reserved(s, agent) && v.contact(site).is_some_and(|goal|
                            guarded(sim, rules, v, p, goal) || retry_by_car(v, s, site))
                            && v.unit(agent).is_some_and(|w| w.type_id == rider && !w.in_team
                                && !w.docked && needs_new_ride(sim, rules, v, p, s, w))
                    }).take(2).count()
                } else { 0 };
                let free = v.own.iter().filter(|u| u.type_id == id
                    && spare_spy_car(sim, v, p, s, u) && !reserved(s, u.id)
                    && distance_sq(u.cell, v.base_center) <= 24 * 24).count();
                let pending = super::super::supply::pending(sim, v).filter(|&q| q == id).count();
                free + pending >= seats_needed(waiting, waiting > 0 && mechanic == Some(id))
            } else {
                owned
            };
            if spy && !ty.flies && ramp.is_none()
                && !clear_dash(sim, v, p, rider, at, e.cell)
                && escort(sim, v, p, s, at, e.cell, |_| true).is_none()
            {
                continue;
            }
            if !ready && (money.saturating_sub(price) < reserve
                || !roster.can_build(sim, rules, obj)) { continue; }
            // Rank the route before the price. A car at home cannot
            // cover a channel or displace a safe flight past a screen.
            let rank = (cash, !rush || ty.flies, spy && !ty.flies, !ready, price);
            if best.is_none_or(|(old, _)| rank < old) {
                best = Some((rank, (!ready).then_some(id)));
            }
            if !spy || (rush && !cash) { break; }
        }
    }
    best.and_then(|(_, id)| id)
}

fn screened(v: &View, p: &Profiles, from: Cell, to: Cell) -> bool {
    v.contacts().any(|e| {
        p.get(e.type_id).is_some_and(|t| {
            (t.detect_disguise || e.kind == Kind::Vehicle && t.ground_range > 0)
                && distance_to_way_sq(e.cell, from, to) <= 36
        })
    })
}

fn turn_away(from: Cell, target: Cell, mut open: impl FnMut(Cell, Cell) -> bool) -> Option<Cell> {
    // The strict unload pass checks the rear cell and the next one.
    // After one step the rear is the cell we just vacated.
    let mut best = None;
    for dx in -1i16..=1 {
        for dy in -1i16..=1 {
            let cell = |x, y| Some((from.0.checked_add_signed(x)?, from.1.checked_add_signed(y)?));
            let (Some(turn), Some(exit)) = (cell(dx, dy), cell(-dx, -dy)) else {
                continue;
            };
            let d = distance_sq(exit, target);
            if d < distance_sq(from, target) && open(turn, exit) {
                let key = (d, distance_sq(turn, target), turn);
                if best.is_none_or(|old| key < old) {
                    best = Some(key);
                }
            }
        }
    }
    best.map(|(_, _, turn)| turn)
}

pub(crate) fn opportunity(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    s: &ArmyState,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
) -> bool {
    let Some(rider) = p
        .production_candidates(crate::sim::ai_unit_choice::UnitChoiceKind::Infantry)
        .iter()
        .find_map(|&(_, id, idx)| {
            if p.profile_at(idx).kind != Kind::Engineer {
                return None;
            }
            let ty = sim.interner().object_type(id, rules)?;
            roster.can_build(sim, rules, ty).then_some(id)
        })
    else {
        return false;
    };
    v.own.iter().any(|u| {
        available(v, p, s, u, false)
            && distance_sq(u.cell, v.base_center) <= 18 * 18
            && tech_rides::fits_type(sim, rules, u, rider)
            && v.seen.iter().any(|e| {
                v.enemies.contains(&e.owner)
                    && !s.insertions.iter().any(|r| r.target == e.id)
                    && distance_sq(e.cell, v.base_center) > 15 * 15
                    && prize(sim, rules, p, e)
                    && capture_value(sim, rules, v, p, e, rider, u.type_id, 0) > 0
                    && unit_reaches(sim, p, u, e.cell, 4)
                    && approach(sim.zone_grid(), v, p, u, e, false).is_some()
            })
    })
}

pub(crate) fn spy_for_ride(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    s: &ArmyState,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
) -> Option<InternedId> {
    p.spy_infantry_ids().iter().copied().find(|&id| {
        has_spy_lift(sim, rules, v, p, s, id)
            && sim
                .interner()
                .object_type(id, rules)
                .is_some_and(|ty| roster.can_build(sim, rules, ty))
    })
}

pub(crate) fn has_spy_lift(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    s: &ArmyState,
    spy: InternedId,
) -> bool {
    v.own.iter().any(|u| {
        p.get(u.type_id).is_some_and(|ty| ty.flies)
            && available(v, p, s, u, true)
            && tech_rides::fits_type(sim, rules, u, spy)
    })
}

/// A vehicle can cross a patrol's outer detection area while the spy
/// stays inside. Leave a clear final dash from the rear exit to the door.
pub(super) fn clear_dash(
    sim: &Simulation, v: &View, p: &Profiles, rider: InternedId, from: Cell, door: Cell,
) -> bool {
    dash_except(sim, v, p, from, door, None, p.get(rider).map_or(0, |w| w.speed))
}

fn dash_except(
    sim: &Simulation, v: &View, p: &Profiles, from: Cell, door: Cell, guard: Option<u64>, pace: i32,
) -> bool {
    let steps = isqrt(distance_sq(from, door));
    steps <= 4 && (0..=steps).all(|step| {
        let (x, y) = toward(from, door, step);
        !v.enemies.iter().any(|&h| sim.fog().detects_disguise_for_house(h, x, y))
    }) && v.contacts().all(|e| {
        p.get(e.type_id).is_none_or(|t| {
            let d = distance_to_way_sq(e.cell, from, door);
            if t.crusher && !t.flies && !t.naval && d <= 4 {
                return false;
            }
            if guard == Some(e.id) || !t.detect_disguise {
                return true;
            }
            if e.kind == Kind::Infantry && !t.flies && t.speed > 0
                && t.ground_range <= 2 && pace > 0 && distance_sq(from, door) <= 4
            {
                // The spy has to enter the building. A melee detector
                // has to reach the dash first. Keep ties at the door out.
                use super::super::harvester_route::{PATH_PERCENT, frames_per_cell};
                let spy_time = i64::from(steps.max(1)) * frames_per_cell(pace);
                let pursuit = isqrt(d).saturating_sub(t.ground_range.max(1));
                // Start-up and the final lunge take time even with an
                // immediate attack order. Allow less than one infantry step.
                const LUNGE_FRAMES: i64 = 20;
                return d >= 16 && i64::from(pursuit) * frames_per_cell(t.speed)
                    + LUNGE_FRAMES * PATH_PERCENT > spy_time;
            }
            d > (t.ground_range.clamp(1, 64) + 3).pow(2)
        })
    })
}

// Include known passenger and garrison fire on the approach and at the ramp.
fn exposure(p: &Profiles, e: &Seen, hull: &Profile, from: Cell, to: Cell) -> i64 {
    let distance = distance_to_way_sq(e.cell, from, to);
    // A parked strike aircraft has no standing arc over its airfield.
    uniform::guns(p, e).filter(|g| !g.airport_bound)
        .filter(|g| g.ground_range > 0 && distance <= g.ground_range.min(64).pow(2))
        .map(|g| g.rate_vs(hull).max(0))
        .sum()
}

// A vehicle's visible weapon mode is enough. Do not inspect an
// opponent's passenger manifest to identify the person inside.
fn incoming(
    entities: &EntityStore, interner: &StringInterner, rules: &RuleSet, v: &Profiles, e: &Seen, hull: &Profile, at: Cell,
) -> i64 {
    if v.get(e.type_id).is_some_and(|g| g.gunner) && e.cargo.is_empty()
        && let Some(unit) = entities.get(e.id)
        && let mode = unit.current_weapon_number()
        && mode > 0
        && let Some(gun) = v.production_candidates(crate::sim::ai_unit_choice::UnitChoiceKind::Infantry)
            .iter().find_map(|&(_, id, _)| {
                if interner.object_type(id, rules)?.ifv_mode != mode { return None; }
                v.part(Part::Gunner(e.type_id, id))
            })
    {
        if gun.ground_range < 1 || distance_sq(e.cell, at) > gun.ground_range.min(64).pow(2) {
            return 0;
        }
        return gun.rate_vs(hull).max(0);
    }
    exposure(v, e, hull, at, at)
}

// The route grid uses a mobile hull's stock weapon. A gunner can
// replace that weapon entirely, including with a repair tool.
fn raid_fire(entities: &EntityStore, interner: &StringInterner, rules: &RuleSet, grid: &Dangers, v: &View, p: &Profiles, hull: &Profile) -> Vec<i64> {
    let mut fire = grid.fire_at(p, hull);
    for (rate, threat) in fire.iter_mut().zip(&grid.threats) {
        if threat.repulse || threat.defense
            || !p.get(threat.type_id).is_some_and(|g| g.gunner || g.open_topped)
        { continue; }
        if let Some(live) = v.contacts().find(|e|
            e.cell == threat.cell && e.type_id == threat.type_id)
        {
            *rate = incoming(entities, interner, rules, p, live, hull, live.cell);
        }
    }
    fire
}

// A coarse tile can graze a gun's range for four cells even when only
// one cell of the actual drive is exposed. Charge time inside each arc,
// including the final stop to unload. A raid need not survive the return.
fn drive_loss(grid: &Dangers, fire: &[i64], p: &Profiles, way: &route::Way,
    mut from: Cell, pace: i64) -> i64 {
    let mut damage = 0i64;
    for &to in &way.turns {
        let steps = isqrt(distance_sq(from, to));
        // Count the time leaving each cell. The next leg or the unload
        // budget accounts for time spent at this leg's endpoint.
        for step in 0..steps {
            let at = toward(from, to, step);
            for &index in &way.passes {
                let i = usize::from(index);
                let threat = &grid.threats[i];
                // A past defeat should steer the route, but is not another
                // gun firing alongside the defenders we can see today.
                let range = p.get(threat.type_id).map_or(0, |h| h.ground_range);
                let reach = threat.cargo.iter().filter_map(|&id| p.part(Part::Rider(threat.type_id, id)))
                    .map(|r| r.ground_range).fold(range, i32::max);
                if !threat.repulse && reach > 0 && distance_sq(threat.cell, at) <= reach.min(512).pow(2) {
                    damage = damage.saturating_add(fire[i].max(0).saturating_mul(pace));
                }
            }
        }
        from = to;
    }
    // Rates are per 1,000 frames and pace is in hundredths of a frame.
    damage / 100_000
}

fn drive_way(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, grid: &Dangers, fire: &[i64],
    u: &Own, ty: &Profile, exit: Cell,
) -> Option<route::Way> {
    let road = reach_of(sim, p, u)?;
    // This path already includes the detour. Do not charge the mining
    // estimate's extra path length on every cell. Use live speed when
    // cruising faster, e.g. after picking up a speed upgrade.
    let speed = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(ty.speed);
    let live = sim.entities().get(u.id).map_or(0, |e|
        crate::sim::movement::SpeedRules::new(rules, sim.interner(), sim.houses()).owner_current_speed(e));
    let pace = 25_600 / i64::from(speed.max(live).max(1));
    const UNLOAD_FRAMES: i64 = 6;
    let ramp = v.contacts().map(|e| incoming(sim.entities(), sim.interner(), rules, p, e, ty, exit)).sum::<i64>()
        .saturating_mul(UNLOAD_FRAMES) / 1000;
    let budget = i64::from(u.hp) - ramp;
    if budget <= 0 || pace <= 0 { return None; }
    let find = |avoid: &[(Cell, i32)]| route::find_paced(sim, grid, fire, budget, Some(road),
        (pace * i64::from(route::TILE) / 100).max(1), u.cell, exit, avoid);
    let mut way = find(&[])?;
    if !safe_approach(v, p, ty, u.cell, &way.turns) {
        let avoid: Vec<_> = v.contacts().filter_map(|e| {
            let r = uniform::guns(p, e).map(|gun| gun.control_range[ty.armor]).max()?;
            (r > 0).then_some((e.cell, r.min(64) + 2))
        }).collect();
        way = find(&avoid)?;
        if !safe_approach(v, p, ty, u.cell, &way.turns) { return None; }
    }
    let drive = drive_loss(grid, fire, p, &way, u.cell, pace);
    if drive >= budget { return None; }
    way.lost = (drive + ramp) * 1000 / i64::from(u.hp);
    Some(way)
}

// Prefer less exposure, then the nearer door. Keep the first equivalent
// exit so two simultaneous raids can use opposite sides of a building.
fn drive_to_door(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, grid: &Dangers, fire: &[i64],
    car: &Own, hull: &Profile, exits: impl Iterator<Item = Cell>,
) -> Option<route::Way> {
    let mut best = None;
    for exit in exits {
        let Some(way) = drive_way(sim, rules, v, p, grid, fire, car, hull, exit) else { continue };
        if way.lost == 0 { return Some(way); }
        let key = (way.lost, distance_sq(car.cell, exit));
        if best.as_ref().is_none_or(|(old, _)| key < *old) {
            best = Some((key, way));
        }
    }
    best.map(|(_, way)| way)
}

// Engineers are visible on the last steps. Price the exposed walk
// separately from the hull and the disguised spy's detector race.
fn can_enter(entities: &EntityStore, interner: &StringInterner, rules: &RuleSet, v: &View, p: &Profiles, walker: &Profile, hp: i32, exit: Cell, goal: Cell) -> bool {
    let pace = super::super::harvester_route::frames_per_cell(walker.speed);
    let steps = isqrt(distance_sq(exit, goal)).max(1);
    let mut remaining = i64::from(hp) * 100_000;
    for n in 0..steps {
        let at = toward(exit, goal, n);
        let rate = v.contacts().map(|e| incoming(entities, interner, rules, p, e, walker, at)).sum::<i64>();
        remaining = remaining.saturating_sub(rate.saturating_mul(pace));
        if remaining <= 0 { return false; }
    }
    true
}

fn check_option(checked: &mut BTreeMap<rewards::Reward, u8>, reward: rewards::Reward) -> bool {
    let n = checked.entry(reward).or_default();
    if *n >= 3 { return false; }
    *n += 1;
    true
}

// A long bridge crossing may still be following one valid order. Keep
// making progress toward the door, without crossing the final perimeter
// until the actual dismount lane opens.
fn staging_cells(from: Cell, goal: Cell, waypoint: Option<Cell>) -> impl Iterator<Item = Cell> {
    let gap = distance_sq(from, goal);
    waypoint.into_iter()
        .chain([toward(goal, from, 14), toward(goal, from, 18), toward(from, goal, 9)])
        .filter(move |&at| {
            let left = distance_sq(at, goal);
            left >= 12 * 12 && left < gap && distance_sq(at, from) > 4
        })
}

// An uninterrupted leg can take longer than the entire wait allowance.
// Start the short wait once at the waypoint, retaining the overall deadline.
fn wait_for_door(
    age: u32, frame: u32, at: Cell, distance: i32, last: Option<&mut LastOrder>,
) -> bool {
    if age >= 1800 || distance <= 6 * 6 { return false; }
    let Some(order) = last.filter(|o| frame.saturating_sub(o.frame) <= age) else {
        return age < 180;
    };
    if order.kind == MOVE && distance_sq(at, decode_cell_key(order.target)) <= 4 {
        order.kind = tactics::SPY_WAIT;
        order.frame = frame;
    }
    age < 180 || matches!(order.kind, MOVE | tactics::SPY_WAIT)
        && frame.saturating_sub(order.frame) < 150
}

// The chosen door can close after boarding. Try other upgrades from the
// current position before spending the only safe window on the return trip.
fn alternate_drop(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, grid: &Dangers,
    car: &Own, current: u64, speed: i32, taken: &BTreeMap<u64,Cell>,
) -> Option<(u64,Cell,Cell)> {
    let road = reach_of(sim,p,car)?;
    let hull = p.get(car.type_id)?;
    let fire = raid_fire(sim.entities(), sim.interner(), rules, grid, v, p, hull);
    let mut options: Vec<_> = v.seen.iter().filter_map(|e| {
        if e.id == current || !e.kind.building() || e.invulnerable || e.hp <= 0
            || !v.enemies.contains(&e.owner) || !p.get(e.type_id)?.spyable
            || v.enemies.iter().any(|&h| sim.fog().detects_disguise_for_house(h,e.cell.0,e.cell.1))
        { return None; }
        let ty = sim.interner().object_type(e.type_id,rules)?;
        let (reward,value) = rewards::offer(sim,rules,v.owner,e.owner,ty,isqrt(distance_sq(car.cell,e.cell)))?;
        (reward != rewards::Reward::Cash).then_some((std::cmp::Reverse(value),reward,e))
    }).collect();
    options.sort_by_key(|&(rank,_,e)| (rank,e.id));
    let mut checked = BTreeMap::new();
    for (_,reward,e) in options {
        // Duplicate factories must not crowd out every barracks and lab.
        if !check_option(&mut checked, reward) { continue; }
        let doors = ramps(sim, v, p, e, car.cell, road, Some(speed), taken.get(&e.id).copied());
        if let Some(way) = drive_to_door(sim, rules, v, p, grid, &fire, car, hull, doors.into_iter()) {
            let exit = *way.turns.last()?;
            return Some((e.id, exit, way.next_from(car.cell, 2).unwrap_or(exit)));
        }
    }
    None
}

// If the spy cannot win the race, check for a gunner with a clear lane.
fn escort<'a>(
    sim: &Simulation,
    v: &'a View,
    p: &Profiles,
    s: &ArmyState,
    at: Cell,
    door: Cell,
    free: impl Fn(u64) -> bool,
) -> Option<(&'a Own, &'a Seen)> {
    let guard = v.contacts().find(|e| {
        p.get(e.type_id).is_some_and(|t| {
            t.detect_disguise
                && distance_to_way_sq(e.cell, at, door) <= (t.ground_range.clamp(1, 64) + 3).pow(2)
        })
    })?;
    let victim = p.get(guard.type_id)?;
    if guard.hp <= 0
        || guard.invulnerable
        || victim.flies
        || guard.kind != Kind::Infantry
        || !dash_except(sim, v, p, at, door, Some(guard.id), 0)
    {
        return None;
    }
    let ready = |u: &&Own| {
        if !free(u.id)
            || u.kind != Kind::Vehicle
            || u.docked
            || u.in_team
            || u.deployed
            || u.deploy_transitioning
            || u.hp <= 0
            || out_with_attack(s, u.id)
            || s.guard.contains(&u.id)
            || s.scout == Some(u.id)
            || s.pickets.iter().any(|&(id, _)| id == u.id)
            || s.raiders.contains_key(&u.id)
            || reserved(s, u.id)
            || s.tech_ride.is_some_and(|r| r.carrier == u.id)
            || s.hunt.as_ref().is_some_and(|h| h.units.contains(&u.id))
            || tech_rides::committed_to_trip(v, s, u)
            || matches!(u.mission, Some(MissionType::Enter | MissionType::Unload))
        {
            return false;
        }
        let Some(&rider) = u.cargo.first() else { return false };
        let Some(gun) = p.part(Part::Gunner(u.type_id, rider)) else { return false };
        let armor = gun.vs_ground[3..6].iter().copied().max().unwrap_or(0);
        let power = gun.rate_vs(victim);
        p.combat_gunner(u.type_id, rider)
            && !gun.repairs()
            && !gun.hits_air()
            && power > 2 * i64::from(armor)
            && power.saturating_mul(60) >= i64::from(guard.hp) * 1000
            && unit_reaches(sim, p, u, guard.cell, gun.ground_range.clamp(1, 8))
            && !v.contacts().any(|e| {
                e.id != guard.id && exposure(p, e, gun, u.cell, guard.cell) > 0
            })
    };
    v.army()
        .filter(ready)
        .min_by_key(|u| {
            (
                !s.orders.get(&u.id).is_some_and(|o| o.kind == ATTACK && o.target == guard.id),
                distance_sq(u.cell, guard.cell),
                u.id,
            )
        })
        .map(|car| (car, guard))
}

// A spy can enter from the side away from the patrol. The anchor alone
// makes a detector at one corner appear to cover every side of a factory.
fn entrance(p: &Profiles, e: &Seen, from: Cell) -> Cell {
    let (w, h) = p.get(e.type_id).map_or((1, 1), |t| t.foundation);
    (from.0.clamp(e.cell.0, e.cell.0.saturating_add(w.saturating_sub(1))),
     from.1.clamp(e.cell.1, e.cell.1.saturating_add(h.saturating_sub(1))))
}

// A safer stop can be farther from the wall. If the current trip
// reached it and it still passes the exit checks, finish the turn.
fn prefer_arrival(exits: &mut [Cell], at: Cell, since: u32, last: Option<&LastOrder>) {
    if last.is_some_and(|o| o.kind == MOVE && o.frame >= since && o.target == cell_key(at))
        && let Some(index) = exits.iter().position(|&cell| cell == at)
    {
        exits.swap(0, index);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn finish_at_the_requested_stop_only_while_it_is_still_safe() {
    let close = (38, 30);
    let far = (36, 30);
    let mut exits = [close, far];
    let order = LastOrder { kind: MOVE, target: cell_key(far), frame: 120 };
    prefer_arrival(&mut exits, far, 121, Some(&order));
    assert_eq!(exits[0], close);
    prefer_arrival(&mut exits, far, 110, Some(&order));
    assert_eq!(exits[0], far);
    let mut blocked = [close];
    prefer_arrival(&mut blocked, far, 110, Some(&order));
    assert_eq!(blocked, [close]);
}

/// Try the full perimeter before asking for an escort. The exit and the
/// second cell behind it must be open, and the driver needs room to turn.
fn ramps(sim: &Simulation, v: &View, p: &Profiles, target: &Seen, from: Cell,
    road: Reach, spy_speed: Option<i32>, taken: Option<Cell>) -> Vec<Cell> {
    let Some(size) = p.get(target.type_id).map(|t| t.foundation) else { return Vec::new() };
    let mut sites = Vec::new();
    let mut entries = spy_watch::entries(target.cell, size, from, v.map_size);
    // Also try the ends of each side. A parked tank can obstruct the
    // middle of a factory wall without blocking its other entrances.
    let (x, y) = target.cell;
    let (w, h) = size;
    for dx in 0..w.min(64) {
        for row in [y.checked_sub(1), y.checked_add(h)].into_iter().flatten() {
            entries.push((x.saturating_add(dx), row));
        }
    }
    for dy in 0..h.min(64) {
        for col in [x.checked_sub(1), x.checked_add(w)].into_iter().flatten() {
            entries.push((col, y.saturating_add(dy)));
        }
    }
    entries.sort_unstable();
    entries.dedup();
    for entry in entries {
        let door = entrance(p, target, entry);
        let away = |(x,y): Cell| Some((x.checked_add_signed(entry.0.cmp(&door.0) as i16)?,
            y.checked_add_signed(entry.1.cmp(&door.1) as i16)?));
        // The passenger can finish a short, concealed walk where the
        // vehicle cannot survive another step. Try the closest stop
        // first. Every intervening cell must be open for the passenger.
        let mut previous = entry;
        let stops = if spy_speed.is_some() { 3 } else { 1 };
        for _ in 0..stops {
            let Some(at) = away(previous) else { break };
            let Some(turn) = away(at) else { break };
            if !reach_at(sim, MovementZone::Infantry, at)
                .is_some_and(|feet| reaches(sim, feet, entry, 0))
                || v.contacts().any(|e| e.kind.building()
                    && [entry, at, turn].iter().any(|&cell| entrance(p, e, cell) == cell))
            {
                break;
            }
            previous = at;
            if !reaches(sim, road, at, 0) || !reaches(sim, road, turn, 0)
                || spy_speed.is_some_and(|speed| !dash_except(sim, v, p, at, door, None, speed)) {
                continue;
            }
            let crowded = taken.is_some_and(|other| distance_sq(other, at) <= 9);
            let key = (crowded, distance_sq(at, door), distance_sq(from, at), at);
            sites.push(key);
        }
    }
    sites.sort_unstable();
    sites.into_iter().map(|(_,_,_,at)| at).collect()
}

fn can_cover(
    sim: &Simulation,
    v: &View,
    p: &Profiles,
    s: &ArmyState,
    at: Cell,
    door: Cell,
    rider: InternedId,
) -> bool {
    clear_dash(sim, v, p, rider, at, door) || escort(sim, v, p, s, at, door, |_| true).is_some()
}

// A detector near the origin of a wide building may leave another
// entrance open. Walk to the perimeter before issuing Capture so the
// pathfinder does not choose the guarded side again.
pub(super) fn foot_entry(
    sim: &Simulation, v: &View, p: &Profiles, spy: &Own, target: &Seen,
    patrols: &[(Cell, i32)], blocked: impl Fn(Cell) -> bool,
) -> Option<Cell> {
    let size = p.get(target.type_id)?.foundation;
    let foot = reach_of(sim, p, spy)?;
    spy_watch::entries(target.cell, size, spy.cell, v.map_size).into_iter()
        .filter(|&at| {
            let door = entrance(p, target, at);
            patrols.iter().all(|&(pos, r)| distance_to_way_sq(pos, at, door) > r.pow(2))
                && (at == spy.cell || !blocked(at))
                && reaches(sim, foot, at, 0)
                && clear_dash(sim, v, p, spy.type_id, at, door)
        })
        .min_by_key(|&at| (distance_sq(spy.cell, at), at))
}

pub(super) fn can_drive(
    sim: &Simulation, rules: &RuleSet, v: &View, p: &Profiles, s: &ArmyState, rider: &Own, id: u64,
) -> bool {
    v.contact(id).is_some_and(|target| {
        distance_sq(target.cell, rider.cell) > 5 * 5 && v.own.iter().any(|u| {
            p.get(u.type_id).is_some_and(|ty| !ty.flies)
                && pickup(sim, v, p, u, rider)
                && available(v, p, s, u, true)
                && tech_rides::fits(sim, rules, u, rider)
                && unit_reaches(sim, p, rider, u.cell, 1)
                && p.get(u.type_id).is_some_and(|hull| {
                    let safe = |at| !control_risk(v, p, hull, at, at);
                    reach_of(sim, p, u).is_some_and(|road| {
                        ramps(sim, v, p, target, u.cell, road, p.get(rider.type_id).map(|r| r.speed), None)
                            .into_iter().any(safe)
                    }) || approach(sim.zone_grid(), v, p, u, target, false)
                        .is_some_and(|at| safe(at) && can_cover(sim, v, p, s, at, target.cell, rider.type_id))
                })
        })
    })
}

pub(super) fn can_fly(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    s: &ArmyState,
    rider: &Own,
    id: u64,
) -> bool {
    v.contact(id).is_some_and(|target| {
        v.own.iter().any(|u| {
            p.get(u.type_id).is_some_and(|ty| ty.flies)
                && distance_sq(u.cell, rider.cell) <= 18 * 18
                && available(v, p, s, u, true)
                && tech_rides::fits(sim, rules, u, rider)
                && approach(sim.zone_grid(), v, p, u, target, true).is_some()
        })
    })
}

fn approach(
    zones: Option<&ZoneGrid>,
    v: &View,
    p: &Profiles,
    u: &Own,
    e: &Seen,
    air: bool,
) -> Option<Cell> {
    let zones = zones?;
    let driver = if air {
        None
    } else {
        Some(reach_in_grid(zones, p, u)?)
    };
    drop_site(zones, v, p, u.cell, e, driver)
}

fn drop_site(
    zones: &ZoneGrid,
    v: &View,
    p: &Profiles,
    from: Cell,
    e: &Seen,
    reach: Option<Reach>,
) -> Option<Cell> {
    let foot = zones.map_for(MovementZone::Infantry)?;
    let door = zone_cell_near(foot, e.cell)?;
    let infantry = foot.zone_at(door.0, door.1, MovementLayer::Ground);
    let driver = match reach {
        Some(r) => Some((zones.map_for(r.zone())?, r.component())),
        None => None,
    };
    let air = driver.is_none();
    let mut best = None;
    for radius in if air { 10..=18 } else { 2..=5 } {
        for (dx, dy) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, 1),
            (1, -1),
            (-1, -1),
        ] {
            // Clamping an off-map point can put a spy right under the
            // defenses it was supposed to avoid.
            let (Some(x), Some(y)) = (
                e.cell.0.checked_add_signed(dx * radius),
                e.cell.1.checked_add_signed(dy * radius),
            ) else {
                continue;
            };
            let at = (x, y);
            if at.0 >= v.map_size.0
                || at.1 >= v.map_size.1
                || foot.zone_at(x, y, MovementLayer::Ground) != infantry
                || driver
                    .is_some_and(|(map, zone)| map.zone_at(x, y, MovementLayer::Ground) != zone)
            {
                continue;
            }
            if air
                && v.contacts().any(|enemy| {
                    p.get(enemy.type_id).is_some_and(|g| {
                        (g.hits_air()
                            && distance_to_way_sq(enemy.cell, from, at)
                                <= (g.air_range.clamp(1, 64) + 3).pow(2))
                            || (g.ground_range > 0
                                && distance_sq(enemy.cell, at)
                                    <= (g.ground_range.min(64) + 2).pow(2))
                            || (g.detect_disguise
                                && distance_to_way_sq(enemy.cell, at, e.cell) <= 81)
                    })
                })
            {
                continue;
            }
            let key = (distance_sq(e.cell, at), distance_sq(from, at), at);
            if best.is_none_or(|old| key < old) {
                best = Some(key);
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|(_, _, at)| at)
}

#[allow(
    clippy::too_many_arguments,
    reason = "coordinate the existing orders and route survey"
)]
pub(super) fn manage_raids(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    dangers: Option<&Dangers>,
    s: &mut ArmyState,
    o: &mut Orders<'_>,
    free: &[&Own],
    tuning: &BrainTuning,
    launch: bool,
) {
    let frame = v.frame;
    let enabled = tuning.next_gen
        && tuning.multi_tactics
        && !tuning.turtle
        && !module_claims(
            sim.houses(),
            sim.ext_modules(),
            v.owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
        );
    if !enabled {
        // A module can take over abilities during a trip. End any
        // capture or sale, cancel boarding and take passengers home
        // with the movement orders the commander still controls.
        s.spy_goals.clear();
        s.insertions.retain(|r| r.released.is_none());
        for r in &mut s.insertions {
            r.target = 0;
        }
    }
    if enabled {
        escape_capture(sim, v, p, s, o);
    }
    let launch = launch && enabled;
    let mut raids = std::mem::take(&mut s.insertions);
    // The caller already removed defenders from the free pool. A local
    // alarm must not cancel boarding in an otherwise idle car.
    let staging = enabled && s.spy_goals.keys().any(|&id| v.unit(id).is_some());
    if (staging || (launch && frame >= s.insertion_retry)) && s.mode != Mode::Retreat {
        let mut riders: Vec<_> = v.own.iter().filter(|u| u.kind == Kind::Engineer
            || s.spy_goals.contains_key(&u.id)).collect();
        riders.sort_by_key(|u| {
            let site = s.spy_goals.get(&u.id).and_then(|&id| v.contact(id));
            let rush = site.is_some_and(|e| guarded(sim, rules, v, p, e) || retry_by_car(v, s, e.id));
            (site.is_none(), !rush, u.id)
        });
        for rider in riders {
            let spy = rider.disguised_as_enemy && p.get(rider.type_id).is_some_and(|t| t.spy);
            if !spy && (!launch || frame < s.insertion_retry || raids.len() >= 3) { continue; }
            if !(spy || rider.kind == Kind::Engineer)
                || rider.in_team
                || rider.docked
                || tech_rides::committed_to_trip(v, s, rider)
                || o.held(rider.id)
                || s.hut_trips.contains_key(&rider.id)
                || s.tech_ride.is_some_and(|ride| ride.engineer == rider.id)
                || s.boarding.contains_key(&rider.id)
                || raids.iter().any(|r| r.passenger == rider.id)
                || (!spy
                    && (rider.mission == Some(MissionType::Capture)
                        || reach_of(sim, p, rider).is_some_and(|foot| {
                            tech_rides::preferred_power(sim, rules, v, s, rider, foot).is_some()
                        })
                        || !v.tech.is_empty()
                            && !v
                                .tech
                                .iter()
                                .all(|(_, at)| distance_sq(*at, rider.cell) > 30 * 30)))
            {
                continue;
            }
            let mut carriers: Vec<_> = v
                .own
                .iter()
                .filter(|u| {
                    !o.held(u.id)
                        && !raids
                            .iter()
                            .any(|r| r.released.is_none() && r.carrier == u.id)
                        && (if spy { pickup(sim, v, p, u, rider) }
                            else { distance_sq(rider.cell, u.cell) <= 18 * 18 })
                        && available(v, p, s, u, spy)
                        && tech_rides::fits(sim, rules, u, rider)
                        && p.get(u.type_id).is_some_and(|t| {
                            t.flies
                                || ((u.kind == Kind::Transport
                                    || free.iter().any(|x| x.id == u.id))
                                    && unit_reaches(sim, p, rider, u.cell, 1))
                        })
                })
                .collect();
            if carriers.is_empty() {
                continue;
            }
            carriers.sort_by_key(|u| (distance_sq(rider.cell, u.cell), u.id));
            let mut targets: Vec<_> = v
                .seen
                .iter()
                .filter(|e| {
                    v.enemies.contains(&e.owner)
                        && !raids.iter().any(|r| r.target == e.id && !(spy && r.spy))
                        && if spy {
                            // A short flight can be the only way across a channel.
                            s.spy_goals.get(&rider.id) == Some(&e.id)
                                && (distance_sq(e.cell, rider.cell) > 5 * 5
                                    || !unit_reaches(sim, p, rider, e.cell, 4))
                        } else {
                            distance_sq(e.cell, rider.cell) > 15 * 15 && prize(sim, rules, p, e)
                                && can_take(sim, rules, v.owner, rider.id, e.id)
                        }
                })
                .collect();
            targets.sort_by_cached_key(|e| {
                let score = if spy { building_worth(p, e.type_id) } else {
                    capture_value(sim, rules, v, p, e, rider.type_id, carriers[0].type_id, 0)
                };
                (std::cmp::Reverse(score), distance_sq(rider.cell, e.cell), e.id)
            });
            // A valuable building across the water must not hide a reachable
            // target on the carrier's own shore.
            let found = targets.into_iter().find_map(|e| {
                if spy {
                    // One retry takes a car. A second disguised spy may still
                    // walk in when the entrance has no detector.
                    if retry_by_car(v, s, e.id) && !guarded(sim, rules, v, p, e)
                        && raids.iter().any(|r| r.spy && r.target == e.id)
                        && unit_reaches(sim, p, rider, e.cell, 4)
                    {
                        return None;
                    }
                    if (guarded(sim, rules, v, p, e) || retry_by_car(v, s, e.id))
                        && unit_reaches(sim, p, rider, e.cell, 4)
                        && car_on_order(sim, rules, v, p, rider)
                    {
                        carriers.retain(|u| p.get(u.type_id).is_some_and(|t| !t.flies));
                    }
                    let prefer_air = !unit_reaches(sim, p, rider, e.cell, 4)
                        || (screened(v, p, rider.cell, e.cell)
                            && !can_drive(sim, rules, v, p, s, rider, e.id));
                    carriers.sort_by_key(|u| {
                        (
                            p.get(u.type_id).is_none_or(|t| t.flies != prefer_air),
                            distance_sq(rider.cell, u.cell),
                            u.id,
                        )
                    });
                }
                carriers
                    .iter()
                    .copied()
                    .find(|u| {
                        p.get(u.type_id).is_some_and(|t| {
                            if !spy {
                                if capture_value(sim, rules, v, p, e, rider.type_id, u.type_id, 0) <= 0 {
                                    return false;
                                }
                                if !t.flies && let Some(grid) = dangers {
                                    let Some(road) = reach_of(sim, p, u) else { return false };
                                    let exits = ramps(sim, v, p, e, u.cell, road, None, None);
                                    let fire = raid_fire(sim.entities(), sim.interner(), rules, grid, v, p, t);
                                    let doors = exits.into_iter().filter(|&at| {
                                        p.get(rider.type_id).is_some_and(|walker| can_enter(sim.entities(),
                                            sim.interner(), rules, v, p, walker, rider.hp, at, entrance(p, e, at)))
                                    });
                                    return drive_to_door(sim, rules, v, p, grid, &fire, u, t, doors)
                                        .is_some_and(|way| capture_value(sim, rules, v, p, e,
                                            rider.type_id, u.type_id, way.lost) > 0);
                                }
                            }
                            if !t.flies && reach_of(sim, p, u).and_then(|road|
                                ramps(sim, v, p, e, u.cell, road, spy.then_some(p.get(rider.type_id)?.speed), None)
                                    .into_iter().find(|&at| !control_risk(v, p, t, at, at))).is_some()
                            {
                                return true;
                            }
                            approach(sim.zone_grid(), v, p, u, e, t.flies).is_some_and(|at| {
                                // A wide berth around defenses can put the exit
                                // beyond the usual walking threshold. Don't pick
                                // up the spy again for a flight to the same spot.
                                if spy && !t.flies {
                                    return !control_risk(v, p, t, at, at)
                                        && can_cover(sim, v, p, s, at, e.cell, rider.type_id);
                                }
                                !t.flies
                                    || !unit_reaches(sim, p, rider, e.cell, 4)
                                    || (distance_sq(rider.cell, at) > 25
                                        && distance_sq(at, e.cell)
                                            < distance_sq(rider.cell, e.cell))
                            })
                        })
                    })
                    .map(|u| (u, e))
            });
            if let Some((u, e)) = found {
                raids.push(Insertion {
                    passenger: rider.id,
                    carrier: u.id,
                    target: e.id,
                    spy,
                    since: frame,
                    ..Default::default()
                });
            }
        }
    }
    let waiting = raids
        .iter()
        .any(|r| !r.boarded && frame.saturating_sub(r.since) < 180);
    let mut exits = BTreeMap::new();
    for mut r in raids {
        let age = frame.saturating_sub(r.since);
        let rider = v.unit(r.passenger).filter(|u| !u.in_team && !u.docked);
        if let Some(t) = r.released {
            if r.spy {
                if r.target == 0 {
                    if rider.is_some() && frame.saturating_sub(t) < 450 {
                        s.insertions.push(r);
                    }
                    continue;
                }
                // Finishing the automatic exit step can take most of the
                // initial grace period. Keep a live capture at the door,
                // but release a stalled or redirected passenger.
                let elapsed = frame.saturating_sub(t);
                if let Some(w) = rider
                    && let Some(e) = v.contact(r.target)
                    && v.enemies.contains(&e.owner)
                    && (elapsed < 90 || elapsed < 300 && w.mission == Some(MissionType::Capture)
                        && distance_sq(w.cell, entrance(p, e, w.cell)) <= 16)
                    && s.orders.get(&r.passenger).is_some_and(|o| o.kind == CAPTURE && o.target == r.target)
                {
                    let useful = sim.interner().object_type(e.type_id, rules).is_some_and(|ty|
                        rewards::score(sim, rules, v.owner, e.owner, ty, 0).is_some());
                    if useful {
                        o.hold(r.passenger);
                        s.insertions.push(r);
                    } else {
                        o.push([Command::Stop { entity_id: r.passenger }]);
                        s.orders.remove(&r.passenger);
                    }
                }
                continue;
            }
            if frame.saturating_sub(t) >= 600 { continue; }
            // Completed captures are handled by the same sale decision as
            // walking engineers. A transfer alone never completes a raid.
            if v.unit(r.target).is_none()
                && let Some(w) = rider
                && v.contact(r.target)
                    .is_some_and(|e| v.enemies.contains(&e.owner) && prize(sim, rules, p, e))
            {
                o.capture(s, w, r.target);
                o.hold(w.id);
                s.insertions.push(r);
            }
            continue;
        }
        if r.boarded && at_door(sim, v.owner, s, &r) {
            s.orders.remove(&r.carrier);
        }
        let Some(u) = v.unit(r.carrier).filter(|u| !u.in_team) else {
            if r.boarded && !sim.entities().is_alive(r.carrier)
                && let Some(w) = rider
                && v.contact(r.target).is_some_and(|e| distance_sq(w.cell, entrance(p, e, w.cell)) <= 16)
            {
                finish_drop(sim, rules, v, p, s, o, r, w);
            }
            continue;
        };
        // A vehicle ordered to a repair bay earlier in this update must
        // not receive an unload or stop order from the raid as well.
        if o.held(u.id) || o.held(r.passenger) {
            s.insertions.push(r);
            continue;
        }
        let aboard = sim
            .entities()
            .get(u.id)
            .and_then(|e| e.passenger_role().cargo())
            .is_some_and(|c| c.passengers().contains(&r.passenger));
        if r.boarded && !aboard {
            if let Some(w) = rider {
                o.move_to(s, &[u], v.base_center);
                o.hold(u.id);
                finish_drop(sim, rules, v, p, s, o, r, w);
            }
            continue;
        }
        let continue_pickup = launch || (enabled && r.spy && s.mode != Mode::Retreat);
        let approaching = r.spy && !r.boarded && rider.is_some_and(|w|
            w.mission == Some(MissionType::Enter)
                && s.orders.get(&w.id).is_some_and(|o| o.kind == ENTER && o.target == u.id
                    && frame.saturating_sub(o.frame) < 150)
                || u.mission == Some(MissionType::Move)
                    && s.orders.get(&u.id).is_some_and(|o| o.kind == MOVE && o.target == cell_key(w.cell)));
        let expired = pickup_expired(age, approaching, p.get(u.type_id).map_or(0, |h| h.speed));
        if !aboard && (expired || !continue_pickup || rider.is_none() || u.passengers > 0) {
            if rider.is_some_and(|w| w.mission == Some(MissionType::Enter))
                && s.orders
                    .get(&r.passenger)
                    .is_some_and(|last| last.kind == ENTER && last.target == r.carrier)
            {
                o.push([Command::Stop {
                    entity_id: r.passenger,
                }]);
                o.hold(r.passenger);
                s.orders.remove(&r.passenger);
            }
            if !r.spy {
                s.insertion_retry = frame.saturating_add(450);
            } else if rider.is_some() {
                r.released = Some(frame);
                r.target = 0;
                s.insertions.push(r);
            }
            continue;
        }
        let air = p.get(u.type_id).is_some_and(|t| t.flies);
        let target = v.contact(r.target).filter(|e| {
            v.enemies.contains(&e.owner)
                && e.kind.building()
                && !e.invulnerable
                && if r.spy {
                    p.get(e.type_id).is_some_and(|t| t.spyable)
                        && sim.interner().object_type(e.type_id, rules).is_some_and(|ty| {
                            rewards::score(sim, rules, v.owner, e.owner, ty, 0).is_some()
                        })
                } else {
                    prize(sim, rules, p, e) && can_take(sim, rules, v.owner, r.passenger, e.id)
                }
        });
        let pace = rider.map(|w| w.type_id)
            .or_else(|| sim.entities().get(r.passenger).map(|w| w.type_ref()))
            .and_then(|id| p.get(id)).map_or(0, |w| w.speed);
        let dash = |from, door| dash_except(sim, v, p, from,
            target.map_or(door, |e| entrance(p, e, from)), None, pace);
        let on_foot = |e: &Seen, at| {
            r.spy || air || sim.entities().get(r.passenger)
                .and_then(|unit| p.get(unit.type_ref()))
                .zip(sim.entities().health(r.passenger))
                .is_none_or(|(walker, health)|
                    can_enter(sim.entities(), sim.interner(), rules, v, p, walker, health.current(), at, entrance(p, e, at)))
        };
        let mut alternatives = Vec::new();
        let landing = target.and_then(|e| {
            if !air && let Some(road) = reach_of(sim, p, u) {
                alternatives = ramps(sim, v, p, e, u.cell, road, r.spy.then_some(pace), exits.get(&e.id).copied());
                if let Some(hull) = p.get(u.type_id) {
                    alternatives.retain(|&at| !control_risk(v, p, hull, at, at) && on_foot(e, at));
                }
                if aboard && r.spy {
                    prefer_arrival(&mut alternatives, u.cell, r.since, s.orders.get(&u.id));
                }
            }
            if let Some(&at) = alternatives.first() {
                exits.insert(e.id, at);
                return Some(at);
            }
            approach(sim.zone_grid(), v, p, u, e, air)
        });
        let mut cover = None;
        let mut site = landing.filter(|&at| {
            let Some(e) = target else { return false };
            if !r.spy || air { return on_foot(e, at); }
            if p.get(u.type_id).is_some_and(|hull| control_risk(v, p, hull, at, at)) {
                return false;
            }
            if dash(at, e.cell) { return true; }
            cover = escort(sim, v, p, s, at, e.cell, |id| !o.held(id));
            cover.is_some()
        });
        if !aboard {
            // A safe exit alone does not justify boarding. Use the same
            // route and unload budget as the loaded driver. Do this before
            // committing either unit, without cancelling a live Enter.
            if r.spy && !air && !r.boarded && cover.is_none()
                && rider.is_some_and(|w| w.mission != Some(MissionType::Enter))
                && let Some(grid) = dangers
                && let Some(hull) = p.get(u.type_id)
            {
                let doors = site.into_iter().chain(alternatives.iter().copied().skip(1));
                let fire = raid_fire(sim.entities(), sim.interner(), rules, grid, v, p, hull);
                if drive_to_door(sim, rules, v, p, grid, &fire, u, hull, doors).is_none() {
                    if let Some((other, exit, _)) = alternate_drop(
                        sim, rules, v, p, grid, u, r.target, pace, &exits,
                    ) {
                        r.target = other;
                        site = Some(exit);
                        exits.insert(other, exit);
                    } else {
                        // Keep the same driver through a brief obstruction.
                        // No boarding order until the entire drive is viable.
                        if (1..150).contains(&age) && target.is_some() && site.is_some() {
                            s.insertions.push(r);
                        }
                        continue;
                    }
                }
            }
            // A controller may have moved into the pickup lane since dispatch.
            if r.spy && !air && let Some(w) = rider
                && p.get(u.type_id).is_some_and(|h| control_risk(v, p, h, u.cell, w.cell))
            {
                for unit in [u, w] {
                    if (unit.id == u.id && u.mission == Some(MissionType::Move)
                        || unit.id == w.id && w.mission == Some(MissionType::Enter))
                        && s.orders.get(&unit.id).is_some_and(|last|
                            unit.id == u.id && last.kind == MOVE
                            || unit.id == w.id && last.kind == ENTER && last.target == u.id)
                    {
                        o.push([Command::Stop { entity_id: unit.id }]);
                        s.orders.remove(&unit.id);
                        o.hold(unit.id);
                    }
                }
                continue;
            }
            if let Some(w) = rider
                // Keep a confirmed pickup when a moving patrol briefly
                // blocks the door. Still require the target and a landing,
                // then check the dash again before driving and unloading.
                && (site.is_some() || (r.spy && !air && landing.is_some()
                    && w.mission == Some(MissionType::Enter)))
            {
                // A lift can be close across water. Let it reach the spy's
                // shore before asking the passenger to walk to it.
                if r.spy && !air && distance_sq(w.cell, u.cell) > 25 {
                    if !pickup(sim, v, p, u, w) { continue; }
                    if matches!(w.mission, Some(MissionType::Move | MissionType::Capture)) {
                        o.push([Command::Stop { entity_id: w.id }]);
                        s.orders.remove(&w.id);
                    }
                    o.move_to_exact(s, u, w.cell);
                } else if air && (distance_sq(w.cell, u.cell) > 25 || !unit_reaches(sim, p, w, u.cell, 1))
                {
                    o.move_to_exact(s, u, w.cell);
                } else {
                    if u.mission == Some(MissionType::Move) {
                        o.push([Command::Stop { entity_id: u.id }]);
                        s.orders.remove(&u.id);
                    }
                    o.enter(s, &[w], u.id);
                }
                s.insertions.push(r);
            } else if rider.is_some_and(|w| w.mission == Some(MissionType::Enter))
                && s.orders
                    .get(&r.passenger)
                    .is_some_and(|last| last.kind == ENTER && last.target == r.carrier)
            {
                // Boarding can complete after sight of the destination is lost.
                r.target = 0;
                s.insertions.push(r);
            }
            continue;
        }
        if !r.boarded && !air {
            r.since = frame;
        }
        r.boarded = true;
        let age = frame.saturating_sub(r.since);
        if r.target != 0 && age < 2100 && u.mission == Some(MissionType::Unload) {
            s.insertions.push(r);
            continue;
        }
        // Send the escort ahead. The driver follows only as far as a
        // safe staging cell until the detector is actually gone.
        if r.spy && !air && age < 1800 && let Some((car, guard)) = cover {
            o.attack(s, &[car], guard);
            o.hold(car.id);
            let gap = isqrt(distance_sq(u.cell, guard.cell));
            let margin = tactics::patrol_range(sim, rules, guard) + 3;
            let step = toward(u.cell, guard.cell, (gap - margin).max(0));
            if gap > margin + 1 && distance_sq(car.cell, guard.cell) <= gap.saturating_add(4).pow(2)
                && unit_reaches(sim, p, u, step, 0)
                && p.get(u.type_id).is_some_and(|hull| !v.contacts().any(|other| {
                    exposure(p, other, hull, u.cell, step) > 0
                }))
            {
                o.move_to_exact(s, u, step);
            } else if u.mission == Some(MissionType::Move) {
                o.push([Command::Stop { entity_id: u.id }]);
                s.orders.remove(&u.id);
            }
            r.turning = None;
            s.insertions.push(r);
            continue;
        }
        let mut send = false;
        if age < 2100 && cover.is_none()
            && let (Some(e), Some(at)) = (target, site)
        {
            if !r.spy && waiting && age < 180 && s.mode != Mode::Advance {
                s.insertions.push(r);
                continue;
            }
            // Under fire, accept one extra step on foot if the rider
            // can still win the race. Turning can cost the whole raid.
            if !air && distance_sq(u.cell, entrance(p, e, u.cell)) <= 9
                && crate::sim::commander_bridge::passenger_exit(sim, u.id).is_some_and(|exit|
                    (distance_sq(exit, entrance(p, e, exit)) <= 4
                        || distance_sq(exit, entrance(p, e, exit)) <= 9
                        && p.get(u.type_id).is_some_and(|hull| v.contacts().any(|g|
                            exposure(p, g, hull, u.cell, u.cell) > 0)))
                        && (!r.spy || dash(exit, e.cell))
                        && !o.blocks_ground_cell(exit, true)
                        && reach_at(sim, MovementZone::Infantry, exit).is_some())
            {
                o.unload(u.id);
                s.insertions.push(r);
                continue;
            }
            if let Some(turn) = r.turning {
                if u.cell == turn || age > 1800 {
                    // Direction alone is insufficient. The engine scores
                    // neighbouring octants and may prefer a side exit.
                    if r.spy && !air && (u.cell != turn
                        || crate::sim::commander_bridge::passenger_exit(sim, u.id)
                            .is_none_or(|at| !dash(at, e.cell) || o.blocks_ground_cell(at, true)))
                    {
                        r.turning = None;
                        r.target = 0;
                        s.insertions.push(r);
                        continue;
                    }
                    o.unload(u.id);
                } else {
                    o.move_to_exact(s, u, turn);
                }
                send = true;
            } else if u.cell == at || (!r.spy || air) && distance_sq(u.cell, at) <= 1 {
                // The unload routine prefers the rear. Take a short step away
                // from the building so the passenger exits toward its door.
                if !air
                    && let Some(turn) = turn_away(u.cell, entrance(p, e, u.cell), |turn, exit| {
                        unit_reaches(sim, p, u, turn, 0)
                            && (!r.spy || dash(exit, e.cell) && dash(u.cell, e.cell))
                            && !o.blocks_ground_cell(turn, false)
                            && !o.blocks_ground_cell(exit, false)
                            && reach_at(sim, MovementZone::Infantry, u.cell)
                                .is_some_and(|r| reaches(sim, r, exit, 0))
                    })
                {
                    r.turning = Some(turn);
                    o.move_to_exact(s, u, turn);
                } else if !r.spy || air
                    || crate::sim::commander_bridge::passenger_exit(sim, u.id)
                        .is_some_and(|at| dash(at, e.cell) && !o.blocks_ground_cell(at, true))
                {
                    o.unload(u.id);
                } else {
                    r.target = 0;
                }
                send = true;
            } else if let (Some(grid), Some(ty)) = (dangers, p.get(u.type_id)) {
                let fire = if air { grid.fire_at(p, ty) } else { raid_fire(sim.entities(), sim.interner(), rules, grid, v, p, ty) };
                // A fast car can get through fire that would kill a slow one.
                // Budget the remaining HP through unloading at the exit.
                let path = if air {
                    route::find(sim, grid, &fire, i64::from(u.hp), None, u.cell, at, &[])
                        .filter(|way| way.lost <= 100)
                } else {
                    let doors = std::iter::once(at).chain(alternatives.iter().copied().skip(1));
                    drive_to_door(sim, rules, v, p, grid, &fire, u, ty, doors)
                };
                if let Some(way) = path
                    && let Some(&exit) = way.turns.last()
                    && let Some(next) = ground_turn(&way, u.cell, exit, |c| o.blocks_ground_cell(c, false))
                {
                    if !air { exits.insert(e.id, exit); }
                    o.move_to_exact(s, u, next);
                    send = true;
                }
            } else if !r.spy || air || p.get(u.type_id)
                .is_some_and(|hull| !control_risk(v, p, hull, u.cell, at))
            {
                o.move_to_exact(s, u, at);
                send = true;
            }
        }
        if !send && r.spy && !air && r.target != 0 && age < 1800
            && let Some(grid) = dangers
            && let Some((id, exit, next)) = alternate_drop(sim,rules,v,p,grid,u,r.target,pace,&exits)
        {
            r.target = id;
            r.turning = None;
            exits.insert(id,exit);
            o.move_to_exact(s,u,next);
            send = true;
        }
        // A passing unit in a distant doorway need not send a loaded
        // carrier home. Move only along a safe approach, outside the
        // last stretch. The next observation still checks the actual exit.
        if !send && r.spy && !air && age < 1200 && cover.is_none()
            && let (Some(e), Some(grid), Some(hull)) = (target, dangers, p.get(u.type_id))
            && distance_sq(u.cell, e.cell) > 20 * 20
        {
            let fire = raid_fire(sim.entities(), sim.interner(), rules, grid, v, p, hull);
            let prior = s.orders.get(&u.id).filter(|o| o.kind == MOVE && o.frame >= r.since
                && u.mission == Some(MissionType::Move)).map(|o| decode_cell_key(o.target));
            let sites = staging_cells(u.cell, e.cell, prior).filter(|&at| !o.blocks_ground_cell(at, false)
                && unit_reaches(sim, p, u, at, 0) && !control_risk(v, p, hull, at, at));
            if let Some(way) = drive_to_door(sim, rules, v, p, grid, &fire, u, hull, sites)
                && way.lost == 0
                && let Some(&exit) = way.turns.last()
                && let Some(next) = ground_turn(&way, u.cell, exit, |c| o.blocks_ground_cell(c, false))
            {
                r.turning = None;
                o.move_to_exact(s, u, next);
                send = true;
            }
        }
        // A patrol or a moving vehicle can close the exit for one
        // observation. Recheck from safety, with a bounded departure wait.
        if !send && r.spy && !air
            && p.get(u.type_id).is_some_and(|hull| !v.contacts().any(|e| {
                p.get(e.type_id).is_some_and(|g| g.rate_vs(hull) > 0
                    && distance_sq(e.cell, u.cell) <= (g.ground_range.clamp(1,64) + 2).pow(2))
            }))
            && target.is_some_and(|e| wait_for_door(
                age, frame, u.cell, distance_sq(u.cell, e.cell), s.orders.get_mut(&u.id),
            ))
        {
            if u.mission == Some(MissionType::Move) {
                o.push([Command::Stop { entity_id: u.id }]);
            }
            s.insertions.push(r);
            continue;
        }
        if !send {
            if r.target != 0 && !r.spy {
                s.insertion_retry = frame.saturating_add(450);
            }
            // Keep control until the passenger is safely back on land.
            tech_rides::return_passenger(sim, v, p, u, s, o, age > 3000);
            r.target = 0;
        }
        s.insertions.push(r);
    }
    for raid in &s.insertions {
        if raid.released.is_none() {
            o.hold(raid.carrier);
            o.hold(raid.passenger);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_idle_infiltrator_moves_before_the_next_capture_shot() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    for (mind, immune, flee) in [(true, false, true), (false, false, false), (true, true, false)] {
        let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
            "[Countries]\n0=Americans\n1=Russians\n\
             [InfantryTypes]\n0=SCOUT\n1=WARDEN\n\
             [SCOUT]\nStrength=80\nSpeed=5\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nImmuneToPsionics={immune}\n\
             [WARDEN]\nStrength=100\nSpeed=4\nPrimary=Pulse\n\
             [Pulse]\nRange=7\nDamage=1\nROF=20\nWarhead=Signal\nProjectile=Ray\n[Ray]\nAG=yes\n\
             [Warheads]\n0=Signal\n[Signal]\nMindControl={mind}\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ))).unwrap();
        let mut sim = rival_arena_with_size(&rules, 8, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let p = Profiles::new(sim.interner(), &rules);
        let spy = Own {
            type_id: sim.interner().get("SCOUT").unwrap(), kind: Kind::Other,
            mission: Some(MissionType::AreaGuard), ..engineer_at(1, (25, 25))
        };
        let mut v = huts_view(3000, vec![spy], vec![]);
        v.map_size = (64, 64);
        v.owner = sim.interner().get("Americans").unwrap();
        let enemy = sim.interner().get("Russians").unwrap();
        v.enemies = vec![enemy];
        v.seen.push(Seen {
            id: 2, owner: enemy, cell: (33, 25), type_id: sim.interner().get("WARDEN").unwrap(),
            kind: Kind::Infantry, hp: 100, cargo: vec![], on_bridge: false, invulnerable: false,
        });
        let mut state = ArmyState::default();
        let mut orders = Orders::new(v.owner, 1, v.frame);
        escape_capture(&sim, &v, &p, &mut state, &mut orders);
        assert_eq!(orders.held(1), flee, "mind={mind}, immune={immune}");
        if flee {
            let stop = decode_cell_key(state.orders[&1].target);
            assert!(distance_sq(stop, v.seen[0].cell) > 8 * 8);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_blocked_factory_does_not_cancel_a_long_trip_or_hide_other_rewards() {
    use rewards::Reward::*;
    let mut seen = BTreeMap::new();
    let tries: Vec<_> = [Vehicles, Vehicles, Vehicles, Vehicles, Infantry, Research]
        .into_iter().filter(|&r| check_option(&mut seen,r)).collect();
    assert_eq!(tries, [Vehicles,Vehicles,Vehicles,Infantry,Research]);
    let at = (82, 98);
    let mut order = LastOrder { kind: MOVE, target: cell_key(at), frame: 22576 };
    // The vehicle takes 210 frames to get there. The first blocked
    // observation must not cause an immediate trip back home.
    assert!(wait_for_door(210, 22786, at, 400, Some(&mut order)));
    assert!(wait_for_door(330, 22906, at, 400, Some(&mut order)));
    assert!(!wait_for_door(360, 22936, at, 400, Some(&mut order)));
    assert!(!wait_for_door(1850, 22936, at, 400, Some(&mut order)));
    assert!(!wait_for_door(100, 22936, at, 4, None));
    let mut old = LastOrder { kind: MOVE, target: cell_key(at), frame: 20000 };
    assert!(!wait_for_door(210, 22786, at, 400, Some(&mut old)));
    let trip = |at| staging_cells((120, 119), (70, 81), Some(at)).collect::<Vec<_>>();
    assert_eq!(trip((110, 110))[0], (110, 110));
    assert!(!trip((138, 131)).contains(&(138, 131)));
    assert!(!trip((73, 80)).contains(&(73, 80)));
    assert!(trip((120, 119)).iter().any(|&at| distance_sq(at, (120, 119)) <= 100));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn price_the_ride_and_the_delay_without_counting_both_sales() {
    assert!(margin(2000,1000,1000,0,500,700,300)>0);
    assert!(margin(2000,1000,1000,0,500,700,900)<0);
    assert!(margin(2000,1000,1000,650,500,700,900)>0);
    assert!(margin(500,250,250,0,500,700,0)<0);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn turn_places_the_second_unload_cell_towards_the_target() {
    assert_eq!(turn_away((10, 10), (13, 14), |_, _| true), Some((9, 9)));
    assert_eq!(
        turn_away((10, 10), (13, 14), |_, exit| exit != (11, 11)),
        Some((10, 9))
    );
    assert_eq!(turn_away((10, 10), (13, 14), |_, _| false), None);
    assert_eq!(turn_away((0, 0), (4, 5), |_, _| true), None);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn separate_engineers_board_separate_cars_and_spy_lands_outside_the_base() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FV\n1=HTK\n2=RENAMEDLIFT\n\
         [FV]\nStrength=200\nSpeed=10\nPassengers=1\nSizeLimit=1\n\
         [HTK]\nStrength=200\nSpeed=8\nPassengers=5\nSizeLimit=1\n\
         [RENAMEDLIFT]\nStrength=200\nSpeed=10\nPassengers=5\nSizeLimit=1\nConsideredAircraft=yes\nJumpJet=yes\nMovementZone=Fly\n\
         [InfantryTypes]\n0=ENGINEER\n1=AGENT\n\
         [AGENT]\nStrength=80\nSize=1\nSpeed=5\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\n\
         [ENGINEER]\nStrength=75\nEngineer=yes\n\
         [BuildingTypes]\n0=WAR\n1=GUARD\n[GUARD]\nStrength=500\nPrimary=Gun\n[Gun]\nRange=14\nDamage=50\nROF=35\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [WAR]\nStrength=1000\nCapturable=yes\nSpyable=yes\nCost=2000\nFactory=UnitType\n",
    )).unwrap();
    let tuning = BrainTuning {
        next_gen: true,
        multi_tactics: true,
        ..Default::default()
    };
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        64,
        (0..64).flat_map(|y| (49..52).map(move |x| (x, y))),
    );
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let p = Profiles::new(sim.interner(), &rules);
    let own = |id, name: &str, kind| Own {
        kind,
        type_id: sim.interner().get(name).unwrap(),
        ..engineer_at(id, (10, 10))
    };
    let mut v = huts_view(
        3000,
        vec![
            own(1, "ENGINEER", Kind::Engineer),
            own(2, "ENGINEER", Kind::Engineer),
            own(3, "FV", Kind::Vehicle),
            own(4, "HTK", Kind::Vehicle),
        ],
        vec![],
    );
    v.owner = sim.interner().get("Americans").unwrap();
    v.map_size = (64, 64);
    v.enemies = vec![sim.interner().get("Russians").unwrap()];
    for (id, cell) in [(60, (40, 30)), (61, (40, 40))] {
        v.seen.push(Seen {
            id,
            cell,
            owner: sim.interner().get("Russians").unwrap(),
            kind: Kind::Building,
            type_id: sim.interner().get("WAR").unwrap(),
            hp: 1000,
            cargo: vec![],
            on_bridge: false,
            invulnerable: false,
        });
    }
    // A disguised passenger can use a safe exit farther from the
    // wall. Engineers must still be delivered at the original distance.
    let road = reach_of(&sim, &p, &v.own[2]).unwrap();
    let exits = |speed| ramps(&sim, &v, &p, &v.seen[0], (10, 10), road, speed, None);
    assert!(exits(None).contains(&(38, 30)));
    assert!(!exits(None).contains(&(36, 30)));
    assert!(exits(Some(5)).contains(&(36, 30)));
    assert!(!exits(Some(5)).contains(&(35, 30)));
    // The lowest ID breaks ties, but its site is on the opposite shore.
    v.seen.push(Seen {
        id: 59,
        cell: (60, 30),
        ..v.seen[0].clone()
    });
    let mut s = ArmyState::default();
    // A vehicle and an engineer assigned to a neutral building belong to
    // their shuttle, even on a turn when boarding is blocked.
    let mut shared = ArmyState {
        tech_ride: Some(crate::sim::commander_state::TechRide {
            carrier: 3,
            engineer: 2,
            target: 80,
            since: 2900,
            loaded: false,
            returning: false,
        }),
        ..Default::default()
    };
    shared.trips.push(Trip {
        transport: 77,
        passengers: vec![4],
        leg: Leg::Boarding,
        frame: v.frame,
    });
    let mut busy = Orders::new(v.owner, 1, v.frame);
    manage_raids(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut shared,
        &mut busy,
        &[&v.own[2], &v.own[3]],
        &tuning,
        true,
    );
    assert!(shared.insertions.is_empty());
    assert!(busy.groups().is_empty());
    shared.trips.clear();
    let mut shared_orders = Orders::new(v.owner, 1, v.frame);
    manage_raids(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut shared,
        &mut shared_orders,
        &[&v.own[2], &v.own[3]],
        &tuning,
        true,
    );
    assert_eq!(shared.insertions.len(), 1);
    assert_eq!(shared.insertions[0].carrier, 4);
    assert_eq!(shared.insertions[0].passenger, 1);

    let mut o = Orders::new(v.owner, 1, v.frame);
    manage_raids(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut s,
        &mut o,
        &[&v.own[2], &v.own[3]],
        &tuning,
        true,
    );
    assert_eq!(s.insertions.len(), 2);
    assert!(s.insertions.iter().all(|r| matches!(r.target, 60 | 61)));
    assert_ne!(s.insertions[0].target, s.insertions[1].target);
    assert_ne!(s.orders[&1].target, s.orders[&2].target);
    assert!(o.held(3) && o.held(4));
    let heli = own(5, "RENAMEDLIFT", Kind::Transport);
    let agent = sim.interner().get("AGENT").unwrap();
    v.own.push(heli.clone());
    let mut agent_unit = own(6, "AGENT", Kind::Other);
    agent_unit.disguised_as_enemy = true;
    v.own.push(agent_unit);
    // An open door does not help if the driver cannot reach it alive.
    // Retry the same pickup after the covering fire is gone.
    let mut ground = huts_view(v.frame, vec![v.own[2].clone(), v.own[5].clone()], vec![]);
    ground.owner = v.owner;
    ground.map_size = v.map_size;
    ground.enemies = v.enemies.clone();
    ground.own[0].hp = 100;
    ground.seen.push(v.seen[0].clone());
    ground.seen.push(Seen {
        id: 80,
        type_id: sim.interner().get("GUARD").unwrap(),
        kind: Kind::Vehicle,
        cell: (39, 29),
        ..v.seen[0].clone()
    });
    let mut booking = ArmyState::default();
    booking.spy_goals.insert(6, 60);
    booking.insertion_retry = 4000; // Engineer cooldown must not cancel a spy.
    assert_eq!(pickup_post(&sim, &rules, &ground, &p, &booking, &ground.own[1]), None);
    // Two failed walks request the first empty seat before army grouping.
    // Buying it does not call the agent back until the drive checks out.
    {
        let mut retry = ArmyState::default();
        retry.spy_goals.extend([(6, 60), (700, 60), (701, 60)]);
        let mut orders = Orders::new(v.owner, 2, v.frame);
        ground.base_center = ground.own[0].cell;
        let pool = |state: &ArmyState, orders: &Orders<'_>| {
            pickup_pool(&sim, &rules, &ground, &p, state, orders, &tuning, &BTreeSet::new())
        };
        assert_eq!(pool(&retry, &orders), BTreeSet::from([3]));
        // The first trip also saves enough time to request a car.
        // The route still needs to pass the live fire check below.
        assert_eq!(pool(&booking, &orders), BTreeSet::from([3]));
        let mut near = ground.own[1].clone();
        near.cell = ground.seen[0].cell;
        near.mission = Some(MissionType::Capture);
        assert!(!needs_seat(&ground, &p, &booking, &near));
        near.cell = ground.own[1].cell;
        assert!(needs_seat(&ground, &p, &booking, &near));
        assert!(!needs_new_ride(&sim, &rules, &ground, &p, &booking, &near));
        orders.hold(3);
        assert!(pool(&retry, &orders).is_empty());
    }
    for (frame, expect) in [(3000, false), (3600, false), (3630, true)] {
        if expect { ground.seen.truncate(1); }
        ground.frame = frame;
        let grid = Dangers::new(&ground, &Memory::default(), &p, &[]);
        let mut ride = Orders::new(v.owner, 2, frame);
        manage_raids(&sim, &rules, &ground, &p, Some(&grid), &mut booking, &mut ride,
            &[&ground.own[0]], &tuning, true);
        assert_eq!(booking.insertions.len(), usize::from(expect), "frame {frame}");
        assert_eq!(ride.held(3), expect);
        assert_eq!(ride.held(6), expect);
    }
    let mut covert = ArmyState::default();
    covert.spy_goals.insert(6, 60);
    let mut flight = Orders::new(v.owner, 2, v.frame);
    manage_raids(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut covert,
        &mut flight,
        &[],
        &tuning,
        true,
    );
    assert_eq!(covert.insertions.len(), 1);
    assert!(covert.insertions[0].spy);
    assert_eq!(covert.insertions[0].carrier, 5);
    assert_eq!(covert.orders[&6].target, 5);
    assert!(flight.held(5) && flight.held(6));
    // On a narrow channel, the commander must be able to book the
    // very flight it relies on when it tells the spy to wait.
    let mut shore = huts_view(v.frame, v.own[4..].to_vec(), vec![]);
    shore.owner = v.owner;
    shore.map_size = v.map_size;
    shore.enemies = v.enemies.clone();
    shore.seen.push(v.seen[2].clone());
    shore.own[0].cell = (52, 30);
    shore.own[1].cell = (47, 30);
    let far = &v.seen[2];
    assert!(!unit_reaches(&sim, &p, &shore.own[1], far.cell, 4));
    let mut cross = ArmyState::default();
    let mut wait = Orders::new(v.owner, 3, v.frame);
    tactics::manage_spies(
        &sim,
        &rules,
        &shore,
        &Memory::default(),
        &p,
        &tuning,
        &mut cross,
        &mut wait,
        &[(far.id, far.cell, far.type_id)],
        &mut Vec::new(),
    );
    assert_eq!(cross.spy_goals.get(&6), Some(&far.id));
    assert!(wait.groups().is_empty());
    shore.frame += 60;
    assert_eq!(distance_sq(shore.own[1].cell, shore.own[0].cell), 25);
    assert!(!unit_reaches(&sim, &p, &shore.own[1], shore.own[0].cell, 1));
    let mut pickup = Orders::new(v.owner, 4, shore.frame);
    manage_raids(
        &sim,
        &rules,
        &shore,
        &p,
        None,
        &mut cross,
        &mut pickup,
        &[],
        &tuning,
        true,
    );
    assert_eq!(cross.insertions[0].carrier, 5);
    assert!(pickup.held(5) && pickup.held(6));
    assert!(!cross.orders.contains_key(&6));
    assert!(pickup.groups().iter().flatten().any(|e| matches!(
        e.payload,
        Command::Move {
            entity_id: 5,
            target_rx: 47,
            target_ry: 30
        }
    )));
    shore.frame += 60;
    shore.own[0].cell = (46, 31);
    let mut board = Orders::new(v.owner, 5, shore.frame);
    manage_raids(
        &sim,
        &rules,
        &shore,
        &p,
        None,
        &mut cross,
        &mut board,
        &[],
        &tuning,
        true,
    );
    assert_eq!(cross.insertions.len(), 1);
    assert_eq!(cross.insertions[0].target, far.id);
    assert_eq!(cross.orders[&6].target, 5);
    assert!(board.held(5) && board.held(6));
    // The first target stays reserved. A second spy and lift should
    // choose another factory instead of waiting for the first one.
    shore.own.push(Own {
        id: 7,
        ..shore.own[0].clone()
    });
    shore.own.push(Own {
        id: 8,
        ..shore.own[1].clone()
    });
    let other = Seen {
        id: 69,
        cell: (60, 35),
        ..far.clone()
    };
    shore.seen.push(other.clone());
    tactics::manage_spies(
        &sim,
        &rules,
        &shore,
        &Memory::default(),
        &p,
        &tuning,
        &mut cross,
        &mut board,
        &[
            (far.id, far.cell, far.type_id),
            (other.id, other.cell, other.type_id),
        ],
        &mut Vec::new(),
    );
    assert_eq!(cross.spy_goals.get(&8), Some(&other.id));
    shore.frame += 60;
    let mut together = Orders::new(v.owner, 6, shore.frame);
    manage_raids(
        &sim,
        &rules,
        &shore,
        &p,
        None,
        &mut cross,
        &mut together,
        &[],
        &tuning,
        true,
    );
    assert_eq!(cross.insertions.len(), 2);
    assert_eq!(cross.insertions[1].target, other.id);
    assert_eq!(cross.orders[&8].target, 7);
    let mut arrived = huts_view(v.frame, v.own[4..].to_vec(), vec![]);
    arrived.owner = v.owner;
    arrived.enemies = v.enemies.clone();
    arrived.map_size = v.map_size;
    let factory = &v.seen[0];
    arrived.seen.push(factory.clone());
    arrived.seen.push(Seen {
        id: 70,
        type_id: sim.interner().get("GUARD").unwrap(),
        cell: (40, 31),
        ..factory.clone()
    });
    let pad = approach(
        sim.zone_grid(),
        &arrived,
        &p,
        &arrived.own[0],
        factory,
        true,
    )
    .unwrap();
    assert!(distance_sq(pad, factory.cell) > 15 * 15);
    arrived.own[0].cell = pad;
    arrived.own[1].cell = pad;
    assert!(unit_reaches(&sim, &p, &arrived.own[1], factory.cell, 4));
    let mut foot = ArmyState::default();
    foot.spy_goals.insert(6, factory.id);
    let mut walking = Orders::new(v.owner, 7, arrived.frame);
    manage_raids(
        &sim,
        &rules,
        &arrived,
        &p,
        None,
        &mut foot,
        &mut walking,
        &[],
        &tuning,
        true,
    );
    assert!(foot.insertions.is_empty() && !walking.held(6));
    v.own.pop();
    assert!(has_spy_lift(&sim, &rules, &v, &p, &s, agent));
    v.own.last_mut().unwrap().passengers = 1;
    assert!(!has_spy_lift(&sim, &rules, &v, &p, &s, agent));
    let e = &v.seen[0];
    assert_eq!(approach(None, &v, &p, &heli, e, true), None);
    let pad = approach(sim.zone_grid(), &v, &p, &heli, e, true).unwrap();
    assert!(distance_sq(pad, e.cell) >= 100);
    let corner = Seen {
        cell: (2, 3),
        ..e.clone()
    };
    let pad = approach(sim.zone_grid(), &v, &p, &heli, &corner, true).unwrap();
    assert!(distance_sq(pad, corner.cell) >= 100);
    assert!(pad.0 < v.map_size.0 && pad.1 < v.map_size.1);
    assert!(
        distance_sq(
            approach(sim.zone_grid(), &v, &p, &v.own[2], e, false).unwrap(),
            e.cell
        ) <= 9
    );
    // A transport with an overdue passenger must still complete the trip
    // home. A subsequent return of the target cannot restart the raid.
    let owner = v.owner;
    let eng = sim
        .spawn_object("ENGINEER", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let car = sim
        .spawn_object("FV", "Americans", 12, 10, 0, &rules)
        .unwrap();
    sim.entities_mut_for_test()
        .get_mut(car)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .set_passengers_for_test(vec![eng]);
    let mut u = v.own[2].clone();
    u.id = car;
    u.passengers = 1;
    u.cell = (38, 28);
    v.own = vec![u];
    v.frame = 3700;
    let mut delayed = ArmyState {
        insertions: vec![Insertion {
            passenger: eng,
            carrier: car,
            target: 60,
            since: 500,
            boarded: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut handed_off = sim.clone();
    assert_eq!(
        handed_off.claim_for_test(
            "Americans",
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES as u8,
            &rules
        ),
        vera20k_wasm_ext_abi::Status::Ok,
    );
    let mut paused = delayed.clone();
    paused.insertions[0].since = v.frame - 90;
    paused.spy_goals.insert(6, 60);
    let mut home = Orders::new(owner, 3, v.frame);
    manage_raids(
        &handed_off,
        &rules,
        &v,
        &p,
        None,
        &mut paused,
        &mut home,
        &[],
        &tuning,
        true,
    );
    assert!(home.held(car) && paused.spy_goals.is_empty());
    assert_eq!(paused.insertions[0].target, 0);
    assert!(home.groups().iter().flatten().any(|e| matches!(e.payload,
        Command::Move { entity_id, target_rx, .. } if entity_id == car && target_rx < 20)));
    let mut back = Orders::new(owner, 3, v.frame);
    manage_raids(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut delayed,
        &mut back,
        &[],
        &tuning,
        false,
    );
    assert!(back.held(car));
    assert!(back.groups().iter().flatten().any(|e| matches!(e.payload,
        Command::Move { entity_id, target_rx, .. } if entity_id == car && target_rx < 20)));
    assert_eq!(delayed.insertions[0].target, 0);
    v.frame += 60;
    v.own[0].cell = v.base_center;
    let mut repairing = Orders::new(owner, 4, v.frame);
    repairing.hold(car);
    manage_raids(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut delayed,
        &mut repairing,
        &[],
        &tuning,
        true,
    );
    assert!(repairing.groups().is_empty());
    assert_eq!(delayed.insertions.len(), 1);
    v.frame += 60;
    let mut unload = Orders::new(owner, 5, v.frame);
    manage_raids(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut delayed,
        &mut unload,
        &[],
        &tuning,
        true,
    );
    assert!(unload.groups().iter().flatten().any(|e| matches!(e.payload,
        Command::UnloadPassengers { transport_id } if transport_id == car)));
    for world in [&mut sim, &mut handed_off] {
        world
            .entities_mut_for_test()
            .get_mut(car)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .set_passengers_for_test(vec![]);
    }
    v.own[0].passengers = 0;
    v.frame += 60;
    let mut free = Orders::new(owner, 6, v.frame);
    manage_raids(
        &handed_off,
        &rules,
        &v,
        &p,
        None,
        &mut paused,
        &mut free,
        &[],
        &tuning,
        true,
    );
    assert!(paused.insertions.is_empty() && !free.held(car));
    assert!(free.groups().is_empty());
    let mut finish = Orders::new(owner, 6, v.frame);
    manage_raids(
        &sim,
        &rules,
        &v,
        &p,
        None,
        &mut delayed,
        &mut finish,
        &[],
        &tuning,
        false,
    );
    assert!(delayed.insertions.is_empty());
    assert!(!finish.groups().iter().flatten().any(|e| matches!(
        e.payload,
        Command::SellBuilding { .. } | Command::CaptureBuilding { .. }
    )));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn the_sale_window_only_closes_the_engineer_door() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::world::{FrameEffects, TickLane};
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n0=CREW\n1=MOLE\n[CREW]\nEngineer=yes\nMovementZone=Infantry\nSpeedType=Foot\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\nStrength=75\nSpeed=4\n\
         [MOLE]\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nMovementZone=Infantry\nSpeedType=Foot\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\nStrength=100\nSpeed=5\n\
         [BuildingTypes]\n0=WORKS\n[WORKS]\nStrength=600\nCost=2000\nCapturable=yes\nRepairable=yes\nSpyable=yes\nFactory=UnitType\n"
    )).unwrap();
    rules.set_buildup_control_for_test("WORKS", [0, 17, 8]);
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test().game_options_mut_for_test().short_game = false;
    let works = sim.spawn_object("WORKS", "Russians", 26, 16, 0, &rules).unwrap();
    let crew = sim.spawn_object("CREW", "Americans", 23, 16, 0, &rules).unwrap();
    let spy = sim.spawn_object("MOLE", "Americans", 24, 16, 0, &rules).unwrap();
    let step = |s: &mut Simulation| {
        s.advance_app_frame(&[], &rules, 67, TickLane::Ordinary, &mut FrameEffects::default()).unwrap();
    };
    for _ in 0..150 { step(&mut sim); }
    sim.session_mut_for_test().game_options_mut_for_test().multi_engineer = false;
    assert!(sim.can_capture_or_infiltrate_building(crew, works, &rules));
    assert!(capture_open(&sim, &rules, works, 600));
    assert!(sim.can_capture_or_infiltrate_building(spy, works, &rules));
    assert!(sim.apply_command("Russians", &Command::SellBuilding { entity_id: works }, Some(&rules)));
    for _ in 0..10 {
        if sim.entities().mission(works).unwrap().current().known() == Some(MissionType::Selling) { break; }
        step(&mut sim);
    }
    assert_eq!(sim.entities().mission(works).unwrap().current().known(), Some(MissionType::Selling));
    assert!(!capture_open(&sim, &rules, works, 600));
    assert!(sim.can_capture_or_infiltrate_building(spy, works, &rules));
    let owner = sim.interner().get("Americans").unwrap();
    let mut defense = sim.clone();
    assert!(defense.apply_command("Americans", &Command::CaptureBuilding {
        engineer_id: crew, target_building_id: works,
    }, Some(&rules)));
    let enemy = defense.interner().get("Russians").unwrap();
    for _ in 0..110 {
        step(&mut defense);
        assert_eq!(defense.entities().get(works).unwrap().owner(), enemy);
    }
    assert!(!sim.houses()[&owner].veteran_units());
    assert!(sim.apply_command("Americans", &Command::CaptureBuilding {
        engineer_id: spy, target_building_id: works,
    }, Some(&rules)));
    for _ in 0..130 {
        step(&mut sim);
        if sim.houses()[&owner].veteran_units() { break; }
    }
    assert!(sim.houses()[&owner].veteran_units());
    assert!(sim.entities().is_object_alive(works));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn raid_sale_requires_a_new_engineer_capture_and_a_legal_sale() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    use crate::sim::world::{FrameEffects, TickLane};
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [VehicleTypes]\n0=CAR\n[CAR]\nStrength=250\nSpeed=8\nROT=5\nSizeLimit=1\nPassengers=2\nMovementZone=Normal\nSpeedType=Track\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [InfantryTypes]\n0=CREW\n[CREW]\nEngineer=yes\nSize=1\nMovementZone=Infantry\nSpeed=4\nSpeedType=Foot\nStrength=75\nSight=8\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=600\nCost=2000\nSoylent=300\nCapturable=yes\nRepairable=yes\n"
    )).unwrap();
    rules.set_buildup_control_for_test("PLANT", [0, 17, 3]);
    let tuning = BrainTuning {
        next_gen: true,
        multi_tactics: true,
        ..Default::default()
    };
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .multi_engineer = false;
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let car = sim
        .spawn_object("CAR", "Americans", 10, 16, 0, &rules)
        .unwrap();
    let plant = sim
        .spawn_object("PLANT", "Russians", 34, 16, 0, &rules)
        .unwrap();
    sim.spawn_object("CAR", "Russians", 24, 26, 0, &rules)
        .unwrap();
    let eng = sim
        .spawn_object("CREW", "Americans", 12, 16, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let step = |sim: &Simulation, state: &mut ArmyState, frame: u32| {
        let mut v = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        v.enemies = vec![enemy];
        v.frame = frame;
        v.base_center = (6, 12);
        v.map_size = (sim.session().map_width(), sim.session().map_height());
        if sim.entities().get(plant).unwrap().owner() == enemy && v.contact(plant).is_none() {
            v.seen.push(Seen {
                id: plant,
                owner: enemy,
                type_id: sim.interner().get("PLANT").unwrap(),
                cell: (34, 16),
                kind: Kind::Building,
                hp: 600,
                on_bridge: false,
                cargo: vec![],
                invulnerable: false,
            });
        }
        let mut orders = Orders::new(owner, u64::from(frame), frame);
        let launching = state.insertions.iter().any(|r| r.released.is_none());
        manage_raids(
            sim,
            &rules,
            &v,
            &profiles,
            None,
            state,
            &mut orders,
            &[],
            &tuning,
            launching,
        );
        captured_sites::sell_captures(sim, &rules, &v, &profiles, state, &mut orders, true);
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    let mut state = ArmyState {
        insertions: vec![Insertion {
            carrier: car,
            passenger: eng,
            target: plant,
            since: 60,
            ..Default::default()
        }],
        ..Default::default()
    };
    let advance = |sim: &mut Simulation| {
        sim.advance_app_frame(
            &[],
            &rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    };
    for _ in 0..60 {
        advance(&mut sim);
    }
    // Start at assignment. Let the game perform the boarding, drive
    // and disembarkation before the engineer tries to take the plant.
    let mut frame = 60;
    let mut boarded = false;
    let mut unload = false;
    let capture = 'trip: loop {
        assert!(
            frame < 1800,
            "raid did not reach its target: {:?}",
            state.insertions
        );
        for command in step(&sim, &mut state, frame) {
            match command {
                Command::CaptureBuilding {
                    engineer_id,
                    target_building_id,
                } if engineer_id == eng && target_building_id == plant => break 'trip command,
                Command::UnloadPassengers { transport_id } if transport_id == car => unload = true,
                _ => {}
            }
            assert!(
                sim.apply_command("Americans", &command, Some(&rules)),
                "{command:?}"
            );
        }
        assert!(
            !state.insertions.is_empty(),
            "lost the raid at frame {frame}"
        );
        for _ in 0..15 {
            advance(&mut sim);
        }
        frame += 15;
        boarded |= sim.entities().in_limbo(eng)
            && sim
                .entities()
                .get(car)
                .and_then(|e| e.passenger_role().cargo())
                .is_some_and(|cargo| cargo.passengers().contains(&eng));
    };
    assert!(boarded && unload && !sim.entities().in_limbo(eng));
    let cell = |id| {
        let pos = &sim.entities().get(id).unwrap().position;
        (pos.rx(), pos.ry())
    };
    assert!(
        distance_sq(cell(eng), cell(plant)) < distance_sq(cell(car), cell(plant)),
        "engineer {:?}, carrier {:?}, plant {:?}",
        cell(eng),
        cell(car),
        cell(plant)
    );
    assert!(state.insertions[0].captor.is_some());

    // A house transfer also marks the structure captured. It must not
    // authorize a sale even if the original raider is gone.
    let mut gift = sim.clone();
    let mut other = state.clone();
    other.insertions[0].passenger = u64::MAX;
    gift.change_owner_with_rules(plant, owner, &rules, None, &mut FrameEffects::default());
    assert!(
        gift.entities()
            .get(plant)
            .unwrap()
            .building
            .has_been_captured
            .is_set()
    );
    assert!(gift.can_sell_building(&rules, plant));
    assert!(step(&gift, &mut other, frame + 30).is_empty());

    // Let the real entry record the capture. Drive the decisions here so
    // the simulation cannot run another order between these assertions.
    let enter = |mut sim: Simulation, raid: ArmyState| {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_is_human_for_test(false);
        house.set_player_control_for_test(false);
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Adaptive, &rules, 0, frame as i32);
        let commander = house.vera_commander_mut().unwrap();
        commander.next_think = u32::MAX;
        commander.army = raid;
        sim.attach_drivers(crate::sim::drivers::SimDrivers {
            commander: Some(crate::sim::vera_commander::driver()),
            ext: None,
            teams: None,
        });
        assert!(sim.apply_command("Americans", &capture, Some(&rules)));
        for _ in 0..240 {
            advance(&mut sim);
            if sim.entities().get(eng).is_none() {
                break;
            }
        }
        assert_eq!(sim.entities().get(plant).unwrap().owner(), owner);
        assert!(sim.entities().get_if_object_alive(eng).is_none());
        let state = sim.houses()[&owner].vera_commander().unwrap().army.clone();
        (sim, state)
    };
    for wrong_type in [false, true] {
        let mut other = state.clone();
        if wrong_type {
            other.insertions[0].captor = Some(9);
        } else {
            // Same infantry type, different engineer.
            other.insertions[0].passenger = u64::MAX;
        }
        let (other_sim, mut other) = enter(sim.clone(), other);
        assert!(other.pending_sales.is_empty());
        assert!(step(&other_sim, &mut other, frame + 240).is_empty());
    }
    let (mut sim, mut state) = enter(sim, state);
    assert!(state.pending_sales.contains_key(&plant));
    let mut short = sim.clone();
    short
        .session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = true;
    let mut keep = state.clone();
    assert!(step(&short, &mut keep, frame + 240).is_empty());
    assert!(keep.pending_sales.contains_key(&plant) && !keep.strategy.expecting_refund);
    let mut delegated = sim.clone();
    assert_eq!(
        delegated.claim_for_test(
            "Americans",
            vera20k_wasm_ext_abi::DOMAIN_PRODUCTION as u8,
            &rules
        ),
        vera20k_wasm_ext_abi::Status::Ok,
    );
    let mut delegated_state = state.clone();
    assert!(delegated.can_sell_building(&rules, plant));
    assert!(step(&delegated, &mut delegated_state, frame + 240).is_empty());
    assert!(delegated_state.insertions.is_empty());
    assert!(!delegated_state.strategy.expecting_refund);
    let mut delegated = sim.clone();
    assert_eq!(
        delegated.claim_for_test(
            "Americans",
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES as u8,
            &rules
        ),
        vera20k_wasm_ext_abi::Status::Ok,
    );
    let mut decided = state.clone();
    assert!(step(&delegated, &mut decided, frame + 240).is_empty());
    assert!(decided.insertions.is_empty() && !decided.strategy.expecting_refund);
    let sell = step(&sim, &mut state, frame + 240);
    assert!(matches!(sell.as_slice(),[Command::SellBuilding {entity_id}] if *entity_id == plant));
    assert!(state.strategy.expecting_refund);
    let cash_before = sim.houses()[&owner].economy().available_money();
    assert!(sim.apply_command("Americans", &sell[0], Some(&rules)));
    assert!(step(&sim, &mut state, frame + 270).is_empty());
    for _ in 0..240 {
        advance(&mut sim);
        if sim.entities().get(plant).is_none() {
            break;
        }
    }
    assert!(sim.entities().get_if_object_alive(plant).is_none());
    assert!(sim.houses()[&owner].economy().available_money() > cash_before);
}

#[cfg(all(test, tests_sim_commander))]
#[path = "insertion_tests.rs"]
mod exit_tests;
