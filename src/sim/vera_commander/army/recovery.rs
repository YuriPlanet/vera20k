//! Withdraw before a vehicle loses its last escape window. Even at home,
//! do not start routine repairs until a vehicle has lost over a fifth of its HP.
use super::*;

mod rest;
pub(super) use rest::heals;

pub(super) fn committed_bomber(p: &Profile) -> bool {
    p.flies && !p.airport_bound && p.passengers == 0 && p.speed <= 6
        && p.ground_range <= 3 && p.rate_vs_buildings() > 0
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn only_slow_close_range_bombers_forgo_the_healing_detour() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules=&retail.rules;
    let mut bomber = Profile::of(rules.object("ZEP").unwrap(),rules);
    assert!(committed_bomber(&bomber));
    bomber.speed=12;
    assert!(!committed_bomber(&bomber));
    bomber.speed=4;
    bomber.ground_range=10;
    assert!(!committed_bomber(&bomber));
}

// An expired order may be reassessed, but a damaged ship must still
// clear the fire boundary or wait for a reachable busy berth.
fn keep_withdrawing(age: u32, naval: bool, in_danger: bool, waiting: bool) -> bool {
    age < 300 || naval && (in_danger || waiting)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_timeout_does_not_send_a_ship_back_under_fire() {
    assert!(keep_withdrawing(301, true, true, false));
    assert!(keep_withdrawing(900, true, false, true));
    assert!(!keep_withdrawing(301, true, false, false));
    assert!(!keep_withdrawing(301, false, true, false));
}

fn same_station(own: Option<&LastOrder>, peer: Option<&LastOrder>) -> bool {
    own.zip(peer).is_some_and(|(a, b)| {
        a.kind == WAIT_FOR_FLEET && b.kind == WAIT_FOR_FLEET && a.target == b.target
    })
}

// Auto-fire can continue long after the command that sent the fleet out.
// The engine records the actual shot in the same frame clock as the view.
fn recent_sortie(order: Option<&LastOrder>, last_fire: Option<i64>, frame: u32) -> bool {
    let recent = |at: u32| frame.wrapping_sub(at) <= 300;
    order.is_some_and(|o| matches!(o.kind, ATTACK | ATTACK_MOVE | INTERCEPT | WAIT_FOR_FLEET)
        && recent(o.frame))
        || last_fire.and_then(|f| u32::try_from(f).ok()).is_some_and(recent)
}

// A ship crossing its own port or pausing offshore after a kill is
// still on sortie. Only idle ships in home waters get routine top-ups.
fn on_sortie(home: bool, recent_attack: bool, nearby_fight: bool, moving: bool) -> bool {
    !home || nearby_fight || recent_attack || moving
}

fn needs_service(hp: i32, max: i32, incoming: i64, resting: bool, naval: bool) -> bool {
    if !needs_repair(hp, max) {
        return false;
    }
    let max = i64::from(max);
    let hp = i64::from(hp);
    // Allow a little more turning time at sea. Even concentrated
    // fire cannot send a fighting hull for repairs above 55% HP.
    let low = if naval { 40 } else { 35 };
    let threshold = (low * max).saturating_add(incoming.saturating_mul(75) / 10).min(55 * max);
    resting || hp * 100 <= threshold
}

// A local defender can finish a raider before leaving for routine service.
// Count actual locks on the building and on the vehicle. A unit under fire
// must still be free to break contact.
fn cover_building<'a>(
    sim: &Simulation, rules: &RuleSet, view: &'a View, profiles: &Profiles,
    orders: &Orders<'_>, unit: &Own, hull: &Profile,
) -> Option<(&'a Seen, i64)> {
    if unit.kind != Kind::Vehicle || hull.flies || hull.naval || hull.repairs()
        || unit.hp <= hull.hp / 2 || orders.held(unit.id)
        || view.contacts().any(|e| under_fire(sim, rules, e, unit))
    {
        return None;
    }
    let gun = fighting_profile(profiles, unit)?;
    view.contacts().filter_map(|e| {
        let id = sim.entities().attack_target_of(e.id)?.object_id()?;
        let site = view.unit(id)?;
        if !site.kind.building() || !orders.needs_fire(e) || !tactics::can_fire_now(sim, rules, e.id, site.id) {
            return None;
        }
        let victim = profiles.get(e.type_id)?;
        let damage = objective::damage_in_reach(sim, unit, gun, e, victim, distance_sq(unit.cell, e.cell));
        let hp = orders.remaining_hp(e);
        (damage > 0 && hp <= damage * 3 && tactics::can_fire_now(sim, rules, unit.id, e.id))
            .then_some(((hp + damage - 1) / damage.max(1), e, damage))
    }).min_by_key(|&(rounds,e,_)| (rounds, e.id)).map(|(_,e,n)| (e,n))
}

// A normal service call has a health ceiling. An emergency instead needs
// multiple confirmed attackers with a lethal volley due before the next
// decision plus one turn out of range. Ignore uncommitted threats nearby.
fn imminent_loss(hp: i32, full: i32, shooters: usize, damage: i64) -> bool {
    needs_repair(hp, full) && shooters >= 2 && damage >= i64::from(hp)
}

fn lethal_focus(sim: &Simulation, rules: &RuleSet, view: &View, u: &Own, p: &Profile) -> bool {
    if u.kind != Kind::Vehicle || p.flies || p.naval || !needs_repair(u.hp, p.hp) {
        return false;
    }
    let mut shooters = 0;
    let mut damage = 0i64;
    for e in view.contacts() {
        if !under_fire(sim, rules, e, u) { continue; }
        let Some(w) = weapon_between(sim, rules, e.id, u.id) else { continue };
        let Some(last) = sim.entities().last_fire_frame(e.id) else { continue };
        let now = sim.session().binary_frame();
        let age = i64::from(now).saturating_sub(last.frame());
        if last.frame() < 0 || sim.entities().rearm_timer(e.id)
            .is_none_or(|r| r.remaining(now as i32) > 45)
            || sim.entities().get(e.id).is_none_or(|unit| unit.ammo().is_some_and(|a| a.current()==0))
            || i64::from(distance_sq(e.cell,u.cell))*256*256 < i64::from(w.minimum_range_leptons.max(0)).pow(2)
        { continue; }
        let cycle = i64::from(w.rof.max(1));
        if age < 0 || age > cycle + 15 || w.damage <= 0
            || w.suicide || w.is_mag_beam { continue; }
        let Some(wh) = rules.weapon_warhead(w) else { continue };
        if wh.parasite || wh.psychedelic { continue; }
        let Some(&v) = wh.verses_f64.get(p.armor) else { continue };
        let hit = (v.clamp(0., 10.) * f64::from(w.damage)) as i64;
        if hit <= 0 { continue; }
        shooters += 1;
        damage = damage.saturating_add(hit);
        if imminent_loss(u.hp,p.hp,shooters,damage) { return true; }
    }
    false
}

#[test]
fn only_a_lethal_crossfire_overrides_normal_service() {
    assert!(!imminent_loss(320,400,4,800));
    assert!(!imminent_loss(265,400,1,300));
    assert!(!imminent_loss(265,400,4,264));
    assert!(imminent_loss(265,400,4,265));
}

// A shore launcher may outrange the weapon that actually engages a ship.
pub(super) fn weapon_between<'a>(sim: &Simulation, rules: &'a RuleSet, attacker: u64, target: u64)
    -> Option<&'a crate::rules::weapon_type::WeaponType> {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let ent = sim.entities().get(attacker)?;
    let ty = sim.interner().object_type(ent.type_ref(), rules)?;
    let facts = combat_weapon::attacker_facts(ent, sim.entities().mission(attacker)?, ty);
    let (_, selected) = combat_weapon::select_weapon_against_in_query(
        rules,
        ent,
        ty,
        &facts,
        Some(&TargetKind::Entity(target)),
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        sim.resolved_terrain().map(crate::map::resolved_terrain::NativeCellQuery::canonical).as_ref(),
        Some(sim.house_alliances()),
    )?;
    Some(selected?.weapon)
}

// Coverage is useful for picking a safe berth. For a repair decision,
// charge each ship only for shots aimed at it with a weapon in range.
fn under_fire(sim: &Simulation, rules: &RuleSet, enemy: &Seen, ship: &Own) -> bool {
    if sim.entities().attack_target_of(enemy.id)
        != Some(crate::sim::combat::TargetKind::Entity(ship.id))
    {
        return false;
    }
    let Some(weapon) = weapon_between(sim, rules, enemy.id, ship.id) else { return false };
    let reach = weapon.range_leptons;
    let distance = i64::from(distance_sq(enemy.cell, ship.cell)) * 256 * 256;
    reach > 0 && distance <= i64::from(reach).pow(2)
        && (enemy.kind != Kind::Naval || !rules.weapon_projectile(weapon).is_some_and(|p| p.level)
            || counterbattery::same_sea(sim, enemy.cell, ship.cell))
}

// A coordinated strike can afford to take another volley. Never press
// on if even a short turn under the current fire would leave no way out.
fn supported_hull(hp: i32, full: i32, incoming: i64, escorts: usize, attackers: usize) -> bool {
    let hp = i64::from(hp);
    let full = i64::from(full);
    escorts >= 2 && escorts + 1 >= attackers
        && hp * 100 > full * 40
        && hp * 1000 > full * 200 + incoming.saturating_mul(90)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_fleet_takes_a_volley_but_lone_or_overwhelmed_ships_can_escape() {
    assert!(supported_hull(750, 1200, 3000, 4, 4));
    assert!(!supported_hull(750, 1200, 3000, 0, 1));
    assert!(!supported_hull(750, 1200, 3000, 2, 8));
    assert!(!supported_hull(750, 1200, 6000, 4, 4));
    assert!(!supported_hull(480, 1200, 400, 4, 1));
}

// Leave the apron clear. Preserve the assigned cell even when another
// waiting vehicle advances or a slightly closer position opens up.
fn waiting_cell(
    bay: (u16, u16), from: (u16, u16), old: Option<(u16,u16)>,
    avoid: Option<(u16, u16)>,
    free: impl Fn((u16,u16)) -> bool,
) -> Option<(u16,u16)> {
    let valid = |&at: &(u16,u16)| (25..=64).contains(&distance_sq(bay,at)) && free(at);
    old.filter(valid).or_else(|| {
        (bay.0.saturating_sub(8)..=bay.0.saturating_add(8))
            .flat_map(|x| (bay.1.saturating_sub(8)..=bay.1.saturating_add(8)).map(move |y| (x,y)))
            .filter(valid)
            .min_by_key(|&at| {
                let exposed = avoid.map_or(0, |enemy| -distance_sq(enemy,at).min(20*20));
                (exposed, distance_sq(from,at),at)
            })
    })
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn waiting_positions_stay_off_the_apron_and_away_from_a_fight() {
    let at = waiting_cell((20,20),(12,20),None,Some((12,20)), |_| true).unwrap();
    assert!(at.0 > 20);
    assert_eq!(waiting_cell((20,20),(17,20),Some(at),None, |_| true),Some(at));
    assert_ne!(waiting_cell((20,20),(17,20),Some(at),None, |c| c != at),Some(at));
    assert_eq!(waiting_cell((20,20),(17,20),None,None, |_| false),None);
}

// Free field repairs are worth a detour in a lull. Under fire choose
// the closer safe option, and never redirect a confirmed bay trip.
fn prefer_mobile(distance: i32, bay: Option<i32>, quiet: bool) -> bool {
    quiet || bay.is_none_or(|d| distance < d)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn free_repairs_take_priority_in_safety_but_the_nearest_cover_wins_under_fire() {
    assert!(prefer_mobile(18*18, Some(25), true));
    assert!(!prefer_mobile(18*18, Some(25), false));
    assert!(prefer_mobile(26*26, Some(25), true));
    assert!(prefer_mobile(9, None, false));
}

fn home_mechanic(view: &View, state: &ArmyState, orders: &Orders<'_>, m: &Own) -> bool {
    home_crew(view, state, m) && !orders.held(m.id) && orders.available_for(m.id, Duty::Service)
        && matches!(orders.duty_of(state, m.id), None | Some(Duty::Service | Duty::Guard | Duty::Rally))
}

pub(in super::super) fn home_crew(view: &View, state: &ArmyState, m: &Own) -> bool {
    m.kind == Kind::Vehicle && !m.in_team && !m.docked
        && matches!(state.tasks.get(&m.id).map(|t| t.duty),
            None | Some(Duty::Service | Duty::Guard | Duty::Rally))
        && !out_with_attack(state, m.id)
        && !insertion::reserved(state, m.id)
        && !tech_rides::committed_to_trip(view, state, m)
        && !state.tech_ride.as_ref().is_some_and(|r| r.carrier == m.id)
        && !state.hunt.as_ref().is_some_and(|h| h.units.contains(&m.id))
        && !state.raiders.contains_key(&m.id)
        && !state.boarding.contains_key(&m.id)
        && !state.boarding.values().any(|&(id, _)| id == m.id)
}

// The next repair can change which line is shorter. Charge one place
// for changing a valid waiting line. An open bay, a free crew or danger
// at the current site still takes precedence over this comparison.
fn line_key(load: usize, current: Option<u64>, id: u64, distance: i32) -> (usize, bool, i32, u64) {
    let switching = current.is_some_and(|site| site != id);
    (load.saturating_add(usize::from(switching)), switching, distance, id)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_one_place_difference_does_not_reverse_a_waiting_patient() {
    let existing = line_key(2, Some(10), 10, 144);
    assert!(existing < line_key(1, Some(10), 11, 36));
    assert!(existing > line_key(0, Some(10), 11, 400));
    assert!(line_key(1, None, 11, 400) < line_key(2, None, 10, 36));
}

pub(super) const REVIEW_FRAMES: u32 = 100;
const TRIP_FRAMES: u32 = 900;
pub(super) const CASH_RESERVE: i32 = 3000;

pub(super) fn repair_bill(sim: &Simulation, rules: &RuleSet, u: &Own, bay: &Own) -> Option<i32> {
    let ty = sim.interner().object_type(u.type_id, rules)?;
    let site = sim.interner().object_type(bay.type_id, rules)?;
    crate::sim::radio::receive::vehicle_repair_estimate(rules, site, ty, u.hp)
}

// A one-HP deficit costs exactly one pulse, including custom repair
// steps. Do not abandon paid work just because the full bill is large.
fn stalled_bay(sim: &Simulation, rules: &RuleSet, u: &Own, bay: &Own, cash: i32) -> bool {
    let Some(ty) = sim.interner().object_type(u.type_id, rules) else { return false };
    let Some(site) = sim.interner().object_type(bay.type_id, rules) else { return false };
    crate::sim::radio::receive::vehicle_repair_estimate(rules, site, ty, ty.strength.saturating_sub(1))
        .is_some_and(|price| price > 0 && price > cash)
}

// A paid facility owns the radio link until the engine accepts a
// movement order. Only leave for an actual reserved service position.
fn leave_for_crew(
    orders: &mut Orders<'_>, state: &mut ArmyState, u: &Own, cell: (u16, u16), kind: u8, frame: u32,
) {
    orders.protect_patient(u.id);
    if orders.reserve(u.id, Duty::Service) {
        orders.push([Command::Move { entity_id: u.id, target_rx: cell.0, target_ry: cell.1 }]);
        state.orders.insert(u.id, LastOrder { kind, target: cell_key(cell), frame });
    }
}

// A borrowed unit never enters the wound response. Capture disposal
// and real dock contacts have their own owners. No Stop is needed.
pub(super) fn captive(sim: &Simulation, id: u64) -> bool {
    sim.entities().get(id).is_some_and(|e| e.seldom.mind_control.is_mind_controlled())
}

/// Check membership before claiming a bay or allowing tactical orders.
/// The queue timestamp is seniority, never a timeout. Only a broken leg
/// of the trip is retried. A jet waiting on its pad has no such leg.
pub(in super::super) fn review(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
) {
    let hurt = |u: &Own| {
        !u.in_team && u.hp > 0 && !captive(sim, u.id) && profiles.get(u.type_id).is_some_and(|p| {
            u.hp < p.hp && (u.kind == Kind::Air || u.docked || needs_repair(u.hp, p.hp))
        })
    };
    state.repair_queue.retain(|&id, (provider, _, _)| {
        // A self-healer owns no facility. Keep its refuge past the
        // admission threshold, but release it on full HP or lost ability.
        if *provider == id {
            return view.unit(id).is_some_and(|u| !u.in_team && !u.docked && u.hp > 0
                && !captive(sim, id) && profiles.get(u.type_id).is_some_and(|p| !p.deploys_into_refinery && u.hp < p.hp)
                && rest::heals(sim, rules, id));
        }
        let Some(patient) = view.unit(id) else { return false };
        view.unit(*provider).is_some_and(|b| {
            if b.kind.building() {
                if !hurt(patient) { return false; }
                sim.interner().object_type(b.type_id, rules).is_some_and(|t| t.unit_repair && !t.helipad)
                    && sim.entities().get(b.id).is_some_and(|e| e.building_online() && !e.in_construction_bstate())
            } else {
                !patient.in_team && patient.hp > 0 && !captive(sim, id)
                    && profiles.get(patient.type_id).is_some_and(|p| patient.hp < p.hp)
                    && !b.in_team && fighting_profile(profiles, b).is_some_and(|p| p.repairs())
            }
        })
    });
    state.orders.retain(|&id, last| {
        let Some(u) = view.unit(id) else { return false };
        if u.kind == Kind::Air {
            return !jet_repair::is_service_trip(last) || (!u.in_team && u.hp > 0 && !captive(sim, id));
        }
        if !matches!(last.kind, ENTER | WITHDRAW)
            || !state.tasks.get(&id).is_some_and(|t| t.duty == Duty::Service)
        {
            return true;
        }
        if !hurt(u) && !state.repair_queue.get(&id).is_some_and(|q| q.0 == id) {
            return false;
        }
        // The bay assignment is the only proof of a direct trip.
        // Keep it for pull_back to retry or replace if the bay is lost.
        if last.kind == ENTER || !state.repair_queue.contains_key(&id)
            || u.docked || u.deploy_transitioning || view.frame.saturating_sub(last.frame) < REVIEW_FRAMES
        {
            return true;
        }
        // Preserve actual travel, docking and a patient already at its post.
        let live = |m| matches!(m, Some(MissionType::Move | MissionType::Enter));
        live(u.mission)
            || sim.entities().mission(id).is_some_and(|m| live(m.queued().known()))
            || distance_sq(u.cell, decode_cell_key(last.target)) <= 4
    });
}

pub(super) fn pull_back(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) -> BTreeSet<u64> {
    let mut resting = BTreeSet::new();
    // Respect earlier trips, including an airfield jet already sent to
    // the same facility but not yet in radio contact with it.
    let cash = crate::sim::credit_income::available_money(sim.houses(), view.owner);
    let bill = |u: &Own, b: &Own| repair_bill(sim, rules, u, b);
    let mut spare_cash = cash.saturating_sub(CASH_RESERVE).max(0);
    let mut used: BTreeSet<_> = state
        .orders
        .iter()
        .filter_map(|(&id, o)| {
            let actor = view.unit(id)?;
            if orders.held(id) && o.kind == ENTER && view.frame.saturating_sub(o.frame) < 900 {
                return Some(o.target);
            }
            if actor.kind != Kind::Air { return None; }
            let bay = jet_repair::reserved_bay(o, view.frame)?;
            if let Some(cost) = view.unit(bay).and_then(|b| bill(actor, b)) {
                spare_cash = spare_cash.saturating_sub(cost).max(0);
            }
            Some(bay)
        })
        .collect();
    // Only count a real line at this provider. A unit resting on its own
    // never queues for a bay. Include aircraft waiting on their pads.
    let waiting_bays: BTreeSet<_> = state.repair_queue.iter()
        .filter_map(|(&id, &(bay, _, _))| (id != bay && view.unit(bay)?.kind.building()).then_some(bay))
        .collect();
    let bays: Vec<_> = view
        .own
        .iter()
        .filter_map(|b| {
            if !b.kind.building() {
                return None;
            }
            let t = sim.interner().object_type(b.type_id, rules)?;
            if !t.unit_repair || t.helipad || (rules.ares()
                && (t.factory_rtti() == 3 || t.hover_pad && !rules.general.separate_aircraft)) {
                return None;
            }
            let e = sim.entities().get(b.id)?;
            (e.building_online() && !e.in_construction_bstate()).then_some((b, t.naval, e))
        })
        .collect();
    // Completing a repair can end the radio link without moving the
    // patient. Only clear a pad that another patient actually needs.
    let waiting_pads: BTreeMap<_, _> = bays.iter().filter_map(|(bay, _, e)| {
        let next = e.seldom.radio_contacts.slot(0)
            .or_else(|| state.repair_queue.iter().find(|(_, q)| q.0 == bay.id).map(|(&id, _)| id))?;
        let at = crate::sim::movement::building_dock_cell(
            sim.entities(), bay.id, Some(next), sim.resolved_terrain(), rules, sim.interner(),
        )?;
        Some((at, (bay.id, next)))
    }).collect();
    // A freshly disconnected vehicle can spend a tick changing mission
    // before it can move. Keep the pad closed until it actually clears.
    let mut failed_entries = BTreeMap::new();
    let mut meeting_cells = BTreeMap::new();
    // Unarmed carriers are absent from view.army(), but an empty one
    // parked at a factory exit can still block the exact service cell.
    let on_pad = |u: &Own| !u.in_team && !u.on_bridge && waiting_pads.contains_key(&u.cell)
        && matches!(u.kind, Kind::Vehicle | Kind::Naval | Kind::Transport);
    for u in view.own.iter().filter(|u| on_pad(u)
        || (!u.in_team && matches!(u.kind, Kind::Vehicle | Kind::Naval))) {
        if let Some(&(id, next)) = waiting_pads.get(&u.cell)
            && next != u.id
        {
            used.insert(id);
        }
        if let Some(o) = state.orders.get(&u.id)
            && o.kind == MOVE && u.mission == Some(MissionType::Move)
            && !state.repair_queue.contains_key(&u.id)
            && orders.duty_of(state, u.id) == Some(Duty::Service)
        {
            meeting_cells.insert(decode_cell_key(o.target), u.id);
        }
    }
    // A vehicle can stop short of the pad and go on guard while both
    // radio links still occupy the dock. It may even heal there without
    // the depot. A normal move breaks that stale contact. Never pull a
    // tethered patient, a factory exit or an active approach off its path.
    for u in view.own.iter().filter(|u| !u.in_team
        && if u.docked { matches!(u.kind, Kind::Vehicle | Kind::Naval) } else { on_pad(u) }
        && matches!(u.mission, Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Enter)))
    {
        let Some(actor) = sim.entities().get(u.id) else { continue };
        let id = if u.docked {
            let Some(id) = actor.seldom.radio_contacts.slot(0) else { continue };
            id
        } else {
            let (id, next) = waiting_pads[&u.cell];
            if next == u.id || actor.seldom.radio_contacts.iter_live().next().is_some()
                || (u.kind == Kind::Transport && (u.passengers != 0
                    || state.trips.iter().any(|trip| trip.transport == u.id)
                    || state.boarding.values().any(|&(carrier, _)| carrier == u.id)
                    || !orders.available_for(u.id, Duty::Service)))
                || !matches!(orders.duty_of(state, u.id), None | Some(Duty::Service | Duty::Guard | Duty::Rally))
            {
                continue;
            }
            id
        };
        let Some(&(bay, _, facility)) = bays.iter().find(|(b, _, _)| b.id == id) else { continue };
        let Some(p) = profiles.get(u.type_id) else { continue };
        // An Enter order can retain both the radio link and the bay as
        // its navigation target long after the building has gone idle.
        // A hit can displace the front patient beyond the apron and
        // leave it linked with no navigation target. Observe that case
        // too. A live approach farther away still owns its destination.
        let entering = u.mission == Some(MissionType::Enter);
        // A voluntary trip may lose its budget before reaching the pad.
        // Use the normal safe exit, never break a physical tether.
        let yield_bay = u.docked && u.hp < p.hp && !captive(sim, u.id)
            && heals(sim, rules, u.id)
            && (waiting_bays.contains(&id) || bill(u, bay).is_none_or(|cost| cost > spare_cash));
        if entering && !yield_bay && !(u.docked
            && facility.seldom.radio_contacts.slot(0) == Some(u.id)
            && actor.navigation.nav_com().is_none_or(|n|
                distance_sq(u.cell, bay.cell) <= 4 * 4
                    && n == crate::sim::components::NavTargetRef::object(id))
            && state.orders.get(&u.id).is_some_and(|o| o.kind == ENTER && o.target == id
                && view.frame.saturating_sub(o.frame) >= TRIP_FRAMES)
            && sim.entities().mission(id).is_some_and(|m|
                m.current().known() == Some(MissionType::Guard)
                    && m.queued().known() != Some(MissionType::Repair)))
        {
            continue;
        }
        if (u.docked && !facility.seldom.radio_contacts.contains(u.id)) || orders.held(u.id)
            || actor.seldom.tether.partner().is_some() || (!yield_bay && !entering && actor.navigation.nav_com().is_some())
            || u.deploy_transitioning || u.deployed || p.flies || p.speed <= 0
            || !yield_bay && state.orders.get(&u.id).is_some_and(|o| view.frame.saturating_sub(o.frame) < 150)
        {
            continue;
        }
        if entering && !yield_bay {
            // Travel time is not time stuck. Observe the same patient
            // waiting on the same apron cell across multiple reviews.
            let since = state.repair_queue.get(&u.id)
                .filter(|q| q.0 == id && q.2 == u.cell)
                .map_or(view.frame, |q| q.1);
            if view.frame.saturating_sub(since) < REVIEW_FRAMES {
                failed_entries.insert(u.id, (id, since, u.cell));
                continue;
            }
        }
        // Land vehicles can be on AreaGuard during paid repair ticks.
        // A long approach can also consume the entire retry interval.
        // The facility serves its first contact. A Guard building with
        // no pending Repair cannot resume a stale AreaGuard contact.
        if !yield_bay && u.docked && u.hp < p.hp && facility.seldom.radio_contacts.slot(0) == Some(u.id)
            && sim.entities().mission(id).is_some_and(|m|
                m.current().known() == Some(MissionType::Repair)
                    || m.queued().known() == Some(MissionType::Repair))
            && crate::sim::docking::building_dock::on_repair_pad(
                sim.entities(), sim.interner(), sim.resolved_terrain(), rules, id, u.id,
            )
        {
            continue;
        }
        // An unsuccessful Enter must not renew this link forever. Clear
        // the approach and let the shared line make a fresh assignment.
        let failed = state.orders.get(&u.id).is_some_and(|o| o.kind == ENTER && o.target == id);
        let (command, kind, target) = if !yield_bay && u.docked && needs_repair(u.hp, p.hp) && !failed {
            (Command::clicked_mission(u.id, MissionType::Enter, crate::sim::combat::TargetKind::Entity(id)), ENTER, id)
        } else {
            let reach = reach_of(sim, profiles, u);
            let Some(at) = waiting_cell(bay.cell, u.cell, None, None, |at| {
                at != u.cell && !meeting_cells.contains_key(&at)
                    && !state.repair_queue.values().any(|q| q.2 == at)
                    && reach.is_none_or(|r| reaches(sim, r, at, 0))
                    && !orders.blocks_ground_cell(at, false)
                    && sim.occupancy().get(at.0, at.1).is_none_or(|occ|
                        occ.iter_layer(MovementLayer::Ground).next().is_none())
                    && !view.contacts().any(|e| profiles.get(e.type_id).is_some_and(|gun|
                        gun.rate_vs(p) > 0 && distance_sq(at, e.cell) <= (gun.ground_range + 2).saturating_pow(2)))
            }) else { continue };
            (Command::Move { entity_id: u.id, target_rx: at.0, target_ry: at.1 }, MOVE, cell_key(at))
        };
        if orders.reserve(u.id, Duty::Service) {
            if kind == MOVE {
                let at = decode_cell_key(target);
                meeting_cells.insert(at, u.id);
                // Enter can end on a corner of the right cell, outside
                // the repair radius. Save the exit as a waiting spot so
                // a free mechanic or another bay can take over.
                if yield_bay {
                    failed_entries.insert(u.id, (u.id, view.frame, at));
                    orders.protect_patient(u.id);
                } else if failed && needs_repair(u.hp, p.hp)
                    && crate::sim::movement::building_dock_cell(
                        sim.entities(), id, Some(u.id), sim.resolved_terrain(), rules, sim.interner(),
                    ) == Some(u.cell)
                {
                    failed_entries.insert(u.id, (id, view.frame, at));
                    orders.protect_patient(u.id);
                }
            }
            orders.push([command]);
            state.orders.insert(u.id, LastOrder { kind, target, frame: view.frame });
            resting.insert(u.id);
            orders.hold(u.id);
        }
    }
    let mut healers = BTreeSet::new();
    let mut wounded: Vec<_> = view.own.iter().filter_map(|u| {
        if u.in_team || u.kind.building() || u.hp <= 0 || u.invulnerable
            || orders.held(u.id) || !orders.available_for(u.id, Duty::Service)
        {
            return None;
        }
        let p = profiles.get(u.type_id)?;
        if u.hp >= p.hp || p.airport_bound || captive(sim, u.id) { return None; }
        if u.kind == Kind::Other && sim.interner().object_type(u.type_id, rules)
            .is_none_or(|ty| ty.spawned || ty.missile_spawn) { return None; }
        // Organic excludes neither naval entry nor innate healing. Keep
        // ordinary infantry and non-naval organic units out of repair bays.
        // A slow airborne bomber cannot disengage from anti-air fire
        // to regenerate. Preserve its run, including the staging leg.
        // The refinery's own escape planner yields to the harvesting
        // mission at shelter. Stopping for passive healing cancels deployment.
        if committed_bomber(p) || p.deploys_into_refinery { return None; }
        if !u.docked && p.speed > 0 && rest::heals(sim, rules, u.id) {
            healers.insert(u.id);
        } else if p.flies || (p.organic && !p.naval)
            || !matches!(u.kind, Kind::Vehicle | Kind::Naval)
        {
            return None;
        }
        Some((u, p))
    }).collect();
    // Revalidate membership on every pass, including ownership and damage.
    let queue = std::mem::replace(&mut state.repair_queue, failed_entries);
    // Jets wait on their pads. A landed jet that has already waited
    // longer than the ground/sea line gets first use of its chosen bay.
    let mut loads = BTreeMap::<u64, usize>::new();
    for (&id, &(bay, since, at)) in &queue {
        let Some(jet) = view.unit(id).filter(|u| u.kind == Kind::Air && !u.in_team
            && profiles.get(u.type_id).is_some_and(|p| u.hp < p.hp)) else { continue };
        if !bays.iter().any(|(b, _, _)| b.id == bay) { continue; }
        state.repair_queue.insert(id, (bay, since, at));
        // Keep a displaced jet's seniority without claiming a berth while
        // it returns to its pad. A later landed jet can go first.
        if jet.airborne { continue; }
        *loads.entry(bay).or_default() += 1;
        if !queue.iter().any(|(&other, q)| q.0 == bay && (q.1, other) < (since, jet.id)
            && view.unit(other).is_some_and(|u| !u.airborne)) {
            used.insert(bay);
        }
    }
    // Retire a completed repair even on a tick with no wounded units.
    // Otherwise a later scratch can look like a gap between two pulses.
    state.orders.retain(|&id, order| {
        order.kind != ATTACK || !view.unit(order.target).is_some_and(|patient| {
            matches!(patient.kind, Kind::Vehicle | Kind::Naval)
                && profiles.get(patient.type_id).is_some_and(|p| patient.hp >= p.hp
                    && view.unit(id).and_then(|m| fighting_profile(profiles, m))
                        .is_some_and(|kit| kit.repair[p.armor] > 0))
        })
    });
    if wounded.is_empty() {
        return resting;
    }
    // Include anti-air coverage for flying units that recover on their own.
    let mut threats = BTreeMap::<(u16, u16), Vec<(&Profile, i32, i32)>>::new();
    let mut widest = 0;
    for enemy in view.contacts() {
        let Some(hull) = profiles.get(enemy.type_id) else { continue };
        for (gun, air) in profiles.mounted_weapons(enemy.type_id, hull, &enemy.cargo) {
            if gun.ground_range <= 0 && air <= 0 { continue; }
            let buffered = |r: i32| if r > 0 { r.saturating_add(3) } else { 0 };
            let ground = buffered(gun.ground_range);
            let high = buffered(air);
            widest = widest.max(ground).max(high);
            threats.entry(enemy.cell).or_default().push((
                gun, ground.saturating_pow(2), high.saturating_pow(2),
            ));
        }
    }
    let radius = u16::try_from(widest).unwrap_or(u16::MAX);
    let fire = |cell: (u16, u16), p: &Profile| {
        let lo = (cell.0.saturating_sub(radius), cell.1.saturating_sub(radius));
        let hi = (cell.0.saturating_add(radius), cell.1.saturating_add(radius));
        let mut incoming = 0i64;
        for (&at, guns) in threats.range(lo..=hi) {
            if !(lo.1..=hi.1).contains(&at.1) {
                continue;
            }
            let dist = distance_sq(cell, at);
            for &(gun, ground, air) in guns {
                let range = if p.flies { air } else { ground };
                if dist <= range {
                    incoming = incoming.saturating_add(gun.rate_vs(p));
                }
            }
        }
        incoming
    };
    // A trip already under way owns its bay before new patients compete.
    let mut trips = BTreeMap::new();
    for &(u, p) in &wounded {
        if (u.docked || needs_repair(u.hp, p.hp))
            && let Some(order) = state.orders.get(&u.id)
            && order.kind == ENTER && view.frame.saturating_sub(order.frame) < TRIP_FRAMES
            && let Some(&(bay, sea, entity)) = bays.iter().find(|(b, _, _)| b.id == order.target)
            && (!healers.contains(&u.id) || !waiting_bays.contains(&bay.id)
                && bill(u, bay).is_some_and(|cost| cost <= spare_cash))
            && sea == (u.kind == Kind::Naval || p.naval)
            && entity.seldom.radio_contacts.has_free_or(u.id)
            && fire(bay.cell, p) == 0
            && reach_of(sim, profiles, u).is_none_or(|r| reaches(sim, r, bay.cell, 4))
            && used.insert(bay.id)
        {
            // A second idle depot cannot spend this surplus again.
            if let Some(cost) = bill(u, bay) {
                spare_cash = spare_cash.saturating_sub(cost).max(0);
            }
            trips.insert(u.id, bay.id);
        }
    }
    // Duty decides who may help. Route, risk and travel are evaluated
    // for each patient, independent of changes to the base centroid.
    let mechanics: Vec<_> = view.army().filter_map(|unit| {
        let kit = fighting_profile(profiles, unit)?;
        (kit.repairs() && home_mechanic(view, state, orders, unit)
            && !trips.contains_key(&unit.id) && !queue.contains_key(&unit.id)
            && fire(unit.cell, kit) == 0).then_some((unit, kit))
    }).collect();
    // Finish a safe repair in progress. Otherwise every restored hit point
    // can make a different vehicle the most urgent patient next think.
    let mut treating = BTreeMap::new();
    for (m, kit) in &mechanics {
        let live = sim.entities().attack_target_of(m.id).and_then(|t| t.object_id());
        let assigned = state.orders.get(&m.id).filter(|o| o.kind == ATTACK).map(|o| o.target);
        for id in live.into_iter().chain(assigned) {
            // A spare crew helping a self-healer stays available to a
            // patient who actually depends on it, even between pulses.
            if !healers.contains(&id) && let Some(u) = view.unit(id)
                && matches!(u.kind, Kind::Vehicle | Kind::Naval) && distance_sq(m.cell,u.cell) <= 16 * 16
                && profiles.get(u.type_id).is_some_and(|p|
                    kit.repair[p.armor] > 0 && u.hp < p.hp && fire(u.cell,p)==0
                    && (needs_repair(u.hp, p.hp) || live == Some(id)
                        || (live.is_none() && assigned == Some(id)
                            && state.orders.get(&m.id).is_some_and(|o| view.frame.saturating_sub(o.frame) <= REVIEW_FRAMES)
                            && distance_sq(m.cell, u.cell) <= kit.repair_range.clamp(1, 16).pow(2))))
            {
                treating.entry(u.id).or_insert(m.id);
                break;
            }
        }
    }
    wounded.sort_by_key(|(u, p)| (healers.contains(&u.id), !treating.contains_key(&u.id),
        queue.get(&u.id).map_or(u32::MAX, |q| q.1),
        i64::from(u.hp) * 1000 / i64::from(p.hp.max(1)), u.id));
    for (u, p) in wounded {
        if orders.held(u.id) {
            continue;
        }
        // A radio contact can be either an approach or an actual
        // service. Preserve a working pad, a physical tether and every
        // unrelated link (factory exit, transport, etc.).
        let linked = u.docked && sim.entities().get(u.id).is_some_and(|actor| {
            actor.seldom.tether.partner().is_none() && actor.seldom.radio_contacts.slot(0)
                .is_some_and(|id| bays.iter().any(|(b, sea, e)| {
                    b.id == id && *sea == (u.kind == Kind::Naval || p.naval)
                        && e.seldom.radio_contacts.contains(u.id)
                        && stalled_bay(sim, rules, u, b, cash)
                }))
        });
        let divertible = (linked || (!u.docked && cash < CASH_RESERVE && trips.contains_key(&u.id)))
            && !u.deployed && !u.deploy_transitioning && !p.underwater && !p.organic && p.speed > 0
            && !healers.contains(&u.id) && !mechanics.is_empty() && fire(u.cell, p) == 0;
        if let Some(&bay) = trips.get(&u.id) && !divertible {
            orders.protect_patient(u.id);
            orders.reserve(u.id, Duty::Service);
            if !u.docked && !u.deploy_transitioning {
                orders.enter(state, &[u], bay);
            }
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        if (u.docked && !divertible) || u.deploy_transitioning {
            if u.docked && sim.entities().get(u.id).is_some_and(|e|
                bays.iter().any(|(b, _, _)| e.seldom.radio_contacts.contains(b.id)))
            {
                orders.protect_patient(u.id);
                orders.reserve(u.id, Duty::Service);
            }
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        let resting_here = queue.get(&u.id).filter(|q| q.0 == u.id && healers.contains(&u.id));
        let assigned_crew = queue.get(&u.id).is_some_and(|q|
            mechanics.iter().any(|(m, kit)| m.id == q.0 && kit.repair[p.armor] > 0));
        if !needs_repair(u.hp, p.hp) && resting_here.is_none() && !divertible && !assigned_crew {
            // Keep the live pair together. A newly freed bay must not
            // recall a ship already finishing treatment at the shore.
            if let Some(&medic) = treating.get(&u.id)
                && !orders.held(medic)
                && !matches!(u.mission, Some(MissionType::Attack | MissionType::Move))
            {
                orders.protect_patient(u.id);
                orders.reserve(u.id, Duty::Service);
                // The engine can clear the attack target between pulses.
                // Resume a recent, adjacent pair only, never recall a new patient.
                if sim.entities().attack_target_of(medic).is_none()
                    && let Some(m) = view.unit(medic)
                    && !matches!(m.mission, Some(MissionType::Attack | MissionType::Move))
                {
                    state.orders.remove(&medic);
                    orders.issue_attack(state, &[m], u.id);
                }
                for id in [medic, u.id] {
                    orders.hold(id);
                    resting.insert(id);
                }
            }
            continue;
        }
        let incoming = fire(u.cell, p);
        // Crossing the edge of enemy range does not make a damaged
        // vehicle ready for another charge. Repair orders still take priority.
        let recovering = state.orders.get(&u.id).is_some_and(|o| {
            if o.kind != WITHDRAW { return false; }
            let age = view.frame.saturating_sub(o.frame);
            let vessel = u.kind == Kind::Naval || p.naval;
            if age < 300 || !vessel { return age < 300; }
            // Allow a ship to fire from outside the danger zone. A small
            // buffer prevents oscillation at the very edge of enemy range.
            let near_fire = incoming > 0 || threats.iter().any(|(&at, guns)| {
                guns.iter().any(|&(gun, r, _)| {
                    let margin = isqrt(r).saturating_add(4);
                    distance_sq(u.cell, at) <= margin.saturating_pow(2) && gun.rate_vs(p) > 0
                })
            });
            let waiting = bays.iter().any(|(b, sea, _)| *sea
                && reach_of(sim, profiles, u).is_some_and(|r| reaches(sim, r, b.cell, 4))
                && fire(b.cell, p) == 0);
            keep_withdrawing(age, vessel, near_fire, waiting)
        });

        let naval = u.kind == Kind::Naval || p.naval;
        // An enemy crossing the edge of the bay's safety margin can
        // interrupt admission without endangering the actual waiting spot.
        // Keep seniority there. Never create a new line at an exposed bay.
        let waiting = queue.get(&u.id).copied().filter(|&(id, _, at)|
            bays.iter().any(|(b, sea, _)| b.id == id && *sea == naval
                && (fire(b.cell,p) == 0 || (fire(at,p) == 0 && fire(u.cell,p) == 0))
                && reach_of(sim, profiles, u).is_some_and(|r| reaches(sim,r,b.cell,4)))
            || mechanics.iter().any(|(m, kit)| m.id == id && kit.repair[p.armor] > 0
                && if naval { !p.underwater && shore::within_service(u.cell, m.cell) } else { distance_sq(m.cell, u.cell) <= 64 * 64 }));
        let interrupted = state.orders.get(&u.id).is_some_and(|o| o.kind == ENTER
            && bays.iter().any(|(b, sea, _)| *sea == naval && b.id == o.target));
        // Area guards can keep a live attack target while their aircraft
        // are out, even if the target is no longer in the contact list.
        let engaged = u.mission == Some(MissionType::Attack)
            || (naval && sim.entities().attack_target_of(u.id)
                .and_then(|t| t.object_id()).is_some_and(|id| sim.entities().is_alive(id)))
            || (naval
                && state.naval_target.is_some()
                && state
                    .orders
                    .get(&u.id)
                    .is_some_and(|o| matches!(o.kind, ATTACK | ATTACK_MOVE | MOVE)));
        let at_shore = naval && (state.orders.get(&u.id)
            .is_some_and(|o| o.kind == super::shore::APPROACH)
            || mechanics.iter().any(|(m, _)| state.orders.get(&m.id)
                .is_some_and(|o| o.kind == ATTACK && o.target == u.id)));
        let committed = if naval {
            let home = distance_sq(u.cell,view.base_center) <= 18*18
                || bays.iter().any(|(b,sea,_)| *sea && distance_sq(u.cell,b.cell)<=12*12);
            let recent = recent_sortie(
                state.orders.get(&u.id),
                sim.entities().last_fire_frame(u.id).map(|f| f.frame()),
                view.frame,
            );
            let near = view.contacts().any(|e| e.kind == Kind::Naval && !e.invulnerable
                && distance_sq(u.cell,e.cell) <= 14*14
                && profiles.get(e.type_id).is_some_and(|enemy|
                    enemy.rate_vs(p)>0 || p.rate_vs(enemy)>0));
            // A regroup order replaces the ship's attack record. Its
            // neighbors can still be shooting, including at a shore target.
            let moving = matches!(u.mission, Some(MissionType::Move | MissionType::AttackMove));
            let active_peer = |s: &Own| {
                if s.id == u.id || s.kind != Kind::Naval || s.docked
                    || distance_sq(s.cell, u.cell) > 12 * 12
                {
                    return false;
                }
                // A delayed formation may still be assembling near port.
                if matches!(s.mission, Some(MissionType::Move | MissionType::AttackMove))
                    && same_station(state.orders.get(&u.id), state.orders.get(&s.id))
                    && counterbattery::same_sea(sim, u.cell, s.cell)
                {
                    return true;
                }
                let Some(crate::sim::combat::TargetKind::Entity(id)) =
                    sim.entities().attack_target_of(s.id) else { return false };
                let Some(target) = view.contact(id) else { return false };
                let Some(gun) = profiles.get(s.type_id) else { return false };
                if target.invulnerable || !gun.hits_ships
                    || !profiles.get(target.type_id).is_some_and(|victim| gun.rate_vs(victim) > 0)
                    || !counterbattery::same_sea(sim, u.cell, s.cell)
                {
                    return false;
                }
                weapon_between(sim, rules, s.id, target.id).map(|w| w.range_leptons / 256)
                    .is_some_and(|reach| reach > 0
                        && distance_sq(s.cell, target.cell) <= (reach.min(24) + 1).pow(2))
            };
            !at_shore && (on_sortie(home, recent, near, moving)
                || (p.hits_ships && view.army().any(active_peer)))
        } else { out_with_attack(state,u.id)
            || state.raiders.contains_key(&u.id)
            || state.orders.get(&u.id).is_some_and(|o| matches!(o.kind, INTERCEPT | ATTACK)
                && view.frame.saturating_sub(o.frame)<210)
            || view.contacts().any(|e| distance_sq(u.cell,e.cell)<=14*14
                && profiles.get(e.type_id).is_some_and(|g| g.rate_vs(p)>0)) };
        // A collector working a safe patch is already healing. Do not
        // interrupt an active economic trip for a routine top-up.
        let quiet = incoming == 0 && (u.kind != Kind::Harvester
            || !matches!(u.mission, Some(MissionType::Move | MissionType::Harvest | MissionType::Enter)))
            && !engaged && !committed
            && (at_shore || !out_with_attack(state, u.id) || distance_sq(u.cell, view.base_center) <= 18 * 18);
        // A medic's previous assignment is not a recall order. Keep
        // finishing safe repairs, but release a healthy patient that
        // has rejoined combat before stopping or moving it again.
        let continuing = divertible || resting_here.is_some() || waiting.is_some() || interrupted || (recovering || treating.contains_key(&u.id))
            && (naval || (!engaged && incoming == 0) || i64::from(u.hp) * 100 <= i64::from(p.hp) * 55);
        let urgent = !continuing && !quiet && incoming > 0 && lethal_focus(sim,rules,view,u,p);
        if !continuing && !urgent && !quiet && !naval && state.mode != Mode::Retreat
            && needs_service(u.hp, p.hp, incoming, false, false)
            && let Some((enemy, damage)) = cover_building(sim, rules, view, profiles, orders, u, p)
            && orders.reserve(u.id, Duty::Defend)
        {
            orders.during(Duty::Defend, |o| o.attack(state, &[u], enemy));
            orders.assign_damage(enemy, damage);
            orders.hold(u.id);
            resting.insert(u.id);
            continue;
        }
        // Test the short finishing window before applying the lower
        // withdrawal threshold. A moderately damaged finisher is still busy.
        // A short, favorable exchange can finish before the next recall.
        // Keep the original attack timestamp so this cannot renew itself.
        if !continuing && !urgent && state.mode != Mode::Retreat
            && u.kind == Kind::Vehicle
            && u.mission == Some(MissionType::Attack)
            && u.hp > p.hp / 3 && i64::from(u.hp) * 100 <= i64::from(p.hp) * 80
            && let Some(last) = state.orders.get(&u.id)
            && last.kind == ATTACK && view.frame.saturating_sub(last.frame) < 135
            && sim.entities().attack_target_of(u.id)
                == Some(crate::sim::combat::TargetKind::Entity(last.target))
            && let Some(target) = view.contact(last.target)
            && target.kind == Kind::Defense && orders.needs_fire(target)
            && let Some(tower) = profiles.get(target.type_id)
            && let Some(gun) = fighting_profile(profiles, u)
        {
            let volley = objective::damage_in_reach(
                sim, u, gun, target, tower, distance_sq(u.cell, target.cell),
            );
            let remaining = orders.remaining_hp(target);
            if volley > 0 && remaining <= volley * 3 {
                let frames = (remaining * 45 + volley - 1) / volley + 15;
                if i64::from(view.frame.saturating_sub(last.frame)) + frames <= 135
                    && incoming.saturating_mul(frames) < i64::from(u.hp - p.hp / 4) * 1000 {
                    orders.assign_damage(target, volley);
                    // The defense planner must not count this tank as available.
                    resting.insert(u.id);
                    orders.hold(u.id);
                    continue;
                }
            }
        }
        // Avoid resolving enemy weapons when even maximum pressure
        // cannot change this decision.
        if !continuing && !urgent && !quiet && !needs_service(u.hp, p.hp, i64::MAX, false, naval) {
            continue;
        }
        let mut attackers = Vec::new();
        let pressure = if naval && !continuing && !quiet {
            let mut rate = 0i64;
            for e in view.contacts() {
                let Some(gun) = profiles.get(e.type_id) else { continue };
                let damage = gun.rate_vs(p);
                if damage > 0 && under_fire(sim, rules, e, u) {
                    rate = rate.saturating_add(damage);
                    if e.kind == Kind::Naval && !e.invulnerable {
                        attackers.push((e, gun));
                    }
                }
            }
            rate
        } else {
            incoming
        };
        if !continuing && !urgent && !needs_service(u.hp, p.hp, pressure, quiet, naval) {
            continue;
        }
        if !attackers.is_empty() && (committed || engaged) && p.hits_ships {
            let escorts = view.army().filter(|s| s.kind == Kind::Naval && !s.docked
                && s.id != u.id && !queue.contains_key(&s.id) && !trips.contains_key(&s.id)
                && !state.orders.get(&s.id).is_some_and(|o| matches!(o.kind, ENTER | WITHDRAW))
                && distance_sq(u.cell, s.cell) <= 12 * 12
                && profiles.get(s.type_id).is_some_and(|gun| gun.hits_ships && s.hp > gun.hp / 3
                    && attackers.iter().any(|(e, target)| gun.rate_vs(target) > 0
                        && counterbattery::same_sea(sim, s.cell, u.cell)
                        && counterbattery::same_sea(sim, s.cell, e.cell)
                        && weapon_between(sim, rules, s.id, e.id).map(|w| w.range_leptons / 256)
                            .is_some_and(|reach| reach > 0
                                && distance_sq(s.cell, e.cell) <= (reach.min(24) + 3).pow(2)))))
                .count();
            if supported_hull(u.hp, p.hp, pressure, escorts, attackers.len()) {
                continue;
            }
        }
        if healers.contains(&u.id) {
            let Some(at) = rest::refuge(sim, view, profiles, u, p, orders,
                resting_here.map(|q| q.2), |at| fire(at, p)) else { continue };
            if !orders.reserve(u.id, Duty::Service) { continue; }
            orders.protect_patient(u.id);
            // Only accelerate recovery in place or at an idle local bay.
            // Keep the self reservation so losing a helper cannot recall
            // the patient, even after it passes the admission threshold.
            let local = at == u.cell && incoming == 0 && !p.flies
                && matches!(u.kind, Kind::Vehicle | Kind::Naval);
            let crew = mechanics.iter().copied().filter(|&(m, kit)| {
                if !local || m.id == u.id || orders.held(m.id) || treating.values().any(|&id| id == m.id)
                    || loads.contains_key(&m.id) || kit.repair[p.armor] <= 0 || kit.repair_range < 1
                    || p.underwater || p.organic
                {
                    return false;
                }
                let dist = distance_sq(m.cell, u.cell);
                if naval {
                    return !m.on_bridge && dist <= kit.repair_range.saturating_pow(2);
                }
                dist <= 9 && fire(u.cell, kit) == 0
                    && reach_of(sim, profiles, m).is_some_and(|r| reaches(sim, r, u.cell, 0))
            }).min_by_key(|(m, _)| (
                state.orders.get(&m.id).is_none_or(|o| o.kind != ATTACK || o.target != u.id),
                distance_sq(m.cell, u.cell), m.id,
            ));
            if let Some((m, _)) = crew {
                orders.issue_attack(state, &[m], u.id);
                orders.hold(m.id);
                resting.insert(m.id);
            } else if local && quiet && resting_here.is_none() && !interrupted
                && needs_repair(u.hp, p.hp)
                && let Some(reach) = reach_of(sim, profiles, u)
                && let Some((bay, cost)) = bays.iter().filter(|(b, sea, e)| {
                    *sea == naval && !used.contains(&b.id) && !waiting_bays.contains(&b.id)
                        && !loads.contains_key(&b.id) && e.seldom.radio_contacts.iter_live().next().is_none()
                        && distance_sq(b.cell, u.cell) <= 8 * 8 && fire(b.cell, p) == 0
                        && reaches(sim, reach, b.cell, 4)
                }).filter_map(|&(b, _, _)| Some((b, bill(u, b)?)))
                    .filter(|&(_, cost)| cost <= spare_cash)
                    .min_by_key(|&(b, cost)| (cost, distance_sq(u.cell, b.cell), b.id))
            {
                spare_cash -= cost;
                orders.enter(state, &[u], bay.id);
                used.insert(bay.id);
                orders.hold(u.id);
                resting.insert(u.id);
                continue;
            }
            state.repair_queue.insert(u.id, (u.id, resting_here.map_or(view.frame, |q| q.1), at));
            if at != u.cell {
                orders.withdraw(state, u, at);
            } else if matches!(u.mission, Some(MissionType::Attack | MissionType::AttackMove | MissionType::Harvest))
                // A hovering unit can retain Move after it has stopped. Stop
                // once on arrival, then let the live threat check move it again.
                || u.mission == Some(MissionType::Move)
                    && !(p.flies && resting_here.is_some_and(|q| q.2 == u.cell))
                || interrupted && u.mission == Some(MissionType::Enter)
            {
                orders.push([Command::Stop { entity_id: u.id }]);
                state.orders.remove(&u.id);
            }
            orders.hold(u.id);
            resting.insert(u.id);
            continue;
        }
        let reach = reach_of(sim, profiles, u);
        let reachable = |cell| reach.is_none_or(|r| reaches(sim, r, cell, 4));
        // A MOVE onto the queued exit belongs to a failed insertion.
        // Avoid immediately repeating the same bad approach. Give other
        // providers first choice for one normal trip window.
        let failed_pad = waiting.and_then(|(id, _, at)| {
            state.orders.get(&u.id).filter(|o| o.kind == MOVE && o.target == cell_key(at)
                && view.frame.saturating_sub(o.frame) < TRIP_FRAMES).map(|_| id)
        });
        // Allow one safe patient to wait briefly for free service. Leave
        // ongoing trips alone and keep paid bays available for overflow.
        // After admission, a fleet objective or an expired yard trip
        // does not make an unthreatened ship ineligible for free service.
        // A live dock trip already owns its slot above.
        let economical = !p.underwater && cash < CASH_RESERVE && incoming == 0;
        let save = (economical || (!interrupted && quiet))
            && waiting.is_none_or(|(_, since, _)| view.frame.saturating_sub(since)
                < if economical && naval { TRIP_FRAMES } else if cash < CASH_RESERVE { TRIP_FRAMES / 2 } else { REVIEW_FRAMES });
        let wait_for_mechanic = |b: &Own| save && b.kind == Kind::Vehicle
            && (economical || waiting.is_none_or(|q| q.0 == b.id))
            && loads.get(&b.id).copied().unwrap_or(0) <= 1
            && (orders.held(b.id) || treating.values().any(|&medic| medic == b.id));
        // A busy depot remains an option when comparing a mobile detour.
        let standby = bays.iter()
            .filter(|(b, sea, _)| *sea == naval && failed_pad != Some(b.id)
                && reachable(b.cell) && fire(b.cell,p) == 0)
            .map(|&(b, _, _)| (b, b.cell))
            .chain(mechanics.iter().filter_map(|&(m, kit)| {
                if m.id == u.id || kit.repair[p.armor] <= 0 { return None; }
                let at = if naval {
                    if p.underwater || kit.repair_range < 1 || !wait_for_mechanic(m)
                        || !shore::within_service(u.cell,m.cell) {return None;}
                    // A busy crew may be inland or on another face of
                    // the island. Queue beside the next safe beach.
                    shore::rendezvous(sim, rules, profiles, u, m, orders, |sea, land| {
                        fire(sea, p) == 0 && fire(land, kit) == 0
                            && shore::safe_crossing(u.cell, sea, |c| fire(c,p) == 0)
                            && shore::safe_crossing(m.cell, land, |c| fire(c,kit) == 0)
                    })?.0
                } else {
                    if distance_sq(u.cell,m.cell) > 24 * 24 || !reachable(m.cell) {return None;}
                    m.cell
                };
                Some((m, at))
            }))
            .min_by_key(|&(b, at)| (!wait_for_mechanic(b), line_key(loads.get(&b.id).copied().unwrap_or(0),
                waiting.map(|q| q.0), b.id, distance_sq(u.cell, at))))
            // Prefer any safe provider. Only an existing patient may
            // wait outside a threatened bay. Enter still checks its fire.
            .or_else(|| {
                let (id, _, _) = waiting?;
                bays.iter().find(|(b, _, _)| b.id == id).map(|&(b, _, _)| (b, b.cell))
            });
        let bay = bays
            .iter()
            .filter(|(b, sea, e)| {
                *sea == naval
                    && failed_pad != Some(b.id)
                    && !used.contains(&b.id)
                    && e.seldom.radio_contacts.has_free_or(u.id)
                    && reachable(b.cell)
                    && fire(b.cell, p) == 0
            })
            .min_by_key(|(b, _, _)| {
                (
                    state
                        .orders
                        .get(&u.id)
                        .is_none_or(|o| o.kind != ENTER || o.target != b.id) && waiting.is_none_or(|q| q.0 != b.id),
                    distance_sq(u.cell, b.cell),
                    b.id,
                )
            });
        if naval && !p.underwater && (!interrupted || economical || divertible || quiet) {
            let pair = mechanics.iter().filter(|(m, kit)| {
                m.kind == Kind::Vehicle && !orders.held(m.id) && m.id != u.id
                    && !treating.iter().any(|(&patient, &medic)| medic == m.id && patient != u.id)
                    && kit.repair[p.armor] > 0 && kit.repair_range >= 1
                    && shore::within_service(u.cell, m.cell)
            }).filter_map(|&(m, kit)| {
                let (sea, land) = super::shore::rendezvous(
                    sim, rules, profiles, u, m, orders,
                    |sea, bank| {
                        let available = |cell: (u16, u16), id| {
                            // A mechanic moving to this bank already owns its destination.
                            meeting_cells.get(&cell).is_none_or(|&owner| owner == id)
                                && sim.occupancy().get(cell.0, cell.1).is_none_or(|occ| {
                                    occ.iter_layer(MovementLayer::Ground).all(|o| o.entity_id == id)
                                })
                        };
                        (!u.docked || sea != u.cell) && available(sea, u.id) && available(bank, m.id)
                            && fire(sea, p) == 0 && fire(bank, kit) == 0
                            && shore::safe_crossing(u.cell, sea, |c| fire(c,p) == 0)
                            && shore::safe_crossing(m.cell, bank, |c| fire(c,kit) == 0)
                    },
                )?;
                if !prefer_mobile(distance_sq(u.cell,sea),
                    bay.map(|(b,_,_)| distance_sq(b.cell,u.cell)),
                    quiet || economical || divertible || treating.get(&u.id) == Some(&m.id)
                        || waiting.is_some_and(|q| q.0 == m.id)) {return None;}
                Some((m, sea, land))
            }).min_by_key(|(m, sea, _)| (
                waiting.is_none_or(|q| q.0 != m.id),
                distance_sq(u.cell, *sea),
                m.id,
            ));
            if let Some((m, sea, land)) = pair {
                state.repair_queue.insert(u.id, (m.id, waiting.map_or(view.frame, |q| q.1), sea));
                *loads.entry(m.id).or_default() += 1;
                meeting_cells.insert(sea, u.id);
                meeting_cells.insert(land, m.id);
                if u.docked {
                    leave_for_crew(orders, state, u, sea, shore::APPROACH, view.frame);
                } else if u.cell != sea {
                    orders.shore_move(state, u, sea);
                } else if matches!(u.mission, Some(MissionType::Move | MissionType::Attack)) {
                    orders.push([Command::Stop { entity_id: u.id }]);
                    state.orders.remove(&u.id);
                }
                if m.cell != land {
                    orders.move_to_exact(state, m, land);
                } else if u.cell == sea {
                    orders.issue_attack(state, &[m], u.id);
                } else if matches!(m.mission, Some(MissionType::Move | MissionType::Attack)) {
                    orders.push([Command::Stop { entity_id: m.id }]);
                    state.orders.remove(&m.id);
                }
                orders.protect_patient(u.id);
                orders.reserve(u.id, Duty::Service);
                for id in [m.id, u.id] {
                    orders.hold(id);
                    resting.insert(id);
                }
                continue;
            }
        }
        let mut candidates: Vec<_> = mechanics.iter().copied()
            .filter(|&(m, kit)| !naval && m.id != u.id && !orders.held(m.id)
                && !treating.iter().any(|(&patient, &medic)| medic == m.id && patient != u.id)
                && kit.repair[p.armor] > 0 && reachable(m.cell))
            .collect();
        candidates.sort_unstable_by_key(|&(m, _)| (treating.get(&u.id) != Some(&m.id), distance_sq(u.cell, m.cell), m.id));
        let meeting = candidates.into_iter().find_map(|(m, kit)| {
            let distance = distance_sq(m.cell, u.cell);
            if !prefer_mobile(distance, bay.map(|(b, _, _)| distance_sq(b.cell, u.cell)),
                quiet || economical || divertible)
            {
                return None;
            }
            // Only call the mechanic over if both vehicles are safe and
            // it can actually cross the last few cells to the patient.
            if !u.docked && incoming == 0 && distance <= 9 && fire(u.cell, kit) == 0
                && reach_of(sim, profiles, m).is_some_and(|r| reaches(sim, r, u.cell, 0))
            {
                return Some((m, None));
            }
            // A free mechanic may treat a queued patient where it stands.
            // Losing sight of the mechanic must never reverse a trip to a depot.
            if !divertible && (interrupted || waiting.is_some_and(|q| q.0 != m.id && distance > 8 * 8
                && !(economical && distance_sq(u.cell, q.2) <= 4))) {
                return None;
            }
            // The patient and the mechanic can have different armor. Check
            // the patient's own exposure at a free cell within repair range.
            let reach = reach?;
            let cell = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .filter_map(|(dx, dy)| {
                    Some((m.cell.0.checked_add_signed(dx)?, m.cell.1.checked_add_signed(dy)?))
                })
                .filter(|&at| at != u.cell && !meeting_cells.contains_key(&at)
                    && !orders.blocks_ground_cell(at, false)
                    && reaches(sim, reach, at, 0)
                    && sim.occupancy().get(at.0, at.1).is_none_or(|occ| {
                        occ.iter_layer(MovementLayer::Ground).next().is_none()
                    })
                    && fire(at, p) == 0)
                .min_by_key(|&at| (distance_sq(at, u.cell), at))?;
            Some((m, Some(cell)))
        });
        if divertible && meeting.is_none() {
            // No valid handoff. Keep the old trip or the safety of the
            // current pad. Never send an unpaid patient on a round trip.
            orders.protect_patient(u.id);
            orders.reserve(u.id, Duty::Service);
            if !u.docked {
                orders.enter(state, &[u], trips[&u.id]);
            }
            resting.insert(u.id);
            orders.hold(u.id);
            continue;
        }
        if assigned_crew && !needs_repair(u.hp, p.hp) && meeting.is_none() {
            continue;
        }
        let waiting_spot = standby.filter(|(b, _)| meeting.is_none() && (bay.is_none() || wait_for_mechanic(b)))
            .and_then(|(b, anchor)| {
                let r = reach?;
                let at = waiting_cell(anchor, u.cell, waiting.filter(|q| q.0 == b.id).map(|q| q.2),
                // Area guard can chase even targets that cannot hurt the
                // patient. Prefer the sheltered side of a contested depot.
                view.contacts().filter(|e| distance_sq(anchor,e.cell) <= 20*20
                    && profiles.get(e.type_id).is_some_and(|enemy|
                        p.rate_vs(enemy)>0 || enemy.rate_vs(p)>0))
                    .min_by_key(|e| (distance_sq(anchor,e.cell), e.id)).map(|e| e.cell),
                |at| {
                !meeting_cells.contains_key(&at) && reaches(sim,r,at,0)
                    && (at == u.cell || (!orders.blocks_ground_cell(at,false)
                        && sim.occupancy().get(at.0,at.1).is_none_or(|occ|
                            occ.iter_layer(MovementLayer::Ground).next().is_none())))
                    && fire(at,p) == 0
                    && (!naval || b.kind != Kind::Vehicle || shore::safe_crossing(u.cell, at, |c| fire(c,p) == 0))
            })?;
                Some((b,at))
            });
        if let Some((m, approach)) = meeting {
            let place = waiting.filter(|q| q.0 == m.id && approach.is_none()).unwrap_or((
                m.id, waiting.map_or(view.frame, |q| q.1), approach.unwrap_or(u.cell),
            ));
            state.repair_queue.insert(u.id, place);
            orders.protect_patient(u.id);
            *loads.entry(m.id).or_default() += 1;
            if let Some(cell) = approach {
                meeting_cells.insert(cell, u.id);
                // A single moving endpoint prevents both parties from
                // chasing each other. Stop an old march or repair pursuit.
                if m.mission == Some(MissionType::AreaGuard) {
                    tasks::settle(sim, state, orders, m);
                } else if matches!(m.mission, Some(MissionType::Move | MissionType::Attack)) {
                    orders.push([Command::Stop { entity_id: m.id }]);
                    state.orders.remove(&m.id);
                }
                if u.docked {
                    leave_for_crew(orders, state, u, cell, WITHDRAW, view.frame);
                } else {
                    orders.withdraw(state, u, cell);
                }
            } else {
                if !u.deployed && matches!(u.mission, Some(MissionType::Attack | MissionType::Move))
                {
                    orders.push([Command::Stop { entity_id: u.id }]);
                    state.orders.remove(&u.id);
                }
                // The first repair click does not guarantee the mechanic
                // will reach the patient. Retain the place until healed.
                if let Some(place) = waiting.filter(|q| q.0 == m.id) {
                    state.repair_queue.insert(u.id, place);
                    meeting_cells.insert(place.2, u.id);
                }
                orders.issue_attack(state, &[m], u.id);
            }
            orders.hold(m.id);
            resting.insert(m.id);
        } else if let Some((b, _, _)) = bay.filter(|_| waiting_spot.is_none()) {
            orders.protect_patient(u.id);
            orders.enter(state, &[u], b.id);
            used.insert(b.id);
        } else if let Some((b,at)) = waiting_spot {
            *loads.entry(b.id).or_default() += 1;
            meeting_cells.insert(at, u.id);
            state.repair_queue.insert(u.id,(b.id,waiting.map_or(view.frame, |q| q.1),at));
            orders.protect_patient(u.id);
            orders.reserve(u.id, Duty::Service);
            let leaving = failed_pad == Some(b.id) && incoming == 0 && waiting.is_some_and(|q| q.2 == at)
                && (u.cell == at || u.mission == Some(MissionType::Move)
                    || state.orders.get(&u.id).is_some_and(|o| view.frame.saturating_sub(o.frame) < REVIEW_FRAMES));
            if !leaving {
                if failed_pad == Some(b.id) {
                    // Another patient may have taken the original exit.
                    // Changing the waiting cell is still the same exit leg.
                    orders.move_to_exact(state, u, at);
                } else if distance_sq(u.cell,at)>4 || distance_sq(b.cell,u.cell)<25 || incoming>0 {
                    orders.withdraw(state,u,at);
                } else if matches!(u.mission, Some(MissionType::Move | MissionType::Enter | MissionType::AttackMove | MissionType::Attack)) {
                    orders.push([Command::Stop { entity_id: u.id }]);
                    state.orders.remove(&u.id);
                }
            }
        } else if incoming > 0 {
            let dest = if naval {
                bays.iter()
                    .filter(|(_, sea, _)| *sea)
                    .min_by_key(|(b, _, _)| distance_sq(u.cell, b.cell))
                    .map_or(view.base_center, |(b, _, _)| b.cell)
            } else {
                view.base_center
            };
            let goal = toward(u.cell, dest, 10.min(isqrt(distance_sq(u.cell, dest))));
            if let Some(cell) = reach
                .map_or(Some(goal), |r| reach_cell(sim, r, goal, 5))
                .filter(|&c| fire(c, p) < incoming)
            {
                // Keep a safe destination instead of moving it ten cells
                // further back on every think while the vehicle is escaping.
                let escaping = recovering && u.mission == Some(MissionType::Move)
                    && state.orders.get(&u.id).is_some_and(|o| {
                        let at = decode_cell_key(o.target);
                        distance_sq(u.cell, at) > 4 && fire(at, p) == 0
                            && view.frame.saturating_sub(o.frame) < 150
                    });
                if !escaping { orders.withdraw(state, u, cell); }
            } else if !recovering {
                continue;
            }
        } else if !recovering {
            continue;
        } else if naval && state.orders.get(&u.id).is_some_and(|o|
            view.frame.saturating_sub(o.frame) >= 300)
            && matches!(u.mission, Some(MissionType::Guard | MissionType::AreaGuard | MissionType::Stop))
        {
            let danger = |cell| threats.iter().filter(|(at, guns)| {
                guns.iter().any(|&(gun, r, _)| distance_sq(**at, cell)
                    <= isqrt(r).saturating_add(4).saturating_pow(2) && gun.rate_vs(p) > 0)
            }).count();
            let here = danger(u.cell);
            if here > 0 && let Some(r) = reach {
                let mut best = None;
                for dx in -8i16..=8 {
                    for dy in -8i16..=8 {
                        let (Some(x), Some(y)) = (u.cell.0.checked_add_signed(dx), u.cell.1.checked_add_signed(dy)) else { continue };
                        let at = (x,y);
                        let key = (distance_sq(u.cell,at), distance_sq(view.base_center,at), at);
                        if best.is_none_or(|old| key < old) && reaches(sim,r,at,0)
                            && !orders.blocks_ground_cell(at,false) && danger(at) < here
                            && threats.iter().all(|(&pos,guns)| guns.iter().all(|&(gun,r,_)|
                                gun.rate_vs(p) <= 0 || distance_to_way_sq(pos,u.cell,at) > r))
                        {
                            best = Some(key);
                        }
                    }
                }
                if let Some((_,_,at)) = best { orders.withdraw(state,u,at); }
            }
        }
        orders.protect_patient(u.id);
        orders.reserve(u.id, Duty::Service);
        resting.insert(u.id);
        orders.hold(u.id);
    }
    resting
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn home_service_excludes_tactical_and_infiltration_carriers() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::commander_state::{Insertion, UnitTask};
    let mut car = engineer_at(91, (12, 12));
    car.kind = Kind::Vehicle;
    car.mission = Some(MissionType::Guard);
    let view = huts_view(20, vec![car.clone()], vec![]);
    let orders = Orders::new(view.owner, 0, 20);
    let mut state = ArmyState::default();
    assert!(home_mechanic(&view, &state, &orders, &car));
    state.insertions.push(Insertion { carrier: car.id, ..Default::default() });
    assert!(!home_mechanic(&view, &state, &orders, &car));
    state.insertions.clear();
    for duty in [Duty::Escort, Duty::Advance, Duty::Transport, Duty::Infiltrate] {
        state.tasks.insert(car.id, UnitTask { duty, since: 1, confirmed: 20, resume_wave: None });
        assert!(!home_mechanic(&view, &state, &orders, &car));
    }
    state.tasks.clear();
    car.in_team = true;
    assert!(!home_mechanic(&view, &state, &orders, &car));
    car.in_team = false;
    car.cell = (80, 80);
    assert!(home_mechanic(&view, &state, &orders, &car));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn regrouping_is_not_a_lull_immediately_after_losing_a_target() {
    let station = LastOrder { kind: WAIT_FOR_FLEET, target: cell_key((126, 121)), frame: 90 };
    let peer = LastOrder { frame: 390, ..station };
    assert!(same_station(Some(&station), Some(&peer)));
    assert!(!same_station(Some(&station), Some(&LastOrder { kind: ENTER, ..peer })));
    assert!(!same_station(Some(&station), Some(&LastOrder { target: cell_key((40, 20)), ..peer })));
    assert!(!same_station(Some(&station), None));
    assert!(recent_sortie(Some(&station), Some(370), 391));
    assert!(recent_sortie(None, Some(370), 670));
    assert!(!recent_sortie(None, Some(370), 671));
    assert!(!recent_sortie(None, Some(-100), 10));
    let rest = |home, frame| !on_sortie(home, recent_sortie(Some(&station), None, frame), false, false);
    assert!(!needs_service(950, 1200, 0, rest(false, 150), true));
    assert!(needs_service(400, 1200, 0, rest(false, 150), true));
    assert!(!needs_service(950, 1200, 0, rest(true, 150), true));
    assert!(needs_service(950, 1200, 0, rest(true, 391), true));
    assert!(!needs_service(950, 1200, 0, rest(false, 391), true));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn withdraw_earlier_under_fire_and_top_up_in_quiet() {
    assert!(!needs_service(280, 400, 1000, false, false));
    assert!(!needs_service(221, 400, 5000, false, false));
    assert!(needs_service(219, 400, 5000, false, false));
    assert!(!needs_service(219, 400, 0, false, false));
    assert!(needs_service(139, 400, 0, false, false));
    for naval in [false, true] {
        assert!(needs_service(319, 400, 0, true, naval));
        for hp in [320, 321, 399] {
            assert!(!needs_service(hp, 400, 0, true, naval));
            assert!(!needs_service(hp, 400, 5000, false, naval));
        }
    }
    assert!(!needs_service(400, 400, 0, true, false));
    assert!(!needs_service(280, 400, 1000, false, true));
    for (hp, max) in [(478, 600), (465, 600), (927, 1200), (900, 1200), (221, 400)] {
        assert!(!needs_service(hp, max, i64::MAX, false, true));
        assert!(needs_service(hp, max, 0, true, true));
    }
    assert!(needs_service(220, 400, 1000, false, true));
    assert!(!needs_service(220, 400, 0, false, true));
    assert!(needs_service(160, 400, 0, false, true));
    for busy in [on_sortie(false,true,false,false), on_sortie(true,false,true,false),
        on_sortie(false,false,false,true), on_sortie(true,false,false,true)] {
        assert!(!needs_service(479,600,0,!busy,true));
        assert!(needs_service(240,600,0,!busy,true));
    }
    assert!(!needs_service(479,600,0,!on_sortie(true,true,false,false),true));
    assert!(!needs_service(479,600,0,!on_sortie(false,false,false,false),true));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_ship_ignores_fire_on_its_neighbor_but_leaves_under_direct_fire() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::combat::TargetKind;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=PATROL\n1=SCREEN\n[Water]\nFloat=100%\n\
         [PATROL]\nNaval=yes\nMovementZone=Water\nSpeedType=Float\nStrength=600\nSpeed=7\nPrimary=Gun\n\
         [SCREEN]\nNaval=yes\nMovementZone=Water\nSpeedType=Float\nStrength=900\nSpeed=6\nPrimary=Gun\n\
         [Gun]\nDamage=60\nRange=5\nROF=30\nProjectile=Shell\nWarhead=AP\n[Shell]\nAG=yes\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [BuildingTypes]\n0=PIER\n[PIER]\nNaval=yes\nUnitRepair=yes\nStrength=1000\nNumberOfDocks=1\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    flood(&mut sim, &rules, 64, (0..64).flat_map(|y| (24..64).map(move |x| (x,y))));
    let pier = sim.spawn_object("PIER", "Russians", 26, 30, 0, &rules).unwrap();
    let ship = sim.spawn_object("PATROL", "Russians", 40, 30, 0, &rules).unwrap();
    let peer = sim.spawn_object("SCREEN", "Russians", 40, 31, 0, &rules).unwrap();
    let foe = sim.spawn_object("SCREEN", "Americans", 43, 30, 0, &rules).unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = huts_view(90, vec![
        Own { type_id: sim.interner().get("PIER").unwrap(), kind: Kind::Building,
            hp: 1000, ..engineer_at(pier, (26, 30)) },
        Own { type_id: sim.interner().get("PATROL").unwrap(), kind: Kind::Naval,
            hp: 300, mission: Some(MissionType::Attack), ..engineer_at(ship, (40, 30)) },
    ], vec![]);
    view.owner = sim.interner().get("Russians").unwrap();
    view.seen.push(Seen { id: foe, owner: sim.interner().get("Americans").unwrap(),
        type_id: sim.interner().get("SCREEN").unwrap(), kind: Kind::Naval,
        cell: (43,30), hp: 900, on_bridge: false, cargo: vec![], invulnerable: false });
    for (target, range, hp, leave) in [
        (peer, 3, 300, false), (ship, 7, 300, false), (ship, 3, 478, false),
        (ship, 3, 300, true), (peer, 3, 220, true),
    ] {
        view.own[1].hp = hp;
        view.seen[0].cell.0 = 40 + range;
        sim.entities_mut_for_test().attack_target_mut_for_test(foe).unwrap()
            .set_for_test(Some(TargetKind::Entity(target)));
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 90, 90);
        let held = pull_back(&sim, &rules, &view, &profiles, &mut state, &mut orders);
        assert_eq!(held.contains(&ship), leave, "target={target} range={range} hp={hp}");
        assert_eq!(state.orders.get(&ship).map(|o| (o.kind,o.target)), leave.then_some((ENTER,pier)));
        assert!(state.repair_queue.is_empty());
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_damaged_tank_uses_a_land_bay_and_a_ship_uses_the_yard() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n1=SHIP\n2=FIX\n[FIX]\nStrength=200\nSpeed=8\nArmor=light\nPrimary=Tool\nSecondary=Gun\n[Tool]\nDamage=-20\nRange=1\nROF=10\nProjectile=Shell\nWarhead=AP\n[BuildingTypes]\n0=DEPOT\n1=YARD\n2=POST\n\
        [POST]\nStrength=500\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=4\n\
        [InfantryTypes]\n0=RIFLE\n[RIFLE]\nStrength=100\nSpeed=4\nOccupier=yes\nOccupyWeapon=Gun\nPrimary=Gun\n\
        [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
        [Gun]\nDamage=40\nRange=5\nROF=30\nProjectile=Shell\nWarhead=AP\n[Shell]\nAG=yes\n\
        [TANK]\nStrength=300\nSpeed=5\nArmor=heavy\nPrimary=Gun\n[TANK2]\nStrength=300\n\
        [SHIP]\nStrength=300\nSpeed=7\nNaval=yes\n\
        [DEPOT]\nStrength=500\nUnitRepair=yes\nNumberOfDocks=1\n\
        [YARD]\nStrength=1000\nNaval=yes\nUnitRepair=yes\nNumberOfDocks=1\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let depot = sim
        .spawn_object("DEPOT", "Russians", 20, 22, 0, &rules)
        .unwrap();
    let yard = sim
        .spawn_object("YARD", "Russians", 24, 22, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let types: BTreeMap<_,_> = ["TANK","SHIP","DEPOT","YARD","FIX"].into_iter()
        .map(|name| (name,sim.interner().get(name).unwrap())).collect();
    let obj = |id, name: &str, kind, x| Own {
        type_id: types[name],
        kind,
        hp: 239,
        ..engineer_at(id, (x, 22))
    };
    let view = huts_view(
        90,
        vec![
            obj(depot, "DEPOT", Kind::Building, 20),
            obj(yard, "YARD", Kind::Building, 24),
            obj(80, "TANK", Kind::Vehicle, 25),
            obj(81, "SHIP", Kind::Naval, 19),
        ],
        vec![],
    );
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 90, 90);
    let resting = pull_back(&sim, &rules, &view, &profiles, &mut state, &mut orders);
    assert_eq!(resting, BTreeSet::from([80, 81]));
    assert_eq!(state.orders[&80].target, depot);
    assert_eq!(state.orders[&81].target, yard);
    // An amphibious landing and a warp share the same assignment. Even a
    // critically damaged passenger must not take a bay before its raid ends.
    {
        let mut away = huts_view(90, view.own.clone(), vec![]);
        away.own[2].hp = 25;
        let mut raid = ArmyState::default();
        raid.trips.push(Trip {
            transport: 53, passengers: vec![80, 82], leg: Leg::Landing, frame: 20,
        });
        raid.landing = Some((25, 22));
        raid.landing_target = Some(99);
        raid.wave.push(80);
        raid.relief.push(80);
        raid.repair_queue.insert(80, (depot, 20, (24, 22)));
        raid.orders.insert(80, LastOrder { kind: ENTER, target: depot, frame: 75 });
        raid.tasks.insert(80, crate::sim::commander_state::UnitTask {
            duty: Duty::Service, since: 70, confirmed: 75, resume_wave: None,
        });
        receive_landing(&sim, &away, &profiles, &mut raid, &mut Orders::new(away.owner, 90, 90));
        assert_eq!(raid.trips[0].passengers, vec![82]);
        assert_eq!(raid.raiders.get(&80), Some(&99));
        let mut work = Orders::new(away.owner, 90, 90);
        work.begin_jobs(&raid, &away);
        work.reconcile_jobs(&mut raid);
        assert!(raid.wave.is_empty() && raid.relief.is_empty());
        assert!(!raid.repair_queue.contains_key(&80));
        assert!(!raid.orders.contains_key(&80));
        review(&sim, &rules, &away, &profiles, &mut raid);
        work.start_tasks(&mut raid, &away, false);
        let resting = work.during(Duty::Service, |o| {
            pull_back(&sim, &rules, &away, &profiles, &mut raid, o)
        });
        assert!(!resting.contains(&80));
        assert!(resting.contains(&81));
        work.protect_patient(80);
        assert!(!work.available_for(80, Duty::Service));
        assert!(!work.during(Duty::Service, |o| o.reserve(80, Duty::Engage)));
        assert!(!work.reserve(80, Duty::Defend));
        assert!(work.reserve(80, Duty::Engage));
        work.dodge(&mut raid, away.unit(80).unwrap(), (27, 24));
        assert_eq!(work.duty_of(&raid, 80), Some(Duty::Evade));
        assert_eq!(raid.orders[&80].kind, orders::DODGE);
        assert!(raid.raiders.contains_key(&80));
        assert!(!work.reserve(80, Duty::Recall));
        work.finish_tasks(&mut raid, &mut Vec::new());
        raid.raiders.clear();
        receive_landing(&sim, &away, &profiles, &mut raid, &mut Orders::new(away.owner, 90, 90));
        let mut work = Orders::new(away.owner, 100, 100);
        work.begin_jobs(&raid, &away);
        work.start_tasks(&mut raid, &away, false);
        assert!(work.reserve(80, Duty::Service));
        // A home unload never starts a raid.
        raid.trips[0].passengers.push(80);
        raid.raiders.insert(80, 99);
        away.base_center = (22, 21);
        receive_landing(&sim, &away, &profiles, &mut raid, &mut Orders::new(away.owner, 90, 90));
        assert!(raid.raiders.is_empty());
        // Early ownership is handed to the same final order gate.
        let mut work = Orders::new(away.owner, 110, 110);
        work.dedicate(&mut away.own[2], jobs::Job::Recycling);
        work.start_tasks(&mut raid, &away, false);
        assert!(!work.reserve(80, Duty::Service));
        assert!(!work.reserve(80, Duty::Engage));
    }
    // A local patient can wait for an occupied mobile kit while cash is
    // short. The same wait must not tie up a second patient indefinitely.
    let mut local = huts_view(90, vec![view.own[0].clone(),view.own[2].clone(),
        obj(87,"TANK",Kind::Vehicle,26),obj(88,"FIX",Kind::Vehicle,27)], vec![]);
    local.base_center = (21,22);
    local.own[1].hp = 140;
    let mut q = ArmyState::default();
    let mut work = Orders::new(local.owner,90,90);
    pull_back(&sim,&rules,&local,&profiles,&mut q,&mut work);
    assert_eq!(q.repair_queue.get(&87).map(|q|q.0),Some(88));
    local.frame = 690;
    let mut work = Orders::new(local.owner,690,690);
    pull_back(&sim,&rules,&local,&profiles,&mut q,&mut work);
    assert_eq!(q.orders[&87].target,depot);
    // Review removes interrupted legs, not a valid place in line.
    for (id, provider) in [(80, depot), (81, yard)] {
        let mut check = huts_view(90, view.own.clone(), vec![]);
        let mut line = ArmyState::default();
        line.tasks.insert(id, crate::sim::commander_state::UnitTask {
            duty: Duty::Service, since: 90, confirmed: 90, resume_wave: None,
        });
        line.repair_queue.insert(id, (provider, 90, (35, 22)));
        line.orders.insert(id, LastOrder { kind: WITHDRAW, target: cell_key((35,22)), frame: 90 });
        check.own.iter_mut().find(|u| u.id == id).unwrap().mission = Some(MissionType::Attack);
        for (frame, live) in [(189, true), (190, false)] {
            check.frame = frame;
            review(&sim, &rules, &check, &profiles, &mut line);
            assert_eq!(line.orders.contains_key(&id), live);
            assert_eq!(line.repair_queue[&id].1, 90);
        }
        line.repair_queue.clear();
        line.orders.insert(id, LastOrder { kind: ENTER, target: provider, frame: 90 });
        review(&sim, &rules, &check, &profiles, &mut line);
        assert_eq!(line.orders[&id].target, provider);
        line.repair_queue.insert(id, (provider, 90, (35, 22)));
        check.own.iter_mut().find(|u| u.id == id).unwrap().hp = 240;
        review(&sim, &rules, &check, &profiles, &mut line);
        assert!(!line.repair_queue.contains_key(&id));
        assert!(!line.orders.contains_key(&id));
    }
    // A linked patient already at the pad may show AreaGuard even after
    // the first payment. Cross the admission threshold without dislodging it.
    for (index, provider, name) in [(2, depot, "TANK"), (3, yard, "SHIP")] {
        let at = crate::sim::movement::building_dock_cell(
            sim.entities(), provider, None, sim.resolved_terrain(), &rules, sim.interner(),
        ).unwrap();
        let id = sim.spawn_object(name, "Russians", at.0, 30, 0, &rules).unwrap();
        let pos = &mut sim.entities_mut_for_test().get_mut(id).unwrap().position;
        pos.set_rx_for_test(at.0);
        pos.set_ry_for_test(at.1);
        for (a, b) in [(id, provider), (provider, id)] {
            sim.entities_mut_for_test().get_mut(a).unwrap().seldom.radio_contacts.insert(b).unwrap();
        }
        use crate::sim::mission::MissionId;
        sim.entities_mut_for_test().mission_mut_for_test(provider).unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Repair), 2);
        let mut entry = huts_view(1100, vec![view.own[index - 2].clone(), Own {
            id, cell: at, hp: 7, mission: Some(MissionType::Enter), docked: true,
            ..view.own[index].clone()
        }], vec![]);
        sim.entity_mut_for_test(id).unwrap().navigation.set_nav_com_for_test(Some(
            crate::sim::components::NavTargetRef::object(provider),
        ));
        for (age, mission, clear) in [
            (TRIP_FRAMES - 1, MissionType::Guard, false),
            (TRIP_FRAMES, MissionType::Repair, false),
            (TRIP_FRAMES, MissionType::Guard, true),
        ] {
            sim.entities_mut_for_test().mission_mut_for_test(provider).unwrap()
                .set_current_for_test(MissionId::from_known(mission), 0);
            let mut line = ArmyState::default();
            entry.frame = age + 10;
            line.orders.insert(id, LastOrder { kind: ENTER, target: provider, frame: 10 });
            let mut out = Orders::new(entry.owner, u64::from(entry.frame), entry.frame);
            pull_back(&sim, &rules, &entry, &profiles, &mut line, &mut out);
            assert_ne!(line.orders[&id].kind, MOVE, "still approaching");
            entry.frame += REVIEW_FRAMES;
            let mut out = Orders::new(entry.owner, u64::from(entry.frame), entry.frame);
            pull_back(&sim, &rules, &entry, &profiles, &mut line, &mut out);
            assert_eq!(line.orders[&id].kind == MOVE, clear, "{mission:?} after {age}");
        }
        // Displacement outside the old four-cell radius must not block
        // the next patient indefinitely. Travel and progress remain safe.
        let mut displaced = entry;
        displaced.own[1].cell = (29, 25);
        let mut stalled = ArmyState::default();
        stalled.orders.insert(id, LastOrder { kind: ENTER, target: provider, frame: 10 });
        for scan in 0..5 {
            displaced.frame += REVIEW_FRAMES;
            if scan == 2 {
                sim.entity_mut_for_test(id).unwrap().navigation.set_nav_com_for_test(None);
            }
            if scan == 3 {
                displaced.own[1].cell.0 += 1;
            }
            let mut out = Orders::new(displaced.owner, u64::from(displaced.frame), displaced.frame);
            pull_back(&sim, &rules, &displaced, &profiles, &mut stalled, &mut out);
            assert_eq!(stalled.orders[&id].kind == MOVE, scan == 4, "{name} scan {scan}");
        }
        sim.entities_mut_for_test().mission_mut_for_test(provider).unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Repair), 2);
        let mut q = ArmyState::default();
        q.orders.insert(id, LastOrder { kind: ENTER, target: provider, frame: 10 });
        for (frame, hp) in [(300, 227), (600, 249), (990, 299)] {
            let here = huts_view(frame, vec![view.own[index - 2].clone(), Own {
                id, cell: at, hp, mission: Some(MissionType::AreaGuard), docked: true,
                ..view.own[index].clone()
            }], vec![]);
            let mut out = Orders::new(here.owner, u64::from(frame), frame);
            let held = pull_back(&sim, &rules, &here, &profiles, &mut q, &mut out);
            assert!(held.contains(&id));
            assert!(out.into_groups().is_empty());
            assert!(q.repair_queue.is_empty());
        }
        sim.entities_mut_for_test().mission_mut_for_test(provider).unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 1);
        let mut here = huts_view(1200, vec![view.own[index - 2].clone(), Own {
            id, cell: at, hp: 210, mission: Some(MissionType::AreaGuard), docked: true,
            ..view.own[index].clone()
        }], vec![]);
        let mut retry = Orders::new(here.owner, 1200, 1200);
        pull_back(&sim, &rules, &here, &profiles, &mut q, &mut retry);
        assert_eq!(q.orders[&id].kind, MOVE);
        for (a, b) in [(id, provider), (provider, id)] {
            assert!(sim.entities_mut_for_test().get_mut(a).unwrap().seldom.radio_contacts.remove(b).is_some());
        }
        // A fully healed unit can remain idle right on the pad even
        // after disconnect. It should move only when someone needs it.
        let closest_exit = decode_cell_key(q.orders[&id].target);
        assert_eq!(q.repair_queue[&id].2, closest_exit);
        here.own[1].cell = closest_exit;
        here.own[1].docked = false;
        here.frame = 1320;
        let mut waiting = Orders::new(here.owner, 1320, 1320);
        pull_back(&sim, &rules, &here, &profiles, &mut q, &mut waiting);
        assert!(waiting.into_groups().is_empty());
        assert_eq!(q.repair_queue[&id].1, 1200);
        let mut displaced = q.clone();
        let old = (at.0 + 15, at.1);
        displaced.repair_queue.get_mut(&id).unwrap().2 = old;
        displaced.orders.get_mut(&id).unwrap().target = cell_key(old);
        here.own[1].cell = old;
        pull_back(&sim, &rules, &here, &profiles, &mut displaced,
            &mut Orders::new(here.owner, 1320, 1320));
        assert_ne!(displaced.repair_queue[&id].2, old);
        assert_eq!(displaced.orders[&id].kind, MOVE);
        assert_eq!(displaced.orders[&id].target, cell_key(displaced.repair_queue[&id].2));
        here.own[1].cell = closest_exit;
        if index == 2 {
            let mut alt = obj(101, "FIX", Kind::Vehicle, closest_exit.0 + 1);
            alt.hp = 200;
            alt.cell.1 = closest_exit.1;
            here.own.push(alt);
            here.frame = 1350;
            pull_back(&sim, &rules, &here, &profiles, &mut q, &mut Orders::new(here.owner,1350,1350));
            assert_eq!(q.orders[&101].target, id);
            here.own.pop();
        }
        here.own[1].cell = at;
        here.own[1].hp = 300;
        here.frame = 1500;
        for busy in [false, true] {
            let mut q = ArmyState::default();
            if busy {
                let next = view.own[index].clone();
                q.repair_queue.insert(next.id, (provider, 900, closest_exit));
                here.own.push(next);
            }
            let mut out = Orders::new(here.owner, 1500, 1500);
            pull_back(&sim, &rules, &here, &profiles, &mut q, &mut out);
            assert_eq!(q.orders.get(&id).map(|o| o.kind), busy.then_some(MOVE));
            if busy {
                let exit = decode_cell_key(q.orders[&id].target);
                assert_ne!(exit, closest_exit);
                let line = q.repair_queue[&view.own[index].id];
                assert_eq!(line.1, 900);
                assert_ne!(exit, line.2);
            }
        }
        // A parked unarmed carrier can block either kind of repair pad.
        // Clear only an empty one, without turning it into a patient.
        here.own[1].kind = Kind::Transport;
        for loaded in [true, false] {
            here.own[1].passengers = if loaded { 1 } else { 0 };
            let mut line = ArmyState::default();
            line.repair_queue.insert(view.own[index].id, (provider, 900, closest_exit));
            let mut out = Orders::new(here.owner, 1500, 1500);
            pull_back(&sim, &rules, &here, &profiles, &mut line, &mut out);
            assert_eq!(line.orders.get(&id).map(|o| o.kind), (!loaded).then_some(MOVE));
            assert!(!line.repair_queue.contains_key(&id));
        }
    }
    // A full vehicle on guard kept the depot reserved while aircraft waited.
    // A wounded guard should resume entry. Never disrupt an active repair.
    let tank = sim.spawn_object("TANK", "Russians", 19, 25, 0, &rules).unwrap();
    sim.entities_mut_for_test().get_mut(tank).unwrap().seldom.radio_contacts.insert(depot).unwrap();
    sim.entities_mut_for_test().get_mut(depot).unwrap().seldom.radio_contacts.insert(tank).unwrap();
    for (hp, mission, expected) in [
        (239, MissionType::Guard, Some(ENTER)),
        (240, MissionType::Guard, Some(MOVE)),
        (280, MissionType::Sleep, None),
        (300, MissionType::Move, None),
        (300, MissionType::AreaGuard, Some(MOVE)),
    ] {
        let stalled = huts_view(900, vec![view.own[0].clone(), Own {
            id: tank, cell: (19,25), hp, mission: Some(mission), docked: true,
            ..view.own[2].clone()
        }], vec![]);
        let mut q = ArmyState::default();
        let mut out = Orders::new(stalled.owner, 900, 900);
        pull_back(&sim, &rules, &stalled, &profiles, &mut q, &mut out);
        assert_eq!(q.orders.get(&tank).map(|o| o.kind), expected);
        let commands = out.into_groups();
        assert_eq!(commands.len(), usize::from(expected.is_some()));
        if expected == Some(ENTER) {
            let mut later = stalled;
            later.frame += 180;
            let mut retry = Orders::new(later.owner, u64::from(later.frame), later.frame);
            pull_back(&sim, &rules, &later, &profiles, &mut q, &mut retry);
            assert_eq!(q.orders[&tank].kind, MOVE);
        }
        if expected == Some(MOVE) && hp == 300 {
            assert!(sim.apply_command("Russians", &commands[0][0].payload, Some(&rules)));
            assert!(!sim.entities().get(depot).unwrap().seldom.radio_contacts.contains(tank));
            assert!(!sim.entities().get(tank).unwrap().seldom.radio_contacts.contains(depot));
        }
    }
    // Two busy depots split their overflow while the ship uses its yard.
    let other = sim.spawn_object("DEPOT", "Russians", 30, 22, 0, &rules).unwrap();
    let mut mixed = huts_view(120, view.own.clone(), vec![]);
    mixed.own.push(obj(other, "DEPOT", Kind::Building, 30));
    for id in 101..=103 {
        mixed.own.push(obj(id, "TANK", Kind::Vehicle, 21));
    }
    let mut queues = ArmyState::default();
    pull_back(&sim, &rules, &mixed, &profiles, &mut queues, &mut Orders::new(view.owner, 0, 120));
    assert_eq!(queues.orders[&80].target, depot);
    assert_eq!(queues.orders[&101].target, other);
    assert_eq!(queues.repair_queue[&102].0, depot);
    assert_eq!(queues.repair_queue[&103].0, other);
    assert_eq!(queues.orders[&81].target, yard);
    let mut view = view;
    // A radio contact can take the depot after the tank has started towards it.
    let mut interrupted = state.clone();
    sim.entities_mut_for_test().get_mut(depot).unwrap().seldom.radio_contacts.insert(999).unwrap();
    view.frame = 120;
    view.own.iter_mut().find(|u| u.id == 80).unwrap().cell = (38,22);
    let held = pull_back(&sim,&rules,&view,&profiles,&mut interrupted,
        &mut Orders::new(view.owner,120,120));
    assert!(held.contains(&80));
    assert_eq!(interrupted.repair_queue[&80].0,depot);
    assert_eq!(interrupted.orders[&80].kind,WITHDRAW);
    sim.entities_mut_for_test().get_mut(depot).unwrap().seldom.radio_contacts.remove(999).unwrap();
    view.frame = 1050;
    pull_back(&sim,&rules,&view,&profiles,&mut interrupted,
        &mut Orders::new(view.owner,1050,1050));
    assert_eq!(interrupted.orders[&80].kind,ENTER);
    assert_eq!(interrupted.orders[&80].target,depot);
    view.own.iter_mut().find(|u| u.id == 80).unwrap().cell = (25,22);
    view.frame = 90;
    let mut patient = obj(87, "TANK", Kind::Vehicle, 25);
    patient.hp = 90;
    let mut safe = huts_view(150, vec![patient], vec![]);
    let mut escaping = ArmyState::default();
    Orders::new(view.owner, 90, 90).withdraw(&mut escaping, &safe.own[0], (30,22));
    for (tick, held) in [(150, true), (389, true), (390, false)] {
        safe.frame = tick;
        let mut orders = Orders::new(view.owner, tick.into(), tick);
        let resting = pull_back(&sim, &rules, &safe, &profiles, &mut escaping, &mut orders);
        assert_eq!(resting.contains(&87), held);
        assert_eq!(orders.held(87), held);
    }
    let mut urgent = obj(82, "TANK", Kind::Vehicle, 21);
    urgent.hp = 20;
    view.own.push(urgent);
    let mut again = Orders::new(view.owner, 120, 120);
    let reserved = pull_back(&sim, &rules, &view, &profiles, &mut state, &mut again);
    assert!(reserved.contains(&80));
    assert_eq!(state.orders[&80].target, depot);
    assert!(reserved.contains(&82));
    let place = state.repair_queue[&82];
    assert_eq!(place.0, depot);
    assert_eq!(state.orders[&82].kind, WITHDRAW);
    assert_eq!(decode_cell_key(state.orders[&82].target), place.2);
    assert!((25..=64).contains(&distance_sq(place.2, (20,22))));

    // A later patient cannot take the first patient's cell or jump the queue.
    let mut assisted = state.clone();
    let mut nearby = obj(101,"FIX",Kind::Vehicle,22);
    nearby.hp = 200;
    view.own.push(nearby);
    pull_back(&sim,&rules,&view,&profiles,&mut assisted,&mut Orders::new(view.owner,150,150));
    assert_eq!(assisted.orders[&101].target,82);
    // Free treatment takes over the patient and releases its paid slot.
    // Keep its original seniority in case the mechanic disappears.
    assert_eq!(assisted.repair_queue[&82],(101,place.1,(21,22)));
    view.own.pop();
    let mut line = state.clone();
    let mut second = obj(83, "TANK", Kind::Vehicle, 21);
    second.hp = 10;
    view.own.push(second);
    let mut distant = obj(100,"FIX",Kind::Vehicle,54);
    distant.hp = 200;
    distant.cell = (33,22);
    view.own.push(distant);
    view.frame = 510;
    let mut next = Orders::new(view.owner, 510, 510);
    next.reserve_patients(&line, &view);
    assert!(!next.jobs.accepts(82, jobs::Job::Recycling));
    next.start_tasks(&mut line, &view, false);
    for duty in [Duty::Advance, Duty::Defend, Duty::Rally, Duty::Guard, Duty::Intercept] {
        assert!(!next.reserve(82,duty));
    }
    let held = next.during(Duty::Service, |o|
        pull_back(&sim, &rules, &view, &profiles, &mut line, o));
    assert!(held.contains(&82) && held.contains(&83));
    assert_eq!(line.repair_queue[&82],place);
    assert_eq!(line.repair_queue[&83].0, 100);
    assert_ne!(line.repair_queue[&83].2,place.2);
    next.finish_tasks(&mut line, &mut Vec::new());
    view.own.iter_mut().find(|u| u.id == 80).unwrap().hp = 300;
    view.frame = 540;
    let mut next = Orders::new(view.owner, 540, 540);
    next.start_tasks(&mut line, &view, false);
    next.during(Duty::Service, |o|
        pull_back(&sim,&rules,&view,&profiles,&mut line,o));
    assert_eq!(line.orders[&82].kind, ENTER);
    assert_eq!(line.orders[&82].target, depot);
    assert!(!line.repair_queue.contains_key(&82));
    assert!(line.repair_queue.contains_key(&83));
    let mut lost = huts_view(570,vec![obj(83,"TANK",Kind::Vehicle,21)],vec![]);
    lost.own[0].hp = 10;
    pull_back(&sim,&rules,&lost,&profiles,&mut line,&mut Orders::new(view.owner,570,570));
    assert!(line.repair_queue.is_empty());
    view.own.iter_mut().find(|u| u.id == 80).unwrap().hp = 239;
    view.frame = 90;
    view.own.pop();
    view.own.pop();
    view.own.pop();
    let mut helper = obj(99,"FIX",Kind::Vehicle,26);
    helper.hp = 200;
    helper.cell.1 += 1;
    view.own.push(helper);
    let mut mobile = ArmyState::default();
    let mut orders = Orders::new(view.owner, 130, 130);
    pull_back(&sim,&rules,&view,&profiles,&mut mobile,&mut orders);
    assert_eq!(mobile.orders[&99].target,80);
    assert!(!mobile.orders.contains_key(&80));
    view.own.pop();
    view.seen.push(Seen {
        id: 93,
        owner: sim.interner().get("Americans").unwrap(),
        type_id: sim.interner().get("POST").unwrap(),
        kind: Kind::Building,
        cell: (17, 22),
        hp: 500,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let uses_depot = |view: &View| {
        let mut state = ArmyState::default();
        let mut orders = Orders::new(view.owner, 130, 130);
        pull_back(&sim, &rules, view, &profiles, &mut state, &mut orders);
        state.orders.get(&80).is_some_and(|o| o.kind == ENTER && o.target == depot)
    };
    assert!(uses_depot(&view));
    view.seen[0].cargo.push(sim.interner().get("RIFLE").unwrap());
    assert!(!uses_depot(&view));
    // The armed post covers the depot but cannot reach the patient on
    // the far side. Do not make the waiting tank rally between scans.
    let mut paused = ArmyState::default();
    let here = (27, 22);
    view.own[2].cell = here;
    paused.repair_queue.insert(80, (depot, 30, here));
    for frame in [150, 300, 450] {
        view.frame = frame;
        let mut orders = Orders::new(view.owner, frame.into(), frame);
        let held = pull_back(&sim, &rules, &view, &profiles, &mut paused, &mut orders);
        assert!(held.contains(&80));
        assert_eq!(paused.repair_queue[&80], (depot, 30, here));
        assert!(!paused.orders.contains_key(&80));
    }
    view.seen.clear();
    view.frame = 480;
    pull_back(&sim, &rules, &view, &profiles, &mut paused, &mut Orders::new(view.owner, 480, 480));
    assert_eq!(paused.orders[&80].kind, ENTER);
    assert!(!paused.repair_queue.contains_key(&80));
    view.own[3].mission = Some(MissionType::Attack);
    view.own[2].kind = Kind::Air;
    let mut state = ArmyState::default();
    let mut orders = Orders::new(view.owner, 100, 100);
    assert!(pull_back(&sim, &rules, &view, &profiles, &mut state, &mut orders).is_empty());
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_retreating_tank_leaves_fire_before_calling_the_mechanic() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::mission::MissionId;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n1=FIX\n\
         [TANK]\nStrength=300\nSpeed=5\nArmor=heavy\nPrimary=Gun\n\
         [FIX]\nStrength=200\nSpeed=8\nArmor=light\nPrimary=Tool\nSecondary=Gun\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,0%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=40\nRange=5\nROF=30\nProjectile=Shell\nWarhead=AP\n\
         [Tool]\nDamage=-20\nRange=1\nROF=10\nProjectile=Shell\nWarhead=AP\n\
         [Shell]\nAG=yes\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let tank = sim.spawn_object("TANK", "Russians", 25, 22, 0, &rules).unwrap();
    let mechanic = sim.spawn_object("FIX", "Russians", 28, 22, 0, &rules).unwrap();
    let enemy = sim.spawn_object("TANK", "Americans", 20, 22, 0, &rules).unwrap();
    sim.entities_mut_for_test().health_mut_for_test(tank).unwrap().set_for_test(20);
    sim.entities_mut_for_test().mission_mut_for_test(tank).unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Move), 0);

    let profiles = Profiles::new(sim.interner(), &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let attacker = view.contact(enemy).unwrap();
    let repairer = view.unit(mechanic).unwrap();
    assert_eq!(repairer.kind, Kind::Vehicle);
    let kit = fighting_profile(&profiles, repairer).unwrap();
    let hull = profiles.get(view.unit(tank).unwrap().type_id).unwrap();
    let gun = profiles.get(attacker.type_id).unwrap();
    assert!(kit.repair[hull.armor] > 0 && gun.rate_vs(kit) == 0 && gun.rate_vs(hull) > 0);

    // The same damaged hull must not be recalled while controlled,
    // even when a mechanic happens to be close to the engagement.
    sim.entity_mut_for_test(tank).unwrap().seldom.mind_control
        .set_controller_for_test(Some(mechanic));
    let mut captured = ArmyState::default();
    let mut kept = Orders::new(owner, 60, 60);
    assert!(!pull_back(&sim, &rules, &view, &profiles, &mut captured, &mut kept).contains(&tank));
    assert!(!kept.held(tank));
    assert!(!captured.orders.contains_key(&tank));
    assert!(kept.into_groups().into_iter().flatten().next().is_none());
    captured.repair_queue.insert(tank, (mechanic, 0, view.base_center));
    review(&sim, &rules, &view, &profiles, &mut captured);
    assert!(!captured.repair_queue.contains_key(&tank));
    sim.entity_mut_for_test(tank).unwrap().seldom.mind_control
        .set_controller_for_test(None);

    let mut state = ArmyState { mode: Mode::Retreat, ..Default::default() };
    let mut orders = Orders::new(owner, 90, 90);
    pull_back(&sim, &rules, &view, &profiles, &mut state, &mut orders);
    let mut moved = false;
    for order in orders.groups().iter().flatten() {
        match order.payload {
            Command::Move { entity_id, target_rx, target_ry } if entity_id == tank => {
                let destination = (target_rx, target_ry);
                assert!(distance_sq(attacker.cell, destination) > (gun.ground_range + 3).pow(2));
                assert_eq!(distance_sq(repairer.cell, destination), 1);
                moved = true;
            }
            Command::Stop { entity_id } if entity_id == tank => panic!("stopped under fire"),
            Command::Attack { attacker_id, .. } if attacker_id == mechanic => {
                panic!("sent a mechanic into the fight")
            }
            _ => {}
        }
    }
    assert!(moved);

    // The nearer mechanic is immune, but all of its neighboring cells
    // expose the tank. The original meeting point is still usable.
    let near = sim.spawn_object("FIX", "Russians", 26, 22, 0, &rules).unwrap();
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let mut state = ArmyState { mode: Mode::Retreat, ..Default::default() };
    let mut orders = Orders::new(owner, 120, 120);
    let resting = pull_back(&sim, &rules, &view, &profiles, &mut state, &mut orders);
    assert!(resting.contains(&mechanic) && !resting.contains(&near));
    assert!(orders.groups().iter().flatten().any(|order| matches!(order.payload,
        Command::Move { entity_id, target_rx, target_ry } if entity_id == tank
            && distance_sq((target_rx, target_ry), repairer.cell) == 1
    )));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_stalled_paid_patient_needs_an_actual_free_handoff_before_leaving() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    for (yard, patient, kind, x) in [
        ("GAYARD", "DEST", Kind::Naval, 40),
        ("GADEPT", "MTNK", Kind::Vehicle, 19),
    ] {
        let mut sim = rival_arena_with_size(rules, 7, 64);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        flood(&mut sim, rules, 64, (0..64).flat_map(|y| (32..64).map(move |a| (a, y))));
        let bay = sim.spawn_object(yard, "Russians", x, 25, 0, rules).unwrap();
        let id = sim.spawn_object(patient, "Russians", x + 6, 25, 0, rules).unwrap();
        let owner = sim.entities().get(id).unwrap().owner();
        let profiles = Profiles::new(sim.interner(), rules);
        let ty = |n| sim.interner().get(n).unwrap();
        let site = Own { type_id: ty(yard), kind: Kind::Building, hp: 1500, ..engineer_at(bay,(x,25)) };
        let unit = Own {
            type_id: ty(patient), kind, hp: 140, mission: Some(MissionType::Enter),
            ..engineer_at(id,(x+6,25))
        };
        let crew = Own {
            type_id: ty("FV"), kind: Kind::Vehicle, hp: 200, passengers: 1,
            cargo: vec![ty("ENGINEER")], ..engineer_at(800,(30,24))
        };
        let mut v = huts_view(300, vec![site, unit, crew], vec![]);
        v.owner = owner;
        v.base_center = (25, 24);
        for linked in [false, true] {
            if linked {
                for (a, b) in [(id,bay),(bay,id)] {
                    sim.entities_mut_for_test().get_mut(a).unwrap().seldom.radio_contacts.insert(b).unwrap();
                }
            }
            v.own[1].docked = linked;
            for (credits, busy) in [(5000,false),(0,true),(0,false)] {
                sim.houses_mut_for_test().get_mut(&owner).unwrap().economy_mut_for_test().set_credits_for_test(credits);
                let mut line = ArmyState::default();
                line.orders.insert(id, LastOrder { kind: ENTER, target: bay, frame: 290 });
                if busy { line.mode = Mode::Advance; line.wave.push(800); }
                let mut out = Orders::new(owner,300,300);
                out.start_tasks(&mut line,&v,false);
                out.during(Duty::Service, |o| pull_back(&sim,rules,&v,&profiles,&mut line,o));
                let changed = credits == 0 && !busy;
                let sent = out.groups().iter().flatten().any(|cmd|
                    matches!(cmd.payload,Command::Move{entity_id,..} if entity_id==id));
                assert_eq!(sent, changed, "{patient} linked {linked} credits {credits} busy {busy}");
                assert_eq!(line.repair_queue.get(&id).map(|q| q.0), changed.then_some(800));
                if changed {
                    v.own[1].hp = profiles.get(v.own[1].type_id).unwrap().hp - 1;
                    v.own[1].docked = false;
                    review(&sim, rules, &v, &profiles, &mut line);
                    assert_eq!(line.repair_queue[&id].0,800);
                    v.own[1].hp = 140;
                }
            }
        }
    }
}

#[test]
fn crossfire_checks_real_locks_and_cooldowns() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::combat::TargetKind;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=HULL\n[HULL]\nStrength=400\nSpeed=5\nArmor=heavy\nPrimary=Cannon\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[Cannon]\nDamage=140\nRange=7\nMinimumRange=2\nROF=55\nProjectile=Shell\nWarhead=AP\n[Shell]\nAG=yes\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules,7,64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner=sim.interner().get("Russians").unwrap();
    let tank=sim.spawn_object("HULL","Russians",25,22,0,&rules).unwrap();
    let a=sim.spawn_object("HULL","Americans",20,22,0,&rules).unwrap();
    let b=sim.spawn_object("HULL","Americans",21,24,0,&rules).unwrap();
    let close=sim.spawn_object("HULL","Americans",24,22,0,&rules).unwrap();
    let profiles=Profiles::new(sim.interner(),&rules);
    let danger=|sim:&Simulation| {
        let view=View::read(sim,&rules,&profiles,owner,false,false).unwrap();
        let u=view.unit(tank).unwrap();
        lethal_focus(sim,&rules,&view,u,profiles.get(u.type_id).unwrap())
    };
    sim.entities_mut_for_test().health_mut_for_test(tank).unwrap().set_for_test(265);
    let now=sim.session().binary_frame();
    for foe in [a,close,b] {
        assert!(!danger(&sim));
        sim.entities_mut_for_test().attack_target_mut_for_test(foe).unwrap()
            .set_for_test(Some(TargetKind::Entity(tank)));
        assert!(!danger(&sim));
        sim.entities_mut_for_test().last_fire_frame_mut(foe).unwrap().set_for_test(i64::from(now));
    }
    assert!(danger(&sim));
    sim.entities_mut_for_test().rearm_timer_mut_for_test(b).unwrap().start(now as i32,50);
    assert!(!danger(&sim));
}


#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_wounded_guard_can_finish_a_raider_but_will_not_chase_or_ignore_return_fire() {
    use crate::sim::combat::TargetKind;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let car = sim.spawn_object("FV", "Americans", 41, 45, 0, rules).unwrap();
    let victim = sim.spawn_object("GAREFN", "Americans", 45, 45, 0, rules).unwrap();
    let foe = sim.spawn_object("E1", "Russians", 44, 45, 0, rules).unwrap();
    let owner = sim.interner().get("Americans").unwrap();
    let ps = Profiles::new(sim.interner(), rules);
    let responds = |sim:&Simulation| {
        let v = View::read(sim, rules, &ps, owner, true, true).unwrap();
        let u = v.unit(car).unwrap();
        cover_building(sim, rules, &v, &ps, &Orders::new(owner,1,10), u, ps.get(u.type_id).unwrap()).is_some()
    };
    sim.entities_mut_for_test().health_mut_for_test(car).unwrap().set_for_test(102);
    assert!(!responds(&sim));
    sim.entities_mut_for_test().attack_target_mut_for_test(foe).unwrap().set_for_test(Some(TargetKind::Entity(victim)));
    assert!(responds(&sim));
    sim.entities_mut_for_test().health_mut_for_test(car).unwrap().set_for_test(50);
    assert!(!responds(&sim));
    sim.entities_mut_for_test().health_mut_for_test(car).unwrap().set_for_test(102);
    sim.entities_mut_for_test().attack_target_mut_for_test(foe).unwrap().set_for_test(Some(TargetKind::Entity(car)));
    assert!(!responds(&sim));
}
