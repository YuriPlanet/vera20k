//! Maritime capability and task projection. A remembered submerged contact
//! may request a detector or a water search, never a native attack by ID.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::combat_capability::{maritime_fire,maritime_weapon,naval_targeting_slot,MaritimeFire};
use crate::rules::object_type::{ObjectCategory,ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::Observation;
use crate::sim::intern::InternedId;
use crate::sim::production::CanBuild;
use super::{AssistBrain,build,census::{Slot,Unit},orders};
use super::advance::cell_distance;

type Cell=(u16,u16);
#[derive(Debug,Clone,Copy)]
pub(super) struct Contact {
    pub(super) type_id:InternedId,
    pub(super) cell:Cell,
    pub(super) hp:i32,
    pub(super) seen:u64,
}

#[derive(Debug,Default)]
pub(super) struct Director {
    pub(super) contacts:BTreeMap<u64,Contact>,
    pub(super) unexplained:BTreeMap<Cell,(Cell,u64)>,
    own_hull_hp:BTreeMap<u64,i32>,
    pub(super) tasks:BTreeMap<u64,(u64,Cell)>,
    /// Native-queued same-target attacks may remain active through rearm;
    /// a planning pass is not license to restart Mission_Attack every 15f.
    pub(super) attack_lease:BTreeMap<u64,(u64,u64)>,
    attack_work:super::pilots::AttackWatch,
    pub(super) repeat_suppressed:u64,
    pub(super) next_buy:u64,
    pub(super) cursor:usize,
    observed_at:Option<u64>,
}

impl Director{
    pub(super) fn attack_allowed(&self,actor:u64,target:u64,now:u64)->bool{
        self.attack_work.allowed(actor,target,now)
    }
}

pub(super) fn same_target_lease(lease:Option<&(u64,u64)>,target:u64,now:u64)->bool{
    lease.is_some_and(|(old,at)|*old==target&&now.saturating_sub(*at)<180)
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    if brain.maritime.observed_at.is_some_and(|at|now.saturating_sub(at)<15){return;}
    brain.maritime.observed_at=Some(now);
    let ships:Vec<_>=if obs.forces_enabled(){
        brain.census.units.iter().filter(|u|sea_unit(brain,rules,obs,u)
            &&brain.tracked.tasks.get(u.entity_id).is_none()
            &&obs.passengers(u.entity_id)==0
            &&!brain.tracked.held(now,u.entity_id)).copied().collect()
    }else{Vec::new()};
    let live:BTreeSet<_>=ships.iter().map(|u|u.entity_id).collect();
    brain.maritime.attack_work.retain(&live,now);
    for u in ships{
        let id=u.entity_id;
        let target=if u.mission.known()==Some(crate::sim::mission::MissionType::Attack){
            obs.attack_target(id).filter(|t|obs.visible_enemy_contains(*t)&&obs.is_hostile(*t))
                .and_then(|t|obs.observed_object_cell(t).map(|at|(t,at)))
        }else{None};
        if let Some(stalled)=brain.maritime.attack_work.sample(now,id,u.cell,target,
            obs.own_rearm_start(id),obs.own_ammo(id)){
            brain.tracked.retire_primary(id,crate::sim::control::Goal::Attack{target:stalled});
            if brain.maritime.tasks.get(&id).is_some_and(|(t,_)|*t==stalled){
                brain.maritime.tasks.remove(&id);
            }
            if brain.maritime.attack_lease.get(&id).is_some_and(|(t,_)|*t==stalled){
                brain.maritime.attack_lease.remove(&id);
            }
            log::info!("auto play: ap007_sea_attack_stall tick={now} actor={id} target={stalled}");
        }
    }
    for row in obs.visible_enemy_entities() {
        if !obs.object_type(rules,row.type_id).is_some_and(|ty|ty.naval||ty.underwater)
            || !obs.naval_contact_visible(row.entity_id) {continue;}
        let fresh=!brain.maritime.contacts.contains_key(&row.entity_id);
        brain.maritime.contacts.insert(row.entity_id,Contact{type_id:row.type_id,cell:row.cell,
            hp:obs.health(row.entity_id).unwrap_or(1).max(1),seen:now});
        if fresh {
            brain.naval_demand_at=None;
            brain.maritime.next_buy=now;
            log::info!("auto play: stable_u9_sea_contact tick={now} actor={} cell={:?}",row.entity_id,row.cell);
        }
    }
    // Own HP is observable even when the source of damage is not. A loss
    // at sea with no visible compatible attacker requests observation only;
    // it is not evidence that a particular hidden submarine exists.
    let mut samples=BTreeMap::new();
    for u in brain.census.units.iter().filter(|u|u.slot==Slot::Ship&&u.controllable()
        && obs.known_water_cell(u.cell.0,u.cell.1)) {
        let Some(hp)=obs.health(u.entity_id) else{continue;};
        samples.insert(u.entity_id,hp);
        if !brain.maritime.own_hull_hp.get(&u.entity_id).is_some_and(|old|hp<*old)
            || obs.naval_contact_sensed_at(u.cell) {continue;}
        let explained=obs.visible_threat_candidates(rules,u.cell).into_iter().any(|e|
            obs.naval_contact_visible(e.entity_id)
            && obs.can_hurt(rules,e.entity_id,u.entity_id)
            && cell_distance(e.cell,u.cell)<=super::tactics::danger_reach_against(
                rules,obs,e.entity_id,u.entity_id)+2);
        if !explained {
            let key=(u.cell.0/24,u.cell.1/24);
            if !brain.maritime.unexplained.contains_key(&key) {
                brain.naval_demand_at=None;
                brain.maritime.next_buy=now;
                log::info!("auto play: stable_u9_unknown_sea_damage tick={now} own={} cell={:?}",u.entity_id,u.cell);
            }
            brain.maritime.unexplained.insert(key,(u.cell,now));
        }
    }
    brain.maritime.own_hull_hp=samples;
    brain.maritime.unexplained.retain(|_,(cell,seen)|now.saturating_sub(*seen)<=1800
        && (now.saturating_sub(*seen)<=180 || !obs.naval_contact_sensed_at(*cell)));
    // Search evidence expires, not the strategic enemy house or the fog.
    // A swept last-known cell is not proof the submarine was destroyed.
    brain.maritime.contacts.retain(|id,c| {
        if obs.owns_object(*id){return false;}
        let age=now.saturating_sub(c.seen);
        age<=5400 && (age<=180 || !obs.naval_contact_sensed_at(c.cell))
    });
    brain.maritime.tasks.retain(|id,_|obs.owns_object(*id)&&!obs.owned_by_hand(*id));
    brain.maritime.attack_lease.retain(|id,(target,at)|
        obs.owns_object(*id)&&!obs.owned_by_hand(*id)
            &&now.saturating_sub(*at)<=240 &&obs.visible_enemy_contains(*target));
}

pub(super) fn live_fire(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    target:&ObjectType)->MaritimeFire
{
    let Some(ty)=obs.entity_type(rules,actor) else{return MaritimeFire::default();};
    let slot=naval_targeting_slot(ty,target,target.underwater);
    if slot<0 {return MaritimeFire::default();}
    let Some(gun)=obs.observed_actor_weapon(rules,actor,if ty.gunner{0}else{slot as usize})
    else{return MaritimeFire::default();};
    maritime_weapon(rules,ty,gun,target,target.underwater)
}

pub(super) fn sea_unit(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit)->bool {
    u.controllable() && !u.in_service() && u.slot==Slot::Ship
        && u.health_permille>0 && !u.traits.harvester && !u.traits.yard_maker
        && !brain.census.exclusive.contains(&u.entity_id)
        && !brain.joint_ops.reserves(u.entity_id)
        && !super::super_ops::owns_strike_actor(brain,u.entity_id)
        && !obs.own_warp_in_progress(u.entity_id)
        && !obs.own_repair_service(rules,u.entity_id)
        && !brain.census.factory_handoffs.contains_key(&u.entity_id)
        && !brain.specialist_shuttles.contains_key(&u.entity_id)
        && obs.object_type(rules,u.type_id).is_some_and(|ty|
            orders::ferry_mode(rules,ty).is_none() && (u.traits.combat||ty.sensors_sight>0))
}

fn connected(obs:&Observation<'_>,ty:&ObjectType,from:Cell,to:Cell)->bool {
    !obs.has_zone_grid() || (obs.known_water_cell(to.0,to.1)
        && obs.can_reach(ty.movement_zone,from,to))
}

/// One actual producer in the appropriate known water component. Do not
/// manufacture a fleet in an unrelated lake to answer an ocean contact.
fn producer_water_entries(obs:&Observation<'_>,producer:u64)->Vec<Cell>{
    let Some(from)=obs.observed_object_cell(producer)else{return Vec::new();};
    let mut entries=Vec::new();
    for r in [0i32,2,4,6,8]{
        for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)]{
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(from.0)+dx),
                u16::try_from(i32::from(from.1)+dy))else{continue;};
            if obs.known_water_cell(x,y){entries.push((x,y));}
        }
    }
    entries.sort_unstable();entries.dedup();entries
}

fn producer_connected(obs:&Observation<'_>,ty:&ObjectType,entries:&[Cell],to:Cell)->bool{
    obs.has_zone_grid()&&obs.known_water_cell(to.0,to.1)
        &&entries.iter().any(|from|obs.can_reach(ty.movement_zone,*from,to))
}

/// Water firing/escort posts around an observed coast or confirmed landing.
fn water_posts(obs:&Observation<'_>,at:Cell)->Vec<Cell>{
    let mut result=Vec::new();
    for r in [1i32,2,4,6,8,10,12]{
        for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)]{
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),
                u16::try_from(i32::from(at.1)+dy))else{continue;};
            if obs.known_water_cell(x,y){result.push((x,y));}
        }
    }
    result.sort_unstable();result.dedup();result
}

/// Shore support is tied to a visible local ground operation, not just
/// an inaccessible island or a transport crossing. No hidden target lookup.
pub(super) fn shore_support(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)
    ->Vec<crate::sim::control::observation::EnemyEntity> {
    if !obs.has_zone_grid()||brain.census.available_ground_fighters(rules,obs)==0{return Vec::new();}
    let fronts=super::advance::ordinary::front_targets(brain,obs);
    let mut rows:Vec<_>=obs.visible_enemy_entities().filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        if ty.naval||ty.underwater||super::siege_counter::combat_air_actor(rules,obs,e.entity_id)
            ||obs.visible_enemy_invulnerable(e.entity_id){return None;}
        let control=super::tactics::actor_control_reach(rules,obs,e.entity_id).is_some();
        let clear=brain.asset_ops.clearance_gun(e.entity_id);
        let battery=super::siege_counter::dangerous_battery(rules,ty)
            &&obs.visible_enemy_building_operational(rules,e.entity_id);
        if !control&&!clear&&!battery{return None;}
        let local=clear||fronts.iter().any(|(_,at)|cell_distance(*at,e.cell)<=24)
            ||brain.push_target.is_some_and(|(_,_,at)|cell_distance(at,e.cell)<=24)
            ||brain.census.near_controllable_combat(e.cell,20);
        (local&&!orders::active_capture_prize(brain,rules,obs,e)).then_some((!control,!clear,e.entity_id,e))
    }).collect();
    rows.sort_unstable_by_key(|(control,clear,id,_)|(*control,*clear,*id));
    let mut result:Vec<_>=rows.into_iter().take(24).filter_map(|(_,_,_,e)|
        (!shore_posts(obs,e.cell).is_empty()).then_some(e)).take(8).collect();
    if let Some(e)=super::strategic_board::shore_target(brain,rules,obs){
        if !result.iter().any(|old|old.entity_id==e.entity_id){result.push(e);}
    }
    result
}

/// Do not change the existing short escort/landing ring. Long-range shore
/// launchers get an additional bounded set of known firing positions.
fn shore_posts(obs:&Observation<'_>,at:Cell)->Vec<Cell>{
    let mut posts=water_posts(obs,at);
    for r in [16i32,20,24] {
        for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r*2/3,r*2/3),
            (-r*2/3,r*2/3),(r*2/3,-r*2/3),(-r*2/3,-r*2/3)] {
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),u16::try_from(i32::from(at.1)+dy))else{continue;};
            if obs.known_water_cell(x,y){posts.push((x,y));}
        }
    }
    posts.sort_unstable();posts.dedup();posts
}

/// A positive native water-connection witness from a real hull or a legal
/// purchase with a real producer. No new speculative shipyard is requested
/// just by the strategic reader. Exact route/controller review stays in
/// purchase and naval_operations, not in the strategic map.
pub(super) fn strategic_shore_possible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    e:crate::sim::control::observation::EnemyEntity)->bool {
    let Some(target)=obs.object_type(rules,e.type_id)else{return false;};
    let posts=shore_posts(obs,e.cell);
    if posts.is_empty()||!obs.has_zone_grid(){return false;}
    let guns=brain.safety.control_envelopes();
    for u in brain.census.units.iter().filter(|u|u.slot==super::census::Slot::Ship).take(8){
        if !sea_unit(brain,rules,obs,u)||u.health_permille<500{continue;}
        let Some(ty)=obs.object_type(rules,u.type_id)else{continue;};
        let fire=live_fire(rules,obs,u.entity_id,target);
        if fire.output90_milli>0&&fire.reach_cells>=8
            &&obs.can_hurt(rules,u.entity_id,e.entity_id)&&obs.can_engage(rules,u.entity_id,e.entity_id)
            &&shore_connection(obs,ty,&[u.cell],&posts,e.cell,fire.reach_cells,-1,
                &guns,obs.own_control_immune(rules,u.entity_id)){return true;}
    }
    if !obs.production_enabled(){return false;}
    for (ty,_) in build::class_types(rules,obs,ObjectCategory::Vehicle).filter(|(ty,_)|
        ty.naval&&!ty.spawned&&!ty.harvester&&!super::census::Traits::of(rules,ty).suicide
        &&orders::ferry_mode(rules,ty).is_none()).take(16){
        if obs.can_build(rules,ty,true)!=CanBuild::Yes||obs.cost_of(rules,ty)<=0
            ||obs.cost_of(rules,ty)>obs.credits(){continue;}
        let fire=maritime_fire(rules,ty,target,false);
        if fire.output90_milli==0||fire.reach_cells<8{continue;}
        let Some(producer)=obs.current_producer(rules,ty)else{continue;};
        let entries=producer_water_entries(obs,producer);
        if shore_connection(obs,ty,&entries,&posts,e.cell,fire.reach_cells,-1,
            &guns,ty.immune_to_psionics){return true;}
    }
    false
}

/// Positive connectivity plus the conservative shared control-leg screen.
/// This is a planning witness, not a native route or a firing permission.
fn shore_leg_safe(guns:&[super::safety::Envelope],immune:bool,from:Cell,to:Cell)->bool {
    immune||super::safety::safe_leg(guns,from,to,false)
}

fn shore_connection(obs:&Observation<'_>,ty:&ObjectType,entries:&[Cell],
    posts:&[Cell],target:Cell,reach:i32,min_distance:i32,
    guns:&[super::safety::Envelope],immune:bool)->bool {
    obs.has_zone_grid()&&reach>1&&posts.iter().any(|&post|
        cell_distance(post,target)>min_distance
        &&cell_distance(post,target)<=reach.saturating_sub(1)
        &&obs.known_water_cell(post.0,post.1)
        &&entries.iter().any(|&from|
            shore_leg_safe(guns,immune,from,post)
            &&obs.can_reach(ty.movement_zone,from,post)))
}

/// A prospective long-range ship must have a real producer on a connected
/// known water component, a compatible weapon and a conservative safe leg.
/// No new producer or imagined route is credited by this query.
pub(super) fn prospective_shore_range(rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType,producer:u64,target:&ObjectType,at:Cell,danger:i32,
    guns:&[super::safety::Envelope])->Option<i32>{
    let fire=maritime_fire(rules,ty,target,false);
    if fire.reach_cells<12||fire.output90_milli==0{return None;}
    let entries=producer_water_entries(obs,producer);
    let posts=shore_posts(obs,at);
    shore_connection(obs,ty,&entries,&posts,at,fire.reach_cells,danger,guns,ty.immune_to_psionics)
        .then_some(fire.reach_cells)
}

fn long_shore_priority(urgent_sea:bool,already_covered:bool,reach:i32,output:u64)->bool {
    !urgent_sea&&!already_covered&&reach>=12&&output>0
}

fn landings(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Vec<(u64,Cell)>{
    brain.specialist_shuttles.iter().filter_map(|(&carrier,trip)|{
        let ty=obs.entity_type(rules,carrier)?;
        if !obs.owns_object(carrier)||obs.owned_by_hand(carrier)
            ||orders::ferry_mode(rules,ty)!=Some(orders::FerryMode::Sea){return None;}
        let (_,drop)=trip.sea_landing()?;
        Some((carrier,drop))
    }).collect()
}

/// Shore fire is a local demand from an active sea landing. An idle ship
/// in another ocean does not satisfy it.
pub(super) fn has_landing_demand(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool{
    !landings(brain,rules,obs).is_empty()
}

pub(super) fn landing_threats(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)
    ->Vec<crate::sim::control::observation::EnemyEntity>{
    let landings=landings(brain,rules,obs);
    if landings.is_empty(){return Vec::new();}
    obs.visible_enemy_entities().filter(|e|
        landings.iter().any(|(_,drop)|cell_distance(*drop,e.cell)<=18)
        &&obs.naval_contact_visible(e.entity_id)
        &&!obs.visible_enemy_invulnerable(e.entity_id)
        &&obs.object_type(rules,e.type_id).is_some_and(|ty|
            !ty.naval&&!ty.underwater&&!crate::rules::combat_capability::UnitProfile::of(ty).airborne_type)
        &&!orders::active_capture_prize(brain,rules,obs,*e))
        .collect()
}

/// An unused ship can cover a real pending landing if it has a connected
/// safe water post. No ferry commands or fictional shore movement here.
pub(super) fn landing_support(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    unit:&Unit,visible:&[crate::sim::control::observation::EnemyEntity])->Option<(u64,Cell)>{
    if !unit.traits.combat{return None;}
    let landings=landings(brain,rules,obs);
    if landings.is_empty(){return None;}
    let ty=obs.entity_type(rules,unit.entity_id)?;
    let guns=super::safety::envelopes(rules,obs,unit.entity_id,visible,true);
    let mut best=None;
    for (carrier,drop) in landings{
        let contacts:Vec<_>=visible.iter().filter_map(|e|{
            if cell_distance(e.cell,drop)>18||!obs.naval_contact_visible(e.entity_id)
                ||!obs.can_hurt(rules,unit.entity_id,e.entity_id)
                ||obs.visible_enemy_invulnerable(e.entity_id)
                ||orders::active_capture_prize(brain,rules,obs,*e)
            {return None;}
            let reach=super::tactics::actual_threat_reach(rules,obs,unit.entity_id,e.entity_id);
            (reach>0).then_some((e.cell,reach.saturating_add(2)))
        }).collect();
        if contacts.is_empty(){continue;}
        for post in water_posts(obs,drop){
            if !connected(obs,ty,unit.cell,post)
                ||!super::safety::safe_leg(&guns,unit.cell,post,false){continue;}
            // Only escort if a matching observed hostile threatens the
            // landing, or a real maritime contact can be answered here.
            let useful=contacts.iter().any(|(at,reach)|cell_distance(*at,post)<=*reach);
            if !useful{continue;}
            let rank=(obs.destination(unit.entity_id)!=Some(post),
                brain.maritime.tasks.get(&unit.entity_id).is_none_or(|(old,_)|*old!=carrier),
                cell_distance(unit.cell,post),cell_distance(drop,post),carrier,post);
            if best.is_none_or(|old|rank<old){best=Some(rank);}
        }
    }
    best.map(|(_,_,_,_,carrier,post)|(carrier,post))
}

/// Positive marginal maritime capacity, not the number of existing hulls.
/// Estimate a ten-volley-window (900 ticks) clearing need; the minimum
/// positive answer for an uncovered target is independent of army size.
/// Sensors are an orthogonal capability and cannot substitute for weapons.
pub(super) fn purchase<'r>(brain:&mut AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,free:i32)
    ->Option<(&'r ObjectType,InternedId)>
{
    if !brain.naval_demand && brain.maritime.contacts.is_empty()
        && brain.maritime.unexplained.is_empty(){return None;}
    if obs.tick()<brain.maritime.next_buy{return None;}
    brain.maritime.next_buy=obs.tick().saturating_add(30);
    if free<=0||!obs.production_enabled(){return None;}
    let candidates:Vec<_>=build::all_class_types(rules,obs,ObjectCategory::Vehicle)
        .filter(|(ty,_)|ty.naval&&!ty.spawned&&!ty.harvester
            &&!super::census::Traits::of(rules,ty).suicide
            &&orders::ferry_mode(rules,ty).is_none())
        .filter_map(|(ty,id)|{
            let price=obs.cost_of(rules,ty);
            (price>0&&price<=free&&obs.can_build(rules,ty,true)==CanBuild::Yes
                &&build::house_owns(rules,obs,ty)&&obs.has_producer(rules,ty))
                .then_some((ty,id,price))
        }).collect();
    if candidates.is_empty(){return None;}
    let ships:Vec<_>=brain.census.units.iter().filter(|u|sea_unit(brain,rules,obs,u)).collect();
    // Aggregate by contact type and connected district, not by all-map count.
    // Each hull contributes only its actual selected weapon in that district.
    let mut groups: BTreeMap<(InternedId,Cell), (Cell,i64,usize)> = BTreeMap::new();
    for c in brain.maritime.contacts.values() {
        let key=(c.type_id,(c.cell.0/24,c.cell.1/24));
        let group=groups.entry(key).or_insert((c.cell,0,0));
        group.1=group.1.saturating_add(i64::from(c.hp.max(1)));
        group.2+=1;
    }
    let groups:Vec<_>=groups.into_iter().collect();
    let mut outputs=vec![0u64;groups.len()];
    let mut detectors:Vec<_>=groups.iter().map(|(_, (at,_,_))|
        obs.naval_contact_sensed_at(*at)).collect();
    // Credit a hull to one contact group. A destroyer assigned to a
    // submarine hunt cannot simultaneously satisfy a distant fleet's DPS.
    let mut allocated=std::collections::BTreeSet::new();
    for u in &ships{
        let Some(ty)=obs.object_type(rules,u.type_id)else{continue;};
        if obs.attack_target(u.entity_id).is_some_and(|target|
            !brain.maritime.contacts.contains_key(&target)
            &&obs.engage(rules,u.entity_id,target)==crate::sim::control::observation::Engage::Ready){
            continue;
        }
        let committed=obs.attack_target(u.entity_id)
            .or_else(||brain.maritime.tasks.get(&u.entity_id).map(|(id,_)|*id))
            .and_then(|id|brain.maritime.contacts.get(&id))
            .map(|c|(c.type_id,(c.cell.0/24,c.cell.1/24)));
        let choice=groups.iter().enumerate().filter_map(|(index,(key,(at,hp,_)))|{
            let target=obs.object_type(rules,key.0)?;
            if !connected(obs,ty,u.cell,*at){return None;}
            let fire=live_fire(rules,obs,u.entity_id,target);
            let sensor=target.underwater&&ty.sensors_sight>0&&!detectors[index];
            if fire.output90_milli==0&&!sensor{return None;}
            let required=((*hp).max(1) as u64).saturating_mul(1000).div_ceil(10);
            let covered=outputs[index]>=required&&!sensor;
            Some((covered,committed!=Some(*key),cell_distance(u.cell,*at),index,
                fire.output90_milli,sensor))
        }).min();
        if let Some((_,_,_,index,output,sensor))=choice{
            allocated.insert(u.entity_id);
            outputs[index]=outputs[index].saturating_add(output
                .saturating_mul(u64::from(u.health_permille))/1000);
            detectors[index]|=sensor;
        }
    }
    let demands:Vec<_>=groups.into_iter().enumerate().filter_map(|(index,((type_id,_),(at,hp,count)))|{
        let target=obs.object_type(rules,type_id)?;
        let required=(hp.max(1) as u64).saturating_mul(1000).div_ceil(10);
        Some((target,at,required.saturating_sub(outputs[index]),target.underwater&&!detectors[index],count))
    }).collect();
    let unknown:Vec<_>=brain.maritime.unexplained.values().map(|(cell,_)|*cell)
        .filter(|cell|!obs.naval_contact_sensed_at(*cell)
            &&!ships.iter().any(|u|obs.object_type(rules,u.type_id).is_some_and(|ty|
                ty.sensors_sight>0&&connected(obs,ty,u.cell,*cell)
                &&(cell_distance(u.cell,*cell)<=i32::from(ty.sensors_sight.max(1))
                    ||brain.maritime.tasks.get(&u.entity_id).is_some_and(|(_,at)|cell_distance(*at,*cell)<=4)))))
        .collect();
    let mut shore=landing_threats(brain,rules,obs);
    shore.extend(shore_support(brain,rules,obs));
    shore.sort_unstable_by_key(|e|e.entity_id);shore.dedup_by_key(|e|e.entity_id);
    if shore.is_empty()&&demands.is_empty()&&unknown.is_empty()&&brain.naval_demand
        &&obs.has_zone_grid(){
        let ground:Vec<_>=brain.census.units.iter().filter(|u|brain.census.main_available(u)
            &&super::census::ground_combatant(rules,obs,u)).collect();
        let home=brain.census.base_cell.unwrap_or((0,0));
        let mut objectives:Vec<_>=obs.visible_enemy_entities().filter(|e|
            obs.naval_contact_visible(e.entity_id)&&!obs.visible_enemy_invulnerable(e.entity_id)
            &&obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Building)
            &&!orders::active_capture_prize(brain,rules,obs,*e)
            &&!water_posts(obs,e.cell).is_empty()).collect();
        objectives.sort_by_key(|e|(cell_distance(home,e.cell),e.entity_id));
        let n=objectives.len();
        if n>0{objectives.rotate_left((obs.tick()/30) as usize%n);}
        shore.extend(objectives.into_iter().take(8).filter(|e|!ground.is_empty()
            &&ground.iter().all(|u|obs.object_type(rules,u.type_id).is_none_or(|ty|
                !orders::building_approachable(obs,ty.movement_zone,u.cell,e.cell)))));
    }
    let control_guns=brain.safety.control_envelopes();
    let shore_demands:Vec<_>=shore.iter().filter_map(|e|{
        let target=obs.object_type(rules,e.type_id)?;
        let posts=shore_posts(obs,e.cell);
        if posts.is_empty(){return None;}
        let hp=obs.health(e.entity_id).unwrap_or(1).max(1) as u64;
        let required=hp.saturating_mul(1000).div_ceil(10);
        // A maritime task or a moving native target is not ready fire.
        // Do not suppress the first useful shore gun because a destroyer is
        // trying to sail into a controller's range.
        let supplied=ships.iter().filter(|u|!allocated.contains(&u.entity_id)
            &&obs.attack_target(u.entity_id)==Some(e.entity_id)
            &&!obs.out_of_ammo(u.entity_id)
            &&obs.engage(rules,u.entity_id,e.entity_id)==crate::sim::control::observation::Engage::Ready
            &&obs.can_contribute_attack(rules,u.entity_id,e.entity_id)
            &&shore_leg_safe(&control_guns,obs.own_control_immune(rules,u.entity_id),u.cell,u.cell))
            .map(|u|live_fire(rules,obs,u.entity_id,target).output90_milli
                .saturating_mul(u64::from(u.health_permille))/1000)
            .fold(0u64,u64::saturating_add);
        let long_covered=ships.iter().filter(|u|!allocated.contains(&u.entity_id)&&u.health_permille>=500)
            .any(|u|{
                let id=u.entity_id;
                let Some(ty)=obs.object_type(rules,u.type_id)else{return false;};
                if obs.out_of_ammo(id)||obs.attack_target(id).is_some_and(|other|
                    other!=e.entity_id&&obs.engage(rules,id,other)==crate::sim::control::observation::Engage::Ready){
                    return false;
                }
                let fire=live_fire(rules,obs,id,target);
                fire.reach_cells>=12&&fire.output90_milli>0
                    &&shore_connection(obs,ty,&[u.cell],&posts,e.cell,fire.reach_cells,-1,
                        &control_guns,obs.own_control_immune(rules,id))
            });
        Some((target,e.cell,posts,required.saturating_sub(supplied),long_covered))
    }).collect();
    // Old search evidence retains its normal procurement score, but must
    // not indefinitely veto the first long-range shore answer.
    let recent=|seen:u64|obs.tick().saturating_sub(seen)<=600;
    let urgent_sea=demands.iter().any(|(_,at,gap,detector,_)|
        (*gap>0||*detector)&&brain.maritime.contacts.values().any(|c|
            recent(c.seen)&&(c.cell.0/24,c.cell.1/24)==(at.0/24,at.1/24)))
        ||unknown.iter().any(|at|brain.maritime.unexplained.values().any(|(cell,seen)|
            *cell==*at&&recent(*seen)));
    let mut best=None;
    let mut entries_by_producer=BTreeMap::<u64,Vec<Cell>>::new();
    for (ty,id,price) in candidates{
        let producers=super::regional_production::options(brain,rules,obs,ty);
        let Some(current)=producers.first().copied()else{continue;};
        // Lazy per-review reuse: an unrelated producer with no connection
        // does not make the sea weapon query run at all. No value survives
        // this immutable Observation.
        let mut sea_fire:Vec<_>=(0..demands.len()).map(|_|None::<MaritimeFire>).collect();
        let mut shore_fire:Vec<_>=(0..shore_demands.len()).map(|_|None::<MaritimeFire>).collect();
        for producer in producers{
            let entries=entries_by_producer.entry(producer)
                .or_insert_with(||producer_water_entries(obs,producer));
            if entries.is_empty(){continue;}
            let mut gain=0u64;
            for ((target,at,gap,detector,count),cached) in demands.iter().zip(&mut sea_fire){
                if !producer_connected(obs,ty,entries,*at){continue;}
                let fire=cached.get_or_insert_with(||maritime_fire(rules,ty,target,target.underwater));
                let weapon=fire.output90_milli.min(*gap);
                let sensor=if *detector&&ty.sensors_sight>0{
                    25_000u64.saturating_mul((*count).max(1) as u64)
                }else{0};
                // The purchased ship can serve one district at a time.
                gain=gain.max(weapon.saturating_add(sensor));
            }
            if ty.sensors_sight>0&&unknown.iter().any(|at|producer_connected(obs,ty,entries,*at)){
                gain=gain.max(25_000);
            }
            let sea_gain=gain;
            let mut first_long=false;
            for ((target,at,posts,gap,long_covered),cached) in shore_demands.iter().zip(&mut shore_fire){
                let fire=cached.get_or_insert_with(||maritime_fire(rules,ty,target,false));
                if fire.output90_milli>0&&shore_connection(obs,ty,entries,posts,*at,
                    fire.reach_cells,-1,&control_guns,ty.immune_to_psionics){
                    let first=long_shore_priority(urgent_sea,*long_covered,fire.reach_cells,fire.output90_milli);
                    first_long|=first;
                    gain=gain.max(if first{fire.output90_milli/2}else{fire.output90_milli.min(*gap)/2});
                }
            }
            if gain==0{continue;}
            let score=(urgent_sea&&sea_gain>0,first_long,gain.saturating_mul(1000)/price as u64,
                producer==current,std::cmp::Reverse(brain.census.type_count(id)),
                std::cmp::Reverse(id),std::cmp::Reverse(producer));
            if best.is_none_or(|(old,_,_,_)|score>old){best=Some((score,ty,id,producer));}
        }
    }
    if let Some((score,ty,id,producer))=best{
        if score.1{log::info!("auto play: ap011_shore_choice tick={} type={}",obs.tick(),ty.id);}
        super::regional_production::hint(brain,obs.tick(),id,producer);
        log::debug!("auto play: stable_u18_naval_choice tick={} type={} producer={producer}",obs.tick(),ty.id);
        return Some((ty,id));
    }
    None
}

/// Establish disjoint local sea objectives for actual compatible ships.
/// The later executor still decides whether and when to issue a command.
pub(super) fn plan_contacts(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ships:&[Unit],visible:&[crate::sim::control::observation::EnemyEntity])
{
    let mut goals=BTreeMap::new();
    let sea:Vec<_>=visible.iter().copied().filter(|e|obs.object_type(rules,e.type_id)
        .is_some_and(|ty|ty.naval||ty.underwater)).collect();
    if sea.is_empty(){return;}
    let mut promised=BTreeMap::<u64,u64>::new();
    for u in ships {
        let Some(ty)=obs.object_type(rules,u.type_id) else{continue;};
        let old=brain.maritime.tasks.get(&u.entity_id).map(|(target,_)|*target);
        let candidate=sea.iter().filter_map(|e|{
            if !brain.maritime.attack_allowed(u.entity_id,e.entity_id,obs.tick()){return None;}
            let target=obs.object_type(rules,e.type_id)?;
            let fire=live_fire(rules,obs,u.entity_id,target);
            if fire.output90_milli==0 || !obs.can_engage(rules,u.entity_id,e.entity_id)
                || !connected(obs,ty,u.cell,e.cell){return None;}
            let hp=obs.health(e.entity_id).unwrap_or(1).max(1) as u64;
            let covered=promised.get(&e.entity_id).copied().unwrap_or(0)>=hp*100;
            let engaged=obs.attack_target(u.entity_id)==Some(e.entity_id)
                &&obs.engage(rules,u.entity_id,e.entity_id)==crate::sim::control::observation::Engage::Ready;
            Some((!engaged,covered,old!=Some(e.entity_id),cell_distance(u.cell,e.cell),
                e.entity_id,e.cell,fire.output90_milli))
        }).min();
        if let Some((_,_,_,_,id,at,output))=candidate {
            let total=promised.entry(id).or_default();
            *total=total.saturating_add(output.saturating_mul(u64::from(u.health_permille))/1000);
            goals.insert(u.entity_id,(id,at));
        }
    }
    brain.maritime.tasks.extend(goals);
}

/// Can this actual local cohort close on a matching naval target?
/// It is an estimate of the selected duel, not authority to cross other
/// hostile batteries. Unknown hostile effects never justify entry.
pub(super) fn local_entry(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,enemy:crate::sim::control::observation::EnemyEntity,
    visible:&[crate::sim::control::observation::EnemyEntity])->bool
{
    if !obs.naval_contact_visible(enemy.entity_id){return false;}
    let (Some(our_ty),Some(their_ty))=(obs.object_type(rules,u.type_id),
        obs.object_type(rules,enemy.type_id)) else{return false;};
    let fire=live_fire(rules,obs,u.entity_id,their_ty);
    let post=super::safety::approach_post(u.cell,enemy.cell,fire.reach_cells);
    if !obs.known_water_cell(post.0,post.1)||!connected(obs,our_ty,u.cell,post)
        ||(!super::tactics::psychic_immune(rules,obs,u.entity_id)
            &&super::tactics::controller_covering_path(rules,obs,u.cell,post).is_some()){
        return false;
    }
    let reply=live_fire(rules,obs,enemy.entity_id,our_ty);
    if reply.indirect{return false;}
    let hp=obs.health(u.entity_id).unwrap_or(0);
    let enemy_hp=obs.health(enemy.entity_id).unwrap_or(0);
    if hp<=0||enemy_hp<=0{return false;}
    let other:Vec<_>=visible.iter().copied().filter(|e|e.entity_id!=enemy.entity_id).collect();
    let guns=super::safety::envelopes(rules,obs,u.entity_id,&other,true);
    if !super::safety::safe_leg(&guns,u.cell,post,false){return false;}
    let mut output=fire.output90_milli;
    if output==0{return false;}
    for ally in brain.census.units.iter().filter(|ally|ally.entity_id!=u.entity_id
        && sea_unit(brain,rules,obs,ally) && cell_distance(ally.cell,u.cell)<=8
        && (obs.attack_target(ally.entity_id)==Some(enemy.entity_id)
            || (obs.attack_target(ally.entity_id).is_none()
                && brain.maritime.tasks.get(&ally.entity_id).is_some_and(|(id,_)|*id==enemy.entity_id)))
        && obs.can_engage(rules,ally.entity_id,enemy.entity_id)
        && !obs.out_of_ammo(ally.entity_id)
        && !brain.tracked.held(obs.tick(),ally.entity_id))
    {
        if let Some(ty)=obs.object_type(rules,ally.type_id) {
            let ally_guns=super::safety::envelopes(rules,obs,ally.entity_id,&other,true);
            let fire=live_fire(rules,obs,ally.entity_id,their_ty);
            let post=super::safety::approach_post(ally.cell,enemy.cell,fire.reach_cells);
            if connected(obs,ty,ally.cell,post)
                &&super::safety::safe_leg(&ally_guns,ally.cell,post,false)
                &&(super::tactics::psychic_immune(rules,obs,ally.entity_id)
                    ||super::tactics::controller_covering_path(rules,obs,ally.cell,post).is_none())
            {
                output=output.saturating_add(fire.output90_milli);
            }
        }
    }
    // A modeled zero reply is only an advantage if native compatibility
    // also says the enemy cannot hurt us. Special weapons otherwise fail closed.
    if reply.output90_milli==0 && obs.can_hurt(rules,enemy.entity_id,u.entity_id) {return false;}
    let effective=output.saturating_mul(65)/100;
    if effective==0{return false;}
    let kill=(enemy_hp as u64*90_000).div_ceil(effective);
    let gap=(cell_distance(u.cell,enemy.cell)-live_fire(rules,obs,u.entity_id,their_ty).reach_cells).max(0);
    let travel=(gap as u64*150).div_ceil(our_ty.speed.max(1) as u64);
    let loss=reply.output90_milli.saturating_mul(kill.saturating_add(travel).saturating_add(90))/90;
    loss<=hp as u64*500
}

/// A remembered contact supplies a water search only. Use a sensor hull
/// first, then a hull with a matching weapon to rendezvous locally.
pub(super) fn search_cell(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit)
    ->Option<(u64,Cell)>
{
    let ty=obs.object_type(rules,u.type_id)?;
    let remembered=brain.maritime.contacts.iter().filter_map(|(&id,c)|{
        let target=obs.object_type(rules,c.type_id)?;
        if obs.naval_contact_visible(id)
            && !(target.underwater && ty.sensors_sight>0 && !obs.naval_contact_sensed_at(c.cell))
        {return None;}
        if ty.sensors_sight==0 && live_fire(rules,obs,u.entity_id,target).output90_milli==0{return None;}
        if !connected(obs,ty,u.cell,c.cell){return None;}
        // No move into an unrevealed cell or into a guessed live target.
        (obs.known_water_cell(c.cell.0,c.cell.1)
            && cell_distance(u.cell,c.cell)>i32::from(ty.sensors_sight.max(1))/2)
            .then_some((brain.maritime.tasks.get(&u.entity_id).is_none_or(|(old,_)|*old!=id),
                cell_distance(u.cell,c.cell),id,c.cell))
    }).min().map(|(_,_,id,cell)|(id,cell));
    remembered.or_else(||{
        if ty.sensors_sight==0{return None;}
        brain.maritime.unexplained.values().map(|(at,_)|*at)
            .filter(|at|connected(obs,ty,u.cell,*at) && !obs.naval_contact_sensed_at(*at))
            .min_by_key(|at|(cell_distance(u.cell,*at),*at))
            .map(|at|(0,at)) // internal search marker, never an entity attack
    })
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;
    #[test]
    fn native_water_slots_distinguish_submarine_and_surface() {
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=HULL\n1=SUB\n2=COUNTER\n\
             [HULL]\nNaval=yes\nNavalTargeting=0\nPrimary=Gun\n\
             [SUB]\nNaval=yes\nUnderwater=yes\nArmor=heavy\n\
             [COUNTER]\nNaval=yes\nNavalTargeting=1\nPrimary=Gun\nSecondary=Depth\n\
             [Gun]\nDamage=50\nROF=30\nRange=5\nWarhead=WH\nProjectile=Shot\n\
             [Depth]\nDamage=100\nROF=30\nRange=5\nWarhead=WH\nProjectile=Shot\n\
             [Shot]\nAG=yes\nAA=no\nInviso=yes\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).unwrap();
        let hull=rules.object("HULL").unwrap();
        let sub=rules.object("SUB").unwrap();
        let counter=rules.object("COUNTER").unwrap();
        assert_eq!(naval_targeting_slot(hull,sub,true),-1);
        assert_eq!(naval_targeting_slot(counter,sub,true),1);
        assert_eq!(maritime_fire(&rules,hull,sub,true).output90_milli,0);
        assert_eq!(maritime_fire(&rules,counter,sub,true).output90_milli,300_000);
    }

    #[test]
    fn asw_rangefinder_is_not_the_child_weapon_damage() {
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=CARRIER\n1=SUB\n[AircraftTypes]\n0=PATROL\n\
             [CARRIER]\nNaval=yes\nNavalTargeting=1\nPrimary=Gun\nSecondary=Finder\nSpawns=PATROL\nSpawnsNumber=1\n\
             [SUB]\nNaval=yes\nUnderwater=yes\nArmor=heavy\n\
             [PATROL]\nSpawned=yes\nNavalTargeting=2\nPrimary=Depth\n\
             [Gun]\nDamage=50\nROF=30\nRange=5\nWarhead=WH\nProjectile=Shot\n\
             [Finder]\nDamage=1\nROF=30\nRange=8\nSpawner=yes\nWarhead=WH\nProjectile=Shot\n\
             [Depth]\nDamage=100\nROF=30\nRange=5\nWarhead=WH\nProjectile=Shot\n\
             [Shot]\nAG=yes\nAA=no\nInviso=yes\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).unwrap();
        let fire=maritime_fire(&rules,rules.object("CARRIER").unwrap(),rules.object("SUB").unwrap(),true);
        assert!(fire.indirect);
        assert_eq!(fire.reach_cells,8);
        assert_eq!(fire.output90_milli,75_000);
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod rc12_tests {
    use super::*;
    #[test]
    fn same_shot_has_a_bounded_lease_and_other_target_is_free(){
        let lease=(41u64,100u64);
        assert!(same_target_lease(Some(&lease),41,115));
        assert!(same_target_lease(Some(&lease),41,279));
        assert!(!same_target_lease(Some(&lease),41,280));
        assert!(!same_target_lease(Some(&lease),42,115));
        assert!(!same_target_lease(None,41,115));
    }
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap020_r4_shore_route_cannot_cross_a_known_controller(){
    let guns=[super::safety::Envelope{at:(10,10),reach:3}];
    assert!(!shore_leg_safe(&guns,false,(1,10),(20,10)));
    assert!(shore_leg_safe(&guns,false,(1,2),(20,2)));
    assert!(shore_leg_safe(&guns,true,(1,10),(20,10)));
    assert!(!shore_leg_safe(&guns,false,(10,10),(10,10)));
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn ap011_long_shore_support_preserves_urgent_sea_response(){
    assert!(long_shore_priority(false,false,25,1000));
    assert!(!long_shore_priority(true,false,25,1000));
    assert!(!long_shore_priority(false,true,25,1000));
    assert!(!long_shore_priority(false,false,8,1000));
    assert!(!long_shore_priority(false,false,25,0));
}
