//! AP-013/014 integration adapter. Opt-in diagnostics only. Receives finalized
//! proposals by immutable borrow, never returns orders, consumes a command
//! budget, or draws random numbers. Native memo use is measured separately.

use std::io::Read;
use crate::rules::ai_knowledge::{Knowledge, MAX_KNOWLEDGE_BYTES};
use crate::rules::combat_capability::{WeaponEffect, weapon_effect};
#[cfg(all(test, tests_sim_p_s))]
use crate::rules::combat_capability::FireEstimate;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::unit_role::RoleTable;
use crate::sim::control::{Goal, Intent, Order, Observation};
use crate::sim::control::engagement::{Assessment, assess};
use crate::sim::control::observation::Engage;
use crate::sim::control::knowledge_query::{Query, QueryBudget};
use crate::sim::control::spatial_field::{self as field, Accumulator, Field, Layout, RegionGraph, TileKnowledge};

const SAMPLE_TICKS:u64=150;
const FIELD_TICKS:u64=300;
const MAX_SOURCES:usize=2048;
const MAX_SLOTS:usize=64;
const MAX_PAIRS:usize=32;
const MAX_BUILD_QUOTES:usize=4;
const GRAPH_PROBES:usize=32768;


struct Snapshot {
    field:Field,
    graph:RegionGraph,
    own:usize,
    hostile:usize,
    known_tiles:usize,
    truncated:bool,
}

pub(super) struct Shadow {
    enabled:bool,
    knowledge_path:Option<std::path::PathBuf>,
    knowledge:Option<Knowledge>,
    rules_address:usize,
    source_hash:u64,
    last_tick:Option<u64>,
    next_sample:u64,
    next_field:u64,
    field:Option<Snapshot>,
    own_cursor:usize,
}
impl Shadow {
    pub(super) fn new()->Self {
        let (enabled,knowledge_path)=super::intelligence_settings();
        Self{enabled,knowledge_path,
            knowledge:None,rules_address:0,source_hash:0,last_tick:None,next_sample:0,next_field:0,
            field:None,own_cursor:0}
    }
    fn read_knowledge(path:Option<&std::path::Path>,k:&mut Knowledge) {
        let Some(path)=path else{return;};
        let result=(||->Result<usize,String>{
            let f=std::fs::File::open(path).map_err(|e|e.to_string())?;
            let mut bytes=Vec::new();
            f.take((MAX_KNOWLEDGE_BYTES+1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
            k.load_hints(&bytes)
        })();
        match result {
            Ok(n)=>log::info!("auto play: ap013_knowledge_hints accepted={n}"),
            Err(e)=>log::warn!("auto play: ap013_knowledge_hints rejected reason={e}"),
        }
    }
    pub(super) fn sample(&mut self,rules:&RuleSet,roles:Option<&RoleTable>,obs:&Observation<'_>,
                         orders:&[Order],intents:&[Intent]) {
        if !self.enabled{return;}
        let tick=obs.tick();
        let address=rules as *const RuleSet as usize;
        let source_hash=rules.source_ini_hash();
        let changed_rules=self.rules_address!=address || self.source_hash!=source_hash;
        let reused=changed_rules&&self.rules_address!=0;
        if changed_rules ||self.last_tick.is_some_and(|old|tick<old) {
            self.knowledge=None;self.field=None;self.next_sample=0;self.next_field=0;self.own_cursor=0;
            self.rules_address=address;self.source_hash=source_hash;
        }
        self.last_tick=Some(tick);
        if tick<self.next_sample{return;}
        self.next_sample=tick.saturating_add(SAMPLE_TICKS);
        let timer=super::perf::Clock::start(true);
        let Some(roles)=roles else{return;};
        if self.knowledge.is_none(){
            let rebuilt=reused.then(||RoleTable::build(rules));
            let mut k=Knowledge::compile(rules,rebuilt.as_ref().unwrap_or(roles));
            Self::read_knowledge(self.knowledge_path.as_deref(),&mut k);
            log::info!("auto play: ap013_knowledge tick={tick} rule_identity={:016x} profiles={} unknown_records={} hints={}",
                k.rule_identity,k.profile_count(),k.unknown_records(),k.hint_count());
            self.knowledge=Some(k);
        }
        let Some(k)=self.knowledge.as_ref()else{return;};
        if tick>=self.next_field {
            self.next_field=tick.saturating_add(FIELD_TICKS);
            self.field=build_field(rules,obs,true);
            if let Some(s)=&self.field {
                let l=s.field.layout;
                log::info!("auto play: ap014_field tick={tick} side={} width={} height={} own={} hostile={} known_centers={} ground={} air={} surface={} control={} unresolved={} friendly={} own_assets={} hostile_assets={} land_edges={} water_edges={} probes={} truncated={} graph_incomplete={}",
                    l.side,l.width,l.height,s.own,s.hostile,s.known_tiles,
                    s.field.covered_tiles(field::GROUND),s.field.covered_tiles(field::AIR),
                    s.field.covered_tiles(field::SURFACE),s.field.covered_tiles(field::CONTROL),
                    s.field.covered_tiles(field::UNRESOLVED),s.field.covered_tiles(field::FRIENDLY),
                    s.field.covered_tiles(field::OWN_ASSET),s.field.covered_tiles(field::HOSTILE_ASSET),
                    s.graph.ground.len(),s.graph.water.len(),s.graph.probes,s.truncated,s.graph.budget_exhausted);
            }
        }
        let mut pairs=std::collections::BTreeSet::new();
        // Reserve half the sample for actual standing attacks, even if the
        // current frame has many new proposals. Read only our actors' targets.
        for o in orders.iter().filter(|o|matches!(o.goal,Goal::Attack{..})).take(MAX_PAIRS/2) {
            if let Goal::Attack{target}=o.goal {pairs.insert((o.actor,target));}
        }
        let mut visited=0usize;
        for own in obs.own_entities().skip(self.own_cursor).take(if obs.forces_enabled(){256}else{0}) {
            visited+=1;
            if let Some(target)=obs.attack_target(own.entity_id) {pairs.insert((own.entity_id,target));}
            if pairs.len()>=MAX_PAIRS {break;}
        }
        self.own_cursor=if visited==0{0}else{self.own_cursor.saturating_add(visited)};
        let mut counts=[0usize;5];
        let mut detail=0;
        let mut query = Query::new(obs, rules, QueryBudget::new(3 * (MAX_PAIRS + MAX_BUILD_QUOTES)));
        for (actor,target) in pairs {
            if !obs.owns_object(actor)||obs.owned_by_hand(actor)||obs.observed_object_cell(actor).is_none()
                ||!obs.intelligence_contact(rules,target) {continue;}
            let (Some(ty),Some(victim))=(obs.entity_type(rules,actor),obs.entity_type(rules,target))else{continue;};
            let answer = query.fire(actor, target);
            let Some(quote) = answer.value else { continue; };
            let fire = quote.model;
            let engage = quote.engagement;
            let legal=engage!=Engage::Cannot && obs.can_hurt(rules,actor,target);
            let verdict=assess(legal,fire,obs.health(target).unwrap_or(0));
            counts[verdict as usize]+=1;
            if detail<4 && verdict!=Assessment::Effective {
                let hint=k.hint(&ty.id).filter(|h|h.condition.applies(obs.passenger_count(actor)>0,obs.is_deployed(actor)));
                let control_tiles=self.field.as_ref().and_then(|s|obs.observed_object_cell(actor)
                    .and_then(|cell|s.field.at(cell))).map(|v|v[field::CONTROL]);
                log::info!("auto play: ap013_pair tick={tick} actor={actor} type={} target={target} target_type={} result={verdict:?} engage={engage:?} output90_milli={} uncertain={} hint={:?} coarse_control_sources={control_tiles:?}",
                    ty.id,victim.id,fire.output90_milli,fire.uncertain,hint.map(|h|h.kind));
                detail+=1;
            }
        }
        for intent in intents.iter().filter(|i|matches!(i,Intent::QueueProduction{..})).take(MAX_BUILD_QUOTES) {
            let Intent::QueueProduction{type_id}=intent else{continue;};
            let Some(ty)=obs.object_type(rules,*type_id)else{continue;};
            let Some(profile)=k.profile(&ty.id)else{continue;};
            let answer = query.build_quote(*type_id);
            let Some(quote) = answer.value else { continue; };
            log::info!("auto play: ap013_build_quote tick={tick} type={} tech={} prerequisites={} override_count={} can_build={:?} producer={:?} current_cost={} authored_cost={} coverage={:?}",
                ty.id,profile.tech_level,profile.prerequisites.len(),profile.prerequisite_override.len(),
                quote.eligibility,quote.producer,quote.price,profile.cost,answer.coverage);
        }
        log::info!("auto play: ap013_shadow tick={tick} pairs={} ineligible={} unresolved={} no_output={} slow={} effective={} elapsed_us={} field_tick={:?}",
            counts.iter().sum::<usize>(),counts[0],counts[1],counts[2],counts[3],counts[4],
            timer.finish().map_or(0,|n|n.into_iter().fold(0u128,u128::saturating_add)/1000),
            self.field.as_ref().map(|s|s.field.tick));
    }
}

/// Same coarse field for the active strategic reader; no extra graph probes.
pub(super) fn strategic_field(rules:&RuleSet,obs:&Observation<'_>)->Option<(Field,bool)> {
    let s=build_field(rules,obs,false)?;Some((s.field,s.truncated))
}

fn build_field(rules:&RuleSet,obs:&Observation<'_>,with_graph:bool)->Option<Snapshot> {
    let l=Layout::new(obs.map_extent())?;
    let mut a=Accumulator::new(l);
    let mut own=0;
    let mut hostile=0;
    let mut truncated=false;
    for e in obs.own_entities().filter(|e|obs.observed_object_cell(e.entity_id).is_some()).take(MAX_SOURCES+1) {
        if own==MAX_SOURCES{truncated=true;break;}
        own+=1;
        a.add(e.cell,0,field::FRIENDLY);
        if obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Building){
            a.add(e.cell,0,field::OWN_ASSET);
        }
    }
    for e in obs.visible_enemy_entities().filter(|e|obs.intelligence_contact(rules,e.entity_id)).take(MAX_SOURCES+1) {
        if hostile==MAX_SOURCES{truncated=true;break;}
        hostile+=1;
        let Some(ty)=obs.object_type(rules,e.type_id)else{a.add(e.cell,0,field::UNRESOLVED);continue;};
        let building=ty.category==ObjectCategory::Building;
        if building{a.add(e.cell,0,field::HOSTILE_ASSET);}
        let mut reach=[-1i32;5];
        let occupied=obs.observed_occupied_reach(rules,e.entity_id);
        if let Some(r)=occupied{reach[field::UNRESOLVED]=r.max(0);}
        if !building||obs.visible_enemy_building_operational(rules,e.entity_id){
            let count=if ty.gunner{1}else{ty.weapon_record_count().max(if building{2}else{0})};
            if count>MAX_SLOTS{truncated=true;reach[field::UNRESOLVED]=0;}
            for slot in 0..count.min(MAX_SLOTS){
                let Some(w)=obs.observed_actor_weapon(rules,e.entity_id,slot)else{continue;};
                let r=w.range_leptons.max(0).saturating_add(255)/256;
                match weapon_effect(rules,w){
                    WeaponEffect::Disabled|WeaponEffect::Repair=>{},
                    WeaponEffect::MindControl=>reach[field::CONTROL]=reach[field::CONTROL].max(r.saturating_add(2)),
                    WeaponEffect::Direct=>{
                        if let Some(p)=rules.weapon_projectile(w){
                            if p.ag {
                                reach[field::GROUND]=reach[field::GROUND].max(r);
                                // Broad potential against surface contacts; actual
                                // NavalTargeting/armor/submersion is not inferred.
                                reach[field::SURFACE]=reach[field::SURFACE].max(r);
                            }
                            if p.aa{reach[field::AIR]=reach[field::AIR].max(r);}
                        }else{reach[field::UNRESOLVED]=reach[field::UNRESOLVED].max(r);}
                    },
                    _=>reach[field::UNRESOLVED]=reach[field::UNRESOLVED].max(r),
                }
            }
            // Complex passenger/weapon modes are not proof of zero threat.
            if ty.open_topped||ty.bunker||ty.deploy_fire||ty.spawns.is_some() {
                reach[field::UNRESOLVED]=reach[field::UNRESOLVED].max(0);
            }
        }
        for (c,r) in reach.into_iter().enumerate(){a.add(e.cell,r,c);}
    }
    let mut completed=a.finish(obs.tick());
    let mut known_tiles=0;
    completed.sample_centers(|p| {
        if obs.is_cell_visible(p.0,p.1){known_tiles+=1;TileKnowledge::Visible}
        else if obs.is_cell_revealed(p.0,p.1){known_tiles+=1;TileKnowledge::Explored}
        else{TileKnowledge::Unknown}
    });
    let graph=if with_graph&&obs.has_zone_grid(){RegionGraph::build(l,GRAPH_PROBES,
        |p,water|obs.is_cell_visible(p.0,p.1)&&obs.is_cell_in_playfield(p.0,p.1)
            &&if water{obs.known_water_cell(p.0,p.1)}else{obs.has_ground_grid()&&obs.is_ground_walkable(p.0,p.1)},
        |a,b,water|obs.can_reach(if water{MovementZone::Water}else{MovementZone::Normal},a,b))
    }else{RegionGraph{budget_exhausted:true,..Default::default()}};
    Some(Snapshot{field:completed,graph,own,hostile,known_tiles,truncated})
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    #[test]
    fn ap013_shadow_does_not_confuse_unknown_effect_with_weak_direct_fire(){
        let fire=FireEstimate{output90_milli:1000,..Default::default()};
        assert_eq!(assess(true,fire,100),Assessment::Slow);
        assert_eq!(assess(false,fire,100),Assessment::Ineligible);
        assert_eq!(assess(true,FireEstimate{uncertain:true,..fire},100),Assessment::Unresolved);
        assert_eq!(assess(true,FireEstimate::default(),100),Assessment::NoOutput);
        assert_eq!(assess(true,FireEstimate{output90_milli:100_000,..fire},100),Assessment::Effective);
    }
}
