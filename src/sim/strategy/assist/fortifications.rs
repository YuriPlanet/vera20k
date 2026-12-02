//! Fixed defensive positions use native occupancy. Rifle garrisoning
//! uses Capture; mechanical tank bunkers use Enter and reciprocal links.
//! No direct placement, HP change, weapon grant or occupancy write.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::{ruleset::RuleSet,object_type::{ObjectType,ObjectCategory}};
use crate::sim::{intern::InternedId,control::placement::Placement,
    production::{CanBuild,ProductionCategory,category_for_object}};
use crate::sim::{command::Command,control::{Goal,brain::Outbox,observation::{Observation,EnemyEntity}}};
use super::{AssistBrain,advance::{cell_distance,ordinary},census::Slot,orders,
    tasks::JobKind,tracked::TrackedKind};

type Cell=(u16,u16);

#[derive(Debug,Default)]
pub(super) struct Director {
    quiet_since:BTreeMap<u64,u64>,
    eject_after:BTreeMap<u64,u64>,
}

/// Useful stationary cover: actual compatible observed enemy contacts,
/// nearby protected economic assets, or known mineral ground. No assumed
/// enemy locations or type-name-specific positions.
fn protects(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,at:Cell,reach:i32)->bool {
    reach>0 && (brain.census.units.iter().any(|u|
        u.slot==Slot::Building&&cell_distance(u.cell,at)<=reach
        && obs.object_type(rules,u.type_id).is_some_and(|ty|
            ty.construction_yard||ty.resource_destination||ty.refinery
            ||orders::strategic_public_asset(ty)))
        ||brain.ore_known.range((at.0.saturating_sub(reach.min(32) as u16),0)
            ..=(at.0.saturating_add(reach.min(32) as u16),u16::MAX))
            .any(|(cell,_)|cell_distance(*cell,at)<=reach))
}

fn useful_contacts(rules:&RuleSet,obs:&Observation<'_>,actor:u64,at:Cell,
    visible:&[EnemyEntity])->usize {
    let authored=super::tactics::actor_reach(rules,obs,actor);
    visible.iter().filter(|e|cell_distance(at,e.cell)<=authored.saturating_add(2)
        &&obs.can_hurt(rules,actor,e.entity_id)
        && !obs.visible_enemy_invulnerable(e.entity_id)
        && obs.naval_contact_visible(e.entity_id)
        && {let reach=super::tactics::effective_reach_against(rules,obs,actor,e.entity_id);
            reach>0&&cell_distance(at,e.cell)<=reach.saturating_add(2)})
        .count()
}

fn safe_entry(rules:&RuleSet,obs:&Observation<'_>,actor:u64,site:u64,
    from:Cell,at:Cell,visible:&[EnemyEntity])->bool
{
    obs.entity_type(rules,actor).is_some_and(|ty|
        orders::building_perimeter_reachable(rules,obs,ty.movement_zone,from,site))
        && super::safety::safe_leg(&super::safety::envelopes(rules,obs,actor,visible,true),
            from,at,true)
}

/// The same task ledger owns approaching units; the native reciprocal link
/// owns installed ones. Do not build a second ordinary squad inside bunkers.
pub(super) fn run(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox) {
    let now=obs.tick();
    let jobs:Vec<_>=brain.tracked.tasks.entries().filter(|(_,j)|j.kind==JobKind::Bunker).collect();
    let sites:Vec<_>=brain.census.units.iter().filter(|u|u.slot==Slot::Building
        && obs.object_type(rules,u.type_id).is_some_and(|ty|ty.bunker)).copied().collect();
    if jobs.is_empty()&&sites.is_empty(){return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    for (actor,job) in jobs {
        let Some(site)=job.target else{brain.tracked.tasks.release(actor);continue;};
        let Some(u)=brain.census.units.iter().find(|u|u.entity_id==actor&&u.controllable()).copied()
            else{brain.tracked.tasks.release(actor);continue;};
        let Some(b)=sites.iter().find(|b|b.entity_id==site) else{
            brain.tracked.cancel_for_safety(actor);continue;
        };
        if obs.own_tank_bunker(actor)==Some(site){continue;}
        let native=obs.own_bunker_contact(actor,site)||obs.own_destination_object(actor)==Some(site);
        // Ongoing native docking owns the contact, even if the fresh
        // admission now refuses because the single berth is reserved.
        if b.hand||(!native&&!obs.can_enter_own_bunker(rules,actor,site))
            || (!obs.own_bunker_contact(actor,site)
                && !safe_entry(rules,obs,actor,site,u.cell,b.cell,&visible))
        {
            brain.tracked.cancel_for_safety(actor);
            brain.specialist_risk_after.insert((actor,site),now.saturating_add(300));
            if native{let _=out.want(actor,0,Goal::Stop);}
            continue;
        }
        if !native&&!out.ordered_this_frame(actor)
            && now.saturating_sub(job.last_requested)>=75 {
            brain.tracked.void(actor,TrackedKind::Enter);
            if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                actor,TrackedKind::Enter,Some(site),Some(b.cell),Goal::Enter{target:site}) {
                brain.tracked.tasks.claim_requested(now,actor,JobKind::Bunker,Some(site),
                    Some(b.cell),u.cell,Goal::Enter{target:site});
            }
        }
    }
    if now%15!=0{return;}
    let installed:Vec<_>=brain.census.units.iter().filter_map(|u|
        obs.own_tank_bunker(u.entity_id).map(|site|(*u,site))).collect();
    let installed_ids:BTreeSet<_>=installed.iter().map(|(u,_)|u.entity_id).collect();
    brain.fortifications.quiet_since.retain(|id,_|installed_ids.contains(id));
    brain.fortifications.eject_after.retain(|id,until|installed_ids.contains(id)&&now<*until);
    for (u,site) in installed {
        if u.hand||!u.orderable||obs.owned_by_hand(site){continue;}
        let Some(b)=sites.iter().find(|b|b.entity_id==site) else{continue;};
        let reach=super::tactics::actor_reach(rules,obs,u.entity_id);
        let useful=useful_contacts(rules,obs,u.entity_id,b.cell,&visible)>0
            || protects(brain,rules,obs,b.cell,reach);
        if useful {brain.fortifications.quiet_since.remove(&u.entity_id);}
        let quiet=if useful{false}else{
            let since=*brain.fortifications.quiet_since.entry(u.entity_id).or_insert(now);
            now.saturating_sub(since)>=900
        };
        // Native vehicle Deploy is the bunker release action. Only release
        // for an actually useless long-standing post or a damaged bunker;
        // never issue ordinary Move while the installation still owns it.
        let needed=quiet&&ordinary::has_live_front(brain,obs);
        let emergency=b.health_permille<250;
        if obs.production_enabled()&&(needed||emergency)
            &&!brain.fortifications.eject_after.contains_key(&u.entity_id) {
            out.command(Command::DeployMcv{entity_id:u.entity_id});
            brain.fortifications.eject_after.insert(u.entity_id,now.saturating_add(150));
            log::info!("auto play: stable_u11_bunker_release tick={now} actor={} site={site} emergency={emergency}",u.entity_id);
        }
    }
    let mobile=brain.census.available_ground_fighters(rules,obs);
    // Reserve mobile fighting capacity. A real useful bunker can borrow
    // a nearby idle hull, never every tank in the offensive formation.
    let floor=super::orders::defence_mobile_reserve(brain,mobile,visible.len());
    if mobile<=floor{return;}
    let mut spent=0usize;
    for b in sites {
        let site=b.entity_id;
        if b.hand||!b.orderable||b.health_permille<500
            || brain.tracked.tasks.pending_at(JobKind::Bunker,site)>0 {continue;}
        let mut best=None;
        for u in brain.census.units.iter().filter(|u|u.slot==Slot::Vehicle
            && brain.census.available(u)&&u.health_permille>=600&&!u.traits.carries
            && !u.traits.suicide&&!u.traits.irreplaceable&&!u.in_service()
            && !out.ordered_this_frame(u.entity_id)&&!brain.tracked.held(now,u.entity_id)
            && brain.tracked.tasks.get(u.entity_id).is_none()
            && !brain.census.mobile_aa.contains(&u.entity_id)
            && !brain.escorts.values().any(|escort|escort.guard==u.entity_id)
            && ordinary::search_ready(brain,u.entity_id)
            && obs.destination(u.entity_id).is_none()
            && obs.attack_target(u.entity_id).is_none()
            && cell_distance(u.cell,b.cell)<=14
            && obs.can_enter_own_bunker(rules,u.entity_id,site)
            && brain.specialist_risk_after.get(&(u.entity_id,site)).is_none_or(|end|now>=*end))
        {
            let reach=super::tactics::actor_reach(rules,obs,u.entity_id);
            let contacts=useful_contacts(rules,obs,u.entity_id,b.cell,&visible);
            if contacts==0&&!protects(brain,rules,obs,b.cell,reach){continue;}
            if !safe_entry(rules,obs,u.entity_id,site,u.cell,b.cell,&visible){continue;}
            let rank=(std::cmp::Reverse(contacts),cell_distance(u.cell,b.cell),
                std::cmp::Reverse(u.health_permille),u.entity_id);
            if best.is_none_or(|(old,_)|rank<old){best=Some((rank,*u));}
        }
        let Some((_,u))=best else{continue;};
        if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            u.entity_id,TrackedKind::Enter,Some(site),Some(b.cell),Goal::Enter{target:site}) {
            brain.tracked.tasks.claim_requested(now,u.entity_id,JobKind::Bunker,Some(site),
                Some(b.cell),u.cell,Goal::Enter{target:site});
            log::info!("auto play: stable_u11_bunker_entry tick={now} actor={} site={site}",u.entity_id);
            spent+=1;
            if mobile.saturating_sub(spent)<=floor||spent>=4{break;}
        }
    }
}

/// Finished-product survey: a plot must have a local compatible occupant
/// and useful coverage, not just native adjacency. Capture all read-only
/// facts once so the placement closure does not repeatedly scan the army.
struct PlotPerson {
    from:Cell,
    reach:i32,
    zone:crate::rules::locomotor_type::MovementZone,
    contacts:Vec<(Cell,i32)>,
    route:super::site_risk::ProspectiveLegs,
}

pub(super) struct PlotSurvey<'o,'b>{
    obs:&'o Observation<'b>,
    anchor:Cell,
    contested:bool,
    personnel:Vec<PlotPerson>,
    shelter:super::site_risk::ProspectiveLegs,
}
impl<'o,'b> PlotSurvey<'o,'b>{
    pub(super) fn read(brain:&AssistBrain,rules:&RuleSet,obs:&'o Observation<'b>,
        ty:&ObjectType,anchor:Cell,idle_only:bool)->Self{
        let visible:Vec<_>=obs.visible_enemy_entities().collect();
        let contested=visible.iter().any(|e|cell_distance(e.cell,anchor)<=18
            &&super::convergence::mobile_threat(rules,obs,e));
        let personnel=brain.census.units.iter().filter_map(|u|{
            let actor=obs.object_type(rules,u.type_id)?;
            if !u.controllable()||u.in_service()||u.health_permille<500
                ||cell_distance(u.cell,anchor)>24
                ||!brain.census.available(u)
                ||brain.tracked.tasks.get(u.entity_id).is_some()
                ||ordinary::committed_elsewhere(brain,u.entity_id,anchor)
                ||(idle_only&&(u.health_permille<700||!ordinary::search_ready(brain,u.entity_id)
                    ||obs.destination(u.entity_id).is_some()||obs.attack_target(u.entity_id).is_some()
                    ||obs.is_deployed(u.entity_id))){return None;}
            let tank=ty.bunker&&u.slot==Slot::Vehicle&&actor.bunkerable&&actor.has_turret
                &&!u.traits.carries&&!u.traits.irreplaceable&&!u.traits.suicide
                &&actor.speed_type!=crate::rules::locomotor_type::SpeedType::Hover
                &&!brain.census.mobile_aa.contains(&u.entity_id);
            let infantry=!ty.bunker&&ty.can_be_occupied&&u.traits.occupier;
            if !tank&&!infantry{return None;}
            let reach=if tank{super::tactics::actor_reach(rules,obs,u.entity_id)}
                else{orders::occupier_range(rules,actor)};
            if reach<=0{return None;}
            let contacts=visible.iter().filter_map(|e|{
                if cell_distance(e.cell,anchor)>reach.saturating_add(10)
                    ||obs.visible_enemy_invulnerable(e.entity_id)
                    ||!obs.naval_contact_visible(e.entity_id){return None;}
                let range=if tank{
                    if !obs.can_hurt(rules,u.entity_id,e.entity_id){return None;}
                    super::tactics::effective_reach_against(rules,obs,u.entity_id,e.entity_id)
                }else{
                    let target=obs.object_type(rules,e.type_id)?;
                    let w=rules.weapon(actor.occupy_weapon.as_deref()?)?;
                    if crate::rules::combat_capability::UnitProfile::of(target).airborne_type
                        ||!super::siege_counter::effective_ground_warhead(rules,actor,w,target){
                        return None;
                    }
                    reach
                };
                (range>0).then_some((e.cell,range))
            }).collect();
            Some(PlotPerson{from:u.cell,reach,zone:actor.movement_zone,contacts,
                route:super::site_risk::ProspectiveLegs::read(rules,obs,actor,&visible)})
        }).collect();
        Self{obs,anchor,contested,personnel,
            shelter:super::site_risk::ProspectiveLegs::read(rules,obs,ty,&visible)}
    }
    pub(super) fn useful(&self,cell:Cell)->bool{
        self.obs.is_cell_revealed(cell.0,cell.1)&&self.shelter.safe(cell,cell)
            &&self.personnel.iter().any(|p|
                cell_distance(cell,self.anchor)<=p.reach.min(8)
                &&(!self.contested||p.contacts.iter().any(|(at,reach)|
                    cell_distance(cell,*at)<=*reach))
                &&p.route.safe(p.from,cell)
                &&self.obs.can_reach(p.zone,p.from,cell))
    }
}

/// A bunker is useful only when there is a real compatible occupant and
/// a defensible position that covers a threatened asset. Empty structures
/// are not counted as armed defenses. This is a prospective decision;
/// native CanLoad/CanBeOccupiedBy still owns the later actual entry.
pub(super) fn construction_need<'r>(brain:&AssistBrain,rules:&'r RuleSet,
    obs:&Observation<'_>,free:i32)->Option<(&'r ObjectType,InternedId,Cell,u64)> {
    if !obs.forces_enabled()||brain.census.yards==0||brain.mobilization.active()
        ||brain.director.recovering_income()||brain.director.recovering_under_fire()
        ||obs.power_blackout_active(){return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    if visible.is_empty(){return None;}
    let mobile=brain.census.available_ground_fighters(rules,obs);
    if mobile<=orders::defence_mobile_reserve(brain,mobile,visible.len()){return None;}
    let mut personnel:Vec<_>=brain.census.units.iter().filter_map(|u|{
        let ty=obs.object_type(rules,u.type_id)?;
        if !brain.census.available(u)||u.health_permille<700||u.in_service()
            ||brain.tracked.tasks.get(u.entity_id).is_some()
            ||!ordinary::search_ready(brain,u.entity_id)
            ||obs.destination(u.entity_id).is_some()||obs.attack_target(u.entity_id).is_some()
        {return None;}
        let tank=u.slot==Slot::Vehicle&&ty.bunkerable&&ty.has_turret
            &&ty.speed_type!=crate::rules::locomotor_type::SpeedType::Hover
            &&!u.traits.carries&&!u.traits.irreplaceable&&!u.traits.suicide
            &&!brain.census.mobile_aa.contains(&u.entity_id);
        let infantry=u.slot==Slot::Infantry&&u.traits.occupier
            &&orders::occupier_range(rules,ty)>0;
        (tank||infantry).then_some((u,ty,tank))
    }).collect();
    if personnel.is_empty(){return None;}
    personnel.sort_unstable_by_key(|(u,_,_)|u.entity_id);
    let candidates:Vec<_>=super::build::all_class_types(rules,obs,ObjectCategory::Building)
        .filter(|(ty,id)| (ty.bunker||ty.can_be_occupied)&&!ty.wall
            &&category_for_object(ty)==ProductionCategory::Defense
            &&obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty)
            &&!obs.in_production(rules,*id)&&obs.cost_of(rules,ty)>0
            &&obs.cost_of(rules,ty)<=free
            &&!super::plan::consumer_breaks_reserve(rules,obs,&brain.census,ty.power))
        .collect();
    if candidates.is_empty(){return None;}
    let mut assets:Vec<_>=brain.census.units.iter().filter(|u|u.slot==Slot::Building
        &&u.orderable&&obs.object_type(rules,u.type_id).is_some_and(|ty|
            ty.construction_yard||ty.resource_destination||orders::strategic_public_asset(ty)
            ||brain.captured_assets.contains_key(&u.entity_id)))
        .filter(|u|visible.iter().any(|e|cell_distance(u.cell,e.cell)<=18
            &&super::convergence::mobile_threat(rules,obs,e))).collect();
    assets.sort_unstable_by_key(|u|u.entity_id);
    for asset in assets {
        // An existing suitable fortification should be filled rather than
        // buying another one. Actual occupancy remains the execution owner.
        let existing=brain.census.units.iter().any(|u|u.slot==Slot::Building
            &&u.health_permille>0&&cell_distance(u.cell,asset.cell)<=8
            &&obs.object_type(rules,u.type_id).is_some_and(|ty|ty.bunker||ty.can_be_occupied)
            &&visible.iter().any(|e|cell_distance(u.cell,e.cell)<=8));
        if existing{continue;}
        let mut best=None;
        if !personnel.iter().any(|(u,_,_)|cell_distance(u.cell,asset.cell)<=24){continue;}
        for (ty,id) in &candidates {
            let at=asset.cell;
            let survey=PlotSurvey::read(brain,rules,obs,ty,at,true);
            if survey.personnel.is_empty(){continue;}
            let Some(site)=Placement::new(obs,rules).preferring(at)
                .cell_for_where(*id,0,|cell|survey.useful(cell))else{continue;};
            let contacts=survey.personnel.iter().map(|p|p.contacts.iter()
                .filter(|(cell,reach)|cell_distance(*cell,site)<=*reach).count())
                .max().unwrap_or(0);
            let distance=survey.personnel.iter().map(|p|cell_distance(p.from,site))
                .min().unwrap_or(i32::MAX);
            let rank=(std::cmp::Reverse(contacts),obs.cost_of(rules,ty),distance,*id);
            if best.is_none_or(|(old,_,_,_)|rank<old){best=Some((rank,*ty,*id,site));}
        }
        if let Some((_,ty,id,site))=best {
            return Some((ty,id,site,asset.entity_id));
        }
    }
    None
}

/// Existing native installed units are not mobile forces. Keep emergency
/// ejection above; strip competing commands at the final boundary.
pub(super) fn filter(brain:&mut AssistBrain,obs:&Observation<'_>,out:&mut Outbox) {
    let installed: BTreeSet<_>=brain.census.units.iter()
        .filter(|u|obs.own_tank_bunker(u.entity_id).is_some())
        .map(|u|u.entity_id).collect();
    if installed.is_empty(){return;}
    out.review_retain_orders(|o|!installed.contains(&o.actor));
    out.attachments.retain(|a|!installed.contains(&a.actor));
    out.commands.retain(|c|{
        if matches!(c,Command::DeployMcv{entity_id} if installed.contains(entity_id)) {
            // Only this director's currently scheduled release is allowed.
            return super::factory_handoff::command_actor(c).is_some_and(|id|
                brain.fortifications.eject_after.get(&id)==Some(&obs.tick().saturating_add(150)));
        }
        super::factory_handoff::command_actor(c).is_none_or(|id|!installed.contains(&id))
    });
    for actor in installed {
        if brain.tracked.tasks.get(actor).is_some()||brain.tracked.primary_goal(actor).is_some()
            ||brain.tracked.is_claimed(obs.tick(),actor)||ordinary::member(brain,actor) {
            brain.tracked.reset_actor(actor);
            brain.safety.forget(actor);
            ordinary::forget_actor(brain,actor);
        }
    }
}
