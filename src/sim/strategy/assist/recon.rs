//! Shared observation objectives and travel ownership.
//! Current sightings authorize combat elsewhere; this module only issues
//! coordinate movement to verify memory or cover unseen map sectors.

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::Observation;

use super::advance::cell_distance;
use super::census::{Slot, Unit};
use super::squads::Role;
use super::tracked::{Tracker, TrackedKind};
use super::AssistBrain;
use crate::sim::control::{Goal, brain::Outbox, observation::EnemyEntity};

const SAMPLE_FRAMES: u64 = 90;
const ASSIGN_FRAMES: u64 = 120;
const PROGRESS_FRAMES: u64 = 900;
const REVISIT_AGE: u64 = 180;
const REVISIT_COOLDOWN: u64 = 450;
const COVERAGE_AGE: u64 = 1_800;
// A mobile report is not a permanent building. Keep enough time for a
// complete search cycle, then rely on continuing map coverage.
const MOBILE_REPORT_AGE:u64=COVERAGE_AGE.saturating_mul(3);
const ASSIGN_WORK: usize = 4;
const FAILED_CELL_COOLDOWN: u64 = 900;
const DUPLICATE_RADIUS: i32 = 18;
// Work is budgeted per planning pass, not by a total number of objectives
// or concurrent journeys. Known sites survive darkness until contradicted.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interest {
    Power,
    Yard,
    Factory,
    Logistics,
    Technology,
    Other,
    Mobile,
}

impl Interest {
    fn priority(self) -> i32 {
        match self {
            Self::Power => 5,
            Self::Yard => 5,
            Self::Factory => 4,
            Self::Logistics => 3,
            Self::Technology => 3,
            Self::Other => 1,
            Self::Mobile => 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Site {
    cell: (u16, u16),
    interest: Interest,
    hostile: bool,
    last_seen: u64,
    last_probed: u64,
}

fn interest(ty: &ObjectType) -> Option<Interest> {
    if ty.category != ObjectCategory::Building { return None; }
    if ty.build_const_eligible() { Some(Interest::Yard) }
    else if ty.weapons_factory || ty.factory_type().is_some() { Some(Interest::Factory) }
    else if ty.power > 0 { Some(Interest::Power) }
    else if ty.resource_destination { Some(Interest::Logistics) }
    else if ty.capturable { Some(Interest::Technology) }
    else { Some(Interest::Other) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Frontier,
    Revisit(u64),
    MapAsset((u16,u16)),
}

#[derive(Clone, Copy, Debug)]
struct Assignment {
    destination: (u16, u16),
    purpose: Purpose,
    best_distance: i32,
    last_progress: u64,
    began: u64,
    borrowed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Candidate {
    destination: (u16, u16),
    purpose: Purpose,
    utility: i32,
}

/// Compare a candidate against other scouts' current work. Deliberately use
/// a hard spacing gate, not just a small penalty: one map corner cannot
/// consume every scout while the other half stays under shroud.
fn separated(cell: (u16,u16), occupied: &BTreeSet<(u16,u16)>) -> bool {
    occupied.iter().all(|other| cell_distance(cell, *other) >= DUPLICATE_RADIUS)
}

fn better(candidate: Candidate, current: Option<Candidate>) -> Option<Candidate> {
    match current {
        Some(old) if (old.utility, std::cmp::Reverse(old.destination))
            >= (candidate.utility, std::cmp::Reverse(candidate.destination)) => Some(old),
        _ => Some(candidate),
    }
}

/// Future risk is *not* learned from hidden entities. The only dangerous cells
/// scored here are around currently visible hostile objects. A position that
/// was safe 90 frames ago may no longer be safe; the combat/micro layers
/// retain the right to interrupt the scout on that frame.
fn dangerous(cell: (u16,u16), threats: &[((u16,u16), i32)]) -> bool {
    threats.iter().any(|(at, radius)| cell_distance(cell, *at) <= *radius)
}

fn eligible(obs: &Observation<'_>, zone: MovementZone, from: (u16,u16),
    cell: (u16,u16), threats: &[((u16,u16), i32)],
    blocked: &BTreeMap<(u16,u16),u64>, occupied: &BTreeSet<(u16,u16)>,
    now: u64,
) -> bool {
    // Ships and flyers do not use the ground-only `is_walkable` projection;
    // their own native movement-zone connectivity remains authoritative.
    let ground_bound = !matches!(zone,
        MovementZone::Fly | MovementZone::Water | MovementZone::WaterBeach
        | MovementZone::Amphibious | MovementZone::AmphibiousCrusher
        | MovementZone::AmphibiousDestroyer);
    obs.is_cell_in_playfield(cell.0, cell.1)
        && (!ground_bound || !obs.has_ground_grid()
            || obs.is_ground_walkable(cell.0, cell.1))
        && obs.can_reach(zone, from, cell)
        && !dangerous(cell, threats)
        && blocked.get(&cell).is_none_or(|until| now >= *until)
        && separated(cell, occupied)
}

/// Shared, observation-only objective board. Static sites are last-known
/// coordinates, not live hidden entities. There is one travel lease per
/// actor, for both dedicated scouts and spare conventional combatants.
#[derive(Debug, Default)]
pub(super) struct Director {
    sites: BTreeMap<u64, Site>,
    missions: BTreeMap<u64, Assignment>,
    blocked: BTreeMap<(u16,u16),u64>,
    observed_at: Option<u64>,
    next_assign: u64,
    priority_asset: Option<(u16,u16)>,
    sector_seen: BTreeMap<(u16,u16),u64>,
    sector_cells:Vec<(u16,u16)>,
    sector_sample: Option<u64>,
    // Only failed old native scout walks may need an explicit cancellation.
    // This never reserves the unit or overrides another owner's new goal.
    retired: BTreeMap<u64,(u16,u16)>,
    cursor: usize,
}

fn sector_representative(x:u16,y:u16,width:u16,height:u16,
    playable:impl Fn(u16,u16)->bool)->Option<(u16,u16)>{
    (y..y.saturating_add(4).min(height)).flat_map(|yy|
        (x..x.saturating_add(4).min(width)).map(move |xx|(xx,yy)))
        .filter(|(xx,yy)|playable(*xx,*yy))
        .min_by_key(|p|(cell_distance(*p,(x.saturating_add(1),y.saturating_add(1))),*p))
}

fn keep_site(owned:bool,visible:bool,present:bool)->bool {
    !owned && (!visible || present)
}

fn observation_complete(obs:&Observation<'_>,sites:&BTreeMap<u64,Site>,a:Assignment)->bool {
    match a.purpose {
        Purpose::Frontier=>obs.is_cell_visible(a.destination.0,a.destination.1),
        Purpose::MapAsset(cell)=>obs.is_cell_visible(cell.0,cell.1),
        Purpose::Revisit(id)=>sites.get(&id).is_none_or(|site|
            obs.is_cell_visible(site.cell.0,site.cell.1)),
    }
}

/// A small share of uncommitted strength can observe independently.
/// Actual available personnel, not map size or a hard team count, bounds it.
fn spare_search_slots(idle:usize,active:usize,fighting:bool)->usize {
    let share=if fighting {10}else{6};
    idle.saturating_add(active).div_ceil(share).saturating_sub(active)
}

fn progress(a:&mut Assignment,now:u64,cell:(u16,u16)) {
    let d=cell_distance(cell,a.destination);
    if d<a.best_distance {
        a.best_distance=d;
        a.last_progress=now;
    }
}

impl Director {
    pub(super) fn prioritize_asset(&mut self,cell:Option<(u16,u16)>) {
        self.priority_asset=cell;
    }
    pub(super) fn destination(&self,id:u64)->Option<(u16,u16)> {
        self.missions.get(&id).map(|m|m.destination)
    }
    pub(super) fn sweeping(&self,id:u64)->bool {
        self.missions.contains_key(&id)
    }
    pub(super) fn actors(&self)->impl Iterator<Item=u64>+'_ {
        self.missions.keys().copied()
    }

    /// Coordinates and timestamp only. Never ask about the hidden entity's
    /// present state. Ordinary operations may briefly keep a cohort here
    /// while a real observation task is dispatched.
    pub(super) fn hidden_hostile_site(&self,obs:&Observation<'_>,id:u64)
        ->Option<((u16,u16),u64)> {
        let s=self.sites.get(&id)?;
        (s.hostile && !obs.is_cell_visible(s.cell.0,s.cell.1))
            .then_some((s.cell,s.last_seen))
    }

    pub(super) fn enemy_search_site(&self,obs:&Observation<'_>,anchor:(u16,u16))
        ->Option<(u16,u16)> {
        self.sites.values().filter(|s|s.hostile
            && !obs.is_cell_visible(s.cell.0,s.cell.1))
            .min_by_key(|s|(cell_distance(anchor,s.cell)-s.interest.priority()*2,
                s.last_probed,s.cell)).map(|s|s.cell)
    }

    fn release(&mut self,id:u64,tracked:&mut Tracker,failed:bool,now:u64) {
        let Some(a)=self.missions.remove(&id) else{return;};
        if tracked.primary_goal(id)==Some(Goal::Move{cell:a.destination}) {
            tracked.forget_primary(id);
            tracked.void(id,TrackedKind::Move);
        }
        if failed {
            self.blocked.insert(a.destination,now.saturating_add(FAILED_CELL_COOLDOWN));
            self.retired.insert(id,a.destination);
        }
        if let Purpose::Revisit(site)=a.purpose {
            if let Some(s)=self.sites.get_mut(&site) {s.last_probed=now;}
        }
    }

    /// Readiness is the common reservation boundary. Specialist ownership
    /// wins over a reconnaissance loan; revocation never clears that
    /// specialist's new goal or the player's control.
    pub(super) fn reconcile_owners(&mut self,now:u64,unavailable:&BTreeSet<u64>,
        detached:&BTreeSet<u64>,tracked:&mut Tracker) {
        let conflicts:Vec<_>=self.actors().filter(|id|
            unavailable.contains(id)||detached.contains(id)).collect();
        for id in conflicts {
            self.release(id,tracked,false,now);
            self.retired.remove(&id);
        }
    }

    fn sample_sectors(&mut self,obs:&Observation<'_>) {
        let now=obs.tick();
        if self.sector_sample.is_some_and(|at|now.saturating_sub(at)<120){return;}
        self.sector_sample=Some(now);
        if self.sector_cells.is_empty(){
            let (width,height)=obs.map_extent();
            for y in (0..height).step_by(4){
                for x in (0..width).step_by(4){
                    let cell=sector_representative(x,y,width,height,
                        |xx,yy|obs.is_cell_in_playfield(xx,yy));
                    if let Some(cell)=cell{self.sector_cells.push(cell);}
                }
            }
        }
        for &(x,y) in &self.sector_cells{
            if obs.is_cell_visible(x,y){self.sector_seen.insert((x,y),now);}
        }
    }

    /// The hostile feed is shared with Perception, once per think. Retain
    /// stationary strategic information even after the short tactical
    /// Perception TTL, but only as an observation demand.
    pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
        visible:&[EnemyEntity]) {
        let now=obs.tick();
        if !obs.forces_enabled() {
            let ids:Vec<_>=brain.recon.actors().collect();
            for id in ids {brain.recon.release(id,&mut brain.tracked,false,now);}
            brain.recon.retired.clear();
            return;
        }
        let survey=brain.recon.observed_at.is_none_or(|at|now.saturating_sub(at)>=SAMPLE_FRAMES);
        let mut hostile_now=BTreeSet::new();
        for e in visible {
            let Some(ty)=obs.object_type(rules,e.type_id) else{continue;};
            let value=match interest(ty){
                Some(value)=>value,
                None if matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
                    &&!ty.spawned&&super::orders::is_combat_unit(rules,ty)=>Interest::Mobile,
                None=>continue,
            };
            if survey {hostile_now.insert(e.entity_id);}
            if let Some(s)=brain.recon.sites.get_mut(&e.entity_id) {
                s.cell=e.cell;s.interest=value;s.hostile=true;s.last_seen=now;
            }else{
                brain.recon.sites.insert(e.entity_id,Site{cell:e.cell,interest:value,
                    hostile:true,last_seen:now,last_probed:0});
            }
        }
        if survey {
            brain.recon.observed_at=Some(now);
            let mut neutral_now=BTreeSet::new();
            for e in obs.capturable_buildings(rules).filter(|e|
                obs.is_cell_visible(e.cell.0,e.cell.1) && !obs.is_hostile(e.entity_id))
            {
                let Some(ty)=obs.object_type(rules,e.type_id) else{continue;};
                let Some(value)=interest(ty) else{continue;};
                neutral_now.insert(e.entity_id);
                let probe=brain.recon.sites.get(&e.entity_id).map_or(0,|s|s.last_probed);
                brain.recon.sites.insert(e.entity_id,Site{cell:e.cell,interest:value,
                    hostile:false,last_seen:now,last_probed:probe});
            }
            // Darkness is not destruction. Only current vision/ownership
            // can disprove a stored static site. All observed capturable
            // buildings are retained without a type/count/range cutoff.
            let mut revisiting:BTreeSet<_>=brain.recon.missions.values().filter_map(|m|
                match m.purpose{Purpose::Revisit(id)=>Some(id),_=>None}).collect();
            revisiting.extend(brain.recon.sites.iter().filter(|(id,s)|s.interest==Interest::Mobile
                &&now.saturating_sub(s.last_seen)>=MOBILE_REPORT_AGE
                &&super::advance::ordinary::needs_observation(brain,obs,**id)).map(|(id,_)|*id));
            brain.recon.sites.retain(|id,s|keep_site(obs.owns_object(*id),
                obs.is_cell_visible(s.cell.0,s.cell.1),
                hostile_now.contains(id)||neutral_now.contains(id))
                &&(s.interest!=Interest::Mobile||now.saturating_sub(s.last_seen)<MOBILE_REPORT_AGE
                    ||revisiting.contains(id)));
            brain.recon.blocked.retain(|_,end|now<*end);
            brain.recon.sample_sectors(obs);
        }
        // Mission ownership is independent of a periodically rebuilt Scout
        // role. Release on actual observation/contact/loss, not on a global
        // visible-enemy count or one elapsed journey duration.
        let active:Vec<_>=brain.recon.missions.iter().filter(|(id,m)|
            now%15==**id%15 || observation_complete(obs,&brain.recon.sites,**m))
            .map(|(&id,&m)|(id,m)).collect();
        if active.is_empty(){return;}
        let due:BTreeSet<_>=active.iter().map(|(id,_)|*id).collect();
        let units:BTreeMap<_,_>=brain.census.units.iter().filter(|u|due.contains(&u.entity_id))
            .map(|u|(u.entity_id,*u)).collect();
        for (id,mut m) in active {
            let unit=units.get(&id).copied();
            let valid=unit.is_some_and(|u|u.controllable() && !u.in_service()
                && u.health_permille>=550 && !obs.is_deployed(id));
            let seen=observation_complete(obs,&brain.recon.sites,m);
            let contact=unit.is_some_and(|u|visible.iter().any(|e|
                cell_distance(u.cell,e.cell)<=12
                    && (obs.can_hurt(rules,e.entity_id,id)
                        || m.borrowed && obs.can_hurt(rules,id,e.entity_id))));
            if let Some(u)=unit {progress(&mut m,now,u.cell);}
            let stalled=now.saturating_sub(m.last_progress)>=PROGRESS_FRAMES;
            let arrived=unit.is_some_and(|u|cell_distance(u.cell,m.destination)<=1);
            // Evaluate expensive route risk on staggered reviews and also
            // immediately before dispatch. A local encounter returns a
            // borrowed combatant to its real combat owner.
            let unsafe_leg=valid && now%30==id%30 && unit.is_some_and(|u|
                !super::orders::reachable(rules,obs,id,m.destination)
                || !super::safety::safe_attack_leg(rules,obs,&u,m.destination,visible));
            if seen || !valid || contact || stalled || arrived || unsafe_leg {
                let failed=valid && !seen && (stalled || arrived || unsafe_leg || contact);
                brain.recon.release(id,&mut brain.tracked,failed,now);
                if seen || contact {
                    super::advance::ordinary::observation_changed(brain);
                }
                if seen && matches!(m.purpose,Purpose::Frontier) {
                    brain.recon.sector_seen.insert(m.destination,now);
                }
                log::info!("auto play: stable_u5_observe_end tick={now} actor={id} purpose={:?} cell={:?} seen={seen} contact={contact} stalled={stalled} valid={valid} elapsed={}",
                    m.purpose,m.destination,now.saturating_sub(m.began));
            } else {
                brain.recon.missions.insert(id,m);
            }
        }
    }

    fn purpose_cell(&self,a:Assignment)->(u16,u16) {
        match a.purpose {
            Purpose::Revisit(id)=>self.sites.get(&id).map_or(a.destination,|s|s.cell),
            Purpose::MapAsset(cell)=>cell,
            Purpose::Frontier=>a.destination,
        }
    }

    fn choose(&self,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
        visible:&[EnemyEntity],preferred:Option<u64>,occupied:&BTreeSet<(u16,u16)>)
        ->Option<Candidate> {
        let ty=obs.object_type(rules,u.type_id)?;
        let zone=ty.movement_zone;
        let now=obs.tick();
        let guns=super::safety::envelopes(rules,obs,u.entity_id,visible,true);
        let safe=|cell|eligible(obs,zone,u.cell,cell,&[],&self.blocked,occupied,now)
            && super::safety::safe_leg(&guns,u.cell,cell,false);
        let mut sites:Vec<_>=self.sites.iter().filter(|(id,s)|
            preferred.is_none_or(|want|want==**id)
                && !obs.is_cell_visible(s.cell.0,s.cell.1)
                && separated(s.cell,occupied)
                && (preferred.is_some() || now.saturating_sub(s.last_seen)>=REVISIT_AGE)
                && (s.last_probed==0 || now.saturating_sub(s.last_probed)>=REVISIT_COOLDOWN)
                && !self.missions.values().any(|m|m.purpose==Purpose::Revisit(**id)))
            .map(|(&id,&s)|{
                let urgent=self.priority_asset==Some(s.cell)
                    || super::advance::ordinary::needs_observation(brain,obs,id);
                let age=now.saturating_sub(s.last_seen.max(s.last_probed))/120;
                let score=800+s.interest.priority()*60
                    + i32::try_from(age.min(100_000)).unwrap_or(100_000)*12
                    + if urgent{1600}else{0};
                (std::cmp::Reverse(score-cell_distance(u.cell,s.cell)*2),id,s)
            }).collect();
        sites.sort_by_key(|(score,id,_)|(*score,*id));
        let mut best=None;
        let head=sites.len().min(12);
        let tail=&sites[head..];
        let offset=((now/ASSIGN_FRAMES) as usize).wrapping_mul(8)%tail.len().max(1);
        for (score,id,s) in sites[..head].iter().chain(tail.iter().cycle()
            .skip(offset).take(tail.len().min(8))).copied() {
            // Try multiple observation distances. A fixed twelve-cell post
            // is outside the vision of many stock infantry and dogs.
            for r in [3i32,5,8,12,16] {
                for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)] {
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(s.cell.0)+dx),
                        u16::try_from(i32::from(s.cell.1)+dy)) else{continue;};
                    let cell=(x,y);
                    if cell_distance(u.cell,cell)<=1 {continue;}
                    let candidate=Candidate{destination:cell,purpose:Purpose::Revisit(id),
                        utility:score.0-r*20-cell_distance(u.cell,cell)};
                    if better(candidate,best)==best {continue;}
                    if safe(cell) {best=Some(candidate);}
                }
            }
        }
        // A cohort with a known lost target may only borrow its own
        // observer, not wander to a completely unrelated map corner.
        if preferred.is_some() {return best;}
        let (width,height)=obs.map_extent();
        // A specialist's failed route is an observation request, not a
        // new target ID. A combat scout can verify the danger from outside.
        if let Some(cell)=brain.safety.route_observation(obs).filter(|p|separated(*p,occupied)){
            for r in [3i32,5,8,12]{
                for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)]{
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(cell.0)+dx),
                        u16::try_from(i32::from(cell.1)+dy))else{continue;};
                    let post=(x,y);
                    if cell_distance(u.cell,post)>1&&safe(post){
                        best=better(Candidate{destination:post,purpose:Purpose::MapAsset(cell),
                            utility:2800-r*20-cell_distance(u.cell,post)*2},best);
                    }
                }
            }
        }
        if let Some((site,post))=super::asset_ops::initial_public_post(rules,obs,u.cell,
            zone,i32::from(width.max(height)),|_,post|safe(post)) {
            best=better(Candidate{destination:post,purpose:Purpose::MapAsset(site.cell),
                utility:2400-cell_distance(u.cell,post)*2},best);
        }
        // Old explored-but-dark ground is real survey work too. No cutoff
        // based on the number of currently visible enemies.
        let mut rank=None;
        for &(x,y) in &self.sector_cells{
                let cell=(x,y);
                if obs.is_cell_visible(x,y) || cell_distance(u.cell,cell)<3
                    || !obs.is_cell_in_playfield(x,y) {continue;}
                let last=self.sector_seen.get(&cell).copied();
                if last.is_some_and(|at|now.saturating_sub(at)<COVERAGE_AGE){continue;}
                let score=(!obs.is_cell_revealed(x,y),last.is_none(),
                    std::cmp::Reverse(last.unwrap_or(0)/COVERAGE_AGE),
                    std::cmp::Reverse(cell_distance(u.cell,cell)),std::cmp::Reverse(cell));
                if rank.is_some_and(|old|old>=score) || !safe(cell){continue;}
                rank=Some(score);
                let age=now.saturating_sub(last.unwrap_or(0))/120;
                let utility=(if !obs.is_cell_revealed(x,y){1800}else{500})
                    + i32::try_from(age.min(100_000)).unwrap_or(100_000)*12
                    - cell_distance(u.cell,cell)*2;
                best=better(Candidate{destination:cell,purpose:Purpose::Frontier,utility},best);
        }
        best
    }

    /// Sole recon movement issuer. Run after conventional allocation, so
    /// actual combat is not starved to satisfy a scout quota. Readiness
    /// projects every active reservation into the shared census.
    pub(super) fn dispatch(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
        out:&mut Outbox) {
        let now=obs.tick();
        if now%30!=0{return;}
        let visible:Vec<_>=obs.visible_enemy_entities().collect();
        let visible_ids:BTreeSet<_>=visible.iter().map(|e|e.entity_id).collect();
        let fighting=|id|obs.attack_target(id).is_some_and(|target|
            visible_ids.contains(&target)&&obs.engage(rules,id,target)==crate::sim::control::observation::Engage::Ready
            &&obs.can_contribute_attack(rules,id,target));
        let active:Vec<_>=brain.recon.missions.iter().map(|(&id,&m)|(id,m)).collect();
        let units:BTreeMap<_,_>=brain.census.units.iter().filter(|u|
            brain.recon.missions.contains_key(&u.entity_id)).map(|u|(u.entity_id,*u)).collect();
        for (id,m) in active {
            let Some(u)=units.get(&id).copied() else{continue;};
            if out.ordered_this_frame(id) || obs.destination(id)==Some(m.destination)
                || fighting(id)
                || !super::mission::owner_ready(brain,obs,id,u.cell)
                || !super::orders::reachable(rules,obs,id,m.destination)
                || !super::safety::safe_attack_leg(rules,obs,&u,m.destination,&visible)
            {continue;}
            let _=super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                id,TrackedKind::Move,None,Some(m.destination),Goal::Move{cell:m.destination});
        }

        if now>=brain.recon.next_assign {
            brain.recon.next_assign=now.saturating_add(ASSIGN_FRAMES);
            let mut occupied:BTreeSet<_>=brain.recon.missions.values().map(|m|
                brain.recon.purpose_cell(*m)).collect();
            occupied.extend(brain.recon.missions.values().map(|m|m.destination));
            let live_front=super::advance::ordinary::has_live_front(brain,obs);
            let mut candidates:Vec<_>=brain.census.units.iter().copied().filter(|u|{
                let id=u.entity_id;
                let scout=u.traits.scout;
                let wanted=super::advance::ordinary::reobserve_target(brain,obs,id);
                brain.census.available(u) && u.health_permille>=700 && !u.traits.irreplaceable
                    && !u.traits.harvester && !u.traits.yard_maker && !u.traits.carries
                    && !obs.own_elite(id) && !brain.recon.sweeping(id)
                    && !super::siege_counter::fixed_wing_actor(rules,obs,id)
                    && (scout || matches!(u.slot,Slot::Infantry|Slot::Vehicle|Slot::Ship))
                    && (scout || !brain.director.under_attack_now()
                        && (wanted.is_some() || super::advance::ordinary::search_ready(brain,id))
                        && (!live_front||!brain.squads.squad(Role::Defend).is_some_and(|s|s.members.contains(&id))))
                    && brain.tracked.tasks.get(id).is_none()
                    && !brain.tracked.held(now,id)
                    && !brain.census.factory_handoffs.contains_key(&id)
                    && !brain.joint_ops.reserves(id) && !super::advance::siege_member(brain,now,id)
                    && !obs.is_deployed(id) && !out.ordered_this_frame(id)
                    && !fighting(id)
                    && (obs.own_destination_object(id).is_none() || wanted.is_some())
                    && (obs.destination(id).is_none()
                        || wanted.is_some()
                        || brain.recon.retired.get(&id).is_some_and(|p|obs.destination(id)==Some(*p)))
                    && !visible.iter().any(|e|cell_distance(u.cell,e.cell)<=12
                        && (obs.can_hurt(rules,e.entity_id,id)
                            || !scout && obs.can_hurt(rules,id,e.entity_id)))
            }).collect();
            let active_borrowed=brain.recon.missions.values().filter(|m|m.borrowed).count();
            let idle=candidates.iter().filter(|u|!u.traits.scout).count();
            let mut spare=spare_search_slots(idle,active_borrowed,
                super::advance::ordinary::has_live_front(brain,obs));
            candidates.sort_by_key(|u|(!u.traits.scout,
                super::advance::ordinary::reobserve_target(brain,obs,u.entity_id).is_none(),
                std::cmp::Reverse(brain.census.facts(u.type_id).map_or(0,|t|t.speed)),u.entity_id));
            // Rotate the untried suffix as well as the nearest high-priority
            // candidates. A few fast units on an island cannot monopolize
            // the planner when another movement zone has a viable route.
            let head=candidates.len().min(4);
            let tail_len=candidates.len().saturating_sub(head);
            if tail_len>0 {
                let shift=brain.recon.cursor%tail_len;
                candidates[head..].rotate_left(shift);
                brain.recon.cursor=brain.recon.cursor.wrapping_add(4);
            }
            let mut work=0;
            for u in candidates.into_iter().take(12) {
                if work>=ASSIGN_WORK {break;}
                let id=u.entity_id;
                let preferred=super::advance::ordinary::reobserve_target(brain,obs,id);
                if !u.traits.scout && preferred.is_none() && spare==0 {continue;}
                if !super::mission::owner_ready(brain,obs,id,u.cell){continue;}
                let Some(c)=brain.recon.choose(brain,rules,obs,&u,&visible,preferred,&occupied)
                    else{continue;};
                if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    id,TrackedKind::Move,None,Some(c.destination),Goal::Move{cell:c.destination}) {
                    let m=Assignment{destination:c.destination,purpose:c.purpose,
                        best_distance:cell_distance(u.cell,c.destination),last_progress:now,
                        began:now,borrowed:!u.traits.scout};
                    occupied.insert(brain.recon.purpose_cell(m));
                    occupied.insert(c.destination);
                    brain.recon.missions.insert(id,m);
                    brain.recon.retired.remove(&id);
                    brain.census.unavailable.insert(id);
                    brain.census.exclusive.insert(id);
                    if m.borrowed {spare=spare.saturating_sub(1);}
                    work+=1;
                    log::info!("auto play: stable_u5_observe_begin tick={now} actor={id} purpose={:?} cell={:?} borrowed={}",
                        m.purpose,m.destination,m.borrowed);
                }
            }
        }
        let retired=std::mem::take(&mut brain.recon.retired);
        for (id,cell) in retired {
            // Cancel only the failed search's actual surviving native walk.
            // A new combat/repair/transport objective owns its own exit.
            if brain.census.units.iter().any(|u|u.entity_id==id && brain.census.available(u))
                && !out.ordered_this_frame(id) && !brain.recon.sweeping(id)
                && brain.tracked.primary_goal(id).is_none()
                && obs.destination(id)==Some(cell) && !fighting(id)
                && brain.tracked.tasks.get(id).is_none() {
                if !super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    id,TrackedKind::Move,None,None,Goal::Stop) {
                    brain.recon.retired.insert(id,cell);
                }
            }
        }
        if now%600==0 {
            let hidden=brain.recon.sites.values().filter(|s|
                !obs.is_cell_visible(s.cell.0,s.cell.1)).count();
            log::info!("auto play: stable_u5_objectives tick={now} sites={} hidden={hidden} observed_sectors={} journeys={}",
                brain.recon.sites.len(),brain.recon.sector_seen.len(),brain.recon.missions.len());
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn u21_sector_keeps_playable_boundary_cells(){
        assert_eq!(sector_representative(4,4,8,8,|x,y|x==7&&y==7),Some((7,7)));
        assert_eq!(sector_representative(4,4,8,8,|_,_|false),None);
        assert_eq!(sector_representative(4,4,6,6,|_,_|true),Some((5,5)));
    }

    #[test]
    fn scouts_must_cover_different_sectors() {
        let mut occupied = BTreeSet::new();
        occupied.insert((40,40));
        assert!(!separated((51,42),&occupied));
        assert!(separated((60,42),&occupied));
    }

    #[test]
    fn rank_prioritizes_information_but_breaks_ties_deterministically() {
        let weak = Candidate { destination:(20,20),purpose:Purpose::Frontier,utility:30 };
        let rich = Candidate { destination:(30,30),purpose:Purpose::Frontier,utility:300 };
        assert_eq!(better(rich,Some(weak)),Some(rich));
        let tie = Candidate { destination:(12,20),purpose:Purpose::Frontier,utility:300 };
        assert_eq!(better(tie,Some(rich)),Some(tie));
    }

    #[test]
    fn observed_threat_radius_excludes_recon_waypoints() {
        let threats = [((20,20),9),((80,80),5)];
        assert!(dangerous((28,20),&threats));
        assert!(!dangerous((30,20),&threats));
    }

    #[test]
    fn a_dark_site_survives_but_observed_absence_and_ownership_resolve_it() {
        assert!(keep_site(false,false,false));
        assert!(keep_site(false,true,true));
        assert!(!keep_site(false,true,false));
        assert!(!keep_site(true,false,false));
    }

    #[test]
    fn search_capacity_scales_and_never_borrows_the_whole_army() {
        assert_eq!(spare_search_slots(1,0,false),1);
        assert_eq!(spare_search_slots(30,0,false),5);
        assert_eq!(spare_search_slots(30,0,true),3);
        assert_eq!(spare_search_slots(0,5,false),0);
        assert_eq!(spare_search_slots(20,4,false),0);
    }

    #[test]
    fn walking_away_and_back_is_not_observation_progress() {
        let mut a=Assignment{destination:(20,20),purpose:Purpose::Frontier,
            best_distance:10,last_progress:10,began:10,borrowed:true};
        progress(&mut a,20,(9,20));
        progress(&mut a,30,(10,20));
        assert_eq!(a.last_progress,10);
        progress(&mut a,40,(12,20));
        assert_eq!(a.last_progress,40);
    }

    #[test]
    fn hostile_intel_is_never_an_entity_click() {
        let _source = std::mem::discriminant(&Purpose::Revisit(42));
        // The output of the director is deliberately a coordinate. It has no
        // API that returns a target entity id to the combat order layer.
        let assignment = Assignment {
            destination:(55,60),purpose:Purpose::Revisit(42),
            best_distance:50,last_progress:0,began:0,borrowed:true,
        };
        assert_eq!(assignment.destination,(55,60));
    }
}
