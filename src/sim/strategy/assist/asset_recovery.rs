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

#[derive(Debug)]
struct Pack {
    yard:u64,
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
    homes:BTreeMap<u64,Home>,
    retry:BTreeMap<u64,u64>,
}

fn anchor(brain:&AssistBrain,except:u64,preferred:Option<u64>)->Option<Home> {
    brain.census.units.iter().filter(|u|u.traits.yard&&u.entity_id!=except)
        .min_by_key(|u|(preferred!=Some(u.entity_id),
            brain.captured_assets.contains_key(&u.entity_id),
            u.entity_id))
        .map(|u|Home{yard:u.entity_id,cell:u.cell})
}

pub(super) fn home(brain:&AssistBrain,actor:u64)->Option<(u64,Cell)> {
    brain.asset_recovery.homes.get(&actor).map(|h|(h.yard,h.cell))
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
fn unique_new_maker(candidates:impl Iterator<Item=u64>)->Option<u64> {
    let mut candidates=candidates;
    let first=candidates.next()?;
    candidates.next().is_none().then_some(first)
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    let mut state=std::mem::take(&mut brain.asset_recovery);
    state.retry.retain(|_,until|now<*until);
    let actors:Vec<_>=state.homes.keys().copied().collect();
    for id in actors {
        if !obs.owns_object(id)||obs.health(id).is_none_or(|hp|hp<=0)
            || obs.owned_by_hand(id) {
            // A deployed building has a fresh id too. The existing Yard
            // job checks actual building type/site; don't call loss success.
            state.homes.remove(&id);
            brain.retrieve_makers.remove(&id);
            brain.foreign_ready_makers.remove(&id);
            brain.seen_makers.remove(&id);
            continue;
        }
        let old=state.homes[&id];
        if let Some(next)=anchor(brain,id,Some(old.yard)) {
            if next.yard!=old.yard {
                brain.maker_journeys.remove(&id);
                brain.foreign_ready_makers.remove(&id);
                brain.retrieve_makers.insert(id);
                log::info!("auto play: stable_u11_recall_anchor tick={now} maker={id} yard={}",next.yard);
            }
            state.homes.insert(id,next);
        }
    }
    if let Some(pack)=state.pending.take() {
        // The construction yard must actually disappear, not merely lose
        // its owner's control or stop being orderable during selling.
        let gone=!obs.owns_object(pack.yard)&&obs.observed_object_cell(pack.yard).is_none();
        let maker=if gone {
            unique_new_maker(brain.census.units.iter().filter(|u|
                u.traits.yard_maker&&u.type_id==pack.maker_type
                && u.orderable&&!u.hand&&!pack.before.contains(&u.entity_id)
                && cell_distance(u.cell,pack.origin)<=2).map(|u|u.entity_id))
        }else{None};
        if let Some(id)=maker {
            let next=anchor(brain,pack.yard,Some(pack.home.yard)).unwrap_or(pack.home);
            state.homes.insert(id,next);
            brain.retrieve_makers.insert(id);
            brain.seen_makers.insert(id);
            brain.foreign_ready_makers.remove(&id);
            brain.maker_journeys.remove(&id);
            if next.yard==pack.home.yard&&obs.entity_type(rules,id).is_some_and(|ty|
                obs.can_reach(ty.movement_zone,brain.census.unit(id).map_or(pack.origin,|u|u.cell),pack.post)){
                let from=brain.census.unit(id).map_or(pack.origin,|u|u.cell);
                brain.maker_journeys.insert(id,(pack.post,from,now));
            }
            brain.tracked.reset_actor(id);
            log::info!("auto play: stable_u11_pack_observed tick={now} yard={} maker={id} anchor={:?}",
                pack.yard,next.cell);
        }else if now.saturating_sub(pack.at)>=600||obs.owned_by_hand(pack.yard) {
            state.retry.insert(pack.yard,now.saturating_add(450));
            log::debug!("auto play: stable_u11_pack_unconfirmed tick={now} yard={} disappeared={gone}",pack.yard);
        }else{state.pending=Some(pack);}
    }
    brain.asset_recovery=state;
    let _=rules;
}

/// Existing economic outposts have independent value: retain a functioning
/// same-tree forward base when it actually has a local production or income
/// reason. Foreign seeds and isolated captured yards normally return.
fn productive_outpost(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    yard:u64,cell:Cell,home:Cell)->bool
{
    brain.census.units.iter().filter(|u|u.entity_id!=yard&&u.slot==super::census::Slot::Building
        && u.health_permille>0 && cell_distance(u.cell,cell)<=10
        && cell_distance(u.cell,home)>12).any(|u|
            obs.object_type(rules,u.type_id).is_some_and(|ty|
                ty.resource_destination || ty.refinery || ty.factory_type().is_some()))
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
        if captured&&!foreign&&!emergency&&productive_outpost(brain,rules,obs,id,u.cell,home.cell){
            continue;
        }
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
    brain.asset_recovery.pending=Some(Pack{yard,origin,maker_type,home,post,before,at:now});
    out.command(Command::UndeployBuilding{entity_id:yard});
    log::info!("auto play: stable_u11_pack_requested tick={now} yard={yard} origin={origin:?} home={:?}",home.cell);
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;
    #[test]
    fn a_repack_request_cannot_choose_an_ambiguous_new_identity() {
        assert_eq!(unique_new_maker([17].into_iter()),Some(17));
        assert_eq!(unique_new_maker([17,18].into_iter()),None);
        assert_eq!(unique_new_maker(std::iter::empty()),None);
    }
}
