//! Recovery of actually observed captured construction yards. Native
//! undeploy constructs a NEW stable id, so a request on the old building
//! cannot itself certify the arrival of an MCV or its eventual deployment.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::{brain::Outbox,observation::Observation};
use crate::sim::intern::InternedId;
use crate::sim::command::Command;
use super::{AssistBrain,orders,expand,advance::cell_distance};
use super::tracked::TrackedKind;

type Cell=(u16,u16);
#[derive(Debug,Clone,Copy)]
struct Home {yard:u64,cell:Cell}

#[derive(Debug,Clone,Copy)]
struct Recovery {source:u64,captured:bool,anchor:Option<Home>,arrived:bool}

#[derive(Debug)]
struct Pack {
    yard:u64,
    captured:bool,
    origin:Cell,
    maker_type:InternedId,
    home:Home,
    post:Cell,
    before:BTreeSet<u64>,
    at:u64,
}

#[derive(Debug,Default)]
pub(super) struct Director {
    pending:Option<Pack>,
    homes:BTreeMap<u64,Recovery>,
    retry:BTreeMap<u64,u64>,
}

fn anchor(brain:&AssistBrain,except:u64,preferred:Option<u64>)->Option<Home> {
    brain.census.units.iter().filter(|u|u.traits.yard&&u.entity_id!=except
        &&(!super::p3_asset_enabled()||(u.orderable&&u.health_permille>0)))
        .min_by_key(|u|(preferred!=Some(u.entity_id),
            brain.captured_assets.contains_key(&u.entity_id),
            u.entity_id))
        .map(|u|Home{yard:u.entity_id,cell:u.cell})
}

pub(super) fn home(brain:&AssistBrain,actor:u64)->Option<(u64,Cell)> {
    brain.asset_recovery.homes.get(&actor).and_then(|r|r.anchor).map(|h|(h.yard,h.cell))
}

impl Director {
    pub(super) fn homes_contains_for_scope(&self,id:u64)->bool {self.homes.contains_key(&id)}
}

pub(super) fn recovering(brain:&AssistBrain,actor:u64)->bool {
    brain.asset_recovery.homes.contains_key(&actor)
}

/// Matching a unique, newly observed, correct-type unit near the native
/// conversion origin is evidence, not an engine-provided conversion token.
/// Never arbitrarily adopt one of several possible makers.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum MakerMatch {Missing,Unique(u64),Ambiguous}

fn match_new_maker(candidates:impl Iterator<Item=u64>)->MakerMatch {
    let mut candidates=candidates;
    let Some(first)=candidates.next()else{return MakerMatch::Missing;};
    if candidates.next().is_some(){MakerMatch::Ambiguous}else{MakerMatch::Unique(first)}
}

fn unique_new_maker(candidates:impl Iterator<Item=u64>)->Option<u64> {
    match match_new_maker(candidates){MakerMatch::Unique(id)=>Some(id),_=>None}
}

/// The request may be removed by a final reviewer. Never observe a
/// conversion from an undeploy that did not leave the final Outbox.
pub(super) fn reconcile_pack_proposal(brain:&mut AssistBrain,now:u64,out:&Outbox) {
    if !super::p3_asset_enabled(){return;}
    let lost=brain.asset_recovery.pending.as_ref().is_some_and(|p|p.at==now
        &&!out.commands.iter().any(|c|matches!(c,Command::UndeployBuilding{entity_id} if *entity_id==p.yard)));
    if lost {
        if let Some(p)=brain.asset_recovery.pending.take(){
            brain.asset_recovery.retry.insert(p.yard,now.saturating_add(450));
            log::info!("auto play: p3_asset_pack_unconfirmed tick={now} yard={} reason=not_submitted",p.yard);
        }
    }
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    let mut state=std::mem::take(&mut brain.asset_recovery);
    state.retry.retain(|_,until|now<*until);
    let actors:Vec<_>=state.homes.keys().copied().collect();
    for id in actors {
        let old=state.homes[&id];
        if !obs.owns_object(id)||obs.health(id).is_none_or(|hp|hp<=0)
            || obs.owned_by_hand(id) {
            // Only the accepted, exact deployment witness can report a
            // new owned building. Never infer a success from disappearance.
            if super::p3_asset_enabled(){
                if obs.owns_object(id)&&obs.owned_by_hand(id){
                    log::info!("auto play: p3_asset_scope_released tick={now} source={} maker={id}",old.source);
                }else if let Some(yard)=brain.tracked.tasks.yard_deploy_observed(now,id,obs){
                    let mode=match old.anchor{
                        Some(h) if obs.owns_object(h.yard)&&obs.health(h.yard).is_some_and(|hp|hp>0)
                            &&obs.observed_object_cell(yard).is_some_and(|c|cell_distance(c,h.cell)<=18)=>"home",
                        None=>"no_anchor",
                        _=>"other",
                    };
                    log::info!("auto play: p3_asset_redeploy_observed tick={now} source={} maker={id} yard={yard} mode={mode} captured={}",old.source,old.captured);
                }else{
                    log::info!("auto play: p3_asset_redeploy_unconfirmed tick={now} source={} maker={id}",old.source);
                }
            }
            state.homes.remove(&id);
            brain.retrieve_makers.remove(&id);
            brain.foreign_ready_makers.remove(&id);
            brain.seen_makers.remove(&id);
            if super::p3_asset_enabled(){
                brain.maker_journeys.remove(&id);
            }
            continue;
        }
        let next=anchor(brain,id,old.anchor.map(|h|h.yard));
        if let Some(next)=next {
            let changed=old.anchor.is_none_or(|h|h.yard!=next.yard);
            if changed {
                brain.maker_journeys.remove(&id);
                brain.foreign_ready_makers.remove(&id);
                brain.retrieve_makers.insert(id);
                log::info!("auto play: stable_u11_recall_anchor tick={now} maker={id} yard={}",next.yard);
            }
            let arrived=if super::p3_asset_enabled(){
                let at_home=brain.census.unit(id).is_some_and(|u|cell_distance(u.cell,next.cell)<=expand::RETRIEVE_ARRIVED_CELLS);
                if at_home&&(changed||!old.arrived){
                    log::info!("auto play: p3_asset_home_arrived tick={now} source={} maker={id} anchor={}",old.source,next.yard);
                }
                (!changed&&old.arrived)||at_home
            }else{false};
            state.homes.insert(id,Recovery{anchor:Some(next),arrived,..old});
        }else if super::p3_asset_enabled()&&old.anchor.is_some(){
            // The last standing anchor vanished. Drop its planned route;
            // the existing first-yard deployment owner handles recovery.
            brain.maker_journeys.remove(&id);
            brain.foreign_ready_makers.remove(&id);
            brain.retrieve_makers.remove(&id);
            state.homes.insert(id,Recovery{anchor:None,arrived:false,..old});
            log::info!("auto play: p3_asset_anchor_lost tick={now} source={} maker={id}",old.source);
        }
    }
    if let Some(pack)=state.pending.take() {
        // The construction yard must actually disappear, not merely lose
        // its owner's control or stop being orderable during selling.
        let gone=!obs.owns_object(pack.yard)&&obs.observed_object_cell(pack.yard).is_none();
        let strict=super::p3_asset_enabled();
        let mut ambiguous=false;
        let mut terminal=false;
        let maker=if strict {
            // Require visibility of the origin, and never resolve a once
            // ambiguous conversion by waiting for a candidate to leave.
            if (obs.owns_object(pack.yard)&&obs.owned_by_hand(pack.yard))
                ||(!obs.owns_object(pack.yard)&&obs.observed_object_cell(pack.yard).is_some()){
                terminal=true;
                None
            }else if gone&&obs.is_cell_visible(pack.origin.0,pack.origin.1)
                &&now>pack.at&&now.saturating_sub(pack.at)<600 {
                match match_new_maker(brain.census.units.iter().filter(|u|
                    u.traits.yard_maker&&u.type_id==pack.maker_type
                    &&!pack.before.contains(&u.entity_id)
                    &&u.health_permille>0&&cell_distance(u.cell,pack.origin)<=2
                    &&obs.observed_object_cell(u.entity_id).is_some()).map(|u|u.entity_id)){
                    MakerMatch::Unique(id) if brain.census.unit(id).is_some_and(|u|
                        u.orderable&&!u.hand&&!brain.census.factory_handoffs.contains_key(&id))=>Some(id),
                    MakerMatch::Unique(_)=>{terminal=true;None},
                    MakerMatch::Ambiguous=>{ambiguous=true;terminal=true;None},
                    MakerMatch::Missing=>None,
                }
            }else{None}
        }else if gone{
            unique_new_maker(brain.census.units.iter().filter(|u|
                u.traits.yard_maker&&u.type_id==pack.maker_type
                && u.orderable&&!u.hand&&!pack.before.contains(&u.entity_id)
                && cell_distance(u.cell,pack.origin)<=2).map(|u|u.entity_id))
        }else{None};
        if let Some(id)=maker {
            let next=anchor(brain,pack.yard,Some(pack.home.yard));
            let next=if strict{next}else{Some(next.unwrap_or(pack.home))};
            state.homes.insert(id,Recovery{source:pack.yard,captured:pack.captured,anchor:next,arrived:false});
            if next.is_some(){brain.retrieve_makers.insert(id);}
            brain.seen_makers.insert(id);
            brain.foreign_ready_makers.remove(&id);
            brain.maker_journeys.remove(&id);
            if next.is_some_and(|h|h.yard==pack.home.yard)&&obs.entity_type(rules,id).is_some_and(|ty|
                obs.can_reach(ty.movement_zone,brain.census.unit(id).map_or(pack.origin,|u|u.cell),pack.post)){
                let from=brain.census.unit(id).map_or(pack.origin,|u|u.cell);
                brain.maker_journeys.insert(id,(pack.post,from,now));
            }
            brain.tracked.reset_actor(id);
            if let Some(h)=next{
                log::info!("auto play: stable_u11_pack_observed tick={now} yard={} maker={id} anchor={:?}",pack.yard,h.cell);
            }else{
                log::info!("auto play: stable_u11_pack_observed tick={now} yard={} maker={id} anchor=none",pack.yard);
            }
        }else if terminal||now.saturating_sub(pack.at)>=600
            ||((!strict||obs.owns_object(pack.yard))&&obs.owned_by_hand(pack.yard)) {
            state.retry.insert(pack.yard,now.saturating_add(450));
            if strict {
                let reason=if ambiguous{"ambiguous"}else if terminal{"ownership_or_scope"}else{"timeout"};
                log::info!("auto play: p3_asset_pack_unconfirmed tick={now} yard={} reason={reason}",pack.yard);
            }
            log::debug!("auto play: stable_u11_pack_unconfirmed tick={now} yard={} disappeared={gone}",pack.yard);
        }else{state.pending=Some(pack);}
    }
    brain.asset_recovery=state;
    let _=rules;
}

pub(super) fn pack(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox) {
    // Serialize only the ambiguous identity conversion, not concurrent
    // already-confirmed return journeys. Never pack the last yard.
    if brain.asset_recovery.pending.is_some()||brain.census.yards<=1{return;}
    let now=obs.tick();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut choices=Vec::new();
    for u in &brain.census.units {
        let id=u.entity_id;
        let Some(ty)=obs.object_type(rules,u.type_id) else{continue;};
        if !ty.construction_yard||u.hand||!u.orderable
            || obs.owned_by_hand(id)||!obs.can_repack_yard(rules,id)
            || brain.asset_recovery.retry.contains_key(&id)
            || expand::yard_committed(brain,now,id)
            || !brain.tracked.admits(now,id,TrackedKind::Deploy,None,None)
        {continue;}
        let Some(home)=anchor(brain,id,None) else{continue;};
        // Preserve the established base even if another captured yard has
        // a lower object id. For emergency packing, only isolated yards.
        let captured=brain.captured_assets.contains_key(&id);
        let remote=cell_distance(home.cell,u.cell)>14;
        let foreign=super::build::foreign_yard(rules,obs,ty);
        let attackers=visible.iter().filter(|e|cell_distance(e.cell,u.cell)<=14).count();
        let emergency=remote&&orders::should_pack_captured_yard(u.health_permille,attackers)
            && !brain.census.home_cells.iter().any(|at|*at!=u.cell&&cell_distance(*at,u.cell)<=8);
        if !remote||!(captured||emergency){continue;}
        // Field feedback: a genuinely captured remote yard is a retrieval
        // prize even if a captured factory/refinery stands nearby. Do not
        // pack self-built productive outposts merely for being productive.
        // The surviving yard, native repack, safe exit and confirmed new
        // MCV identity checks below remain mandatory.
        let Some(maker)=ty.undeploys_into.as_deref().and_then(|name|rules.object(name)) else{continue;};
        if !expand::makes_a_yard(rules,maker){continue;}
        let Some(maker_type)=obs.type_id(&maker.id) else{continue;};
        let Some(origin)=obs.own_undeploy_origin(rules,id) else{continue;};
        let perimeter=orders::building_perimeter(rules,obs,id);
        // The actual house rally can drift after capture. Search a bounded
        // set of real rear posts around the pinned surviving yard instead.
        let mut route=None;
        for (dx,dy) in [(3,0),(-3,0),(0,3),(0,-3),(4,4),(-4,4),(4,-4),(-4,-4),
            (6,0),(-6,0),(0,6),(0,-6),(6,6),(-6,6),(6,-6),(-6,-6)] {
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(home.cell.0)+dx),
                u16::try_from(i32::from(home.cell.1)+dy)) else{continue;};
            let post=(x,y);
            if !obs.is_cell_in_playfield(x,y)||!obs.is_ground_walkable(x,y){continue;}
            if super::site_risk::prospective_ground_leg(rules,obs,maker,&visible,origin,post)
                &&perimeter.iter().any(|&from|obs.can_reach(maker.movement_zone,from,post)
                    &&super::site_risk::prospective_ground_leg(rules,obs,maker,&visible,from,post)){
                let key=(cell_distance(origin,post),post);
                if route.is_none_or(|old|key<old){route=Some(key);}
            }
        }
        if let Some((_,post))=route{
            choices.push((!emergency,!foreign,cell_distance(u.cell,home.cell),id,home,origin,maker_type,post));
        }
    }
    choices.sort_by_key(|(emergency,foreign,distance,id,_,_,_,_)|
        (*emergency,*foreign,*distance,*id));
    let Some((_,_,_,yard,home,origin,maker_type,post))=choices.into_iter().next()else{return;};
    brain.tracked.record(now,yard,TrackedKind::Deploy,None,None);
    brain.yard_commit.insert(yard,now);
    let before=obs.own_entities().map(|e|e.entity_id).collect();
    let captured=brain.captured_assets.contains_key(&yard);
    brain.asset_recovery.pending=Some(Pack{yard,captured,origin,maker_type,home,post,before,at:now});
    out.command(Command::UndeployBuilding{entity_id:yard});
    log::info!("auto play: stable_u11_pack_requested tick={now} yard={yard} origin={origin:?} home={:?}",home.cell);
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;
    #[test]
    fn ap020_p3_asset_pack_distinguishes_absence_from_ambiguity(){
        assert_eq!(match_new_maker(std::iter::empty()),MakerMatch::Missing);
        assert_eq!(match_new_maker([17].into_iter()),MakerMatch::Unique(17));
        assert_eq!(match_new_maker([17,18].into_iter()),MakerMatch::Ambiguous);
    }

    #[test]
    fn a_repack_request_cannot_choose_an_ambiguous_new_identity() {
        assert_eq!(unique_new_maker([17].into_iter()),Some(17));
        assert_eq!(unique_new_maker([17,18].into_iter()),None);
        assert_eq!(unique_new_maker(std::iter::empty()),None);
    }
}
