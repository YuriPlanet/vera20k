//! Conservative specialist micro and local base emergencies.
//!
//! These requests use the same tracked orders as the rest of AutoPlay. Native
//! combat, passenger-weapon selection and unit deployment own the mechanics.
//! This module decides *when* to ask, never writes game state directly.

use std::collections::{BTreeMap,BTreeSet};
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::brain::Outbox;
use crate::sim::control::observation::Observation;
use crate::sim::control::Goal;

use super::AssistBrain;
use super::orders::{issue_tracked, ordered_this_frame};
use super::squads::Role;
use super::tracked::TrackedKind;
use super::squared_distance;

const BASE_ALERT_RADIUS: i32 = 17;
const AIR_ALERT_RADIUS: i32 = 32;
const DEFENDER_REACH: i32 = 33;

/// Air threats enter the alarm perimeter before reaching the yard: a slow
/// bomber must be engaged on approach, not only after its first bomb lands.
fn alarm_radius(airborne: bool) -> i32 {
    if airborne { AIR_ALERT_RADIUS } else { BASE_ALERT_RADIUS }
}
const CARRIER_BOARD_RANGE: i32 = 4;
const CARRIER_RETRY: u64 = 90;
const SIEGE_DEPLOY_RANGE: i32 = 12;
const SIEGE_DANGER_RANGE: i32 = 4;
const SIEGE_LOCK_FRAMES: u64 = 300;
const MINE_CLEAR_STALL: u64 = 600;

/// One temporary mining-district defence loan. Enemy HP is not an actor's
/// receipt: another tank may have caused it. Observe this soldier's approach
/// or its own weapon cycle. A lease expires even if the danger remains.
#[derive(Debug,Clone,Copy)]
pub(super) struct MineClearanceLease {
    pub(super) target:u64,
    pub(super) until:u64,
    /// False when we merely observed an existing native shot from another
    /// owner. Never retire somebody else's Attack when the loan expires.
    owned_primary:bool,
    progress:u64,
    last_cell:(u16,u16),
    progress_cell:(u16,u16),
    best_distance:i32,
    rearm:Option<i32>,
    ammo:Option<i32>,
}
impl MineClearanceLease {
    fn new(now:u64,target:u64,cell:(u16,u16),enemy:(u16,u16),
        rearm:Option<i32>,ammo:Option<i32>,owned_primary:bool)->Self {
        Self{target,until:now.saturating_add(MINE_CLEAR_STALL),owned_primary,progress:now,
            last_cell:cell,progress_cell:cell,
            best_distance:super::advance::cell_distance(cell,enemy),rearm,ammo}
    }
    fn sample(&mut self,now:u64,cell:(u16,u16),enemy:(u16,u16),
        native_target:Option<u64>,rearm:Option<i32>,ammo:Option<i32>) {
        let distance=super::advance::cell_distance(cell,enemy);
        // Target movement and one-cell back-and-forth are not progress.
        let travelled=cell!=self.last_cell && distance<self.best_distance
            &&super::advance::cell_distance(cell,self.progress_cell)>=2;
        let fired=native_target==Some(self.target)
            &&(self.rearm.zip(rearm).is_some_and(|(old,new)|new>old)
                ||self.ammo.zip(ammo).is_some_and(|(old,new)|new<old));
        if travelled || fired {
            self.progress=now;
            self.until=now.saturating_add(MINE_CLEAR_STALL);
            self.progress_cell=cell;
        }
        self.best_distance=self.best_distance.min(distance);
        self.last_cell=cell;
        self.rearm=rearm;
        self.ammo=ammo;
    }
}

/// Whether the unit is a live airborne threat, regardless of whether a
/// mod listed it in VehicleTypes or AircraftTypes. A deployed helicopter is
/// on the ground; a balloon-hoverer is always aloft.
fn airborne(ty: &crate::rules::object_type::ObjectType, deployed: bool) -> bool {
    ty.category == ObjectCategory::Aircraft || ty.balloon_hover
        || (ty.jumpjet && !deployed)
}

/// Native Iron Curtain/Force Shield is a timer, not an unusually thick armor.
/// Shooting such a unit wastes the defense window. Mobile units directly in
/// its path retreat to a reachable safe cell and retry after the timer ends.
/// Only enemy states already exposed in the player's current vision are read.
pub(super) fn avoid_invulnerable_assault(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    let dangers: Vec<_> = obs.visible_enemy_entities()
        .filter(|enemy| obs.visible_enemy_invulnerable(enemy.entity_id))
        .filter(|enemy| obs.entity_type(rules,enemy.entity_id)
            .is_some_and(|ty| ty.category != ObjectCategory::Building))
        .filter(|enemy| brain.census.base_cell.is_some_and(|home|
            squared_distance(home, enemy.cell) <= 36 * 36)
            || brain.census.units.iter().any(|unit|
                unit.traits.combat && squared_distance(unit.cell,enemy.cell) <= 12 * 12))
        .collect();
    let mut issued = 0;
    for enemy in dangers {
        for unit in &brain.census.units {
            if issued >= 8 { return; }
            if !unit.controllable() || !unit.traits.combat || unit.in_service()
                || ordered_this_frame(out,unit.entity_id)
                || squared_distance(unit.cell,enemy.cell) > 12 * 12
                || super::orders::committed_garrison_entry(
                    &brain.tracked,rules,obs,unit.entity_id)
            { continue; }
            let Some(ty) = obs.entity_type(rules,unit.entity_id) else { continue; };
            // Offset along eight rays *away* from the invulnerable tank.
            // Do not retreat toward a second gun or a cell the unit cannot reach.
            // A retreat must actually leave the engagement perimeter. At
            // 12 cells, a soldier already touching the shielded tank could
            // only travel to distance 12-14, failing the >14 safety test and
            // receiving no move at all. Search farther rings instead; the
            // native reachability and known-gun safety gates still apply.
            let offsets = [(-20,0),(20,0),(0,-20),(0,20),
                (-16,-16),(-16,16),(16,-16),(16,16),
                (-24,0),(24,0),(0,-24),(0,24)];
            let safe = offsets.iter().filter_map(|(dx,dy)| {
                let x = u16::try_from(i32::from(unit.cell.0)+dx).ok()?;
                let y = u16::try_from(i32::from(unit.cell.1)+dy).ok()?;
                let cell=(x,y);
                (obs.is_cell_in_playfield(x,y)
                    && obs.can_reach(ty.movement_zone,unit.cell,cell)
                    && squared_distance(cell,enemy.cell) > 14 * 14
                    && !super::tactics::unsafe_post(rules,obs,unit.entity_id,cell))
                    .then_some(cell)
            }).min_by_key(|cell| (squared_distance(unit.cell,*cell),*cell));
            if let Some(safe)=safe
                && issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    unit.entity_id,TrackedKind::Avoid,None,Some(safe),
                    Goal::Move { cell: safe })
            {
                issued+=1;
            }
        }
    }
}

// A short response window is a planning estimate, never a promised ETA or
// proof of a kill. Keep actual ready output separate from approaching actors.
const CORE_RESPONSE_TICKS:u64=270;
const CORE_REVIEW_TICKS:u64=15;
const CORE_RELIEF_REACH:i32=24;
const CORE_RELIEF_PER_REVIEW:usize=4;
const CORE_RELIEF_CANDIDATES:usize=12;

fn core_output_gap(hp:Option<i32>,ready_output:u64)->bool {
    hp.is_some_and(|v|v>0 && ready_output<(v as u64).saturating_mul(1000))
}

/// Do not call a distant, merely reachable unit ready. At most one observed
/// approaching responder is credited as a pending approach; real ready fire
/// may still be added while that approach has not arrived.
fn core_relief_slot(gap:bool,ready:bool,pending:usize)->bool {
    gap&&(ready||pending==0)
}

/// Select exactly the same first N unique-key rows as a complete sort.
/// Do not sort a large tail that this bounded review cannot inspect.
fn retain_best<T,K:Ord>(rows:&mut Vec<T>,limit:usize,key:impl Fn(&T)->K){
    if rows.len()>limit{
        rows.select_nth_unstable_by_key(limit,&key);
        rows.truncate(limit);
    }
    rows.sort_unstable_by_key(key);
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_r5_bounded_core_selection_matches_full_sort(){
    let original:Vec<_>=(0..97).rev().map(|id|(id%7,id)).collect();
    for limit in [0,1,12,97,100]{
        let mut expected=original.clone();expected.sort_unstable();expected.truncate(limit);
        let mut selected=original.clone();retain_best(&mut selected,limit,|r|*r);
        assert_eq!(selected,expected);
    }
}

/// Supplemental local response inside the existing base-defence owner.
/// A native attack on a core contact is evidence of assignment; a proposal
/// is not a receipt. Do not introduce a second persistent actor ledger.
pub(super) fn reinforce_core(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    let now=obs.tick();
    if !obs.forces_enabled() || now%CORE_REVIEW_TICKS!=0 || !brain.board.core_at_risk(){return;}
    let core=brain.board.core_contacts().clone();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut contacts:Vec<_>=visible.iter().filter_map(|e|{
        let asset=*core.get(&e.entity_id)?;
        let cell=obs.observed_object_cell(asset)?;
        if !obs.owns_object(asset)||!obs.intelligence_contact(rules,e.entity_id)
            ||obs.attack_target(e.entity_id)!=Some(asset)
            ||obs.visible_enemy_invulnerable(e.entity_id){return None;}
        let health=brain.census.unit(asset).map_or(1000,|u|u.health_permille);
        Some((health,e.entity_id,asset,cell,*e))
    }).collect();
    contacts.sort_unstable_by_key(|r|(r.0,r.1,r.2));
    if contacts.is_empty(){return;}
    let cover_actors:BTreeSet<_>=brain.cover_detail.values().map(|(id,_,_)|*id).collect();

    // Count each native actor once, for its one actual target. Fixed guns
    // are included when their observed target is ready; a moving tank is not.
    let mut fire=BTreeMap::<u64,u64>::new();
    let mut pending=BTreeMap::<u64,usize>::new();
    for own in obs.own_entities() {
        let id=own.entity_id;
        let Some(target)=obs.attack_target(id).filter(|t|core.contains_key(t)) else{continue;};
        if obs.owned_by_hand(id)||obs.out_of_ammo(id)
            ||!obs.can_contribute_attack(rules,id,target){continue;}
        if obs.engage(rules,id,target)==crate::sim::control::observation::Engage::Ready {
            let estimate=obs.fire_estimate(rules,id,target);
            let credit=response_credit(estimate,CORE_RESPONSE_TICKS,true);
            let sum=fire.entry(target).or_default();*sum=sum.saturating_add(credit);
        }else if obs.destination(id).is_some()
            &&obs.observed_object_cell(target).is_some_and(|at|
                super::advance::cell_distance(own.cell,at)<=CORE_RELIEF_REACH){
            *pending.entry(target).or_default()+=1;
        }
    }
    let mut proposed=0;
    for (_,target,asset,home,e) in contacts {
        if proposed>=CORE_RELIEF_PER_REVIEW{break;}
        let ready_output=fire.get(&target).copied().unwrap_or(0);
        let approaching=pending.get(&target).copied().unwrap_or(0);
        let hp=obs.health(target);
        let gap=core_output_gap(hp,ready_output);
        if now%600==0 {
            log::info!("auto play: ap020_core_demand tick={now} asset={asset} threat={target} hp={hp:?} ready_output={ready_output} pending={approaching} gap={gap}");
        }
        if !gap{continue;}
        // Rank cheaply before any route/safety query. The local garrison and
        // uncommitted nearby units are eligible, not the all-map attack force.
        let mut candidates:Vec<_>=brain.census.units.iter().copied().filter(|u|{
            let id=u.entity_id;
            super::advance::cell_distance(u.cell,e.cell)<=CORE_RELIEF_REACH
                &&super::advance::cell_distance(u.cell,home)<=CORE_RELIEF_REACH
                &&brain.census.available(u)&&u.controllable()&&u.traits.combat
                &&obs.attack_target(id).is_none_or(|old|
                    old!=target
                    &&super::advance::cell_distance(u.cell,home)<=BASE_ALERT_RADIUS
                    &&obs.engage(rules,id,old)!=crate::sim::control::observation::Engage::Ready
                    &&obs.engage(rules,id,target)==crate::sim::control::observation::Engage::Ready)
                &&!u.traits.scout&&!u.traits.suicide&&!u.traits.captures
                &&!u.traits.irreplaceable&&!u.traits.yard_maker&&!u.traits.harvester
                &&!u.in_service()&&!obs.owned_by_hand(id)
                &&!brain.census.exclusive.contains(&id)
                &&brain.tracked.tasks.get(id).is_none()
                &&!brain.tracked.held(now,id)
                &&!brain.joint_ops.reserves(id)&&!brain.asset_guards.contains_key(&id)
                &&!brain.specialist_shuttles.contains_key(&id)
                &&!brain.specialist_shuttles.values().any(|trip|trip.has_passenger(id))
                &&!brain.crate_claims.contains_key(&id)&&!brain.crate_returns.contains_key(&id)
                &&!cover_actors.contains(&id)
                &&!brain.mine_clearance.get(&id).is_some_and(|lease|now<lease.until)
                &&!super::super_ops::owns_strike_actor(brain,id)
                &&!super::advance::charge_member(brain,now,id)
                &&!super::advance::siege_member(brain,now,id)
                &&!brain.safety.reserved(rules,obs,u)
                &&!ordered_this_frame(out,id)
                &&!obs.out_of_ammo(id)
                // Do not divert a travelling remote front. A genuinely local
                // departure may still be borrowed before its next attack.
                &&(super::advance::cell_distance(u.cell,home)<=BASE_ALERT_RADIUS
                    ||(obs.destination(id).is_none()
                        &&super::advance::ordinary::assigned_target(brain,id).is_none()))
        }).filter_map(|u|{
            let id=u.entity_id;
            if !obs.can_hurt(rules,id,target)||!obs.can_engage(rules,id,target)
                ||protect_controlled_friend(brain,rules,obs,id,target){return None;}
            let ready=obs.engage(rules,id,target)==crate::sim::control::observation::Engage::Ready;
            if !core_relief_slot(gap,ready,approaching){return None;}
            Some((!ready,super::advance::cell_distance(u.cell,e.cell),
                std::cmp::Reverse(u.health_permille),id,u))
        }).collect();
        retain_best(&mut candidates,CORE_RELIEF_CANDIDATES,|r|(r.0,r.1,r.2,r.3));
        for (approach,_,_,id,u) in candidates {
            if approach {
                // A target's occupied building cell is not a path witness.
                // Leave fixed-gun assault to existing standoff/siege owners.
                if !obs.has_zone_grid()||!obs.entity_type(rules,target).is_some_and(|ty|
                    ty.category!=ObjectCategory::Building)
                    ||!super::orders::reachable(rules,obs,id,e.cell)
                    ||super::tactics::lethal_approach(rules,obs,id,u.cell,e.cell).is_some()
                {continue;}
            }
            let post=if approach{e.cell}else{u.cell};
            if !brain.safety.known_control_leg(rules,obs,id,u.cell,post,false)
                ||!super::safety::safe_attack_leg(rules,obs,&u,post,&visible)
                ||(super::tactics::unfavourable_direct_trade(rules,obs,id,target)
                    &&!super::tactics::supported_direct_trade(&brain.census,rules,obs,id,target,u.cell))
            {continue;}
            if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                id,TrackedKind::Engage,Some(target),Some(e.cell),Goal::Attack{target}) {
                proposed+=1;
                // This remains a proposal: final safety/Tracker reconciliation
                // and L2 own acceptance. Do not add it to ready fire.
                log::info!("auto play: ap020_core_relief tick={now} actor={id} asset={asset} threat={target} approach={approach} proposed=true");
                break;
            }
        }
    }
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_r3_core_credit_is_not_an_approach_receipt(){
    assert!(!core_output_gap(None,0));
    assert!(!core_output_gap(Some(0),0));
    assert!(core_output_gap(Some(100),99_999));
    assert!(!core_output_gap(Some(100),100_000));
    assert!(core_relief_slot(true,true,3));
    assert!(core_relief_slot(true,false,0));
    assert!(!core_relief_slot(true,false,1));
    assert!(!core_relief_slot(false,true,0));
}

/// Highest priority local response, without pulling the remote attack squad
/// away from its objective. Defenders choose a visible target that actually
/// threatens a yard, mine or harvester; they do not shoot neutral property.
pub(super) fn protect_base(brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox) {
    let mut sites: Vec<(u16, u16)> = brain.census.yard_cells.iter()
        .chain(brain.census.refinery_cells.iter()).copied().collect();
    let core=brain.board.core_contacts().clone();
    if !core.is_empty(){
        sites.extend(core.values().filter_map(|id|obs.observed_object_cell(*id)));
        sites.sort_unstable();sites.dedup();
    }
    // A foreign-side mobile yard is 3,000 credits' worth of future technology.
    // Treat it as a temporary protected base asset on the entire trip home,
    // including when it was found outside any existing base perimeter.
    sites.extend(brain.census.units.iter().filter_map(|unit| {
        if !unit.traits.yard_maker || !unit.controllable() { return None; }
        let ty = obs.object_type(rules,unit.type_id)?;
        let yard = rules.object(ty.deploys_into.as_deref()?)?;
        (brain.census.yards == 0 || super::build::foreign_yard(rules,obs,yard)
            ||(super::p3_asset_enabled()&&super::asset_recovery::recovering(brain,unit.entity_id)))
            .then_some(unit.cell)
    }));
    let miners: Vec<_> = brain.census.units.iter().filter(|u| u.traits.harvester).map(|u| u.cell).collect();
    if sites.is_empty() && miners.is_empty() { return; }
    let visible_buildings: std::collections::BTreeSet<_> = obs.visible_enemy_entities()
        .filter(|e| obs.object_type(rules,e.type_id).is_some_and(|ty| ty.category == ObjectCategory::Building))
        .map(|e| e.entity_id).collect();
    let threats: Vec<_> = obs.visible_enemy_entities()
        .filter(|enemy| core.contains_key(&enemy.entity_id) || obs.entity_type(rules, enemy.entity_id)
            .is_some_and(|ty| (ty.category != ObjectCategory::Building
                && super::convergence::mobile_threat(rules,obs,enemy))
                || ((0..8).any(|slot| ty.weapon_at(slot).is_some())
                    && obs.attack_target(enemy.entity_id).is_some())))
        .filter(|enemy| core.contains_key(&enemy.entity_id) || sites.iter().any(|site| {
            let air = obs.entity_type(rules, enemy.entity_id).is_some_and(|ty|
                airborne(ty,obs.is_deployed(enemy.entity_id)));
            // A mind-controller creeping toward the yard is an emergency
            // before it enters ordinary tank weapon range; once it has stolen
            // a defender, the stolen tank is a threat of its own.
            let psychic = obs.entity_type(rules, enemy.entity_id).is_some_and(|ty|
                super::tactics::mind_control_reach(rules, ty).is_some());
            let urgent = obs.entity_type(rules, enemy.entity_id).is_some_and(|ty|
                super::tactics::emergency_threat_score(rules,ty) >= 900);
            let radius = if psychic || urgent { alarm_radius(air).max(28) }
                else { alarm_radius(air) };
            squared_distance(*site, enemy.cell) <= radius * radius
        }) || brain.census.units.iter().any(|miner| miner.traits.harvester
                && squared_distance(miner.cell, enemy.cell) <= 8 * 8))
        .collect();
    if threats.is_empty() { return; }
    let defenders = brain.squads.squad(Role::Defend)
        .map(|s| s.members.clone()).unwrap_or_default();
    let attackers = brain.squads.squad(Role::Attack)
        .map(|s| s.members.clone()).unwrap_or_default();
    let mut issued = 0;
    for defender in &brain.census.units {
        if issued >= 5 { break; }
        // Base emergencies can also borrow an idle *local* mobile not assigned
        // to the attacking fist. This is especially important against air:
        // the Defense role may contain only anti-ground units.
        let local = sites.iter().any(|site|
            squared_distance(*site, defender.cell) <= 17 * 17)
            || miners.iter().any(|site| squared_distance(*site,defender.cell) <= 12*12);
        let guard_site=brain.asset_guards.get(&defender.entity_id).copied();
        let guard_cell=guard_site.and_then(|id|brain.asset_guard_alerts.get(&id))
            .map(|(_,_,_,cell)|*cell);
        let in_guard_district=|enemy:&crate::sim::control::observation::EnemyEntity|{
            guard_site.is_none_or(|asset|obs.attack_target(enemy.entity_id)==Some(asset)
                ||guard_cell.is_some_and(|at|squared_distance(at,enemy.cell)<=18*18))
        };
        let shared_local=guard_site.is_some()&&local
            &&threats.iter().any(|enemy|in_guard_district(enemy)
                &&obs.can_hurt(rules,defender.entity_id,enemy.entity_id)
                &&obs.engage(rules,defender.entity_id,enemy.entity_id)
                    ==crate::sim::control::observation::Engage::Ready);
        let local_reserve = !attackers.contains(&defender.entity_id)
            && local && obs.attack_target(defender.entity_id).is_none();
        // A soldier assigned to Attack but still standing *inside* the base
        // cannot watch a harvester or yard get destroyed. A real nearby raid
        // temporarily outranks its stale push role; never recall the remote
        // attacking fist or overwrite an ongoing firefight.
        let emergency_loan = attackers.contains(&defender.entity_id)
            && local && obs.attack_target(defender.entity_id).is_none()
            && threats.iter().any(|enemy| miners.iter().any(|site| squared_distance(*site,enemy.cell) <= 10*10)
                || sites.iter().any(|site| {
                let air = obs.entity_type(rules, enemy.entity_id).is_some_and(|ty|
                    airborne(ty,obs.is_deployed(enemy.entity_id)));
                squared_distance(*site, enemy.cell) <= alarm_radius(air).pow(2)
            }));
        // Anti-air must interrupt even an already fighting base garrison when
        // a bomber approaches; ground-only fighters are not diverted to sky.
        let air_emergency = local && threats.iter().any(|enemy| {
            obs.entity_type(rules,enemy.entity_id).is_some_and(|ty|
                airborne(ty,obs.is_deployed(enemy.entity_id)))
                && obs.can_engage(rules, defender.entity_id, enemy.entity_id)
                && obs.can_hurt(rules, defender.entity_id, enemy.entity_id)
        });
        let critical_emergency = local && threats.iter().any(|enemy| {
            !obs.visible_enemy_invulnerable(enemy.entity_id)
                && obs.entity_type(rules,enemy.entity_id).is_some_and(|ty|
                    super::tactics::emergency_threat_score(rules,ty) >= 900)
                && obs.can_engage(rules, defender.entity_id, enemy.entity_id)
                && obs.can_hurt(rules, defender.entity_id, enemy.entity_id)
        });
        // A local compatible gun may protect a directly threatened sole
        // core without borrowing a remote or unready unit for the new branch.
        let core_emergency=local&&threats.iter().any(|e|core.contains_key(&e.entity_id)
            && !obs.visible_enemy_invulnerable(e.entity_id)
            && obs.can_hurt(rules,defender.entity_id,e.entity_id)
            && obs.engage(rules,defender.entity_id,e.entity_id)==crate::sim::control::observation::Engage::Ready);
        let local_contact = local && brain.census.main_available(defender) && obs.attack_target(defender.entity_id).is_some_and(|id|
            visible_buildings.contains(&id))
            && threats.iter().any(|e| super::convergence::mobile_threat(rules,obs,e)
                && obs.engage(rules,defender.entity_id,e.entity_id) == crate::sim::control::observation::Engage::Ready
                && obs.can_hurt(rules,defender.entity_id,e.entity_id));
        if !(defenders.contains(&defender.entity_id) || local_reserve
            || emergency_loan || air_emergency || critical_emergency || local_contact
            || core_emergency || shared_local)
            || !defender.controllable()
            ||super::super_ops::owns_strike_actor(brain,defender.entity_id)
            ||guard_site.is_some()&&!local
            ||brain.census.exclusive.contains(&defender.entity_id)&&guard_site.is_none()
            || brain.cover_detail.values().any(|(id,_,_)|*id==defender.entity_id)
            || brain.mine_clearance.get(&defender.entity_id).is_some_and(|lease|obs.tick()<lease.until)
            || defender.in_service() || !defender.traits.combat
            || brain.safety.reserved(rules,obs,defender)
            || ordered_this_frame(out, defender.entity_id)
            || (brain.tracked.held(obs.tick(), defender.entity_id)
                && !emergency_loan && !air_emergency && !critical_emergency && !local_contact
                && !core_emergency && !(local && obs.attack_target(defender.entity_id).is_none()))
        { continue; }
        let core_only=core_emergency&&!(defenders.contains(&defender.entity_id)||local_reserve
            ||emergency_loan||air_emergency||critical_emergency||local_contact||shared_local);
        let core_only=core_only || core_emergency&&brain.tracked.held(obs.tick(),defender.entity_id)
            &&!emergency_loan&&!air_emergency&&!critical_emergency&&!local_contact
            &&!(local&&obs.attack_target(defender.entity_id).is_none());
        let target = threats.iter()
            .filter(|enemy| !core_only || (core.contains_key(&enemy.entity_id)
                &&obs.engage(rules,defender.entity_id,enemy.entity_id)==crate::sim::control::observation::Engage::Ready))
            .filter(|enemy|in_guard_district(enemy))
            .filter(|enemy| squared_distance(defender.cell, enemy.cell)
                <= DEFENDER_REACH * DEFENDER_REACH)
            .filter(|enemy| !local_contact || (super::convergence::mobile_threat(rules,obs,enemy)
                && obs.engage(rules,defender.entity_id,enemy.entity_id) == crate::sim::control::observation::Engage::Ready))
            .filter(|enemy| !obs.visible_enemy_invulnerable(enemy.entity_id)
                && !protect_controlled_friend(brain,rules,obs,defender.entity_id,enemy.entity_id)
                && obs.can_engage(rules, defender.entity_id, enemy.entity_id)
                && obs.can_hurt(rules, defender.entity_id, enemy.entity_id))
            .filter(|enemy|{
                let Some(theirs)=obs.object_type(rules,enemy.type_id) else{return false;};
                let id=defender.entity_id;
                let ready=obs.engage(rules,id,enemy.entity_id)
                    ==crate::sim::control::observation::Engage::Ready;
                if let Some(control)=super::tactics::actor_control_reach(rules,obs,enemy.entity_id) {
                    if !super::tactics::psychic_immune(rules,obs,id) {
                        return ready && super::advance::cell_distance(defender.cell,enemy.cell)>control+1;
                    }
                }
                if super::tactics::anti_infantry_standoff(rules,theirs) {
                    return ready || obs.object_type(rules,defender.type_id).is_some_and(|ours|
                        super::tactics::personnel_resistant(rules,theirs,ours))
                        && super::orders::reachable(rules,obs,id,enemy.cell)
                        && super::tactics::lethal_approach(rules,obs,id,defender.cell,enemy.cell).is_none();
                }
                true
            })
            .filter(|enemy|{
                // The distant mining district must not recruit a lone tank
                // through a dangerous or disconnected route. The bounded
                // clearance detail above owns coordinated pursuit.
                let remote_mine=brain.mine_incidents.contains_key(&enemy.entity_id)
                    && sites.iter().all(|site|squared_distance(*site,enemy.cell)>18*18);
                !remote_mine || obs.engage(rules,defender.entity_id,enemy.entity_id)
                    ==crate::sim::control::observation::Engage::Ready
            })
            .min_by_key(|enemy| {
                // Attacks directly aimed at income assets take precedence.
                let attacks_asset = obs.attack_target(enemy.entity_id).is_some_and(|id|
                    brain.census.units.iter().any(|unit|
                        unit.entity_id == id && unit.traits.harvester)
                    || obs.own_entities().any(|own|
                        own.entity_id == id && sites.contains(&own.cell)));
                let parasite_weapon = obs.entity_type(rules, enemy.entity_id).is_some_and(|ty| {
                    (0..8).filter_map(|slot| ty.weapon_at(slot))
                        .filter_map(|name| rules.weapon(name))
                        .filter_map(|weapon| weapon.warhead.as_deref())
                        .filter_map(|name| rules.warhead(name))
                        .any(|warhead| warhead.parasite)
                });
                let (airborne, controller, urgency) = obs.entity_type(rules, enemy.entity_id)
                    .map(|ty| (airborne(ty,obs.is_deployed(enemy.entity_id)),
                        super::tactics::mind_control_reach(rules, ty).is_some(),
                        super::tactics::emergency_threat_score(rules,ty)))
                    .unwrap_or((false, false, 0));
                (!core.contains_key(&enemy.entity_id), -urgency, !attacks_asset, !airborne, !controller, !parasite_weapon,
                    sites.iter().chain(miners.iter()).map(|site| squared_distance(*site,enemy.cell))
                        .min().unwrap_or(i32::MAX),enemy.entity_id)
            });
        let Some(target) = target else { continue; };
        let id=defender.entity_id;
        if obs.attack_target(id)==Some(target.entity_id){continue;}
        // Core-to-core and ordinary-to-ordinary ties must not reset a good
        // native firing cycle. New direct emergencies may still replace it.
        if let Some(old)=obs.attack_target(id) {
            let priority=|enemy:u64| {
                if core.contains_key(&enemy){0}
                else if obs.attack_target(enemy)==Some(id)
                    ||obs.attack_target(enemy).is_some_and(|asset|
                        brain.census.units.iter().any(|u|u.entity_id==asset
                            &&(u.traits.yard||u.traits.refinery||u.traits.harvester)))
                    ||obs.entity_type(rules,enemy).is_some_and(|ty|
                        super::tactics::emergency_threat_score(rules,ty)>=900
                            ||airborne(ty,obs.is_deployed(enemy))){1}
                else{2}
            };
            let emergency=priority(target.entity_id)<priority(old)
                &&obs.engage(rules,id,target.entity_id)==crate::sim::control::observation::Engage::Ready;
            if super::tactics::keep_ready_contact(rules,obs,id,target.entity_id,emergency){continue;}
        }
        if issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
            defender.entity_id, TrackedKind::Engage, Some(target.entity_id), Some(target.cell),
            Goal::Attack { target: target.entity_id }) { issued += 1; }
    }
}

/// A recently controlled friendly is still a recoverable asset. Prefer an
/// observed controller and a feasible, actual damaging weapon. No attempt
/// is recorded for an unseen or unreachable controller.
const LIBERATION_WINDOW:u64=210;
const LIBERATION_RETRY:u64=450;

// Independent opt-in experiment. Absence preserves the old counter policy.

#[derive(Default)]
struct CounterRouteSample{
    memory_blocked:usize,
    prefix_blocked:usize,
    self_post:usize,
    pointer_mismatch:usize,
    native_attack:usize,
    native_move:usize,
    proposals:usize,
}

fn counter_native_matches(goal:Goal,mission:Option<crate::sim::mission::MissionType>,
    attack:Option<u64>,destination:Option<(u16,u16)>)->bool{
    use crate::sim::mission::MissionType;
    match goal{
        Goal::Attack{target}=>mission==Some(MissionType::Attack)&&attack==Some(target),
        Goal::Move{cell}=>mission==Some(MissionType::Move)&&destination==Some(cell),
        _=>false,
    }
}

// Review the currently observed prefix only for a continuing native
// mission. This is not a route prediction and never admits a forbidden leg.
fn counter_prefix_safe(from:(u16,u16),route:&[(u16,u16)],
    mut allowed:impl FnMut((u16,u16),(u16,u16))->bool)->bool{
    let mut last=from;
    for &next in route{
        if next==last{continue;}
        if !allowed(last,next){return false;}
        last=next;
    }
    true
}

fn counter_route_allowed(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    actor:u64,from:(u16,u16),post:(u16,u16),continuing:bool,
    enabled:bool,immune:bool,audit:&mut CounterRouteSample)->bool{
    if !enabled||immune{return true;}
    if !brain.safety.known_control_leg(rules,obs,actor,from,post,false){
        audit.memory_blocked+=1;
        return false;
    }
    if continuing && !counter_prefix_safe(from,&obs.own_route_prefix(actor),|a,b|
        brain.safety.known_control_leg(rules,obs,actor,a,b,false)){
        audit.prefix_blocked+=1;
        return false;
    }
    true
}

/// Bounded work per review, not a permanent cap on eligible controllers.
/// Both rescue and prevention contacts rotate through their priority group.
fn controller_review_batch(targets:&mut [(bool,i32,u64)],round:u64)->Vec<(bool,i32,u64)> {
    let split=targets.iter().take_while(|(ordinary,_,_)|!*ordinary).count();
    let (rescue,other)=targets.split_at_mut(split);
    let rescue_quota=if other.is_empty(){12}else{8};
    let n=rescue.len().min(rescue_quota);
    let m=other.len().min(12-n);
    let n=n+(12-n-m).min(rescue.len()-n);
    let rescue_len=rescue.len();
    let other_len=other.len();
    if rescue_len>0 {rescue.rotate_left((round as usize).wrapping_mul(n)%rescue_len);}
    if other_len>0 {other.rotate_left((round as usize).wrapping_mul(m)%other_len);}
    rescue.iter().take(n).chain(other.iter().take(m)).copied().collect()
}

/// Planning credit only, never evidence of a successful hit or rescue.
/// Approaching guns are reservations, not actual available fire.
fn response_credit(fire:crate::rules::combat_capability::FireEstimate,
    horizon:u64,ready:bool)->u64
{
    if fire.uncertain {return 0;}
    let credit=fire.output90_milli.saturating_mul(horizon)/90;
    if ready {credit}else{0}
}

fn open_liberation_window(windows:&mut std::collections::BTreeMap<u64,(u64,u64)>,
    victim:u64,controller:u64,now:u64) {
    windows.entry(victim).or_insert((controller,now.saturating_add(LIBERATION_WINDOW)));
}

pub(super) fn attempt_liberation(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    use crate::sim::control::observation::Engage;
    use super::advance::cell_distance;
    let now=obs.tick();
    if now%15!=0{return;}
    let route_mode=super::p3_counter_route_setting();
    let route_enabled=route_mode==Some(true);
    let mut route_audit=CounterRouteSample::default();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let pairs:Vec<_>=visible.iter().filter_map(|victim|
        obs.visible_liberation_target(victim.entity_id).map(|controller|(victim.entity_id,controller)))
        .collect();
    let pair_set:std::collections::BTreeSet<_>=pairs.iter().copied().collect();
    let controllers:std::collections::BTreeSet<_>=pairs.iter().map(|(_,id)|*id).collect();
    let expired:Vec<_>=brain.liberation_window.iter().filter(|(victim,(controller,end))|
        now>=*end||!pair_set.contains(&(**victim,*controller)))
        .map(|(id,_)|*id).collect();
    for victim in expired {
        brain.liberation_window.remove(&victim);
        if obs.owns_object(victim) {
            log::info!("auto play: v62_liberation_recovered tick={now} victim={victim}");
        }
        brain.liberation_retry.insert(victim,now.saturating_add(LIBERATION_RETRY));
    }
    brain.liberation_retry.retain(|_,end|now<*end);
    for &(victim,controller) in &pairs {
        if !brain.liberation_retry.contains_key(&victim)
            && !brain.liberation_window.contains_key(&victim) {
            open_liberation_window(&mut brain.liberation_window,victim,controller,now);
            log::info!("auto play: stable_u3_liberation_observed tick={now} victim={victim} controller={controller}");
        }
    }
    // A controller must be answered before it acquires the first victim.
    // Keep existing rescues first, then only controllers threatening a
    // currently present ground force. Share the original four-order budget.
    let vulnerable=std::cell::OnceCell::new();
    let mut targets:Vec<(bool,i32,u64)>=visible.iter().filter_map(|e|{
        let rescue=controllers.contains(&e.entity_id)
            ||brain.safety.recent_control_response(e.entity_id,now);
        let reach=super::tactics::actor_control_reach(rules,obs,e.entity_id)?;
        if obs.object_type(rules,e.type_id).is_some_and(|ty|ty.category==ObjectCategory::Building)
            &&!obs.visible_enemy_building_operational(rules,e.entity_id){return None;}
        let leased=brain.tracked.tasks.pending_at(super::tasks::JobKind::Counter,e.entity_id)>0;
        let near=vulnerable.get_or_init(||brain.census.units.iter()
            .filter(|u|u.controllable()&&!u.in_service()
                &&(super::census::ground_combatant(rules,obs,u)
                    ||super::naval::sea_unit(brain,rules,obs,u))
                &&!super::tactics::psychic_immune(rules,obs,u.entity_id))
            .map(|u|u.cell).collect::<Vec<_>>())
            .iter().map(|cell|cell_distance(*cell,e.cell)).min();
        (rescue||leased||near.is_some_and(|d|d<=reach.saturating_add(12)))
            .then_some((!rescue,near.unwrap_or(i32::MAX),e.entity_id))
    }).collect();
    targets.sort_unstable();
    if targets.is_empty(){return;}
    let targets=controller_review_batch(&mut targets,now/15);
    let mut used=std::collections::BTreeSet::new();
    let mut issued=0;
    for (_,_,target) in targets {
        let Some(enemy)=visible.iter().find(|e|e.entity_id==target) else {continue;};
        let Some(ty)=obs.object_type(rules,enemy.type_id) else {continue;};
        if obs.visible_enemy_invulnerable(target){continue;}
        let victims:Vec<_>=pairs.iter().filter_map(|(victim,controller)|
            (*controller==target).then_some(*victim)).collect();
        // Existing assault reservations are not evidence of enough
        // actual counter-fire. Respect their members, but fill the gap.
        // Victim-protection cooldown prevents indefinite immunity from
        // our own target selector, not attacks on the visible controller.
        let mut candidates=Vec::new();
        for u in brain.census.units.iter().filter(|u|
            (brain.census.available(u)||brain.tracked.tasks.get(u.entity_id).is_some_and(|j|
                j.kind==super::tasks::JobKind::Counter&&j.target==Some(target)))
            && u.controllable()&&!u.in_service()
            && !obs.own_repair_service(rules,u.entity_id)
            && !brain.safety.reserved(rules,obs,u)
            && (u.health_permille>=700 || (u.health_permille>=450
                && obs.engage(rules,u.entity_id,target)==Engage::Ready))
            && !u.traits.irreplaceable
            && (!u.traits.scout || (super::tactics::psychic_immune(rules,obs,u.entity_id)
                && cell_distance(u.cell,enemy.cell)<=6
                && obs.destination(u.entity_id).is_none()))
            && !used.contains(&u.entity_id)
            && !brain.tracked.held(now,u.entity_id)
            && brain.tracked.tasks.get(u.entity_id).is_none_or(|j|
                j.kind==super::tasks::JobKind::Counter&&j.target==Some(target))
            && brain.specialist_risk_after.get(&(u.entity_id,target)).is_none_or(|end|now>=*end)
            && !brain.cover_detail.values().any(|(id,_,_)|*id==u.entity_id)
            && !brain.joint_ops.reserves(u.entity_id)
            && !brain.census.factory_handoffs.contains_key(&u.entity_id)
            && !super::advance::siege_member(brain,now,u.entity_id)
            && !brain.mine_clearance.contains_key(&u.entity_id)
            && !obs.out_of_ammo(u.entity_id)
            && (cell_distance(u.cell,enemy.cell)<=24
                || obs.engage(rules,u.entity_id,target)==Engage::Ready)
            && (!super::advance::ordinary::committed_elsewhere(brain,u.entity_id,enemy.cell)
                || obs.attack_target(target)==Some(u.entity_id)
                || obs.engage(rules,u.entity_id,target)==Engage::Ready)
            && obs.can_contribute_attack(rules,u.entity_id,target)
            && super::orders::admits(rules,obs,u.entity_id,&Goal::Attack{target})) {
            let id=u.entity_id;
            let Some(ours)=obs.object_type(rules,u.type_id) else {continue;};
            let airborne=super::siege_counter::combat_air_actor(rules,obs,id);
            let immune=super::tactics::psychic_immune(rules,obs,id);
            let psychic=super::tactics::actor_control_reach(rules,obs,target).unwrap_or(0);
            let range=super::tactics::actual_threat_reach(rules,obs,id,target);
            let enemy_range=super::tactics::actual_threat_reach(rules,obs,target,id);
            let ready=obs.engage(rules,id,target)==Engage::Ready;
            // Do not feed another victim to the same controller.
            if !immune&&!airborne&&psychic>0&&cell_distance(u.cell,enemy.cell)<=psychic+1 {continue;}
            // Never claim a non-damaging controller/parasite as a direct
            // rescue gun merely because its native weapon can engage.
            let fire=obs.known_direct_counter_fire(rules,id,target);
            if fire.uncertain||fire.output90_milli==0{continue;}
            if obs.attack_target(id).is_some_and(|old|old!=target && !victims.contains(&old)
                && obs.engage(rules,id,old)==Engage::Ready
                && obs.attack_target(old)==Some(id)) {continue;}
            if airborne {
                if super::siege_counter::air_attack_safe(rules,obs,id,target) {
                    candidates.push((!ready,cell_distance(u.cell,enemy.cell),id,enemy.cell,Goal::Attack{target}));
                }
                continue;
            }
            let guns=super::safety::envelopes(rules,obs,id,&visible,true);
            if ready {
                let continuing=route_enabled && counter_native_matches(Goal::Attack{target},u.mission.known(),
                    obs.attack_target(id),obs.destination(id));
                if !counter_route_allowed(brain,rules,obs,id,u.cell,u.cell,continuing,
                    route_enabled,immune,&mut route_audit){continue;}
                if !super::safety::firing_here(rules,obs,u,target)
                    && !super::tactics::favourable_ready_trade(rules,obs,id,target,u.cell,
                        brain.census.units.iter().filter(|v|v.controllable()&&!v.in_service()
                            &&v.traits.combat&&cell_distance(v.cell,u.cell)<=12).map(|v|v.entity_id))
                    {continue;}
                candidates.push((!ready,cell_distance(u.cell,enemy.cell),id,u.cell,Goal::Attack{target}));
                continue;
            }
            if immune && enemy_range==0 && !obs.is_deployed(id)
                && (if ty.category==ObjectCategory::Building {
                    super::orders::building_approachable(obs,ours.movement_zone,u.cell,enemy.cell)
                }else{super::orders::reachable(rules,obs,id,enemy.cell)})
                && super::safety::safe_leg(&guns,u.cell,enemy.cell,false) {
                candidates.push((true,cell_distance(u.cell,enemy.cell),id,enemy.cell,Goal::Attack{target}));
                continue;
            }
            if obs.is_deployed(id)||u.traits.aircraft||range<=enemy_range.max(if immune{0}else{psychic})+1 {
                continue;
            }
            // Select an actual walkable firing position, not a Move into
            // the controller's cell. Recheck safety and range every sample.
            let r=(range-1).clamp(2,24);
            let mut post=brain.tracked.tasks.get(id).filter(|j|
                j.kind==super::tasks::JobKind::Counter&&j.target==Some(target))
                .and_then(|j|j.cell).filter(|cell|
                    cell_distance(*cell,enemy.cell)<=r
                    &&(immune||cell_distance(*cell,enemy.cell)>psychic+1)
                    &&super::orders::reachable(rules,obs,id,*cell)
                    &&super::safety::safe_leg(&guns,u.cell,*cell,false))
                .filter(|cell|{
                    if route_enabled && *cell==u.cell{
                        route_audit.self_post+=1;
                        return false;
                    }
                    let continuing=route_enabled && counter_native_matches(Goal::Move{cell:*cell},
                        u.mission.known(),obs.attack_target(id),obs.destination(id));
                    counter_route_allowed(brain,rules,obs,id,u.cell,*cell,continuing,
                        route_enabled,immune,&mut route_audit)
                })
                .map(|cell|(cell_distance(u.cell,cell),cell));
            for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),
                (r*2/3,r*2/3),(-r*2/3,r*2/3),(r*2/3,-r*2/3),(-r*2/3,-r*2/3)] {
                if post.is_some_and(|(_,cell)|{
                    obs.destination(id)==Some(cell)
                        &&(!route_enabled||counter_native_matches(Goal::Move{cell},
                            u.mission.known(),obs.attack_target(id),obs.destination(id)))
                }){break;}
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(enemy.cell.0)+dx),
                    u16::try_from(i32::from(enemy.cell.1)+dy)) else {continue;};
                let cell=(x,y);
                if !obs.is_cell_in_playfield(x,y) || !obs.is_ground_walkable(x,y)
                    || !super::orders::reachable(rules,obs,id,cell)
                    || !super::safety::safe_leg(&guns,u.cell,cell,false)
                    || (!immune && cell_distance(cell,enemy.cell)<=psychic+1) {continue;}
                if route_enabled && cell==u.cell{
                    route_audit.self_post+=1;
                    continue;
                }
                let continuing=route_enabled && counter_native_matches(Goal::Move{cell},u.mission.known(),
                    obs.attack_target(id),obs.destination(id));
                if !counter_route_allowed(brain,rules,obs,id,u.cell,cell,continuing,
                    route_enabled,immune,&mut route_audit){continue;}
                let score=(cell_distance(u.cell,cell),cell);
                if post.is_none_or(|old|score<old){post=Some(score);}
            }
            if let Some((distance,cell))=post {
                candidates.push((true,distance,id,cell,Goal::Move{cell}));
            }
        }
        // The nearest hull is not necessarily the best counter. Prefer
        // real ready fire and preserve an already working responder.
        candidates.sort_by_cached_key(|(approach,distance,id,_,goal)|(
            *approach,
            !brain.tracked.tasks.get(*id).is_some_and(|j|
                j.kind==super::tasks::JobKind::Counter&&j.target==Some(target)),
            !matches!(goal,Goal::Attack{target:t} if obs.attack_target(*id)==Some(*t)),
            !super::tactics::psychic_immune(rules,obs,*id),
            super::tactics::shots_to_finish(rules,obs,*id,target),
            *distance,*id));
        let required=obs.health(target).unwrap_or(1).max(1) as u64*1000;
        let horizon=super::advance::controller_response_horizon(rules,obs,target);
        let mut credited=0u64;
        let mut approaching=0u64;
        let mut attempted=false;
        for (_,_,actor,cell,goal) in candidates {
            let existing=brain.tracked.tasks.get(actor).is_some_and(|j|
                j.kind==super::tasks::JobKind::Counter&&j.target==Some(target));
            let ready=obs.engage(rules,actor,target)==Engage::Ready;
            if !existing&&(credited>=required||(!ready&&approaching>=required)){continue;}
            let from=brain.census.unit(actor).map_or(cell,|u|u.cell);
            let old_attack=matches!(goal,Goal::Attack{target:t} if obs.attack_target(actor)==Some(t));
            let old_move=matches!(goal,Goal::Move{cell:c} if obs.destination(actor)==Some(c));
            let native_match=route_mode.is_some() && counter_native_matches(goal,
                brain.census.unit(actor).and_then(|u|u.mission.known()),
                obs.attack_target(actor),obs.destination(actor));
            if route_mode.is_some()&&(old_attack||old_move)&&!native_match{
                route_audit.pointer_mismatch+=1;
            }
            let ready_native=old_attack&&(!route_enabled||native_match);
            let moving_native=old_move&&(!route_enabled||native_match);
            let requested=if ordered_this_frame(out,actor)
                ||!super::mission::counter_ready(brain,obs,actor,from){false}
                else if ready_native || moving_native {true}
                else if issued>=4 {false}
                else {
                    let kind=if matches!(goal,Goal::Attack{..}){TrackedKind::Engage}else{TrackedKind::Move};
                    brain.tracked.tasks.begin_request(now,actor,goal);
                    if existing&&matches!(goal,Goal::Move{..}){
                        brain.tracked.tasks.counter_post(actor,target,cell,from);
                    }
                    let accepted=issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        actor,kind,matches!(goal,Goal::Attack{..}).then_some(target),Some(cell),goal);
                    if !accepted{brain.tracked.tasks.settle_request(now,actor,goal,false);}
                    accepted
                };
            if requested {
                if victims.is_empty() && !ready_native && !moving_native && now%150==0 {
                    log::info!("auto play: v85_control_response tick={now} actor={actor} controller={target} goal={goal:?}");
                }
                attempted=true;used.insert(actor);
                if route_mode.is_some(){
                    if ready_native{route_audit.native_attack+=1;}
                    else if moving_native{route_audit.native_move+=1;}
                    else{route_audit.proposals+=1;}
                }
                if !ready_native && !moving_native {issued+=1;}
                brain.tracked.tasks.counter_claim(now,actor,target,cell,from,obs.health(target));
                let fire=obs.fire_estimate(rules,actor,target);
                if ready&&ready_native {
                    credited=credited.saturating_add(response_credit(fire,horizon,true));
                }else{
                    approaching=approaching.saturating_add(response_credit(fire,horizon,true));
                }
                if !existing {
                    log::info!("auto play: stable_u15_counter_claim tick={now} actor={actor} controller={target} ready={ready_native}");
                }
                if !ready_native && !moving_native {
                    log::debug!("auto play: stable_u8_control_response tick={now} actor={actor} controller={target} goal={goal:?} credited={credited} required={required}");
                }
            }
        }
        if attempted {
            for victim in victims {
                if !brain.liberation_retry.contains_key(&victim) {
                    if !brain.liberation_window.contains_key(&victim) {
                        log::info!("auto play: v62_liberation_window tick={now} victim={victim} controller={target}");
                    }
                    open_liberation_window(&mut brain.liberation_window,victim,target,now);
                }
            }
        }
    }
    if let Some(enabled)=route_mode{
        if now%150==0{
            log::info!("auto play: p34_counter_route tick={now} enabled={enabled} memory_blocked={} prefix_blocked={} self_post={} pointer_mismatch={} native_attack={} native_move={} proposals={}",
                route_audit.memory_blocked,route_audit.prefix_blocked,route_audit.self_post,
                route_audit.pointer_mismatch,route_audit.native_attack,route_audit.native_move,
                route_audit.proposals);
        }
    }
}

fn prefer_liberation(in_window:bool,ready_controller:bool,self_defence:bool)->bool {
    (in_window||ready_controller)&&(!self_defence||ready_controller)
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap005_liberation_preference_preserves_emergency_self_defence(){
    assert!(prefer_liberation(true,false,false));
    assert!(!prefer_liberation(true,false,true));
    assert!(prefer_liberation(false,true,false));
    assert!(prefer_liberation(false,true,true));
    assert!(!prefer_liberation(false,false,false));
}

/// Temporary victim protection applies only while a live, visible controller
/// relationship remains. An immediate self-defence shot is still permitted.
pub(super) fn protect_controlled_friend(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    actor:u64,victim:u64)->bool {
    let Some(controller)=obs.visible_liberation_target(victim) else{return false;};
    let in_window=brain.liberation_window.get(&victim).is_some_and(|(id,end)|
        *id==controller&&obs.tick()<*end);
    let ready_controller=obs.engage(rules,actor,controller)
            ==crate::sim::control::observation::Engage::Ready
        &&obs.can_hurt(rules,actor,controller)
        &&!obs.visible_enemy_invulnerable(controller)
        &&(super::tactics::psychic_immune(rules,obs,actor)
            ||obs.observed_object_cell(actor).is_some_and(|at|
                super::tactics::controller_covering(rules,obs,at).is_none()))
        &&!super::tactics::unfavourable_direct_trade(rules,obs,actor,controller);
    let self_defence=obs.attack_target(victim)==Some(actor)
        &&obs.engage(rules,victim,actor)==crate::sim::control::observation::Engage::Ready
        &&obs.can_hurt(rules,victim,actor);
    // After the bounded rescue window, do not keep an otherwise
    // unrescuable enemy alive indefinitely. A safe immediate alternative
    // is sufficient reason to prefer its live controller.
    prefer_liberation(in_window,ready_controller,self_defence)
}

/// Reconcile after ordinary attack planners. This only blocks explicit
/// assistant attacks, not native automatic fire or already-launched shots.
pub(super) fn review_liberation(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    if brain.liberation_window.is_empty()&&brain.liberation_retry.is_empty(){return;}
    let mut blocked=std::collections::BTreeSet::new();
    out.review_retain_orders(|order|{
        let Goal::Attack{target}=order.goal else{return true;};
        if obs.owned_by_hand(order.actor) || !protect_controlled_friend(brain,rules,obs,order.actor,target)
        {return true;}
        blocked.insert(order.actor);false
    });
    for u in &brain.census.units {
        if !u.controllable() || u.in_service() || !u.traits.combat {continue;}
        let id=u.entity_id;
        if obs.attack_target(id).is_some_and(|victim|protect_controlled_friend(brain,rules,obs,id,victim))
            && !out.orders.iter().any(|o|o.actor==id) {
            blocked.insert(id);
            out.review_push_order(crate::sim::control::intent::Order{actor:id,goal:Goal::Stop});
        }
    }
    for id in blocked {
        brain.tracked.void(id,TrackedKind::Attack);
        brain.tracked.void(id,TrackedKind::Engage);
        brain.tracked.forget_primary(id);
    }
}

/// A mine's attacker remains a local clearance objective after the miner
/// flees. Select only visible live threats, not a hidden enemy location.
/// The existing base guard remains responsible for its own emergency.
/// Return a real previously observed mineral cell in this house's
/// established refinery district. A target need not be attacking a miner
/// this instant. No ore beyond the observed ledger and no hidden enemy IDs.
fn nearby_known_mineral(known:&std::collections::BTreeMap<(u16,u16),u8>,
    bays:&[(u16,u16)],at:(u16,u16),reach:i32)->Option<(u16,u16)> {
    let reach=reach.clamp(1,12);
    let r=reach as u16;
    if !bays.iter().any(|bay|squared_distance(*bay,at)<=(28+reach).pow(2)) {
        return None;
    }
    known.range((at.0.saturating_sub(r),0)..=(at.0.saturating_add(r),u16::MAX))
        .filter(|(cell,_)|squared_distance(**cell,at)<=reach*reach
            && bays.iter().any(|bay|squared_distance(*bay,**cell)<=28*28))
        .min_by_key(|(cell,stage)|(squared_distance(**cell,at),
            std::cmp::Reverse(**stage),**cell))
        .map(|(cell,_)|*cell)
}

pub(super) fn clear_mine_raids(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    use crate::sim::control::observation::Engage;
    use super::advance::cell_distance;
    let now=obs.tick();
    if now%15!=0 {return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let miners:Vec<_>=brain.census.units.iter().filter(|u|u.traits.harvester
        || obs.object_type(rules,u.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Building && ty.resource_destination && ty.enslaves.is_some()))
        .copied().collect();
    for e in &visible {
        if let Some(miner)=miners.iter().find(|m|obs.can_hurt(rules,e.entity_id,m.entity_id)
            && (obs.attack_target(e.entity_id)==Some(m.entity_id)
                || (cell_distance(e.cell,m.cell)<=10
                    && obs.engage(rules,e.entity_id,m.entity_id)==Engage::Ready))) {
            brain.mine_incidents.insert(e.entity_id,(miner.cell,now.saturating_add(600)));
            brain.mining.note_raid(now,miner.cell);
        }
    }
    // Keep a sighted incident only while the threat remains in the mining
    // district. If it disappears, the old ID is not an attack instruction.
    brain.mine_incidents.retain(|target,(cell,end)|now<*end && visible.iter().any(|e|
        e.entity_id==*target && cell_distance(e.cell,*cell)<=22));
    // Separate actual mining danger from offensive opportunity. This
    // transient list is consumed by the existing bounded clearance owner,
    // never by hostile_mining_ground or the miner's safety veto.
    let mut contacts:std::collections::BTreeMap<u64,((u16,u16),bool)>=
        brain.mine_incidents.iter().map(|(id,(cell,_))|(*id,(*cell,false))).collect();
    if !brain.director.under_attack_now()
        && !brain.director.recovering_under_fire() && !brain.mobilization.active() && !brain.census.refinery_cells.is_empty()
    {
        for e in &visible {
            if contacts.contains_key(&e.entity_id) {continue;}
            let Some(ty)=obs.object_type(rules,e.type_id) else{continue;};
            if !matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
                || airborne(ty,obs.is_deployed(e.entity_id))
                || super::tactics::mind_control_reach(rules,ty).is_some()
                || obs.visible_enemy_invulnerable(e.entity_id)
                || brain.mining_hostile_sites.values().any(|(cell,radius,_)|
                    cell_distance(*cell,e.cell)<=*radius)
            {continue;}
            let reach=if ty.resource_gatherer {3} else {
                miners.iter().filter(|m|m.controllable()
                    && obs.can_hurt(rules,e.entity_id,m.entity_id))
                    .map(|m|super::tactics::effective_reach_against(
                        rules,obs,e.entity_id,m.entity_id)).max().unwrap_or(0)
            };
            if reach<=0 {continue;}
            if let Some(field)=nearby_known_mineral(&brain.ore_known,
                &brain.census.refinery_cells,e.cell,reach) {
                contacts.insert(e.entity_id,(field,true));
            }
        }
    }
    let live=&brain.census.units;
    brain.mine_clearance_retry.retain(|_,end|now<*end);
    let mut releases=Vec::new();
    for (&actor,lease) in brain.mine_clearance.iter_mut() {
        let able=live.iter().find(|u|u.entity_id==actor && u.controllable()
            && !u.in_service() && u.health_permille>=650
            && !brain.safety.reserved(rules,obs,u));
        let contact=contacts.get(&lease.target).and_then(|_|visible.iter()
            .find(|enemy|enemy.entity_id==lease.target));
        if let (Some(u),Some(e))=(able,contact) {
            lease.sample(now,u.cell,e.cell,obs.attack_target(actor),
                obs.own_rearm_start(actor),obs.own_ammo(actor));
        }
        let reason=if able.is_none(){Some("actor-unavailable")}
            else if contact.is_none(){Some("threat-gone")}
            else if now>=lease.until {Some("no-own-movement-or-fire")}
            else {None};
        if let Some(reason)=reason {
            releases.push((actor,lease.target,reason,
                now.saturating_sub(lease.progress),lease.owned_primary));
        }
    }
    for (actor,target,reason,idle,owned_primary) in releases {
        brain.mine_clearance.remove(&actor);
        // Failed/no-progress loans cool for longer, but the home-defence
        // and main-attack owners are immediately free to retask this actor.
        let delay=if reason=="no-own-movement-or-fire" {900}else{240};
        brain.mine_clearance_retry.insert(actor,now.saturating_add(delay));
        let primary=Goal::Attack{target};
        // The loan cannot leave behind a resumable attack on its old raid.
        // Never delete another director's more recent different objective.
        let retired=owned_primary && brain.tracked.retire_primary(actor,primary);
        if retired {brain.tracked.void(actor,TrackedKind::Engage);}
        if reason=="no-own-movement-or-fire"
            && live.iter().any(|u|u.entity_id==actor && u.controllable() && !u.in_service())
            && obs.attack_target(actor)==Some(target)
            && obs.engage(rules,actor,target)!=Engage::Ready
            && !out.ordered_this_frame(actor) {
            // One final native cancellation, not a recurring 15-frame Stop.
            let _=out.want(actor,0,Goal::Stop);
        }
        log::info!("auto play: u28_mine_clearance_release tick={now} actor={actor} target={target} reason={reason} no_progress={idle} retired={retired}");
    }
    if contacts.is_empty(){return;}
    let defenders=brain.squads.squad(Role::Defend)
        .map(|s|s.members.clone()).unwrap_or_default();
    let home=brain.census.base_cell;
    let home_guard_count=live.iter().filter(|u|defenders.contains(&u.entity_id)
        && brain.census.available(u) && home.is_some_and(|h|cell_distance(h,u.cell)<=18)).count();
    let mut issued=0;
    let mut spent_home=0;
    let mut incidents:Vec<_>=contacts.iter().filter_map(|(id,(cell,regional))|
        visible.iter().find(|e|e.entity_id==*id).copied()
            .map(|e|(e,*cell,*regional))).collect();
    incidents.sort_by_key(|(e,_,regional)|(*regional,!obs.attack_target(e.entity_id)
        .is_some_and(|target|miners.iter().any(|m|m.entity_id==target)),e.entity_id));
    for (enemy,field,regional) in incidents {
        if issued>=4 {break;}
        let target=enemy.entity_id;
        let Some(ty)=obs.object_type(rules,enemy.type_id) else {continue;};
        if obs.visible_enemy_invulnerable(target) || ty.category==ObjectCategory::Building
            || super::tactics::mind_control_reach(rules,ty).is_some() {continue;}
        // Actual heavy fixed positions and psychic controllers remain the
        // siege/counter owner's job, never a speculative miner-rescue charge.
        let other_threats:Vec<_>=visible.iter().copied().filter(|e|e.entity_id!=target).collect();
        let mut candidates:Vec<_>=live.iter().copied().filter(|u|{
            let id=u.entity_id;
            let old=brain.mine_clearance.get(&id).is_some_and(|lease|lease.target==target && now<lease.until);
            let at_home=home.is_some_and(|h|cell_distance(h,u.cell)<=18);
            let near=cell_distance(u.cell,enemy.cell)<=if regional {20}else{48};
            (old || brain.census.available(u)) && u.controllable() && !u.in_service()
                && !brain.mine_clearance_retry.contains_key(&id)
                && !out.ordered_this_frame(id)
                && matches!(u.slot,super::census::Slot::Infantry|super::census::Slot::Vehicle)
                && !u.traits.aircraft && !u.traits.irreplaceable && !u.traits.scout
                && u.health_permille>=700 && near
                && !brain.safety.reserved(rules,obs,u)
                && !brain.tracked.held(now,id)
                && brain.tracked.tasks.get(id).is_none()
                && !brain.crate_claims.contains_key(&id)
                && !brain.crate_returns.contains_key(&id)
                && (!regional || (!defenders.contains(&id)
                    && !brain.census.mobile_aa.contains(&id)
                    && u.slot==super::census::Slot::Vehicle))
                && !brain.cover_detail.values().any(|(actor,_,_)|*actor==id)
                && !brain.joint_ops.reserves(id)
                && !super::advance::siege_member(brain,now,id)
                && !brain.asset_guards.contains_key(&id)
                && !brain.census.factory_handoffs.contains_key(&id)
                && !obs.is_deployed(id)
                && !obs.owned_by_hand(id)
                && !obs.attack_target(id).is_some_and(|t|t!=target
                    && obs.engage(rules,id,t)==Engage::Ready)
                && (old || !at_home || !defenders.contains(&id)
                    || (!brain.director.under_attack_now() && home_guard_count>2))
                && obs.can_hurt(rules,id,target)
                && super::orders::admits(rules,obs,id,&Goal::Attack{target})
                && (obs.attack_target(id)==Some(target)
                    || brain.tracked.admits(now,id,TrackedKind::Engage,Some(target),Some(enemy.cell)))
                && super::safety::safe_leg(&super::safety::envelopes(
                    rules,obs,id,&other_threats,!regional),u.cell,enemy.cell,false)
                && (obs.engage(rules,id,target)==Engage::Ready
                    || super::orders::reachable(rules,obs,id,enemy.cell))
        }).collect();
        candidates.sort_by_key(|u|(
            !brain.mine_clearance.get(&u.entity_id).is_some_and(|lease|lease.target==target),
            obs.engage(rules,u.entity_id,target)!=Engage::Ready,
            cell_distance(u.cell,enemy.cell),std::cmp::Reverse(u.health_permille),u.entity_id));
        // Cohort local to the nearest responder; do not count a tank across
        // the map or an unqualified weapon as support. A lone ready shot
        // can defend itself but cannot launch a losing pursuit.
        let Some(first)=candidates.first().copied() else {continue;};
        candidates.retain(|u|cell_distance(u.cell,first.cell)<=12);
        let mut home_slots=home_guard_count.saturating_sub(2+spent_home);
        let group:Vec<_>=candidates.into_iter().filter(|u|{
            let loan=defenders.contains(&u.entity_id)
                && home.is_some_and(|h|cell_distance(h,u.cell)<=18)
                && !brain.mine_clearance.contains_key(&u.entity_id);
            if !loan{return true;}
            if home_slots==0{return false;}
            home_slots-=1;true
        }).take((4usize.saturating_sub(issued)).max(1)).collect();
        let strength=group.iter().fold(0i64,|sum,u|sum+i64::from(u.points.max(0)));
        let hp=i64::from(obs.health(target).unwrap_or(ty.strength).max(1));
        let supported=if regional {
            // The healthy local pair may fight ordinary mobile opposition,
            // but not an unseen or numerically superior force. Fixed guns
            // and controllers were still vetoed by the route gate above.
            let local_enemy=i64::from(brain.census.enemy_points(rules,obs,enemy.cell,12).max(0));
            group.len()>=2 && strength>=hp
                && strength.saturating_mul(2)>=local_enemy.saturating_mul(3)
        } else {group.len()>=2 && strength>=hp.saturating_mul(2)};
        for u in group {
            if issued>=4 {break;}
            let id=u.entity_id;
            let ready=obs.engage(rules,id,target)==Engage::Ready;
            let loses=super::tactics::unfavourable_direct_trade(rules,obs,id,target);
            if (regional && !supported) || (!supported && (!ready || loses))
                || (obs.own_elite(id) && !ready && !supported) {continue;}
            let home_loan=defenders.contains(&id) && home.is_some_and(|h|cell_distance(h,u.cell)<=18)
                && !brain.mine_clearance.contains_key(&id);
            if home_loan && home_guard_count.saturating_sub(spent_home)<=2 {continue;}
            if obs.attack_target(id)==Some(target) && (ready || supported) {
                brain.mine_clearance.entry(id).or_insert_with(||
                    MineClearanceLease::new(now,target,u.cell,enemy.cell,
                        obs.own_rearm_start(id),obs.own_ammo(id),false));
                brain.census.unavailable.insert(id);
                if home_loan {spent_home+=1;}
                continue;
            }
            if ordered_this_frame(out,id) {continue;}
            if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                id,TrackedKind::Engage,Some(target),Some(enemy.cell),Goal::Attack{target}) {
                brain.mine_clearance.entry(id).or_insert_with(||
                    MineClearanceLease::new(now,target,u.cell,enemy.cell,
                        obs.own_rearm_start(id),obs.own_ammo(id),true));
                brain.census.unavailable.insert(id);
                if home_loan {spent_home+=1;}
                issued+=1;
                log::info!("auto play: v62_mine_clearance tick={now} actor={id} target={target} field={field:?} supported={supported} regional={regional}");
            }
        }
    }
}

/// Role::Defend alone does not bring a soldier home. In long offensive
/// matches the original Guard order could be issued at the front and the
/// soldier remained there for the rest of the game, despite occupying a
/// permanent reserve slot. Repatriate idle, *uncommitted* guards to reachable
/// cells next to the main base, without stealing active firefights or escorts.
pub(super) fn station_home_reserve(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    if brain.director.under_attack_now() { return; }
    let Some(home) = brain.census.base_cell else { return; };
    let defenders = brain.squads.squad(Role::Defend)
        .map(|s| s.members.clone()).unwrap_or_default();
    let offsets = [(5,0),(-5,0),(0,5),(0,-5),(4,4),(4,-4),(-4,4),(-4,-4)];
    let mut issued = 0usize;
    for unit in &brain.census.units {
        if issued >= 4 { break; }
        if !defenders.contains(&unit.entity_id) || !brain.census.available(unit)
            || super::advance::ordinary::member(brain,unit.entity_id)
            || brain.asset_guards.contains_key(&unit.entity_id)
            || squared_distance(home, unit.cell) <= 12 * 12
            || ordered_this_frame(out, unit.entity_id)
            || obs.attack_target(unit.entity_id).is_some()
            || brain.tracked.held(obs.tick(), unit.entity_id)
            || super::orders::committed_garrison_entry(
                &brain.tracked, rules, obs, unit.entity_id)
        { continue; }
        let Some(ty) = obs.entity_type(rules, unit.entity_id) else { continue; };
        let post = offsets.iter().filter_map(|(dx,dy)| {
            let (Ok(x),Ok(y)) = (
                u16::try_from(i32::from(home.0) + dx),
                u16::try_from(i32::from(home.1) + dy),
            ) else { return None; };
            let cell = (x,y);
            (obs.is_cell_in_playfield(x,y) && obs.is_ground_walkable(x,y)
                && obs.can_reach(ty.movement_zone, unit.cell, cell)
                && obs.nearest_visible_enemy_sq(cell,8).is_none())
                .then_some(cell)
        }).min_by_key(|cell| squared_distance(unit.cell,*cell));
        let Some(post) = post else { continue; };
        if issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
            unit.entity_id, TrackedKind::Move, None, Some(post),
            Goal::Move { cell: post }) {
            issued += 1;
        }
    }
}

/// Estimate current local defense demand from observed combat strength.
/// Quiet districts do not acquire a permanent per-building garrison.
fn defence_contacts(rules:&RuleSet,obs:&Observation<'_>,cell:(u16,u16),
    direct:impl Iterator<Item=GuardContact>)->Vec<GuardContact>{
    let mut contacts=obs.visible_enemies_in_box(cell,super::squads::PUSH_MEET_CELLS as u16);
    contacts.retain(|e|squared_distance(e.cell,cell)<=super::squads::PUSH_MEET_CELLS.pow(2)
        &&super::convergence::mobile_threat(rules,obs,e));
    contacts.extend(direct);
    contacts.retain(|e|obs.object_type(rules,e.type_id).is_some_and(|ty|
        !ty.is_base_defense||obs.visible_enemy_building_operational(rules,e.entity_id)));
    contacts.sort_unstable_by_key(|e|e.entity_id);
    contacts.dedup_by_key(|e|e.entity_id);
    contacts
}

fn contact_demand(rules:&RuleSet,obs:&Observation<'_>,contacts:&[GuardContact])->i32{
    let points=contacts.iter().filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        Some(super::census::fight_points(ty,1000).max(1))
    }).fold(0i32,i32::saturating_add);
    super::squads::required_points(points)
}

pub(super) fn adopt_capture_screen(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    asset:u64,cell:(u16,u16),actors:impl Iterator<Item=u64>) {
    if !obs.owns_object(asset){return;}
    let now=obs.tick();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let contacts=defence_contacts(rules,obs,cell,visible.iter().copied()
        .filter(|e|obs.attack_target(e.entity_id)==Some(asset)));
    let required=contact_demand(rules,obs,&contacts);
    if required<=0{return;}
    let mut points=brain.asset_guards.iter().filter(|(_,id)|**id==asset)
        .filter_map(|(actor,_)|brain.census.unit(*actor))
        .map(|u|u.points).fold(0i32,i32::saturating_add);
    let mut candidates:Vec<_>=actors.filter_map(|id|brain.census.unit(id).copied())
        .filter(|u|u.controllable()&&!u.in_service()&&u.health_permille>=450
            &&!u.traits.aircraft&&u.points>0
            &&super::advance::cell_distance(u.cell,cell)<=10
            &&brain.tracked.tasks.get(u.entity_id).is_none()
            &&!brain.asset_guards.contains_key(&u.entity_id))
        .collect();
    candidates.sort_by_key(|u|(super::advance::cell_distance(u.cell,cell),
        std::cmp::Reverse(u.points),u.entity_id));
    for u in candidates {
        if points>=required{break;}
        if !contacts.iter().any(|e|!obs.visible_enemy_invulnerable(e.entity_id)
            &&obs.can_hurt(rules,u.entity_id,e.entity_id)){continue;}
        if !super::safety::safe_leg(&super::safety::envelopes(rules,obs,u.entity_id,&visible,true),
            u.cell,u.cell,false){continue;}
        brain.asset_guards.insert(u.entity_id,asset);
        brain.asset_guard_posts.insert(u.entity_id,GuardPost::new(u.cell,u.cell,now,None));
        // joint_ops runs after the last readiness refresh. Publish the
        // real handoff now, before ordinary::observe runs in this frame.
        brain.census.exclusive.insert(u.entity_id);
        brain.census.unavailable.insert(u.entity_id);
        points=points.saturating_add(u.points);
        log::info!("auto play: stable_u15_asset_handoff tick={now} actor={} asset={asset} points={points} required={required}",u.entity_id);
    }
}

fn observed_guard_demand(now:u64,current:Option<i32>,previous:Option<(i32,u64)>)->(i32,u64){
    if let Some(points)=current{return (points.max(1),now);}
    previous.filter(|(points,at)|*points>0&&now.saturating_sub(*at)<450)
        .unwrap_or((0,now))
}

#[derive(Clone,Copy,Debug)]
pub(super) struct GuardPost{
    post:(u16,u16),
    last:(u16,u16),
    progress:u64,
    pending:Option<u64>,
    pursuit:Option<u64>,
}
impl GuardPost{
    fn new(post:(u16,u16),last:(u16,u16),now:u64,pending:Option<u64>)->Self{
        Self{post,last,progress:now,pending,pursuit:None}
    }
}

type GuardContact=crate::sim::control::observation::EnemyEntity;
type GuardSite=(u64,(u16,u16),bool,i32);

fn guard_district_aliases(assets:&[GuardSite],signatures:&BTreeMap<u64,Vec<u64>>)
    ->BTreeMap<u64,u64>{
    let mut representatives:BTreeMap<&[u64],Vec<(u64,(u16,u16))>>=BTreeMap::new();
    let mut aliases=BTreeMap::new();
    // Priority is already sorted. Compare with the representative rather
    // than a chain of neighbours, so an extended base cannot merge remote
    // districts transitively.
    for &(id,cell,_,_) in assets{
        let Some(signature)=signatures.get(&id).filter(|s|!s.is_empty())else{continue;};
        let group=representatives.entry(signature.as_slice()).or_default();
        if let Some(&(other,_))=group.iter().find(|(_,at)|
            super::advance::cell_distance(*at,cell)<=super::squads::PUSH_MEET_CELLS){
            aliases.insert(id,other);
        }else{group.push((id,cell));}
    }
    aliases
}

fn guard_credit(
    brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,actor:u64,contacts:&[GuardContact],
)->(i32,i32,bool){
    use crate::sim::control::observation::Engage;
    let Some(u)=brain.census.unit(actor)else{return (0,0,false);};
    let Some(GuardPost{post,progress,pending,..})=brain.asset_guard_posts.get(&actor).copied()
        else{return (0,0,false);};
    if pending.is_some()||!u.controllable()||u.in_service()||u.points<=0
        ||brain.safety.reserved(rules,obs,u)||brain.tracked.tasks.get(actor).is_some()
        ||super::super_ops::owns_strike_actor(brain,actor)||brain.joint_ops.reserves(actor)
        ||obs.own_warp_in_progress(actor)||obs.out_of_ammo(actor){return (0,0,false);}
    let answers=|e:&GuardContact|!obs.visible_enemy_invulnerable(e.entity_id)
        &&obs.can_hurt(rules,actor,e.entity_id);
    let target=obs.attack_target(actor);
    let active=contacts.iter().any(|e|target==Some(e.entity_id)
        &&answers(e)&&obs.engage(rules,actor,e.entity_id)==Engage::Ready);
    let stationed=target.is_none()&&squared_distance(u.cell,post)<=4*4
        &&contacts.iter().any(|e|answers(e)&&obs.engage(rules,actor,e.entity_id)==Engage::Ready);
    if active||stationed{return (u.points.max(0),0,active);}
    if obs.tick().saturating_sub(progress)>=450{return (0,0,false);}
    let approach=contacts.iter().find(|e|target==Some(e.entity_id)&&answers(e)
        &&u.mission.known()==Some(crate::sim::mission::MissionType::Attack))
        .map(|e|super::safety::approach_post(u.cell,e.cell,
            super::tactics::effective_reach_against(rules,obs,actor,e.entity_id)))
        .or_else(||(obs.destination(actor)==Some(post)
            &&contacts.iter().any(answers)).then_some(post));
    let incoming=approach.map_or(0,|at|{
        let d=super::advance::cell_distance(u.cell,at).max(1);
        u.points.max(0).saturating_mul(6)/(d+6)
    });
    (0,incoming,false)
}

type GuardFireIndex=BTreeMap<u64,Vec<(u64,i32)>>;

fn guard_fire_index(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    threats:&BTreeMap<u64,Vec<GuardContact>>)->GuardFireIndex{
    let targets:BTreeSet<_>=threats.values().flatten().map(|e|e.entity_id).collect();
    let mut fire=GuardFireIndex::new();
    if targets.is_empty(){return fire;}
    for u in brain.census.combat_units().filter(|u|u.controllable()&&!u.in_service()
        &&u.points>0&&!u.traits.harvester&&!u.traits.yard_maker){
        let id=u.entity_id;
        let Some(target)=obs.attack_target(id).filter(|t|targets.contains(t))else{continue;};
        if obs.visible_enemy_invulnerable(target)||obs.out_of_ammo(id)
            ||!obs.can_hurt(rules,id,target)
            ||obs.engage(rules,id,target)!=crate::sim::control::observation::Engage::Ready{
            continue;
        }
        fire.entry(target).or_default().push((id,u.points.max(0)));
    }
    fire
}

fn shared_guard_credit(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    site:u64,contacts:&[GuardContact],fire:&GuardFireIndex)->i32{
    // Observation does not change inside think. Recheck current strategy
    // ownership/recovery because these may change between the two passes.
    contacts.iter().flat_map(|e|fire.get(&e.entity_id).into_iter().flatten())
        .filter(|(actor,_)|brain.asset_guards.get(actor)!=Some(&site)
            &&brain.census.unit(*actor).is_some_and(|u|!brain.safety.reserved(rules,obs,u)))
        .map(|(_,points)|*points).fold(0i32,i32::saturating_add)
}

/// Only release non-firing surplus whose removal leaves enough estimated
/// coverage. Sort weak/noncontributing loans first; never count a removed
/// loan as shared fire in this same selection.
fn surplus_guard_releases(required:i32,shared:i32,mut credits:Vec<(u64,i32,bool)>)->Vec<u64>{
    let mut total=i64::from(shared.max(0))+credits.iter().map(|(_,hp,_)|i64::from((*hp).max(0))).sum::<i64>();
    credits.sort_unstable_by_key(|(id,hp,active)|(*active,*hp,*id));
    let mut released=Vec::new();
    for (actor,hp,active) in credits{
        if !active&&total-i64::from(hp.max(0))>=i64::from(required.max(0)){
            total-=i64::from(hp.max(0));
            released.push(actor);
        }
    }
    released
}

/// Frame-local survey, not another owner or persistent strategy table.
pub(super) struct AssetDefenceReview {
    visible:Vec<GuardContact>,
    assets:Vec<GuardSite>,
    threats:BTreeMap<u64,Vec<GuardContact>>,
    fire:GuardFireIndex,
}

pub(super) fn release_asset_guard(brain:&mut AssistBrain,actor:u64){
    if brain.asset_guards.remove(&actor).is_none(){return;}
    if let Some(GuardPost{post,pending,..})=brain.asset_guard_posts.remove(&actor){
        if pending.is_none()&&brain.tracked.primary_goal(actor)==Some(Goal::GuardAt{cell:post}){
            brain.tracked.forget_primary(actor);
            brain.tracked.void(actor,TrackedKind::Guard);
        }
    }
}

/// Settle only the new guard assignment whose exact order reached L2.
pub(super) fn settle_guard_proposal(brain:&mut AssistBrain,actor:u64,goal:Goal,accepted:bool){
    let Some(&GuardPost{post,pending:Some(at),..})=brain.asset_guard_posts.get(&actor)else{return;};
    if at!=brain.last_tick||goal!=(Goal::GuardAt{cell:post}){return;}
    if accepted{
        if let Some(record)=brain.asset_guard_posts.get_mut(&actor){record.pending=None;}
    }else{release_asset_guard(brain,actor);}
}

pub(super) fn reconcile_guard_proposals(brain:&mut AssistBrain,out:&Outbox){
    let lost:Vec<_>=brain.asset_guard_posts.iter().filter_map(|(&actor,&GuardPost{post,pending,..})|
        (pending==Some(brain.last_tick)
            &&!out.orders.iter().any(|o|o.actor==actor&&o.goal==(Goal::GuardAt{cell:post})))
        .then_some(actor)).collect();
    for actor in lost{release_asset_guard(brain,actor);}
}

/// Observe once before the first readiness sample so expired loans do
/// not subtract strength during production, regrouping or base response.
pub(super) fn observe_asset_defence(
    brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sightings:&[GuardContact],
)->Option<AssetDefenceReview>{
    let now=obs.tick();
    if !obs.forces_enabled()||now%15!=0{return None;}
    let visible=sightings.to_vec();
    let mut attackers=BTreeMap::<u64,Vec<crate::sim::control::observation::EnemyEntity>>::new();
    for e in &visible{
        if let Some(id)=obs.attack_target(e.entity_id){attackers.entry(id).or_default().push(*e);}
    }
    let attacked:BTreeSet<_>=attackers.keys().copied().collect();
    let mut buildings:BTreeMap<u64,(crate::sim::intern::InternedId,(u16,u16))>=obs.own_entities()
        .filter_map(|e|{
            let ty=obs.object_type(rules,e.type_id)?;
            (ty.category==ObjectCategory::Building
                &&(ty.construction_yard||ty.factory_type().is_some()
                    ||brain.census.refinery_cells.contains(&e.cell)
                    ||super::orders::strategic_public_asset(ty)
                    ||(brain.captured_assets.contains_key(&e.entity_id)&&guarded_prize(rules,ty))
                    ||((attacked.contains(&e.entity_id)||brain.asset_guard_alerts.contains_key(&e.entity_id))
                        &&ty.tech_level<0&&ty.unsellable
                        &&!ty.wall&&!ty.bridge_repair_hut)))
                .then_some((e.entity_id,(e.type_id,e.cell)))
        }).collect();
    for e in obs.visible_map_structures().filter(|e|!obs.is_hostile(e.entity_id)
        &&!obs.owns_object(e.entity_id)){
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        let landmark=ty.tech_level<0&&ty.unsellable&&!ty.wall&&!ty.bridge_repair_hut
            &&!ty.is_base_defense&&!ty.can_be_occupied;
        if (attacked.contains(&e.entity_id)||brain.asset_guard_alerts.contains_key(&e.entity_id))
            &&(super::orders::strategic_public_asset(ty)||landmark){
            buildings.insert(e.entity_id,(e.type_id,e.cell));
        }
    }
    let mut assets=Vec::new();
    let mut alerts=BTreeMap::new();
    let mut threats=BTreeMap::new();
    for (id,(type_id,cell)) in buildings{
        let Some(ty)=obs.object_type(rules,type_id)else{continue;};
        let hp=obs.health(id).unwrap_or(0); // own or presently observed above
        if hp<=0{continue;}
        let directly_attacked=attacked.contains(&id);
        let contacts=defence_contacts(rules,obs,cell,attackers.get(&id)
            .into_iter().flatten().copied());
        let threatened=!contacts.is_empty();
        let old=brain.asset_guard_alerts.get(&id).copied();
        let hit=old.is_some_and(|(old_hp,_,_,_)|hp<old_hp);
        let current=(threatened||hit).then(||contact_demand(rules,obs,&contacts));
        let (demand,at)=observed_guard_demand(now,current,old.map(|(_,n,t,_)|(n,t)));
        alerts.insert(id,(hp,demand,at,cell));
        let critical=ty.construction_yard||ty.factory_type().is_some()
            ||brain.census.refinery_cells.contains(&cell);
        let priority=if critical&&(directly_attacked||hit){12}
            else if directly_attacked||hit{8}
            else if critical{7}
            else if ty.produce_cash_amount>0{
                4+(i64::from(ty.produce_cash_amount)*900/i64::from(ty.produce_cash_delay.max(1)))
                    .clamp(0,4000) as i32/1000
            }else if ty.hospital||ty.unit_repair{3}
            else if high_value_prize(rules,ty){4}else{2};
        if demand>0{
            threats.insert(id,contacts);
            assets.push((id,cell,true,priority));
        }
    }
    // A non-own site in fog is a remembered location only. Keep a
    // live guard's job while re-observing it; never query hidden HP/owner.
    for (&id,&record) in &brain.asset_guard_alerts{
        let (_,need,at,cell)=record;
        if !alerts.contains_key(&id)&&!obs.is_cell_visible(cell.0,cell.1)
            &&need>0&&now.saturating_sub(at)<450{
            alerts.insert(id,record);
            threats.insert(id,defence_contacts(rules,obs,cell,std::iter::empty()));
            assets.push((id,cell,true,2));
        }
    }
    brain.asset_guard_alerts=alerts;
    assets.sort_by_key(|(id,_,threatened,value)|(!*threatened,std::cmp::Reverse(*value),*id));
    // Only coalesce nearby sites with the same nonempty observed contacts.
    // Different raiders, unknown threats and remote islands stay separate.
    // Preserve individual HP/alert history; alias only this review's loans.
    let signatures:BTreeMap<_,_>=threats.iter().map(|(&id,contacts)|
        (id,contacts.iter().map(|e|e.entity_id).collect::<Vec<_>>())).collect();
    let observed_sites:Vec<_>=assets.iter().copied()
        .filter(|(id,_,_,_)|brain.asset_guard_alerts.get(id).is_some_and(|(_,_,at,_)|*at==now))
        .collect();
    let aliases=guard_district_aliases(&observed_sites,&signatures);
    for asset in brain.asset_guards.values_mut(){
        if let Some(&representative)=aliases.get(asset){*asset=representative;}
    }
    assets.retain(|(id,_,_,_)|!aliases.contains_key(id));
    threats.retain(|id,_|!aliases.contains_key(id));
    let active:BTreeSet<_>=assets.iter().map(|(id,_,_,_)|*id).collect();
    let expired:Vec<_>=brain.asset_guards.iter().filter_map(|(&actor,&asset)|{
        let valid=active.contains(&asset)&&brain.asset_guard_posts.get(&actor)
            .is_some_and(|record|record.pending.is_none())
            &&brain.census.unit(actor).is_some_and(|u|u.controllable()&&!u.in_service()
                &&u.health_permille>=450&&!brain.safety.reserved(rules,obs,u)
                &&brain.tracked.tasks.get(actor).is_none()
                &&!super::super_ops::owns_strike_actor(brain,actor)
                &&!brain.joint_ops.reserves(actor)&&!obs.own_warp_in_progress(actor));
        (!valid).then_some(actor)
    }).collect();
    for actor in expired{
        let asset=brain.asset_guards[&actor];
        release_asset_guard(brain,actor);
        log::debug!("auto play: stable_u26_guard_release tick={now} actor={actor} asset={asset}");
    }
    brain.asset_guard_posts.retain(|id,_|brain.asset_guards.contains_key(id));
    let fire=guard_fire_index(brain,rules,obs,&threats);
    for &(site,_,_,_) in &assets{
        let contacts=threats.get(&site).map(Vec::as_slice).unwrap_or(&[]);
        if contacts.is_empty(){continue;}
        let mut credits=Vec::new();
        for (&actor,_) in brain.asset_guards.iter().filter(|(_,id)|**id==site){
            let (ready,incoming,active)=guard_credit(brain,rules,obs,actor,contacts);
            credits.push((actor,ready.saturating_add(incoming),active));
        }
        if credits.is_empty(){continue;}
        let required=brain.asset_guard_alerts.get(&site).map_or(0,|(_,need,_,_)|*need);
        let shared=shared_guard_credit(brain,rules,obs,site,contacts,&fire);
        for actor in surplus_guard_releases(required,shared,credits){
            release_asset_guard(brain,actor);
            log::debug!("auto play: stable_u27_guard_surplus tick={now} actor={actor} asset={site}");
        }
    }
    Some(AssetDefenceReview{visible,assets,threats,fire})
}

pub(super) fn secure_captured_assets(
    brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    review:Option<AssetDefenceReview>,
){
    let Some(AssetDefenceReview{visible,assets,threats,fire})=review else{return;};
    let now=obs.tick();
    let reserves=brain.squads.squad(Role::Defend)
        .map(|s|s.members.clone()).unwrap_or_default();
    let emergency=brain.director.under_attack_now()||brain.director.recovering_income()
        ||brain.director.recovering_under_fire();
    let live=&brain.census.units;
    let assigned:Vec<_>=brain.asset_guards.iter().map(|(actor,asset)|(*actor,*asset)).collect();
    for (actor,asset) in assigned {
        let Some(u)=brain.census.unit(actor)else{continue;};
        if !u.controllable()||u.in_service()||brain.safety.reserved(rules,obs,u)
            ||brain.tracked.tasks.get(actor).is_some()
            ||super::super_ops::owns_strike_actor(brain,actor)
            ||brain.joint_ops.reserves(actor){continue;}
        let Some(mut record)=brain.asset_guard_posts.get(&actor).copied()
            else {brain.asset_guards.remove(&actor);continue;};
        let post=record.post;
        let guns=super::safety::envelopes(rules,obs,actor,&visible,true);
        let near=squared_distance(post,u.cell)<=4*4;
        let contacts=threats.get(&asset).map(Vec::as_slice).unwrap_or(&[]);
        // Snapshot the read-only capture reservations before the closure: the
        // closure otherwise holds an immutable borrow of `brain` while the
        // guard-post ledger below needs a mutable borrow of the same struct.
        let capture_reserved:std::collections::BTreeSet<u64>=contacts.iter()
            .filter(|e|super::orders::active_capture_prize(brain,rules,obs,**e))
            .map(|e|e.entity_id).collect();
        let attack_safe=|e:&crate::sim::control::observation::EnemyEntity|{
            let target=e.entity_id;
            if !obs.can_hurt(rules,actor,target)||obs.visible_enemy_invulnerable(target)
                ||obs.out_of_ammo(actor)
                ||capture_reserved.contains(&target)
                ||!super::orders::admits(rules,obs,actor,&Goal::Attack{target}){return false;}
            if obs.engage(rules,actor,target)==crate::sim::control::observation::Engage::Ready{
                return super::safety::firing_here(rules,obs,u,target)
                    ||super::safety::safe_attack_leg(rules,obs,u,u.cell,&visible);
            }
            let firing=super::safety::approach_post(u.cell,e.cell,
                super::tactics::effective_reach_against(rules,obs,actor,target));
            super::orders::reachable(rules,obs,actor,firing)
                &&super::safety::safe_attack_leg(rules,obs,u,firing,&visible)
        };
        let current=obs.attack_target(actor).and_then(|id|
            contacts.iter().find(|e|e.entity_id==id)).filter(|e|attack_safe(e));
        let observed_target=current.map(|e|e.entity_id);
        if observed_target!=record.pursuit{
            record.pursuit=observed_target;
            record.last=u.cell;
            record.progress=now;
            brain.asset_guard_posts.insert(actor,record);
        }
        let last=record.last;
        let progress=record.progress;
        let fighting=current.is_some_and(|e|
            obs.engage(rules,actor,e.entity_id)==crate::sim::control::observation::Engage::Ready);
        // An accepted local pursuit is working before it can fire. Keep it
        // while its distance improves; a stale pointer alone gives no credit.
        let pursuit=current.is_some_and(|e|
            super::advance::cell_distance(u.cell,e.cell)<super::advance::cell_distance(last,e.cell)
            ||now.saturating_sub(progress)<450);
        // A stationed guard has a defensive combat objective, not just an
        // indefinitely repeated GuardAt coordinate. Direct asset attackers
        // outrank incidental targets; do not chase outside the local zone.
        if !out.ordered_this_frame(actor)&&!brain.tracked.held(now,actor){
            let target=contacts.iter().filter(|e|attack_safe(e))
                .min_by_key(|e|(obs.attack_target(e.entity_id)!=Some(asset),
                    super::tactics::actor_control_reach(rules,obs,e.entity_id).is_none(),
                    super::advance::cell_distance(u.cell,e.cell),e.entity_id));
            if let Some(e)=target{
                let changes_target=obs.attack_target(actor)!=Some(e.entity_id);
                if changes_target&&(!fighting&&!pursuit
                    ||obs.attack_target(e.entity_id)==Some(asset)
                        &&current.is_none_or(|old|obs.attack_target(old.entity_id)!=Some(asset))){
                    if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        actor,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),Goal::Attack{target:e.entity_id}){
                        // Do not renew a pursuit merely because it won
                        // the frame's proposal rank.
                        continue;
                    }
                }
            }
        }
        if pursuit{
            if current.is_some_and(|e|fighting
                ||super::advance::cell_distance(u.cell,e.cell)<super::advance::cell_distance(last,e.cell)){
                record.last=u.cell;record.progress=now;
                brain.asset_guard_posts.insert(actor,record);
            }
            continue;
        }
        let safe=super::orders::reachable(rules,obs,actor,post)
            && super::safety::safe_leg(&guns,u.cell,post,false);
        if (!safe && !fighting) || (!near&&!fighting&&squared_distance(post,u.cell)>=squared_distance(post,last)
            &&now.saturating_sub(progress)>=450) {
            brain.asset_guards.remove(&actor);
            brain.asset_guard_posts.remove(&actor);
            brain.specialist_risk_after.insert((actor,asset),now.saturating_add(450));
            brain.tracked.cancel_for_safety(actor);
            brain.safety.abandon(actor);
            continue;
        }
        if squared_distance(post,u.cell)<squared_distance(post,last)||fighting
            ||(near&&current.is_none()){
            record.last=u.cell;record.progress=now;
            brain.asset_guard_posts.insert(actor,record);
        }
        if !fighting&&(!near||obs.attack_target(actor).is_some()
            ||obs.destination(actor).is_some_and(|at|
            super::advance::cell_distance(at,post)>4))
            &&obs.destination(actor)!=Some(post)&&!out.ordered_this_frame(actor) {
            let _=issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                actor,TrackedKind::Guard,None,Some(post),Goal::GuardAt{cell:post});
        }
    }
    let home_need=brain.census.base_cell.map_or(0,|home|{
        let contacts=defence_contacts(rules,obs,home,std::iter::empty());
        contact_demand(rules,obs,&contacts)
    });
    let home_available=live.iter().filter(|u|brain.census.available(u)
        &&!brain.asset_guards.contains_key(&u.entity_id)
        &&brain.census.base_cell.is_some_and(|home|
            super::advance::cell_distance(home,u.cell)<=20))
        .map(|u|u.points.max(0)).fold(0i32,i32::saturating_add);
    for (id,cell,threatened,_priority) in assets {
        let required=if threatened{brain.asset_guard_alerts.get(&id).map_or(0,|(_,need,_,_)|*need)}else{0};
        if required<=0{continue;}
        let contacts=threats.get(&id).map(Vec::as_slice).unwrap_or(&[]);
        let mut ready_points=0i32;
        let mut incoming=0i32;
        for (&actor,_) in brain.asset_guards.iter().filter(|(_,asset)|**asset==id){
            let (ready,on_way,_)=guard_credit(brain,rules,obs,actor,contacts);
            ready_points=ready_points.saturating_add(ready);
            incoming=incoming.saturating_add(on_way);
        }
        let shared=shared_guard_credit(brain,rules,obs,id,contacts,&fire);
        let assigned_points=ready_points.saturating_add(incoming).saturating_add(shared);
        let local=live.iter().filter(|u|u.traits.combat && u.controllable()
            && !u.in_service() && u.health_permille>=600
            && matches!(u.slot,super::census::Slot::Infantry|super::census::Slot::Vehicle)
            && !u.traits.aircraft
            && !brain.asset_guards.contains_key(&u.entity_id)
            && reserves.contains(&u.entity_id)
            && squared_distance(u.cell,cell)<=6*6
            && obs.attack_target(u.entity_id).is_none()
            && obs.destination(u.entity_id).is_none()).count();
        if threatened&&now%150==0{
            log::debug!("auto play: stable_u22_asset_defence tick={now} asset={id} ready={ready_points} incoming={incoming} shared={shared} need={required}");
        }
        if assigned_points>=required||contacts.is_empty(){continue;}
        let mut best=None;
        for unit in live.iter().filter(|u|
            (reserves.contains(&u.entity_id)
                ||super::advance::ordinary::search_ready(brain,u.entity_id))
            &&brain.census.available(u)&&u.health_permille>=650
            &&!brain.joint_ops.reserves(u.entity_id)
            &&brain.tracked.tasks.get(u.entity_id).is_none()
            &&!super::advance::ordinary::committed_elsewhere(brain,u.entity_id,cell)
            &&brain.specialist_risk_after.get(&(u.entity_id,id)).is_none_or(|end|now>=*end)
            && !brain.asset_guards.contains_key(&u.entity_id)
            && !brain.census.mobile_aa.contains(&u.entity_id)
            && !out.ordered_this_frame(u.entity_id) && !brain.tracked.held(now,u.entity_id)
            && obs.attack_target(u.entity_id).is_none()
            && matches!(u.slot,super::census::Slot::Infantry|super::census::Slot::Vehicle)
            && !u.traits.aircraft) {
            if !contacts.iter().any(|e|!obs.visible_enemy_invulnerable(e.entity_id)
                &&obs.can_hurt(rules,unit.entity_id,e.entity_id)){continue;}
            let at_home=brain.census.base_cell.is_some_and(|home|
                super::advance::cell_distance(home,unit.cell)<=20);
            if at_home&&super::advance::cell_distance(unit.cell,cell)>10
                &&(home_available.saturating_sub(unit.points.max(0))<home_need
                    ||emergency&&home_need==0){continue;}
            let guns=super::safety::envelopes(rules,obs,unit.entity_id,&visible,true);
            for (dx,dy) in [(3,0),(-3,0),(0,3),(0,-3),(4,4),(-4,4),(4,-4),(-4,-4)] {
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(cell.0)+dx),
                    u16::try_from(i32::from(cell.1)+dy)) else {continue;};
                let post=(x,y);
                if !obs.is_cell_in_playfield(x,y) || !obs.is_ground_walkable(x,y)
                    || !super::orders::reachable(rules,obs,unit.entity_id,post)
                    || !super::safety::safe_leg(&guns,unit.cell,post,false)
                {continue;}
                let crowd=brain.asset_guard_posts.values().filter(|record|
                    squared_distance(record.post,post)<=3*3).count() as i32;
                let near_asset=squared_distance(unit.cell,cell)<=6*6;
                let score=(squared_distance(unit.cell,post).saturating_add(crowd*100)
                    .saturating_add(if local>0 && !near_asset {1000}else{0}),
                    unit.entity_id,post);
                if best.is_none_or(|old|score<old){best=Some(score);}
            }
        }
        let Some((_,actor,post))=best else {continue;};
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            actor,TrackedKind::Guard,None,Some(post),Goal::GuardAt{cell:post}) {
            brain.asset_guards.insert(actor,id);
            brain.census.unavailable.insert(actor);
            brain.census.exclusive.insert(actor);
            if let Some(unit)=live.iter().find(|u|u.entity_id==actor) {
                brain.asset_guard_posts.insert(actor,GuardPost::new(post,unit.cell,now,Some(now)));
            }
            log::info!("auto play: v61_asset_guard tick={now} actor={actor} target={id} post={post:?}");
            break;
        }
    }
}

fn high_value_prize(rules: &RuleSet, ty: &crate::rules::object_type::ObjectType) -> bool {
    ty.build_const_eligible() || ty.construction_yard
        || rules.build_tech_types.iter().any(|name| *name == ty.id)
        || ty.super_weapon.is_some() || ty.super_weapon2.is_some()
}

fn guarded_prize(rules: &RuleSet, ty: &crate::rules::object_type::ObjectType) -> bool {
    high_value_prize(rules, ty) || super::orders::strategic_public_asset(ty)
        || ty.factory_type().is_some()
}

// Garrison release is owned by the native damage/occupancy engine.
// A shortage of mobile defenders must not itself cause Unload.

/// Reconfigure one safe, GI-loaded gunner IFV as a mechanic carrier.
/// Without this step a base that already filled all its IFVs with riflemen
/// could never create the requested engineer IFV, regardless of how many
/// engineers were produced. `Unload` is a normal player order; the native
/// passenger implementation chooses where the exiting soldier can stand.
pub(super) fn free_repair_ifv_seat(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    if brain.director.under_attack_now() || brain.director.recovering_income() { return; }
    let Some(base) = brain.census.base_cell else { return; };
    let available_engineers = brain.census.units.iter().filter(|unit|
        unit.controllable() && unit.traits.engineer && !unit.in_service()
            && obs.inside_transport(unit.entity_id).is_none()).count();
    if available_engineers < 2 { return; }
    let wounded = brain.census.units.iter().any(|unit|
        unit.traits.combat && unit.health_permille < 850
            && obs.entity_type(rules,unit.entity_id).is_some_and(|ty|
                ty.category == ObjectCategory::Vehicle));
    let tanks = brain.census.units.iter().filter(|unit| unit.traits.combat
        && obs.entity_type(rules,unit.entity_id).is_some_and(|ty|
            ty.category == ObjectCategory::Vehicle)).count();
    if !wounded && (tanks < 5 || obs.credits() < 3_000) { return; }
    if brain.census.units.iter().any(|unit|
        repair_ifv_loaded(rules, obs, &brain.census, unit.entity_id))
        || brain.repair_ifv_pending.iter().any(|(id,until)|obs.tick()<*until && obs.owns_object(*id))
    { return; }
    let aa_stock = super::composition::boarding_air_stock(brain,rules,obs);
    let has_empty_chassis = brain.census.units.iter().any(|unit| {
        obs.entity_type(rules, unit.entity_id).is_some_and(|ty| ty.gunner)
            && obs.passengers(unit.entity_id) == 0
            && !super::composition::preserve_air_carrier(rules,obs,unit,aa_stock)
            && squared_distance(base, unit.cell) <= 18 * 18
    });
    if has_empty_chassis { return; }
    let Some(carrier) = brain.census.units.iter().filter(|unit|
        unit.controllable() && !unit.in_service()
            && !brain.specialist_shuttles.contains_key(&unit.entity_id)
            && !ordered_this_frame(out,unit.entity_id)
            && !brain.tracked.held(obs.tick(),unit.entity_id)
            && obs.attack_target(unit.entity_id).is_none()
            && squared_distance(base,unit.cell) <= 18 * 18
            && obs.passengers(unit.entity_id) > 0
            && obs.entity_type(rules,unit.entity_id).is_some_and(|ty| ty.gunner)
            && !super::composition::preserve_air_carrier(rules,obs,unit,aa_stock)
            && !brain.repair_ifv_pending.contains_key(&unit.entity_id)
            && obs.nearest_visible_enemy_sq(unit.cell,9).is_none())
        .min_by_key(|unit|unit.entity_id) else { return; };
    if issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
        carrier.entity_id, TrackedKind::Enter, None, None, Goal::Unload) {
        brain.repair_ifv_pending.insert(carrier.entity_id,
            obs.tick().saturating_add(450));
        log::info!("auto play: unload IFV {} to create mechanic seat",carrier.entity_id);
    }
}

/// Boarding one nearby reserve soldier into IFV (Gunner) or Battle Fortress
/// (OpenTopped) changes the vehicle's weapon behaviour in the *native* engine.
/// Unlike ordinary APC delivery, combat carriers must never auto-unload at
/// the enemy gate. Restrict boarding to spare defenders to avoid dismantling
/// an assault wave — a known regression from generic carrier logic.
pub(super) fn combat_carriers(brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox) {
    if brain.director.recovering_income() || brain.director.under_attack_now()
        || obs.tick() < brain.combat_board_after { return; }
    brain.repair_ifv_pending.retain(|_, until| *until > obs.tick());
    let reserves = brain.squads.squad(Role::Defend)
        .map(|s| s.members.clone()).unwrap_or_default();
    // Mechanics are a separate service, not two riflemen borrowed from the
    // defend squad. The ordinary combat boarding floor still applies below.
    let attackers = brain.squads.squad(Role::Attack)
        .map(|s| s.members.clone()).unwrap_or_default();
    // Once a mechanic is riding a repair IFV, another vehicle must not spend
    // the next engineer. This specialist remains behind the main tank wave.
    let repair_carrier_exists = brain.census.units.iter().any(|u| {
        obs.entity_type(rules, u.entity_id).is_some_and(|carrier_ty| {
            carrier_ty.gunner && brain.census.units.iter().any(|passenger| {
                obs.inside_transport(passenger.entity_id) == Some(u.entity_id)
                    && obs.entity_type(rules, passenger.entity_id).is_some_and(|kind|
                        gunner_repairs(rules, carrier_ty, kind.ifv_mode))
            })
        })
    });
    let pending_mechanic = brain.repair_ifv_pending.iter()
        .filter(|(id,until)|obs.tick()<**until && obs.owns_object(**id))
        .map(|(&id,_)|id).min();
    let mut aa_stock = None;
    for carrier in &brain.census.units {
        if !carrier.controllable() || carrier.in_service()
            || brain.specialist_shuttles.contains_key(&carrier.entity_id)
            || ordered_this_frame(out, carrier.entity_id) { continue; }
        let Some(ty) = obs.entity_type(rules, carrier.entity_id) else { continue; };
        if ty.category != ObjectCategory::Vehicle || ty.naval
            || !(ty.gunner || ty.open_topped) || ty.passengers <= 0
            || obs.passengers(carrier.entity_id) >= ty.passengers as usize
            || brain.tracked.pending_enterers(obs.tick(), carrier.entity_id)
                .any(|passenger| obs.inside_transport(passenger) != Some(carrier.entity_id))
        { continue; }
        // A gunner carrier's passenger IFVMode is the native weapon selector.
        // Prefer a mode not already represented in our loaded IFVs; a row of
        // identical rifleman IFVs throws away the mechanic the player values.
        // For an open-top fortress, longer-range infantry can fire from cover.
        let mut modes = std::collections::BTreeMap::<i32, usize>::new();
        if ty.gunner {
            for passenger in &brain.census.units {
                let Some(parent) = obs.inside_transport(passenger.entity_id) else { continue; };
                if !obs.entity_type(rules, parent).is_some_and(|kind| kind.gunner) {
                    continue;
                }
                if let Some(kind) = obs.entity_type(rules, passenger.entity_id) {
                    *modes.entry(kind.ifv_mode).or_default() += 1;
                }
            }
        }
        // An Engineer's native IFVMode selects a *negative-damage* repair
        // weapon, rather than a passenger rifle. Only take a spare engineer
        // when there is a damaged friendly vehicle to heal. The sole engineer
        // is reserved for capturing public assets, not consumed as a gunner.
        let stock = *aa_stock.get_or_insert_with(||super::composition::boarding_air_stock(brain,rules,obs));
        let wounded_vehicles = brain.census.units.iter().filter(|u| {
            u.health_permille < 850 && u.traits.combat
                && obs.entity_type(rules, u.entity_id)
                    .is_some_and(|kind| kind.category == ObjectCategory::Vehicle)
        }).count();
        let engineer_count = brain.census.units.iter().filter(|u| {
            u.traits.engineer && u.controllable() && !u.in_service()
        }).count();
        let tank_force = brain.census.units.iter().filter(|u| u.traits.combat
            && obs.entity_type(rules,u.entity_id).is_some_and(|kind|
                kind.category == ObjectCategory::Vehicle)).count();
        let prepare_repair = wounded_vehicles > 0
            || (tank_force >= 5 && obs.credits() >= 3_000);
        let home = brain.census.base_cell.is_some_and(|base|
            squared_distance(base, carrier.cell) <= 18 * 18);
        // Prefer one specialist chassis. Keep its seat free until a second
        // engineer is trained: otherwise normal reserve infantry fills it
        // with riflemen first, and the mechanic never gets a slot.
        let selected_repair_carrier = ty.gunner && !repair_carrier_exists
            && (prepare_repair || pending_mechanic==Some(carrier.entity_id)) && home
            && super::composition::repair_carrier_allowed(brain,rules,obs,carrier,stock)
            && match pending_mechanic {
                Some(id) => id==carrier.entity_id,
                None => brain.census.units.iter().filter(|unit| {
                    unit.controllable() && !unit.in_service()
                        && obs.entity_type(rules, unit.entity_id).is_some_and(|kind| kind.gunner)
                        && super::composition::repair_carrier_allowed(brain,rules,obs,unit,stock)
                        && brain.census.base_cell.is_some_and(|base|
                            squared_distance(base, unit.cell) <= 18 * 18)
                }).filter(|unit| obs.passengers(unit.entity_id) == 0)
                  .map(|unit| unit.entity_id).min() == Some(carrier.entity_id),
            };
        if selected_repair_carrier && engineer_count < 2 { continue; }
        if selected_repair_carrier
            && engineer_count >= 2
            && (!attackers.contains(&carrier.entity_id)
                || brain.census.base_cell.is_some_and(|home|
                    squared_distance(home, carrier.cell) <= 18 * 18))
            && obs.attack_target(carrier.entity_id).is_none() {
            let engineer = brain.census.units.iter()
                .filter(|u| u.traits.engineer && u.controllable() && !u.in_service()
                    && !brain.specialist_shuttles.values().any(|trip|trip.has_passenger(u.entity_id))
                    && !ordered_this_frame(out, u.entity_id)
                    && !brain.tracked.held(obs.tick(), u.entity_id)
                    && obs.can_enter_transport(rules, u.entity_id, carrier.entity_id)
                    && squared_distance(u.cell, carrier.cell) <= 24 * 24)
                .filter(|u| obs.entity_type(rules, u.entity_id)
                    .is_some_and(|engineer_ty| gunner_repairs(rules, ty, engineer_ty.ifv_mode)))
                .min_by_key(|u| (squared_distance(u.cell, carrier.cell), u.entity_id));
            if let Some(engineer) = engineer {
                let near = squared_distance(engineer.cell, carrier.cell)
                    <= CARRIER_BOARD_RANGE * CARRIER_BOARD_RANGE;
                let issued = if near {
                    issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
                        engineer.entity_id, TrackedKind::Enter, Some(carrier.entity_id),
                        Some(carrier.cell), Goal::Enter { target: carrier.entity_id })
                } else if !brain.tracked.held(obs.tick(), carrier.entity_id)
                    && obs.nearest_visible_enemy_sq(engineer.cell,8).is_none() {
                    // The IFV is faster than a fragile engineer. Drive the
                    // empty carrier to the protected infantry instead of
                    // asking an engineer to cross the battlefield alone.
                    issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
                        carrier.entity_id, TrackedKind::Move, None,
                        Some(engineer.cell), Goal::Move { cell: engineer.cell })
                } else { false };
                if issued {
                    brain.combat_board_after = obs.tick().saturating_add(CARRIER_RETRY);
                    brain.repair_ifv_pending.insert(carrier.entity_id,
                        obs.tick().saturating_add(300));
                    log::info!("auto play: engineer {} repair IFV rendezvous {} near={near}",
                        engineer.entity_id, carrier.entity_id);
                    break;
                }
                // Reserve the free Gunner seat for the requested engineer;
                // do not fill it with a rifleman in this same frame.
                continue;
            }
        }
        // Never immediately fill a selected mechanic seat with a GI when the
        // engineer is not within reach this frame. The long rendezvous is a
        // mission, not an invitation to change the chassis weapon again.
        if selected_repair_carrier || brain.repair_ifv_pending.contains_key(&carrier.entity_id)
            || reserves.len() < 2
            || (ty.gunner && super::composition::preserve_air_carrier(rules,obs,carrier,stock)) {
            continue;
        }
        // A Battle-Fortress style platform gets no firepower from seats that
        // never fill. Bring the *vehicle* to nearby reserved infantry while
        // safe, then use the native Enter order in range. Never march an
        // unsupported rifleman across an active battle to a front-line hull.
        if ty.open_topped && obs.passengers(carrier.entity_id) < ty.passengers as usize
            && !brain.director.under_attack_now()
            && brain.census.base_cell.is_some_and(|home|
                squared_distance(home, carrier.cell) <= 20 * 20)
            && !brain.tracked.held(obs.tick(), carrier.entity_id)
        {
            let rendezvous = brain.census.units.iter()
                .filter(|inf| inf.slot == super::census::Slot::Infantry
                    && reserves.contains(&inf.entity_id) && inf.controllable()
                    && inf.traits.combat && !inf.in_service()
                    && !ordered_this_frame(out, inf.entity_id)
                    && !brain.tracked.held(obs.tick(), inf.entity_id)
                    && obs.can_enter_transport(rules, inf.entity_id, carrier.entity_id)
                    && squared_distance(inf.cell, carrier.cell) <= 18 * 18
                    && squared_distance(inf.cell, carrier.cell) >
                        CARRIER_BOARD_RANGE * CARRIER_BOARD_RANGE)
                .filter(|inf| obs.nearest_visible_enemy_sq(inf.cell,10).is_none())
                .filter(|inf| obs.can_reach(ty.movement_zone, carrier.cell, inf.cell))
                .min_by_key(|inf| (squared_distance(inf.cell, carrier.cell), inf.entity_id));
            if let Some(inf) = rendezvous
                && issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
                    carrier.entity_id, TrackedKind::Move, None, Some(inf.cell),
                    Goal::Move { cell: inf.cell })
            {
                brain.combat_board_after = obs.tick().saturating_add(CARRIER_RETRY);
                continue;
            }
        }
        let soldiers = brain.census.units.iter()
            .filter(|unit| unit.slot == super::census::Slot::Infantry
                && reserves.contains(&unit.entity_id) && unit.controllable()
                && unit.traits.combat && !unit.traits.engineer && !unit.traits.spy
                && !unit.in_service() && !ordered_this_frame(out, unit.entity_id)
                && !brain.tracked.held(obs.tick(), unit.entity_id)
                && obs.can_enter_transport(rules, unit.entity_id, carrier.entity_id)
                && squared_distance(carrier.cell, unit.cell)
                    <= CARRIER_BOARD_RANGE * CARRIER_BOARD_RANGE)
            // Empty seats are preferable to loading someone who contributes
            // no safe, real damage. Suicide and negative-damage modes require
            // a specialist task instead of being treated as generic guns.
            .filter(|unit| obs.entity_type(rules, unit.entity_id).is_some_and(|passenger|
                super::combinations::passenger_value(rules, obs, ty, passenger, carrier.cell) > 0));
        let soldier = soldiers.max_by_key(|unit| {
            let passenger = obs.entity_type(rules, unit.entity_id);
            let mode = passenger.map_or(0, |kind| kind.ifv_mode);
            let value = passenger.map_or(0, |kind|
                super::combinations::passenger_value(rules, obs, ty, kind, carrier.cell));
            // Repetition is useful only if it answers current threats; a
            // distinctive weapon mode should win a close tie, not override a
            // clearly superior anti-air/anti-armour configuration.
            let diversity = if ty.gunner {
                i64::try_from(modes.get(&mode).copied().unwrap_or(0))
                    .unwrap_or(i64::MAX).saturating_mul(20)
            } else { 0 };
            (value.saturating_sub(diversity),
                -i64::from(squared_distance(unit.cell, carrier.cell)),
                std::cmp::Reverse(unit.entity_id))
        });
        let Some(soldier) = soldier else { continue; };
        if issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
            soldier.entity_id, TrackedKind::Enter, Some(carrier.entity_id), Some(carrier.cell),
            Goal::Enter { target: carrier.entity_id }) {
            brain.combat_board_after = obs.tick().saturating_add(CARRIER_RETRY);
            break;
        }
    }
}

/// Native Gunner mode points to the carrier's weapon slot, not to the
/// Engineer's own primary weapon. Negative damage is the normal repair
/// bullet; this also covers a mod's equivalent mode without a type-name list.
pub(super) fn gunner_repairs(
    rules: &RuleSet, carrier: &crate::rules::object_type::ObjectType, mode: i32,
) -> bool {
    usize::try_from(mode).ok().and_then(|slot| carrier.weapon_at(slot))
        .and_then(|name| rules.weapon(name))
        .is_some_and(|weapon| weapon.damage < 0)
}

/// A loaded engineer IFV is a workshop, not an expendable lone assault car.
pub(super) fn repair_ifv_loaded(
    rules: &RuleSet, obs: &Observation<'_>, census: &super::census::Census,
    carrier: u64,
) -> bool {
    let Some(ty) = obs.entity_type(rules, carrier) else { return false; };
    ty.gunner && census.units.iter().any(|passenger| {
        obs.inside_transport(passenger.entity_id) == Some(carrier)
            && obs.entity_type(rules, passenger.entity_id).is_some_and(|kind|
                gunner_repairs(rules, ty, kind.ifv_mode))
    })
}

/// Repair IFVs need to *stop* next to a damaged tank and enter native Guard
/// so the healer's short Guard scan can choose it. Repeated Move orders would
/// continuously reset that scan. No direct health edits are ever made.
pub(super) fn field_healer(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->bool {
    let Some(ty)=obs.entity_type(rules,actor) else{return false;};
    matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
        && !ty.spawned && ty.speed>0
        && (0..ty.weapon_record_count()).filter_map(|slot|obs.observed_actor_weapon(rules,actor,slot))
            .any(|w|w.damage<0 && !w.never_use)
        && !(0..ty.weapon_record_count()).filter_map(|slot|obs.observed_actor_weapon(rules,actor,slot))
            .any(|w|w.damage>0 && !w.never_use)
}

pub(super) fn field_heal_compatible(rules:&RuleSet,obs:&Observation<'_>,healer:u64,target:u64)->bool {
    if healer==target || !obs.owns_object(healer) || !obs.owns_object(target) {return false;}
    let Some(ty)=obs.entity_type(rules,healer) else{return false;};
    let Some(victim)=obs.entity_type(rules,target) else{return false;};
    matches!(victim.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
        && (0..ty.weapon_record_count()).filter_map(|slot|obs.observed_actor_weapon(rules,healer,slot))
            .any(|w|w.damage<0 && !w.never_use && rules.weapon_projectile(w).is_some_and(|p|p.ag)
                && w.warhead.as_deref().and_then(|name|rules.warhead(name)).is_some_and(|head|
                    f64::from_bits(head.interaction(victim.armor_id()).multiplier().bits())>0.0))
}

pub(super) fn repair_ifvs(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    let now=obs.tick();
    if now%15!=0 {return;}
    brain.repair_ifv_after.retain(|_,until|now<*until);
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut claimed=std::collections::BTreeSet::new();
    for carrier in &brain.census.units {
        let id=carrier.entity_id;
        if !carrier.controllable() || carrier.in_service()
            || brain.specialist_shuttles.contains_key(&id)
            || brain.safety.reserved(rules,obs,carrier)
            || ordered_this_frame(out,id) || brain.tracked.held(now,id)
            || brain.repair_ifv_after.contains_key(&id)
            || brain.tracked.tasks.get(id).is_some()
            || brain.census.factory_handoffs.contains_key(&id)
            || !field_healer(rules,obs,id) {continue;}
        let Some(ty)=obs.entity_type(rules,id) else{continue;};
        let guns=super::safety::envelopes(rules,obs,id,&visible,true);
        // Repair a safe, stationary patient first, not a healthy vehicle
        // currently marching into battle. The native Guard healer scan
        // still owns the actual shot/repair, never set the patient's HP.
        let wounded=brain.census.units.iter().filter(|u|
            u.controllable() && u.entity_id!=id && !u.in_service()
            && u.health_permille>0 && u.health_permille<950
            && !brain.safety.field_retry(u.entity_id,now)
            && !claimed.contains(&u.entity_id)
            && !obs.own_repair_service(rules,u.entity_id)
            && obs.inside_transport(u.entity_id).is_none()
            && squared_distance(u.cell,carrier.cell)<=28*28
            && field_heal_compatible(rules,obs,id,u.entity_id)
            && (brain.safety.reserved(rules,obs,u)
                || (obs.attack_target(u.entity_id).is_none() && obs.destination(u.entity_id).is_none()))
            && super::safety::safe_leg(&guns,carrier.cell,u.cell,false)
            && !visible.iter().any(|e|squared_distance(e.cell,u.cell)<=6*6
                && obs.can_hurt(rules,e.entity_id,u.entity_id)))
            .min_by_key(|u|(!brain.charge_rotating.contains_key(&u.entity_id),
                !obs.own_elite(u.entity_id),u.health_permille,
                squared_distance(u.cell,carrier.cell),u.entity_id));
        let Some(patient)=wounded else{continue;};
        let near=squared_distance(carrier.cell,patient.cell)<=2*2;
        let (goal,post)=if near {
            (Goal::Guard,None)
        }else{
            let post=[(1,0),(-1,0),(0,1),(0,-1),(1,1),(-1,1),(1,-1),(-1,-1)]
                .into_iter().filter_map(|(dx,dy)|{
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(patient.cell.0)+dx),
                        u16::try_from(i32::from(patient.cell.1)+dy)) else{return None;};
                    let cell=(x,y);
                    (obs.is_cell_in_playfield(x,y) && obs.is_ground_walkable(x,y)
                        && obs.can_reach(ty.movement_zone,carrier.cell,cell)
                        && super::safety::safe_leg(&guns,carrier.cell,cell,false))
                        .then_some(cell)
                }).min_by_key(|cell|{
                    let occupied=brain.census.units.iter().filter(|u|u.entity_id!=id
                        && squared_distance(u.cell,*cell)<=1).count();
                    (occupied,squared_distance(carrier.cell,*cell),*cell)
                });
            let Some(post)=post else{continue;};
            (Goal::GuardAt{cell:post},Some(post))
        };
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            id,TrackedKind::Guard,None,post,goal) {
            brain.repair_ifv_after.insert(id,now.saturating_add(if near {120}else{180}));
            claimed.insert(patient.entity_id);
            log::debug!("auto play: v63_field_healer tick={now} actor={id} patient={} hp={}",
                patient.entity_id,patient.health_permille);
            if claimed.len()>=3 {break;}
        }
    }
}

/// Siege Choppers trade mobility for artillery reach when they find a secure
/// firing position near a *visible* enemy building. Never deploy into nearby
/// enemy fire or on an unknown enemy position. Native deploy owns the anim and
/// weapon swap; this pass only presses the player's D-key equivalent.
pub(super) fn siege_artillery(brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox) {
    for unit in &brain.census.units {
        if !unit.controllable() || unit.in_service()
            || brain.joint_ops.reserves(unit.entity_id)
            || ordered_this_frame(out, unit.entity_id) { continue; }
        let Some(ty) = obs.entity_type(rules, unit.entity_id) else { continue; };
        if !(ty.is_simple_deployer && ty.deploy_to_land) { continue; }
        if brain.siege_toggle_after.get(&unit.entity_id).is_some_and(|until| *until > obs.tick()) {
            continue;
        }
        let danger = obs.visible_enemy_entities().any(|enemy|
            squared_distance(unit.cell, enemy.cell) <= SIEGE_DANGER_RANGE * SIEGE_DANGER_RANGE);
        let objective = obs.visible_enemy_entities().any(|enemy|
            obs.entity_type(rules, enemy.entity_id)
                .is_some_and(|target| target.category == ObjectCategory::Building)
            && squared_distance(unit.cell, enemy.cell) <= SIEGE_DEPLOY_RANGE * SIEGE_DEPLOY_RANGE);
        let deployed = obs.is_deployed(unit.entity_id);
        // Debounce both directions; only undeploy when clearly out of combat.
        let toggle = (!deployed && objective && !danger)
            || (deployed && !objective && !danger);
        if !toggle { continue; }
        if issue_tracked(&mut brain.tracked, brain.trace, out, rules, obs,
            unit.entity_id, TrackedKind::Deploy, None, None, Goal::Deploy) {
            brain.siege_toggle_after.insert(unit.entity_id,
                obs.tick().saturating_add(SIEGE_LOCK_FRAMES));
            break;
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn v62_a_rescue_attempt_cannot_indefinitely_extend_victim_protection() {
        let mut windows=std::collections::BTreeMap::new();
        open_liberation_window(&mut windows,9,10,100);
        open_liberation_window(&mut windows,9,10,200);
        assert_eq!(windows.get(&9),Some(&(10,100+LIBERATION_WINDOW)));
    }

    #[test]
    fn aircraft_trigger_home_alert_before_ground_units() {
        assert_eq!(alarm_radius(false), BASE_ALERT_RADIUS);
        assert_eq!(alarm_radius(true), AIR_ALERT_RADIUS);
        assert!(alarm_radius(true) > alarm_radius(false));
    }

    #[test]
    fn retail_gunner_and_open_topped_vehicles_use_native_passenger_modes() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let ifv = rules.object("FV").expect("retail IFV");
        let fortress = rules.object("BFRT").expect("retail battle fortress");
        let chopper = rules.object("SCHP").expect("retail siege chopper");
        assert!(ifv.gunner && ifv.passengers > 0);
        assert!(fortress.open_topped && fortress.passengers > 0);
        assert!(chopper.is_simple_deployer && chopper.deploy_to_land);
    }

    #[test]
    fn engineer_ifv_mode_selects_a_native_healing_weapon() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let ifv = rules.object("FV").expect("IFV");
        let engineer = rules.object("ENGINEER").expect("Engineer");
        assert!(gunner_repairs(&rules, ifv, engineer.ifv_mode));
        let rifleman = rules.object("E1").expect("GI");
        assert!(!gunner_repairs(&rules, ifv, rifleman.ifv_mode));
    }

    #[test]
    fn prizes_include_tech_and_income_but_not_any_building() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        assert!(guarded_prize(&rules, rules.object("GATECH").expect("battle lab")));
        assert!(guarded_prize(&rules, rules.object("CAOILD").expect("oil derrick")));
    }

    #[test]
    fn caps_keep_specialist_micro_from_flooding_the_order_budget() {
        assert!(SIEGE_LOCK_FRAMES > CARRIER_RETRY);
        assert!(BASE_ALERT_RADIUS < DEFENDER_REACH);
        assert!(CARRIER_BOARD_RANGE < DEFENDER_REACH);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v30_airborne_detection_tests {
    use super::*;

    #[test]
    fn balloon_hover_is_anti_air_even_when_declared_as_vehicle() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let kirov = rules.object("ZEP").expect("kirov");
        let tank = rules.object("APOC").expect("apocalypse tank");
        assert!(airborne(kirov, false));
        assert!(!airborne(tank, false));
        assert!(super::super::tactics::emergency_threat_score(&rules, kirov) >= 900);
        assert!(super::super::tactics::emergency_threat_score(
            &rules, rules.object("TANY").expect("C4 commando")) >= 900);
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn v82_mine_contact_survives_worker_absence_without_owning_the_entire_map() {
    let known=std::collections::BTreeMap::from([((42,40),9u8),((90,90),9),((44,43),2)]);
    assert_eq!(nearby_known_mineral(&known,&[(20,40)],(43,40),4),Some((42,40)));
    assert_eq!(nearby_known_mineral(&known,&[(20,40)],(90,90),4),None);
    assert_eq!(nearby_known_mineral(&known,&[(20,40)],(60,40),4),None);
    assert_eq!(nearby_known_mineral(&known,&[],(43,40),4),None);
}

#[cfg(all(test,tests_sim_p_s))]
mod u8_controller_tests {
    use super::*;
    #[test]
    fn controller_work_budget_rotates_both_priority_classes() {
        let mut contacts:Vec<_>=(0..20).map(|id|(id>=10,0,id)).collect();
        let first=controller_review_batch(&mut contacts,0);
        // Restore ordering as the planner does before every review.
        contacts.sort_unstable();
        let second=controller_review_batch(&mut contacts,1);
        assert_eq!(first.len(),12);
        assert_eq!(second.len(),12);
        assert!(second.iter().any(|v|v.2==9));
        assert!(second.iter().any(|v|v.2>=14));
        assert!(first.iter().chain(second.iter()).any(|v|!v.0));
        assert!(first.iter().chain(second.iter()).any(|v|v.0));
    }
    #[test]
    fn response_credit_is_not_a_hit_receipt() {
        use crate::rules::combat_capability::FireEstimate;
        let fire=FireEstimate{output90_milli:180_000,..Default::default()};
        assert_eq!(response_credit(fire,45,true),90_000);
        assert_eq!(response_credit(fire,45,false),0);
        assert_eq!(response_credit(FireEstimate{uncertain:true,..fire},45,true),0);
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn u26_guard_pressure_is_not_a_permanent_peak_or_a_quiet_quota(){
    assert_eq!(observed_guard_demand(10,None,None),(0,10));
    assert_eq!(observed_guard_demand(20,Some(400),Some((900,10))),(400,20));
    assert_eq!(observed_guard_demand(469,None,Some((400,20))),(400,20));
    assert_eq!(observed_guard_demand(470,None,Some((400,20))),(0,470));
    assert_eq!(observed_guard_demand(500,Some(0),None),(1,500));
}

#[cfg(all(test, tests_sim_p_s))]
mod u27_defence_regressions{
    use super::*;
    #[test]
    fn identical_local_contacts_share_a_single_demand_but_other_threats_do_not(){
        let sites=[(10,(10,10),true,12),(11,(15,10),true,7),
            (12,(10,14),true,7),(13,(100,100),true,7),
            (14,(11,11),true,7),(15,(12,12),true,7)];
        let signatures=BTreeMap::from([(10,vec![81,82]),(11,vec![81,82]),
            (12,vec![81,83]),(13,vec![81,82]),(14,vec![]),(15,vec![])]);
        assert_eq!(guard_district_aliases(&sites,&signatures),BTreeMap::from([(11,10)]));
    }

    #[test]
    fn shrinking_threat_releases_only_surplus_without_revoking_live_fire(){
        let credits=vec![(1,600,true),(2,200,false),(3,150,false),(4,0,false)];
        assert_eq!(surplus_guard_releases(700,0,credits.clone()),vec![4,3]);
        assert_eq!(surplus_guard_releases(950,0,credits.clone()),vec![4]);
        assert_eq!(surplus_guard_releases(400,500,credits),vec![4,3,2]);
        assert!(surplus_guard_releases(1000,0,vec![(1,400,false)]).is_empty());
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod p34_counter_route_tests{
    use super::*;
    use crate::sim::mission::MissionType;

    #[test]
    fn ap020_p3_counter_native_mission(){
        let attack=Goal::Attack{target:7};
        let movement=Goal::Move{cell:(3,4)};
        assert!(counter_native_matches(attack,Some(MissionType::Attack),Some(7),None));
        assert!(!counter_native_matches(attack,Some(MissionType::Move),Some(7),None));
        assert!(!counter_native_matches(attack,Some(MissionType::Attack),Some(8),None));
        assert!(counter_native_matches(movement,Some(MissionType::Move),None,Some((3,4))));
        assert!(!counter_native_matches(movement,Some(MissionType::Attack),None,Some((3,4))));
        assert!(!counter_native_matches(movement,None,None,Some((3,4))));
        assert!(!counter_native_matches(Goal::Stop,None,None,None));
    }

    #[test]
    fn ap020_p3_counter_prefix_veto(){
        let route=[(1,1),(2,1),(3,1),(4,1)];
        let mut checked=Vec::new();
        assert!(!counter_prefix_safe((1,1),&route,|a,b|{
            checked.push((a,b));b!=(3,1)
        }));
        assert_eq!(checked,vec![((1,1),(2,1)),((2,1),(3,1))]);
        assert!(counter_prefix_safe((1,1),&route,|_,_|true));
        assert!(counter_prefix_safe((1,1),&[],|_,_|panic!("no segment")));
    }
}
