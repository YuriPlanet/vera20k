//! V49: bounded, rule-derived forecast for one *concentrated* armoured wave.
//! This is an AutoPlay heuristic, not a replica of native combat resolution.
//! Enemy inputs are current visible entities only. Unknown effects are a reason
//! to choose standoff or another front, not free damage for our tanks.
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::control::Goal;
use crate::sim::control::observation::{EnemyEntity, Engage, Observation};
use super::super::{orders, siege_counter, tactics, census::{Slot, Unit}};
use super::cell_distance;

pub(super) const MIN_COLUMN: usize = 3;
pub(super) const MIN_CONTINUATION: usize = 2;
pub(super) const MAX_COHORT_SEARCH: usize = 48;
const DECISIVE_START:usize=8;
const DECISIVE_REMAIN:usize=4;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Mode { Normal, DecisiveBattery, DecisiveController }
impl Mode {
    pub(super) fn decisive(self)->bool {self!=Self::Normal}
    pub(super) fn minimum(self)->usize {
        if self.decisive(){DECISIVE_REMAIN}else{MIN_CONTINUATION}
    }
    fn start(self)->usize {
        if self.decisive(){DECISIVE_START}else{MIN_COLUMN}
    }
}


/// Sample geometrically growing actual local cohorts. A work budget for
/// selecting a leader is not a limit on the number of fighters available.
pub(super) fn cohort_prefixes(n:usize,mode:Mode)->Vec<usize>{
    let mut size=mode.start();
    let mut result=Vec::new();
    if n<size{return result;}
    loop {
        result.push(size);
        if size==n{break;}
        size=size.saturating_mul(2).min(n);
    }
    result
}

/// Candidates are already ordered by distance to the visible battery and ID.
/// Prefer the densest actual local group; proximity breaks ties. Never use
/// all-map army size as a substitute for a physically assembled wave.
pub(super) fn cohesive_leader(cells: &[(u16,u16)]) -> Option<(u16,u16)> {
    let pool=&cells[..cells.len().min(MAX_COHORT_SEARCH)];
    pool.iter().copied().enumerate()
        .max_by_key(|(index,cell)|(
            cells.iter().filter(|other|cell_distance(**other,*cell)<=8).count(),
            std::cmp::Reverse(*index)))
        .map(|(_,cell)|cell)
}

#[derive(Clone, Copy, Debug)]
struct Fire { dps_milli: i64, volley: i64, reach: i32, splash: bool }

fn direct_weapon(rules:&RuleSet,weapon:&WeaponType,target:&ObjectType)->Option<Fire> {
    use crate::rules::combat_capability::{WeaponMatch,weapon_match};
    let WeaponMatch::Direct(fire)=weapon_match(rules,weapon,target,false) else{return None;};
    let head=rules.weapon_warhead(weapon)?;
    // Shared model uses thousandths of HP per 90 frames; the assault
    // forecast uses thousandths of HP per frame and whole opening HP.
    let dps_milli=(fire.output90_milli/90).max(1) as i64;
    let volley=fire.volley_milli.div_ceil(1000) as i64;
    Some(Fire{dps_milli,volley,reach:fire.range_cells(),splash:head.cell_spread_f64>0.5})
}

fn fire(rules:&RuleSet,obs:&Observation<'_>,actor:u64,ty:&ObjectType,
    victim:&ObjectType)->Option<Fire> {
    let count=if ty.gunner {1}else{ty.weapon_record_count()
        .max(if ty.category==ObjectCategory::Building {2}else{0})};
    (0..count).filter_map(|slot|direct_weapon(rules,
        obs.observed_actor_weapon(rules,actor,slot)?,victim))
        .max_by_key(|f|(f.dps_milli,f.reach))
}

pub(super) fn eligible(rules: &RuleSet, obs: &Observation<'_>, unit: &Unit,
    battery: EnemyEntity) -> bool {
    if !unit.controllable() || unit.in_service() || unit.slot != Slot::Vehicle
        || !unit.traits.combat || unit.traits.yard_maker || unit.traits.harvester
        || unit.traits.irreplaceable || unit.traits.suicide
        || unit.health_permille < 700 || obs.is_deployed(unit.entity_id) { return false; }
    let Some(ty) = obs.entity_type(rules,unit.entity_id) else { return false; };
    let Some(target) = obs.entity_type(rules,battery.entity_id) else { return false; };
    if (unit.traits.carries && !ty.gunner) || ty.naval || ty.balloon_hover || ty.jumpjet
        || ty.speed<=0
        || !orders::admits(rules,obs,unit.entity_id,&Goal::Attack {target:battery.entity_id})
        || fire(rules,obs,unit.entity_id,ty,target).is_none() { return false; }
    let reply=obs.fire_estimate(rules,battery.entity_id,unit.entity_id);
    let own=obs.fire_estimate(rules,unit.entity_id,battery.entity_id);
    let hp=obs.health(unit.entity_id).unwrap_or(0).max(0) as u64;
    if hp==0 || (reply.volley_milli>=hp*1000
        && own.direct_reach_cells<=reply.direct_reach_cells.saturating_add(1))
    {return false;}
    obs.engage(rules,unit.entity_id,battery.entity_id)==Engage::Ready
        || orders::building_approachable(obs,ty.movement_zone,unit.cell,battery.cell)
}

fn decisive_fire(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    victim:&ObjectType)->Option<Fire> {
    fire(rules,obs,actor,obs.entity_type(rules,actor)?,victim)
}

/// Only the selected visible single-slot infantry controller is a
/// risk-budgetable contact. Infinite/multi-slot controllers and towers
/// keep the ordinary strict control exclusion.
pub(super) fn single_controller_rof(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->Option<i32> {
    let ty=obs.entity_type(rules,actor)?;
    if ty.category!=ObjectCategory::Infantry || !obs.is_hostile(actor)
        || obs.observed_object_cell(actor).is_none() {return None;}
    let w=obs.observed_actor_weapon(rules,actor,0)?;
    let h=rules.warhead(w.warhead.as_deref()?)?;
    if !h.mind_control || w.never_use || w.infinite_mind_control
        || (!rules.ra2() && w.damage!=1) || w.rof<=0 || w.burst>1
    {return None;}
    // An additional actual controller weapon could shorten the shot cycle.
    if (1..ty.weapon_record_count()).filter_map(|slot|obs.observed_actor_weapon(rules,actor,slot))
        .any(|other|!other.never_use && other.warhead.as_deref().and_then(|id|rules.warhead(id))
            .is_some_and(|wh|wh.mind_control)) {return None;}
    Some((w.rof*4/5).max(1))
}

pub(super) fn decisive_eligible(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    target:EnemyEntity,mode:Mode)->bool {
    if mode==Mode::Normal {return eligible(rules,obs,u,target);}
    if !u.controllable() || u.in_service() || !u.traits.combat
        || !matches!(u.slot,Slot::Vehicle|Slot::Infantry)
        || u.traits.irreplaceable || u.traits.yard_maker || u.traits.harvester
        || u.traits.suicide || u.traits.spawned
        || u.traits.engineer || u.traits.spy || u.health_permille<700
        || obs.is_deployed(u.entity_id) || obs.has_parasite(u.entity_id)
        || obs.out_of_ammo(u.entity_id) {return false;}
    let Some(ty)=obs.entity_type(rules,u.entity_id) else{return false;};
    let Some(victim)=obs.entity_type(rules,target.entity_id) else{return false;};
    if (u.traits.carries && !ty.gunner) || ty.naval || ty.jumpjet || ty.balloon_hover || ty.speed<=0
        || !orders::admits(rules,obs,u.entity_id,&Goal::Attack{target:target.entity_id})
        || !obs.can_hurt(rules,u.entity_id,target.entity_id)
        || decisive_fire(rules,obs,u.entity_id,victim).is_none()
    {return false;}
    if mode==Mode::DecisiveBattery {
        // Keep the normal armoured cohort for batteries, not infantry
        // thrown into anti-infantry towers just to increase the head count.
        return eligible(rules,obs,u,target);
    }
    let Some(gun)=decisive_fire(rules,obs,u.entity_id,victim) else{return false;};
    if !controller_secondary_safe(rules,obs,target,u,gun) {return false;}
    let ready=obs.engage(rules,u.entity_id,target.entity_id)==Engage::Ready;
    ready || orders::reachable(rules,obs,u.entity_id,target.cell)
}

/// An area pulse is not nominal direct DPS. Never approve a rush that
/// assumes the pulse cannot harm susceptible close-range infantry.
/// Ready guns outside its radius can continue; vehicles with zero Verses
/// do not have to fear an anti-infantry-only pulse.
fn controller_secondary_safe(rules:&RuleSet,obs:&Observation<'_>,
    controller:EnemyEntity,u:&Unit,gun:Fire)->bool {
    let Some(ty)=obs.entity_type(rules,controller.entity_id) else{return false;};
    let Some(victim)=obs.entity_type(rules,u.entity_id) else{return false;};
    (1..ty.weapon_record_count()).filter_map(|slot|
        obs.observed_actor_weapon(rules,controller.entity_id,slot)).all(|w|{
        if w.never_use || w.damage<=0 {return true;}
        let Some(wh)=w.warhead.as_deref().and_then(|id|rules.warhead(id)) else{return false;};
        let verses=wh.interaction(victim.armor_id());
        let mult=f64::from_bits(verses.multiplier().bits());
        if !verses.can_fire() || mult<=0.0 {return true;}
        if !mult.is_finite() || !w.area_fire {return false;}
        let radius=siege_counter::max_range_cells(w).max(wh.cell_spread_f64.ceil() as i32);
        let at=cell_distance(u.cell,controller.cell);
        at>radius && (gun.reach>radius+1
            || obs.engage(rules,u.entity_id,controller.entity_id)==Engage::Ready)
    })
}

/// Decisive entry tolerates a larger monetary exchange only if the actual
/// local force has a short, survivable fight. No count of remote troops.
fn decisive_budget(n:usize,minimum:usize,hp:i64,frames:i64,loss:i64,mode:Mode)->bool {
    n>=minimum && hp>0 && frames<=(if mode==Mode::DecisiveController {180}else{420})
        && loss.saturating_mul(100)<=hp.saturating_mul(35)
}

/// A rough upper allowance for travel before the last tank can fire. Retail
/// Speed= is percentage of a cell/frame (see dodge.rs). Include turn/traffic
/// slack and use one cell less than the rounded-up nominal firing range.
fn approach_frames(distance: i32, range: i32, speed: i32) -> i64 {
    i64::from((distance - (range-1).max(1)).max(0)) * 150 / i64::from(speed.max(1)) + 20
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Forecast {
    pub(super) hp: i64,
    pub(super) target_hp: i32,
    pub(super) frames: u64,
    pub(super) approach: u64,
    pub(super) loss_hp: i64,
    pub(super) loss_credits: i64,
    pub(super) allowed: bool,
}

fn acceptable_with_min(n: usize, minimum:usize, hp: i64, cost: i64, target_cost: i64, frames: i64, loss: i64) -> bool {
    n >= minimum && hp > 0 && frames <= 540 && loss.saturating_mul(100) <= hp.saturating_mul(30)
        && loss.saturating_mul(cost.max(1)) / hp <= target_cost.max(1)*3/2 + cost/10
}

/// Only evaluate the exact cohort to which the subsequent order is issued.
/// Damage is a conservative approximation: 65% of friendly nominal fire,
/// full hostile fire + one opening volley, splash/overlap allowance, and
/// no credit for unobserved powers, friendly repairs or future purchases.
pub(super) fn estimate(rules: &RuleSet, obs: &Observation<'_>, battery: EnemyEntity,
    ready: &[&Unit]) -> Option<Forecast> {
    estimate_with_min(rules,obs,battery,ready,MIN_COLUMN,Mode::Normal)
}

pub(super) fn estimate_remaining(rules:&RuleSet,obs:&Observation<'_>,battery:EnemyEntity,
    ready:&[&Unit])->Option<Forecast> {
    estimate_with_min(rules,obs,battery,ready,MIN_CONTINUATION,Mode::Normal)
}

pub(super) fn estimate_mode(rules:&RuleSet,obs:&Observation<'_>,target:EnemyEntity,
    ready:&[&Unit],mode:Mode,continuing:bool)->Option<Forecast> {
    if mode==Mode::Normal {
        return if continuing {estimate_remaining(rules,obs,target,ready)}
            else{estimate(rules,obs,target,ready)};
    }
    let minimum=if continuing {mode.minimum()}else{mode.start()};
    estimate_with_min(rules,obs,target,ready,minimum,mode)
}

fn estimate_with_min(rules:&RuleSet,obs:&Observation<'_>,battery:EnemyEntity,
    ready:&[&Unit],minimum:usize,mode:Mode)->Option<Forecast> {
    if ready.len() < minimum
        || !obs.visible_enemy_entities().any(|e| e.entity_id == battery.entity_id)
        || obs.visible_enemy_invulnerable(battery.entity_id) { return None; }
    let target=obs.entity_type(rules,battery.entity_id)?;
    if target.category==ObjectCategory::Aircraft || target.balloon_hover
        || (target.jumpjet && !obs.is_deployed(battery.entity_id)) || target.underwater {
        return None;
    }
    let target_hp = obs.health(battery.entity_id)?.max(1);
    let mut hp = 0i64;
    let mut cost = 0i64;
    let mut dps = 0i64;
    let mut travel = 0i64;
    let controller_rof=if mode==Mode::DecisiveController {
        Some(single_controller_rof(rules,obs,battery.entity_id)?)
    }else{None};
    let mut susceptible_hp=0i64;
    let mut susceptible_dps=0i64;
    for &u in ready {
        let ty = obs.entity_type(rules,u.entity_id)?;
        if mode.decisive() && (obs.out_of_ammo(u.entity_id) || obs.has_parasite(u.entity_id)
            || obs.is_deployed(u.entity_id) || !obs.can_hurt(rules,u.entity_id,battery.entity_id)
            || !orders::admits(rules,obs,u.entity_id,&Goal::Attack{target:battery.entity_id}))
        {return None;}
        let gun = if mode.decisive(){decisive_fire(rules,obs,u.entity_id,target)?}
            else{fire(rules,obs,u.entity_id,ty,target)?};
        if mode.decisive() {
            let ready_now=obs.engage(rules,u.entity_id,battery.entity_id)==Engage::Ready;
            let reachable=if mode==Mode::DecisiveController {
                orders::reachable(rules,obs,u.entity_id,battery.cell)
            }else{
                orders::building_approachable(obs,ty.movement_zone,u.cell,battery.cell)
            };
            if !ready_now && (!reachable || cell_distance(u.cell,battery.cell)>gun.reach+10) {
                return None;
            }
        }
        let health=i64::from(obs.health(u.entity_id)?);
        if controller_rof.is_some() {
            if !controller_secondary_safe(rules,obs,battery,u,gun) {return None;}
            if !obs.own_control_immune(rules,u.entity_id) {
                susceptible_hp=susceptible_hp.max(health);
                susceptible_dps=susceptible_dps.max(gun.dps_milli);
            }
        }
        hp += health;
        cost += i64::from(obs.cost_of(rules,ty).max(1));
        dps += gun.dps_milli;
        let t = if obs.engage(rules,u.entity_id,battery.entity_id) == Engage::Ready {20}
            else {approach_frames(cell_distance(u.cell,battery.cell),gun.reach,ty.speed)};
        travel = travel.max(t);
    }
    if hp <= 0 || dps <= 0 { return None; }
    // Reserve the strongest susceptible gun *before* predicting time.
    // The short engagement must fit within one full native control ROF;
    // allow one immediate capture, not ten sequential probe victims.
    let effective_dps = ((dps-susceptible_dps)*65/100).max(1);
    let frames = travel + (i64::from(target_hp)*1000 + effective_dps-1)/effective_dps + 30;
    if frames > 540 { return None; }
    if controller_rof.is_some_and(|rof|susceptible_hp>0 && frames>=i64::from(rof)) {
        return None;
    }
    let mut incoming = 0i64;
    let mut volley = 0i64;
    let mut threats = 0usize;
    for enemy in obs.visible_enemy_entities() {
        let Some(ty) = obs.entity_type(rules,enemy.entity_id) else { continue; };
        let fixed = ty.category == ObjectCategory::Building;
        if fixed && !obs.visible_enemy_building_operational(rules,enemy.entity_id) { continue; }
        // Mobile reinforcements are not assumed to stay still. A distant
        // fixed gun cannot shoot this lane, but a nearby mobile one can.
        let reach = siege_counter::battery_reach(rules,ty);
        if cell_distance(enemy.cell,battery.cell) > (if fixed {reach+20} else {20+reach}) { continue; }
        let mut worst = 0i64;
        let mut opening = 0i64;
        for &u in ready {
            let victim = obs.entity_type(rules,u.entity_id)?;
            if let Some(control) = tactics::actor_control_reach(rules,obs,enemy.entity_id) {
                let immune=if mode.decisive(){obs.own_control_immune(rules,u.entity_id)}
                    else{victim.immune_to_psionics};
                let selected=controller_rof.is_some() && enemy.entity_id==battery.entity_id;
                if !selected && !immune
                    && tactics::path_enters_control_box(u.cell,battery.cell,enemy.cell,
                        control + if fixed {1} else {7}) { return None; }
                // The selected controller's primary and area secondary
                // were budgeted/checked above. Other controllers never
                // inherit this permission.
                if selected {continue;}
            }
            let effective=tactics::danger_reach_against(rules,obs,enemy.entity_id,u.entity_id);
            if effective <= 0 || !tactics::path_enters_control_box(u.cell,battery.cell,
                enemy.cell,effective+if fixed {2} else {7}) { continue; }
            // A special effect or unmodeled firing mode in this lane
            // invalidates an ordinary damage-only forecast. The selected
            // single controller has its own explicit budget above.
            let estimate=obs.fire_estimate(rules,enemy.entity_id,u.entity_id);
            if estimate.uncertain {return None;}
            if estimate.output90_milli==0 {continue;}
            let Some(gun)=fire(rules,obs,enemy.entity_id,ty,victim) else{return None;};
            let splash=if gun.splash {175}else{100};
            let shot=gun.volley.saturating_mul(splash)/100;
            if shot>=i64::from(obs.health(u.entity_id)?.max(1))
                && (cell_distance(u.cell,enemy.cell)<=effective+1
                    || obs.engage(rules,u.entity_id,battery.entity_id)!=Engage::Ready)
            {return None;}
            worst=worst.max(gun.dps_milli.saturating_mul(splash)/100);
            opening=opening.max(shot);
        }
        if worst == 0 { continue; }
        threats += 1;
        incoming=incoming.saturating_add(worst);
        volley=volley.saturating_add(opening);
    }
    // An extra overlap allowance accounts for focus/support beams and
    // imperfect spacing, without assuming every tower fires at every tank.
    let loss=(incoming.saturating_mul(frames)/1000).saturating_add(volley)
        .saturating_mul(if threats>1 {125}else{100})/100;
    // A capture is an ownership loss, not merely the controller's Damage=1.
    // Add a further half-hull buffer for the captured gun's possible return fire.
    let loss=loss.saturating_add(susceptible_hp.saturating_mul(3)/2);
    Some(Forecast {hp,target_hp,frames:frames as u64,approach:travel as u64,
        loss_hp:loss,loss_credits:loss.saturating_mul(cost)/hp,
        allowed:if mode.decisive(){decisive_budget(ready.len(),minimum,hp,frames,loss,mode)}
            else{acceptable_with_min(ready.len(),minimum,hp,cost,i64::from(obs.cost_of(rules,target)),frames,loss)}})
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    fn acceptable(n:usize,hp:i64,cost:i64,target_cost:i64,frames:i64,loss:i64)->bool {
        acceptable_with_min(n,MIN_COLUMN,hp,cost,target_cost,frames,loss)
    }
    #[test]
    fn v93_decisive_budget_is_local_bounded_and_not_a_single_tank_exception() {
        assert!(decisive_budget(8,DECISIVE_START,2400,160,600,Mode::DecisiveBattery));
        assert!(!decisive_budget(7,DECISIVE_START,2400,160,600,Mode::DecisiveBattery));
        assert!(!decisive_budget(8,DECISIVE_START,2400,160,841,Mode::DecisiveBattery));
        assert!(!decisive_budget(8,DECISIVE_START,2400,181,100,Mode::DecisiveController));
        assert!(decisive_budget(4,DECISIVE_REMAIN,1200,80,400,Mode::DecisiveBattery));
    }

    #[test]
    fn two_remaining_may_finish_but_never_launch_a_wave() {
        assert!(!acceptable(2,600,1400,1200,90,90));
        assert!(acceptable_with_min(2,MIN_CONTINUATION,600,1400,1200,90,90));
        assert!(!acceptable_with_min(2,MIN_CONTINUATION,600,1400,1200,90,181));
        assert!(!acceptable_with_min(1,MIN_CONTINUATION,600,1400,1200,90,10));
    }
    #[test]
    fn a_viable_line_tank_group_is_not_required_to_be_heavy_armour() {
        // 8 ordinary 300-HP vehicles; 20% forecast HP loss for a useful tower.
        assert!(acceptable(8,2400,5600,1200,180,480));
        assert!(acceptable(3,1200,2400,1200,180,360));
        assert!(!acceptable(3,1200,2400,1200,180,361));
        assert!(!acceptable(3,1200,2400,1200,180,520));
        assert!(!acceptable(2,2400,5600,1200,180,480));
        assert!(!acceptable(8,2400,5600,1200,180,1200));
        assert!(!acceptable(8,2400,5600,1200,541,200));
        // Even a survivable fight may be an unacceptable cash trade.
        assert!(!acceptable(8,2400,10000,100,180,700));
    }
    #[test]
    fn forecast_uses_native_weapon_armour_multiplier_burst_and_rof() {
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=TOWER\n\
             [TANK]\nStrength=300\nSpeed=6\nPrimary=Gun\nArmor=heavy\n\
             [TOWER]\nStrength=600\nFoundation=1x1\nArmor=steel\n\
             [Gun]\nDamage=100\nBurst=2\nROF=50\nRange=5\nWarhead=WH\nProjectile=Bullet\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,50%,100%,100%,100%\n"
        )).unwrap();
        let tower=rules.object("TOWER").unwrap();
        let gun=rules.weapon("Gun").unwrap();
        let fire=direct_weapon(&rules,gun,tower).unwrap();
        assert_eq!(fire.volley,100);
        assert_eq!(fire.dps_milli,2000);
        assert_eq!(fire.reach,5);
        let estimate=crate::rules::combat_capability::weapon_match(&rules,gun,tower,false);
        assert!(matches!(estimate,crate::rules::combat_capability::WeaponMatch::Direct(v)
            if v.volley_milli==100_000 && v.output90_milli==180_000));
    }
    #[test]
    fn zero_verses_are_not_a_direct_fire_solution() {
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=MARKSMAN\n[VehicleTypes]\n0=TANK\n\
             [MARKSMAN]\nStrength=100\nSpeed=5\nPrimary=Gun\nArmor=none\n\
             [TANK]\nStrength=300\nSpeed=5\nArmor=heavy\n\
             [Gun]\nDamage=100\nROF=20\nRange=6\nWarhead=WH\nProjectile=Bullet\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [WH]\nVerses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n"
        )).unwrap();
        let gun=rules.weapon("Gun").unwrap();
        let tank=rules.object("TANK").unwrap();
        assert!(direct_weapon(&rules,gun,tank).is_none());
        assert!(matches!(crate::rules::combat_capability::weapon_match(&rules,gun,tank,false),
            crate::rules::combat_capability::WeaponMatch::Incompatible));
    }
    #[test]
    fn a_nearest_straggler_cannot_hide_the_assembled_column() {
        let cells=[(20,20),(30,20),(31,21),(32,19),(33,20)];
        assert_eq!(cohesive_leader(&cells),Some((30,20)));
        assert_eq!(cohesive_leader(&[(1,1),(20,20)]),Some((1,1)));
        assert_eq!(cohesive_leader(&[]),None);
    }
    #[test]
    fn approach_cost_accounts_for_the_range_gap_and_speed() {
        assert!(approach_frames(12,5,6)>approach_frames(8,5,6));
        assert!(approach_frames(12,5,4)>approach_frames(12,5,8));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod u22_cohort_regression {
    use super::*;
    #[test]
    fn strength_follows_local_cohort_not_old_ceiling(){
        let sizes=cohort_prefixes(37,Mode::DecisiveBattery);
        assert_eq!(sizes,vec![8,16,32,37]);
        assert!(cohort_prefixes(7,Mode::DecisiveBattery).is_empty());
    }
}
