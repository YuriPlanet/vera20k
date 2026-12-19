//! Regional output routing. The engine owns one queue per native category,
//! build eligibility, primary selection and physical exit. We do not cancel,
//! clone or move a paid product, nor write the primary flag directly.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::{object_type::{ObjectCategory,ObjectType},ruleset::RuleSet,
    combat_capability::{weapon_match,WeaponMatch,UnitProfile}};
use crate::sim::{command::Command,intern::InternedId,control::{brain::Outbox,
    intent::Intent,observation::{Observation,EnemyEntity}},production::{ProductionCategory,category_for_object}};
use super::{AssistBrain,orders,advance::{cell_distance,ordinary}};

type Cell=(u16,u16);
const CHANGE_TERM:u64=450;
const RESULT_WINDOW:u64=90;
const MIN_SAVING:i32=8;

#[derive(Debug,Clone,Copy)]
struct Request {type_id:InternedId,producer:u64,at:u64}

#[derive(Debug)]
struct Route {
    type_id: InternedId,
    target: u64,
    producer: u64,
    at: u64,
    admitted: bool,
    attempt: Option<crate::sim::command_feedback::AttemptId>,
    product: Option<u64>,
    progress: DeliveryProgress,
}

use super::operations::DeliveryProgress;

#[derive(Debug,Default)]
pub(super) struct Director {
    next_change:BTreeMap<ProductionCategory,u64>,
    pending:BTreeMap<ProductionCategory,Request>,
    hints:BTreeMap<InternedId,(u64,u64)>, // type -> (producer, exact decision tick)
    // Read actual native product IDs, not guessed new units of a type.
    queued_routes:BTreeMap<ProductionCategory,Route>,
    deliveries:BTreeMap<u64,Route>,
}

pub(super) fn hint(brain:&mut AssistBrain,now:u64,type_id:InternedId,producer:u64){
    brain.regional_production.hints.insert(type_id,(producer,now));
}

fn switchable(category:ProductionCategory)->bool{
    matches!(category,ProductionCategory::Infantry|ProductionCategory::Vehicle|ProductionCategory::Ship)
}

/// Include an alternative only if an idle line can genuinely select it.
/// A shipyard on a different water component is therefore not a phantom
/// producer for an ASW purchase. Current native production remains legal
/// even if the user keeps the selected building.
pub(super) fn options(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType)->Vec<u64>{
    let Some(current)=obs.current_producer(rules,ty)else{return Vec::new();};
    let mut result=vec![current];
    let category=category_for_object(ty);
    if !switchable(category)||!obs.production_enabled()
        ||obs.has_pending_production_commands()
        ||brain.census.line(category).busy()
        ||brain.regional_production.pending.contains_key(&category)
        ||brain.regional_production.next_change.get(&category).is_some_and(|end|obs.tick()<*end)
        ||brain.census.factory_handoffs.values().any(|id|*id==current)
        ||obs.owned_by_hand(current)
    {return result;}
    let Some(current_type)=obs.entity_type(rules,current)else{return result;};
    // Cheap own-only precheck avoids a native type scan for a single factory.
    if !brain.census.units.iter().any(|u|u.slot==super::census::Slot::Building
        &&u.entity_id!=current&&u.controllable()
        &&obs.object_type(rules,u.type_id).is_some_and(|other|
            crate::sim::production::same_primary_group(current_type,other))){
        return result;
    }
    if obs.has_pending_primary_commands(){return result;}
    result.extend(obs.eligible_producers(rules,ty).into_iter().filter(|&id|
        id!=current&&obs.can_switch_own_primary(rules,id)
        &&!brain.census.factory_handoffs.values().any(|factory|*factory==id)
        &&brain.census.unit(id).is_some_and(|u|u.controllable()&&u.health_permille>=500)
        &&obs.entity_type(rules,id).is_some_and(|other|
            crate::sim::production::same_primary_group(current_type,other))));
    result
}

/// A prospective unit has no position yet. Check a real known perimeter,
/// not the factory's blocked foundation centre.
pub(super) fn ground_route(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,
    producer:u64,site:Cell,target:Option<u64>,visible:&[EnemyEntity],safe_to_target:bool)->bool{
    if !obs.has_zone_grid(){return false;}
    let risk=super::site_risk::ProspectiveLegs::read(rules,obs,ty,visible);
    orders::building_perimeter(rules,obs,producer).into_iter().any(|from|
        risk.safe(from,from)
        &&target.map_or_else(||orders::building_approachable(obs,ty.movement_zone,from,site),
            |id|orders::building_perimeter_reachable(rules,obs,ty.movement_zone,from,id))
        &&(!safe_to_target||risk.safe(from,site)))
}

/// Select the shortest actual legal approach for a known capture. Current
/// producer wins a close tie to avoid needless primary churn.
pub(super) fn engineer_producer(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType,site:&EnemyEntity,visible:&[EnemyEntity])->Option<u64>{
    let producers=options(brain,rules,obs,ty);
    engineer_producer_among(rules,obs,ty,site,visible,&producers)
}

pub(super) fn engineer_producer_among(rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType,site:&EnemyEntity,visible:&[EnemyEntity],producers:&[u64])->Option<u64>{
    let &current=producers.first()?;
    if !obs.has_zone_grid(){return None;}
    let risk=super::site_risk::ProspectiveLegs::read(rules,obs,ty,visible);
    let exits=orders::building_perimeter(rules,obs,site.entity_id);
    producers.iter().copied().filter(|id|
        orders::building_perimeter(rules,obs,*id).into_iter().any(|from|
            exits.iter().any(|to|obs.can_reach(ty.movement_zone,from,*to))
            &&risk.safe(from,from)&&risk.safe(from,site.cell)))
        .filter_map(|id|Some((id,cell_distance(obs.observed_object_cell(id)?,site.cell))))
        .min_by_key(|(id,d)|(d.saturating_add(if *id==current{0}else{MIN_SAVING}),*id!=current,*id))
        .map(|(id,_)|id)
}

fn compatible(rules:&RuleSet,ty:&ObjectType,target:&ObjectType)->bool{
    let air=UnitProfile::of(target).airborne_type;
    (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .any(|w|matches!(weapon_match(rules,w,target,air),WeaponMatch::Direct(_)))
}

fn materially_better(current:Option<i32>,candidate:i32)->bool{
    current.is_none_or(|old|candidate.saturating_add(MIN_SAVING)<old)
}

fn combat_producer(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType,producers:&[u64])->Option<(u64,u64)>{
    let &current=producers.first()?;
    if producers.len()<2||ty.engineer||ty.agent||ty.harvester||ty.naval
        ||ty.jumpjet||ty.balloon_hover||orders::ferry_mode(rules,ty).is_some()
        ||!orders::is_combat_unit(rules,ty)
    {return None;}
    let traits=super::census::Traits::of(rules,ty);
    if traits.yard_maker||traits.suicide||traits.irreplaceable{return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut needs=ordinary::reinforcement_needs(brain,obs);
    // Only an actual known front can redirect normal reinforcements.
    // Do not select the furthest enemy structure merely because it is visible.
    needs.retain(|(id,_,_,_)|obs.entity_type(rules,*id).is_some_and(|target|
        compatible(rules,ty,target)));
    needs.sort_by_key(|(id,cell,required,assigned)|(
        std::cmp::Reverse(required.saturating_sub(*assigned)),
        std::cmp::Reverse(*required),*cell,*id));
    for (target,cell,_,_) in needs.into_iter().take(6){
        let is_building=obs.entity_type(rules,target).is_some_and(|t|t.category==ObjectCategory::Building);
        let mut reachable:Vec<_>=producers.iter().filter_map(|&id|{
            let from=obs.observed_object_cell(id)?;
            ground_route(rules,obs,ty,id,cell,is_building.then_some(target),&visible,false)
                .then_some((cell_distance(from,cell),id))
        }).collect();
        let current_distance=reachable.iter().find(|(_,id)|*id==current).map(|(d,_)|*d);
        reachable.sort_unstable();
        if let Some((distance,id))=reachable.first().copied(){
            // A connected current plant wins when the improvement is small.
            return (id!=current&&materially_better(current_distance,distance)).then_some((id,target));
        }
    }
    None
}

/// A refused purchase cannot authorize the associated output switch or
/// later attach a newly produced unit to a speculative front.
pub(super) fn discard_proposal(brain:&mut AssistBrain,type_id:InternedId,now:u64){
    brain.regional_production.queued_routes.retain(|_,r|r.type_id!=type_id||r.at!=now);
    let lines:Vec<_>=brain.regional_production.pending.iter()
        .filter(|(_,r)|r.type_id==type_id&&r.at==now).map(|(line,_)|*line).collect();
    for line in lines{
        brain.regional_production.pending.remove(&line);
        brain.regional_production.next_change.remove(&line);
    }
}

/// Settle the exact same-frame production proposal. A cooldown is not an
/// acceptance for a new route even when an older matching purchase exists.
pub(super) fn settle_admission(brain: &mut AssistBrain, type_id: InternedId, tick: u64,
    status: crate::sim::control::intent::AdmissionStatus)
{
    use crate::sim::control::intent::AdmissionStatus;
    if status != AdmissionStatus::Queued {
        discard_proposal(brain, type_id, tick);
        return;
    }
    for route in brain.regional_production.queued_routes.values_mut() {
        if route.type_id == type_id && route.at == tick { route.admitted = true; }
    }
}

pub(super) fn bind_attempt(brain: &mut AssistBrain, type_id: InternedId,
    attempt: crate::sim::command_feedback::Attempt)
{
    for route in brain.regional_production.queued_routes.values_mut() {
        if route.admitted && route.type_id == type_id && route.at == attempt.issued_at {
            route.attempt = Some(attempt.id);
        }
    }
}

pub(super) fn native_execution(brain: &mut AssistBrain, receipt: &crate::sim::command_feedback::Execution) {
    use crate::sim::command_feedback::ExecutionStatus;
    brain.regional_production.queued_routes.retain(|_, route| {
        if route.attempt != Some(receipt.attempt.id) { return true; }
        route.product = receipt.product;
        let bound = receipt.status == ExecutionStatus::Applied && route.product.is_some();
        log::info!("auto play: skylyn_production_receipt tick={} attempt={} producer={} bound={bound} product={:?}",
            receipt.tick, receipt.attempt.id.0, route.producer, route.product);
        bound
    });
}

/// Bind only the real native factory product, and wait for physical
/// handoff before passing the front hint to the existing ordinary planner.
pub(super) fn observe_deliveries(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    if !obs.forces_enabled()||!obs.production_enabled(){
        brain.regional_production.queued_routes.clear();
        brain.regional_production.deliveries.clear();
        return;
    }
    let now=obs.tick();
    for (line, mut route) in std::mem::take(&mut brain.regional_production.queued_routes) {
        if !route.admitted || !obs.owns_object(route.producer) || obs.owned_by_hand(route.producer) {
            continue;
        }
        if let Some(id) = route.product.filter(|&id| obs.owns_object(id)) {
            if !route.progress.observe_holder(id) { continue; }
            log::debug!("auto play: stable_u19_product_bound tick={now} actor={id} target={} producer={}",route.target,route.producer);
            brain.regional_production.deliveries.insert(id,route);
        }else if now.saturating_sub(route.at)<450{
            brain.regional_production.queued_routes.insert(line,route);
        }
    }
    for (actor, mut route) in std::mem::take(&mut brain.regional_production.deliveries) {
        if !obs.owns_object(actor) {
            route.progress.lose_holder(actor);
            continue;
        }
        if obs.owned_by_hand(actor) { continue; }
        if obs.object_type(rules,route.type_id).is_some_and(|ty|
            obs.factory_line(category_for_object(ty)).is_some_and(|f|f.product_entity==Some(actor)))
            ||brain.census.factory_handoffs.contains_key(&actor){
            brain.regional_production.deliveries.insert(actor,route);
            continue;
        }
        let Some(unit)=brain.census.unit(actor).copied()else{continue;};
        let Some(ty)=obs.object_type(rules,unit.type_id)else{continue;};
        if unit.type_id != route.type_id || !route.progress.observe_delivery(actor) { continue; }
        log::info!("auto play: skylyn_delivery tick={now} actor={actor} type={} delivered={} remaining={}",
            route.type_id, route.progress.delivered(), route.progress.remaining());
        if !brain.census.main_available(&unit)
            ||brain.tracked.tasks.get(actor).is_some()||obs.attack_target(actor).is_some()
            ||!ordinary::search_ready(brain,actor)||!obs.visible_enemy_contains(route.target)
            ||!obs.can_contribute_attack(rules,actor,route.target){continue;}
        let Some(cell)=obs.observed_object_cell(route.target)else{continue;};
        if !orders::building_approachable(obs,ty.movement_zone,unit.cell,cell){continue;}
        ordinary::resume_delivery(brain,actor,route.target,now);
        log::info!("auto play: stable_u19_product_handoff tick={now} actor={actor} target={} cell={:?} requested_producer={}",route.target,unit.cell,route.producer);
    }
}

pub(super) fn route_queues(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox){
    let now=obs.tick();
    let pending:Vec<_>=brain.regional_production.pending.iter().map(|(k,v)|(*k,*v)).collect();
    for (line,request) in pending{
        let confirmed=obs.own_primary_factory(request.producer)
            &&obs.object_type(rules,request.type_id).is_some_and(|ty|
                obs.current_producer(rules,ty)==Some(request.producer));
        if confirmed||now.saturating_sub(request.at)>=RESULT_WINDOW
            ||!obs.owns_object(request.producer)||obs.owned_by_hand(request.producer){
            brain.regional_production.pending.remove(&line);
            log::info!("auto play: stable_u18_primary_result tick={now} line={line:?} producer={} confirmed={confirmed}",request.producer);
        }
    }
    brain.regional_production.hints.retain(|_,(_,at)|*at==now);
    if !obs.production_enabled()||obs.has_pending_production_commands(){return;}
    let mut reviewed=BTreeSet::new();
    let choices:Vec<_>=out.intents.iter().filter_map(|i|match i{
        Intent::QueueProduction{type_id}=>Some(*type_id),_=>None,
    }).collect();
    for type_id in choices{
        let Some(ty)=obs.object_type(rules,type_id)else{continue;};
        let line=category_for_object(ty);
        if !switchable(line)||!reviewed.insert(line){continue;}
        if brain.regional_production.queued_routes.contains_key(&line) { continue; }
        // Bind only to a fresh holder of an actually idle native strip.
        if obs.factory_line(line).is_some_and(|f| f.product_entity.is_some()
            || f.product.is_some() || f.queued != 0) { continue; }
        let producers=options(brain,rules,obs,ty);
        if producers.len()<2{continue;}
        let current=producers[0];
        let hint=brain.regional_production.hints.get(&type_id).map(|(id,_)|*id)
            .filter(|id|producers.contains(id));
        let combat=if hint.is_none()&&obs.forces_enabled()&&!brain.director.under_attack_now()
            &&!brain.director.recovering_income()&&!brain.director.recovering_under_fire()
            &&!brain.mobilization.active(){
            combat_producer(brain,rules,obs,ty,&producers)
        }else{None};
        let wanted=hint.or_else(||combat.map(|(producer,_)|producer));
        let Some(producer)=wanted.filter(|id|*id!=current)else{continue;};
        // No competing sale or new direct primary command for this group.
        if out.intents.iter().any(|i|matches!(i,Intent::SellBuilding{entity_id}
            if *entity_id==producer||*entity_id==current))
            ||out.commands.iter().any(|cmd|match cmd{
                Command::TogglePrimaryFactory{entity_id}=>obs.entity_type(rules,*entity_id)
                    .zip(obs.entity_type(rules,producer)).is_some_and(|(a,b)|
                        crate::sim::production::same_primary_group(a,b)),
                Command::UndeployBuilding{entity_id}=>*entity_id==producer||*entity_id==current,
                _=>false,
            })
        {continue;}
        // The board admits production intents before direct commands; the
        // native PLACE receiver later chooses the current eligible primary.
        // We don't suppress the legal queue even if this optional toggle
        // fails. Never toggle an already selected building a second time.
        if !obs.can_switch_own_primary(rules,producer){continue;}
        out.primary_after_queue(producer,type_id);
        if let Some((_,target))=combat{
            brain.regional_production.queued_routes.insert(line,Route { type_id, target, producer, at: now, admitted: false, attempt: None, product: None,
                progress: DeliveryProgress::new(1) });
        }
        brain.regional_production.pending.insert(line,Request{type_id,producer,at:now});
        brain.regional_production.next_change.insert(line,now.saturating_add(CHANGE_TERM));
        log::info!("auto play: stable_u18_primary_request tick={now} line={line:?} type={} old={current} new={producer} specialist={}",ty.id,hint.is_some());
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod tests{
    use super::*;

    #[test]
    fn ap021_delivery_quantity_survives_loss_of_undelivered_holders() {
        let mut progress = DeliveryProgress::new(10);
        for id in 1..=6 {
            assert!(progress.observe_holder(id));
            assert!(progress.observe_delivery(id));
            assert!(!progress.observe_delivery(id));
        }
        for id in 7..=10 { assert!(progress.observe_holder(id)); }
        for id in 7..=10 { progress.lose_holder(id); }
        assert_eq!(progress.remaining(), 4);
        assert!(!progress.observe_holder(1), "delivered identity cannot be credited twice");
        for id in 11..=14 {
            assert!(progress.observe_holder(id));
            assert!(progress.observe_delivery(id));
        }
        assert_eq!(progress.remaining(), 0);
        assert!(!progress.observe_holder(15));
    }

    #[test]
    fn regional_output_requires_real_connectivity_or_material_savings(){
        assert!(materially_better(None,70));
        assert!(materially_better(Some(90),70));
        assert!(!materially_better(Some(75),70));
        assert!(!materially_better(Some(70),90));
        assert!(switchable(ProductionCategory::Ship));
        assert!(!switchable(ProductionCategory::Building));
        assert!(!switchable(ProductionCategory::Aircraft));
    }
}
