//! Ordinary ore transport: choose work, observe its progress, and recover.
//! Native Harvest, docking and the economy remain authoritative. Tactical
//! movement is borrowed from shared execution; this module alone selects
//! ordinary ore destinations. No campaign/skirmish policy switch.

use super::*;

type Cell = (u16,u16);

#[derive(Debug, Default)]
pub(in crate::sim::strategy::assist) struct Director {
    journeys: BTreeMap<u64,(Cell,Cell,u64)>,
    fields: BTreeMap<u64,Cell>,
    idle_since: BTreeMap<u64,(Cell,u64)>,
    rejected: BTreeMap<u64,(Cell,u64)>,
    standby: BTreeMap<u64,Cell>,
    samples: BTreeMap<u64,MineSample>,
    // At most one bounded shared navigation detour per expedition.
    detours: BTreeMap<u64,(Cell,u64)>,
    recovered: BTreeSet<u64>,
    // Local economy hazard observations survive loss of sight; these
    // coordinates never authorize attacks on an unseen actor.
    raid_districts:BTreeMap<Cell,u64>,
    raid_clear_samples:BTreeMap<Cell,(u64,u64)>,
    raid_review_cursor:usize,
}

const RAID_MEMORY_FRAMES:u64=3600;
const RAID_DISTRICT_CAP:usize=256;
const RAID_RADIUS:i32=8;
const RAID_REVIEW_TERM:u64=30;
const RAID_REVIEW_QUOTA:usize=8;
const RAID_CLEAR_SPAN:u64=120;
// At 256 districts, eight per 30 ticks gives a full sweep in 960 ticks.
const RAID_CLEAR_MAX_GAP:u64=1200;

/// Two separated positive observations, not passage of the old expiry.
/// An unknown/hostile sample resets this witness; no continuity is inferred
/// between two discrete observations.
fn clear_witness(old:Option<(u64,u64)>,now:u64,clear:bool)->(Option<(u64,u64)>,bool){
    if !clear{return (None,false);}
    let first=old.filter(|(_,last)|now.saturating_sub(*last)<=RAID_CLEAR_MAX_GAP)
        .map_or(now,|(first,_)|first);
    (Some((first,now)),now.saturating_sub(first)>=RAID_CLEAR_SPAN)
}

impl Director {
    pub(in crate::sim::strategy::assist) fn note_raid(&mut self,now:u64,at:Cell) {
        // The original finite lease is a safety bound, not a clearance
        // witness. A fresh attack can renew it; missing sight cannot.
        self.expire_raids(now,true);
        // 4-cell bins prevent a moving miner from creating a row each step.
        let district=(at.0/4*4+2,at.1/4*4+2);
        let end=now.saturating_add(RAID_MEMORY_FRAMES);
        let first=self.raid_districts.insert(district,end).is_none();
        self.raid_clear_samples.remove(&district);
        if first {
            log::info!("auto play: field_mine_district tick={now} district={district:?} until={end}");
        }
        if self.raid_districts.len()>RAID_DISTRICT_CAP {
            if let Some(old)=self.raid_districts.iter().min_by_key(|(cell,end)|(**end,**cell))
                .map(|(&cell,_)|cell) {
                    self.raid_districts.remove(&old);
                    self.raid_clear_samples.remove(&old);
                    if super::super::p3_economy_enabled(){
                        log::info!("auto play: p3_mine_memory_evicted tick={now} district={old:?}");
                    }
                }
        }
    }

    fn expire_raids(&mut self,now:u64,report:bool) {
        let before=self.raid_districts.len();
        self.raid_districts.retain(|_,end|now<*end);
        if self.raid_districts.len()!=before {
            self.raid_clear_samples.retain(|cell,_|self.raid_districts.contains_key(cell));
            if report && super::super::p3_economy_enabled(){
                log::info!("auto play: p3_mine_district_expired tick={now} count={}",
                    before-self.raid_districts.len());
            }
        }
    }

    pub(in crate::sim::strategy::assist) fn raid_at(&self,at:Cell)->bool {
        let r=(RAID_RADIUS+2) as u16;
        self.raid_districts.range((at.0.saturating_sub(r),0)..=(at.0.saturating_add(r),u16::MAX))
            .any(|(&cell,_)|cell_distance(cell,at)<=RAID_RADIUS+2)
    }

    pub(in crate::sim::strategy::assist) fn raid_leg(&self,from:Cell,to:Cell)->bool {
        self.raid_districts.keys().all(|&at|
            if cell_distance(at,from)<=RAID_RADIUS+2 {
                cell_distance(at,to)>RAID_RADIUS+2
            }else{
                !super::super::tactics::path_enters_control_box(from,to,at,RAID_RADIUS+2)
            })
    }

    fn clear_journey(&mut self,id:u64) {
        self.journeys.remove(&id);
        self.detours.remove(&id);
        self.recovered.remove(&id);
    }
}

/// Reuse the existing ore-survey owner. Only currently visible coverage
/// can clear a remembered district EARLY. Expiry of its ordinary lease
/// merely restores eligibility for the existing current-risk/route checks.
/// It is never a proof of safety. Scan a rotating bounded quota.
pub(in crate::sim::strategy::assist) fn review_raid_districts(
    brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    if !super::super::p3_economy_enabled()||obs.tick()%RAID_REVIEW_TERM!=0{return;}
    let now=obs.tick();
    brain.mining.expire_raids(now,true);
    let mut state=std::mem::take(&mut brain.mining);
    let mut districts:Vec<_>=state.raid_districts.keys().copied().collect();
    let n=districts.len();
    if n>0{
        districts.rotate_left(state.raid_review_cursor%n);
        state.raid_review_cursor=(state.raid_review_cursor+RAID_REVIEW_QUOTA)%n;
        // Do not query the whole visible enemy weapon roster when every
        // sampled district is still too recent or cannot be fully seen.
        // One immutable observation, one lazily built set for this review.
        let mut threats:Option<Vec<(Cell,i32)>>=None;
        for district in districts.into_iter().take(RAID_REVIEW_QUOTA){
            let radius=RAID_RADIUS+2;
            let recently_raided=state.raid_districts.get(&district).is_some_and(|end|
                now.saturating_sub(end.saturating_sub(RAID_MEMORY_FRAMES))<RAID_CLEAR_SPAN);
            let mut seen=0usize;
            let covered=!recently_raided && (-radius..=radius).all(|dy|
                (-radius..=radius).all(|dx|{
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(district.0)+dx),
                        u16::try_from(i32::from(district.1)+dy))else{return true;};
                    if !obs.is_cell_in_playfield(x,y){return true;}
                    seen+=1;
                    obs.is_cell_visible(x,y)
                }));
            let clear=covered&&seen>0&&!threats.get_or_insert_with(||
                obs.visible_enemy_entities().map(|e|{
                    let (reach,control)=obs.observed_weapon_ranges(rules,e.entity_id);
                    (e.cell,reach.max(control.unwrap_or(0)).max(8))
                }).collect()).iter().any(|(at,reach)|
                    cell_distance(*at,district)<=radius.saturating_add(*reach));
            let (sample,reopen)=clear_witness(state.raid_clear_samples.get(&district).copied(),
                now,clear);
            if reopen{
                state.raid_districts.remove(&district);
                state.raid_clear_samples.remove(&district);
                log::info!("auto play: p3_mine_district_reopened tick={now} district={district:?} cells={seen}");
            }else if let Some(sample)=sample{
                state.raid_clear_samples.insert(district,sample);
            }else{
                state.raid_clear_samples.remove(&district);
            }
        }
        if now%600==0{
            log::info!("auto play: p3_mine_quarantine tick={now} districts={} clear_candidates={}",
                state.raid_districts.len(),state.raid_clear_samples.len());
        }
    }
    brain.mining=state;
}

/// Park without giving the native Harvest scanner permission to seek an
/// alternate seam. Distinct posts stay off ore and refinery entrances.
fn miner_standby_post(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    id:u64,from:(u16,u16),zone:MovementZone,guns:&[super::super::safety::Envelope])
    ->Option<(u16,u16)> {
    let valid=|p:(u16,u16)|obs.is_cell_in_playfield(p.0,p.1)
        && obs.is_ground_walkable(p.0,p.1)
        && !(obs.is_cell_visible(p.0,p.1) && super::super::ore::at(rules,obs,p))
        && !brain.ore_known.contains_key(&p)
        && mining_leg_safe(brain,obs,zone,from,p,guns);
    if let Some(p)=brain.mining.standby.get(&id).copied().filter(|p|valid(*p)) {return Some(p);}
    let mut best=None;
    for at in brain.census.refinery_cells.iter().copied().chain(brain.census.base_cell) {
        for r in [6i32,9,12] {
            for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)] {
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),
                    u16::try_from(i32::from(at.1)+dy)) else {continue;};
                let p=(x,y);
                if !valid(p) {continue;}
                let occupied=brain.census.units.iter().filter(|u|u.entity_id!=id
                    && cell_distance(u.cell,p)<=2).count();
                let claimed=brain.mining.standby.iter().filter(|(other,cell)|
                    **other!=id && cell_distance(**cell,p)<=3).count();
                let score=(occupied+claimed*3,cell_distance(from,p),p);
                if best.is_none_or(|old|score<old) {best=Some(score);}
            }
        }
    }
    best.map(|(_,_,p)|p)
}

pub(in crate::sim::strategy::assist) fn stand_miner_down(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&mut Outbox,id:u64,cell:(u16,u16),zone:MovementZone,
    guns:&[super::super::safety::Envelope]) {
    let now=obs.tick();
    brain.mining.clear_journey(id);
    brain.mining.fields.remove(&id);
    brain.mining.idle_since.remove(&id);
    let post=miner_standby_post(brain,rules,obs,id,cell,zone,guns);
    let goal=if let Some(post)=post {
        let first=brain.mining.standby.insert(id,post).is_none();
        if first {log::info!("auto play: v63_miner_standby tick={now} actor={id} post={post:?}");}
        if cell_distance(cell,post)>2 && obs.destination(id)==Some(post) {return;}
        if cell_distance(cell,post)>2 {Goal::Move{cell:post}} else {Goal::Stop}
    } else {
        if brain.mining.standby.insert(id,cell).is_none() {
            log::info!("auto play: v63_miner_standby tick={now} actor={id} no_safe_post=true");
        }
        Goal::Stop
    };
    if matches!(goal,Goal::Stop) && obs.destination(id).is_none()
        && obs.attack_target(id).is_none()
        && brain.census.units.iter().any(|u|u.entity_id==id
            && matches!(u.mission.known(),Some(MissionType::Guard|MissionType::Sleep)))
    {return;}
    if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
        TrackedKind::Move,None,match goal {Goal::Move{cell}=>Some(cell),_=>None},goal) {
        brain.mining.samples.remove(&id);
    }
}

/// Identify the native ordinary ore-truck capability, not the match mode.
pub(in crate::sim::strategy::assist) fn ore_truck(rules:&RuleSet,obs:&Observation<'_>,
    unit:&super::super::census::Unit)->bool {
    unit.traits.harvester
        && obs.object_type(rules,unit.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Vehicle && ty.enslaves.is_none())
}

/// Interrupt only threatened miners, at most two per frame. The temporary
/// Avoid command uses the normal order gate; deliberately forget the old
/// Harvest primary so Mission Resume does not send it straight back to the
/// dangerous ore. Harvest is selected anew after the safety cooldown.
pub(in crate::sim::strategy::assist) fn harvester_safety(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    let now = obs.tick();
    brain.miner_avoid_until.retain(|_,until| *until > now);
    brain.mining.expire_raids(now,true);
    if brain.census.refinery_cells.is_empty() {
        return;
    }
    let visible: Vec<_> = brain.census.enemies.iter()
        .filter(|enemy| obs.is_cell_visible(enemy.cell.0, enemy.cell.1))
        .map(|enemy| (enemy.entity_id,enemy.cell))
        .collect();
    if visible.is_empty() { return; }
    let mut issued = 0;
    for unit in &brain.census.units {
        if issued >= MINER_ESCAPE_PER_FRAME { break; }
        let id = unit.entity_id;
        if !unit.traits.harvester || !unit.controllable() || unit.in_service()
            || obs.is_deployed(id) || brain.miner_avoid_until.contains_key(&id)
            || out.ordered_this_frame(id)
        {
            continue;
        }
        if !visible.iter().any(|(enemy_id,enemy_cell)| {
            miner_in_danger(rules, obs, *enemy_id, *enemy_cell, id, unit.cell)
        }) { continue; }
        if ore_truck(rules,obs,unit) && visible.iter().any(|(enemy,at)|
            miner_in_danger(rules,obs,*enemy,*at,id,unit.cell)
                && (obs.attack_target(*enemy)==Some(id)
                    ||obs.engage(rules,*enemy,id)==crate::sim::control::observation::Engage::Ready)) {
            brain.mining.note_raid(now,unit.cell);
        }
        let Some(ty) = obs.object_type(rules,unit.type_id) else { continue; };
        let enemy_cells: Vec<_> = visible.iter().map(|(_,cell)| *cell).collect();
        let seen:Vec<_>=obs.visible_enemy_entities().collect();
        let guns=super::super::safety::envelopes(rules,obs,id,&seen,true);
        let Some(post)=miner_standby_post(brain,rules,obs,id,unit.cell,ty.movement_zone,&guns)
            .or_else(||safe_miner_post(obs,ty.movement_zone,unit.cell,
                &brain.census.refinery_cells,&enemy_cells).filter(|post|
                    mining_leg_safe(brain,obs,ty.movement_zone,unit.cell,*post,&guns)))
        else {continue;};
        if ore_truck(rules,obs,unit) && obs.destination(id)==Some(post) {
            continue;
        }
        if issue_tracked(
            &mut brain.tracked, brain.trace, out, rules, obs,
            id, TrackedKind::Avoid, None, Some(post), Goal::Move { cell: post },
        ) {
            brain.tracked.forget_primary(id);
            brain.miner_avoid_until.insert(id, now.saturating_add(MINER_ESCAPE_FRAMES));
            if ore_truck(rules,obs,unit) {
                // The evacuation replaces the expedition. The old district
                // must not be resumed as soon as the tactical intent expires.
                if let Some(field)=brain.mining.journeys.remove(&id).map(|(at,_,_)|at)
                    .or_else(||brain.mining.fields.get(&id).copied())
                {
                    brain.mining.rejected.insert(id,(field,now.saturating_add(900)));
                }
                brain.mining.clear_journey(id);
                brain.mining.fields.remove(&id);
                brain.mining.idle_since.remove(&id);
                brain.mining.samples.remove(&id);
                brain.mining.standby.insert(id,post);
                log::info!("auto play: stable_u1_miner_escape tick={now} actor={id} post={post:?}");
            }
            issued += 1;
            log::debug!("auto play: harvester {id} flees visible threat toward {post:?}");
        }
    }
}

/// Ore selection is local-service first, not global district
/// balancing. Stock is last-observed, and all candidates use actual ore cells
/// rather than the one representative of an entire 8x8 bucket.
fn ore_rank(from:(u16,u16),field:(u16,u16),haul:i32,workers:usize)
    ->(bool,i32,(u16,u16)) {
    (haul>24,haul.saturating_mul(2).saturating_add(cell_distance(from,field))
        .saturating_add((workers.min(8) as i32)*6),field)
}

fn approach_progress(now:u64,from:(u16,u16),best:(u16,u16),target:(u16,u16),
    previous:u64)->((u16,u16),u64) {
    if cell_distance(from,target)<cell_distance(best,target) {(from,now)}
    else {(best,previous)}
}

#[cfg(all(test,tests_sim_p_s))]
mod stable_u1_mining_tests {
    use super::*;
    #[test]
    fn local_ore_beats_a_remote_uncovered_field() {
        assert!(ore_rank((20,20),(22,21),5,3)
            <ore_rank((20,20),(70,70),55,0));
    }
    #[test]
    fn native_destination_change_is_not_payment_or_approach() {
        let mut sample=MineSample::new(100,(40,40),(20,20),0);
        sample.observe(200,(41,40),(20,20),0);
        assert_eq!(sample.last,100);
        sample.observe(300,(41,40),(20,20),1);
        assert_eq!(sample.last,300);
        sample.observe(400,(41,40),(21,21),1);
        assert_eq!(sample.last,400);
    }
    #[test]
    fn oscillation_does_not_restart_mining_trip_clock() {
        let target=(40,40);
        let (best,last)=approach_progress(100,(20,20),(21,21),target,50);
        assert_eq!((best,last),((21,21),50));
        assert_eq!(approach_progress(200,(22,22),best,target,last),((22,22),200));
    }
}

#[derive(Debug,Clone,Copy)]
pub(super) struct MineSample {
    field:(u16,u16),
    best:i32,
    cargo:u32,
    last:u64,
}

impl MineSample {
    fn new(now:u64,field:(u16,u16),from:(u16,u16),cargo:u32)->Self {
        Self{field,best:cell_distance(from,field),cargo,last:now}
    }

    fn observe(&mut self,now:u64,field:(u16,u16),from:(u16,u16),cargo:u32) {
        let distance=cell_distance(from,field);
        // Changed NavCom by itself is not progress. Loading/unloading and
        // new approach to the same target are actual observed changes.
        if cargo!=self.cargo || field==self.field && distance<self.best {
            self.last=now;
        }
        self.cargo=cargo;
        if field!=self.field {self.field=field;self.best=distance;}
        else {self.best=self.best.min(distance);}
    }
}

pub(in crate::sim::strategy::assist) fn harvesters(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    let now=obs.tick();
    if now%15!=0{return;}
    brain.mining.rejected.retain(|_,(_,until)|now<*until);
    let units:Vec<_>=brain.census.units.iter().copied()
        .filter(|u|ore_truck(rules,obs,u) && u.controllable()).collect();
    if now%300==0 {
        let live:BTreeSet<_>=units.iter().map(|u|u.entity_id).collect();
        brain.mining.journeys.retain(|id,_|live.contains(id));
        brain.mining.fields.retain(|id,_|live.contains(id));
        brain.mining.idle_since.retain(|id,_|live.contains(id));
        brain.mining.standby.retain(|id,_|live.contains(id));
        brain.mining.samples.retain(|id,_|live.contains(id));
        brain.mining.detours.retain(|id,_|live.contains(id));
        brain.mining.recovered.retain(|id|live.contains(id));
        brain.mining.rejected.retain(|id,_|live.contains(id));
    }
    if units.is_empty() || brain.census.refinery_cells.is_empty(){return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let fields=brain.ore_scan.as_ref().map(|s|s.fields.clone()).unwrap_or_default();
    let bays=brain.census.refinery_cells.clone();
    for u in units {
        let id=u.entity_id;
        if u.in_service() || u.mission.known()==Some(MissionType::Unload)
            || obs.is_deployed(id) || out.ordered_this_frame(id)
            || brain.miner_avoid_until.get(&id).is_some_and(|until|now<*until)
            || brain.avoid_retreat_until.get(&id).is_some_and(|until|now<*until)
        {continue;}
        if !super::super::mission::owner_ready(brain,obs,id,u.cell) {continue;}
        let Some(ty)=obs.object_type(rules,u.type_id) else{continue;};
        let Some(cargo)=obs.miner_cargo_bales(id) else{continue;};
        let zone=ty.movement_zone;
        let from=u.cell;
        let guns=super::super::safety::envelopes(rules,obs,id,&visible,true);
        let dest=obs.destination(id);
        let harvesting=u.mission.known()==Some(MissionType::Harvest);
        let returning=obs.own_destination_object(id).is_some_and(|bay|
            obs.owns_object(bay) && obs.entity_type(rules,bay).is_some_and(|t|t.resource_destination));
        // Native docking, chrono return, loading and unloading do not get
        // replaced with a district assignment. A real threat may still use
        // the existing emergency escape and final safety reviews.
        if returning {
            brain.mining.clear_journey(id);
            brain.mining.standby.remove(&id);
            brain.mining.idle_since.remove(&id);
            if let Some(post)=dest {
                let sample=brain.mining.samples.entry(id)
                    .or_insert_with(||MineSample::new(now,post,from,cargo));
                sample.observe(now,post,from,cargo);
                if now.saturating_sub(sample.last)>=900 && now%600==0 {
                    log::info!("auto play: stable_u1_miner_dock_wait tick={now} actor={id} cargo={cargo} post={post:?}");
                }
            }
            continue;
        }

        // Read current ore only in current sight. Otherwise use the same
        // legal remembered/static map ore as the existing Survey.
        let safe=|brain:&AssistBrain,at:(u16,u16)|{
            let known=if obs.is_cell_visible(at.0,at.1) {
                super::super::ore::at(rules,obs,at)
            } else {brain.ore_known.contains_key(&at)};
            known && obs.is_ground_walkable(at.0,at.1)
                && mining_leg_safe(brain,obs,zone,from,at,&guns)
        };
        let haul=|at:(u16,u16)|bays.iter().map(|bay|
            cell_distance(*bay,at)).min().unwrap_or(i32::MAX/4);

        // An active native Harvest is not a free truck. Accept it if
        // its actual destination is safe, or if it is collecting at its
        // current cell. An empty parked native scanner is allowed a finite
        // search interval; a partial load is not a reason to redirect it.
        let native_field=dest.unwrap_or(from);
        let rejected=brain.mining.rejected.get(&id).is_some_and(|(bad,end)|
            now<*end && cell_distance(*bad,native_field)<=8);
        let native_work=harvesting && (cargo>0 || !rejected)
            && !brain.mining.raid_at(native_field) && (
            dest.is_some_and(|at|safe(brain,at) && haul(at)<=64)
            || dest.is_none() && safe(brain,from));
        if native_work {
            let field=dest.unwrap_or(from);
            let sample=brain.mining.samples.entry(id)
                .or_insert_with(||MineSample::new(now,field,from,cargo));
            sample.observe(now,field,from,cargo);
            let stalled=now.saturating_sub(sample.last)>=900;
            if stalled && cargo==0 {
                // No actual cargo or approach progress. Only now interrupt
                // the native empty scanner. Keep the failure local and finite.
                brain.mining.rejected.insert(id,(field,now.saturating_add(900)));
                brain.mining.samples.remove(&id);
                brain.mining.clear_journey(id);
                brain.mining.fields.remove(&id);
                brain.tracked.cancel_for_safety(id);
                if admits(rules,obs,id,&Goal::Stop) {
                    let _=out.want(id,0,Goal::Stop);
                }
                brain.miner_avoid_until.insert(id,now.saturating_add(45));
                log::info!("auto play: stable_u1_miner_native_stall tick={now} actor={id} field={field:?}");
                continue;
            }
            if stalled && cargo>0 {
                brain.tracked.void(id,TrackedKind::Harvest);
                if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                    TrackedKind::Harvest,None,None,Goal::Harvest{cell:field}) {
                    brain.mining.samples.insert(id,
                        MineSample::new(now,field,from,cargo));
                    log::info!("auto play: stable_u1_miner_loaded_retry tick={now} actor={id} cargo={cargo}");
                }
                continue;
            }
            brain.mining.clear_journey(id);
            brain.mining.standby.remove(&id);
            brain.mining.idle_since.remove(&id);
            brain.mining.fields.insert(id,field);
            continue;
        }
        brain.mining.samples.remove(&id);

        // A live expedition has first refusal; proximity to a different
        // patch or a transient local stock fluctuation does not replace it.
        if let Some((target,best,last))=brain.mining.journeys.get(&id).copied() {
            // A deliberate detour belongs to this trip, not to a second
            // mining destination. Resume the field only after arrival or
            // a bounded timeout of the detour itself.
            if let Some((post,until))=brain.mining.detours.get(&id).copied() {
                let walking=dest==Some(post) && cell_distance(from,post)>2
                    && mining_leg_safe(brain,obs,zone,from,post,&guns);
                if walking && now<until {continue;}
                brain.mining.detours.remove(&id);
                if brain.tracked.primary_goal(id)==Some(Goal::Move{cell:post}) {
                    brain.tracked.forget_primary(id);
                    brain.tracked.void(id,TrackedKind::Move);
                }
                if cell_distance(from,post)<=2 && safe(brain,target) {
                    // A detour completes; the actual ore objective stays.
                    brain.mining.journeys.insert(id,(target,from,now));
                    let _=issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        TrackedKind::Move,None,Some(target),Goal::Move{cell:target});
                    continue;
                }
                // An interrupted or timed-out detour is not progress.
            }
            if safe(brain,target) && haul(target)<=64 {
                if cell_distance(from,target)<=3 {
                    if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        TrackedKind::Harvest,None,None,Goal::Harvest{cell:target}) {
                        brain.mining.clear_journey(id);
                        brain.mining.fields.insert(id,target);
                        brain.mining.idle_since.remove(&id);
                        log::info!("auto play: stable_u1_miner_arrival tick={now} actor={id} field={target:?}");
                    }
                    continue;
                }
                let (best,last)=approach_progress(now,from,best,target,last);
                if now.saturating_sub(last)<600 {
                    brain.mining.journeys.insert(id,(target,best,last));
                    if dest!=Some(target) {
                        // A settled temporary step or a vanished NavCom
                        // returns to the same owned ore destination.
                        let _=issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                            TrackedKind::Move,None,Some(target),Goal::Move{cell:target});
                    }
                    continue;
                }
                if cargo==0 && !brain.mining.recovered.contains(&id) {
                    brain.mining.recovered.insert(id);
                    if let Some(post)=super::super::navigation::recovery_post(
                        rules,obs,id,zone,from,target)
                        .filter(|post|mining_leg_safe(brain,obs,zone,from,*post,&guns))
                    {
                        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                            TrackedKind::Move,None,Some(post),Goal::Move{cell:post}) {
                            brain.mining.detours.insert(id,(post,now.saturating_add(360)));
                            log::info!("auto play: stable_u1_miner_detour tick={now} actor={id} field={target:?} post={post:?}");
                            continue;
                        }
                    }
                }
            }
            // Reject the failed patch, not just one representative cell.
            // A real detour may briefly move away, hence the longer interval.
            brain.mining.clear_journey(id);
            brain.mining.fields.remove(&id);
            brain.mining.rejected.insert(id,(target,now.saturating_add(900)));
            log::info!("auto play: stable_u1_miner_abandon tick={now} actor={id} field={target:?}");
            if brain.tracked.primary_goal(id)==Some(Goal::Move{cell:target}) {
                brain.tracked.forget_primary(id);
                brain.tracked.void(id,TrackedKind::Move);
            }
            if dest==Some(target) && admits(rules,obs,id,&Goal::Stop) {
                let _=out.want(id,0,Goal::Stop);
                continue;
            }
        }
        let current_safe=dest.map_or_else(||!brain.mining.raid_at(from),
            |at|mining_leg_safe(brain,obs,zone,from,at,&guns));
        if harvesting && cargo>0 && current_safe {
            let entry=brain.mining.idle_since.entry(id).or_insert((from,now));
            if now.saturating_sub(entry.1)<900 {continue;}
            // No live dock pointer and no observed collecting destination
            // for a full interval: allow native Harvest to resume. The
            // cargo stays in the native FSM; never send a loaded expedition.
        }
        if harvesting && current_safe && !rejected {
            let entry=brain.mining.idle_since.entry(id).or_insert((from,now));
            if now.saturating_sub(entry.1)<450 {continue;}
        }
        // A standby Move is a real journey too. Let it reach the safe post
        // before reopening the mine search; don't Stop/Harvest/Move every
        // fifteen frames just because the shortlist changed.
        if let Some(post)=brain.mining.standby.get(&id).copied() {
            if dest==Some(post) && cell_distance(from,post)>2 && current_safe {
                let entry=brain.mining.idle_since.entry(id).or_insert((from,now));
                *entry=approach_progress(now,from,entry.0,post,entry.1);
                if now.saturating_sub(entry.1)<600 {continue;}
            }
            // The safe standby post is a *lease*, not an expendable task.
            // Deleting it before the ore search made every unsuccessful
            // survey create a new Stop/Move and a fresh 180-frame lockout.
            // Keep the lease until an actual new Harvest/Move is accepted.
            if cell_distance(from,post)<=2 || dest!=Some(post) {
                if brain.tracked.primary_goal(id)==Some(Goal::Move{cell:post}) {
                    brain.tracked.forget_primary(id);
                    brain.tracked.void(id,TrackedKind::Move);
                }
                brain.mining.idle_since.remove(&id);
            }
        }
        // Prefer local ore; distribute only new/idle workers, never
        // forcibly move a productive native miner to an uncovered district.
        let mut candidates:Vec<_>=fields.iter().copied().filter(|at|
            haul(*at)<=64 && (haul(*at)<=36 || obs.is_cell_revealed(at.0,at.1))
            && cell_distance(from,*at)<=super::super::ore::REMOTE_WORK_CELLS
            && !brain.mining.rejected.get(&id).is_some_and(|(bad,end)|
                now<*end && cell_distance(*bad,*at)<=8))
            .map(|at|{
                let workers=brain.mining.fields.iter().filter(|(other,field)|
                    **other!=id && cell_distance(**field,at)<=4).count();
                (ore_rank(from,at,haul(at),workers),at)
            })
            .collect();
        candidates.sort_by_key(|(rank,_)|*rank);
        // Risk/connectivity is checked lazily in the ranked list, not for
        // every remote cell on every productive miner's frame.
        let mut candidate=candidates.into_iter().find(|(_,at)|safe(brain,*at))
            .map(|(_,at)|at);
        // A snapshot's list may omit a currently workable ore tile even
        // while our legally observed memory still contains it. Sample that
        // memory only after the shortlist fails, and only every 180 ticks
        // per actor (never omniscient overlays or a repeated full-map scan).
        if candidate.is_none() && (now / 15) % 12 == id % 12 {
            candidate=brain.ore_known.keys().copied().filter(|at|
                haul(*at)<=64
                    && cell_distance(from,*at)<=super::super::ore::REMOTE_WORK_CELLS
                    && !brain.mining.rejected.get(&id).is_some_and(|(bad,end)|
                        now<*end && cell_distance(*bad,*at)<=8)
                    && safe(brain,*at))
                .min_by_key(|at|(ore_rank(from,*at,haul(*at),0),*at));
            if let Some(field)=candidate {
                log::info!("auto play: u28_miner_ore_memory_recovery tick={now} actor={id} field={field:?}");
            }
        }
        if let Some(field)=candidate {
            // Loaded miners resume native Harvest (including its full-load
            // return test); never give them a new long-haul Move.
            let native_scan=(rules.general.tiberium_long_scan/256).max(1);
            let near=cargo>0 || cell_distance(from,field)<=(native_scan/2).clamp(3,12);
            let (kind,cell,goal)=if near {
                (TrackedKind::Harvest,None,Goal::Harvest{cell:field})
            } else {(TrackedKind::Move,Some(field),Goal::Move{cell:field})};
            if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,kind,None,cell,goal) {
                let was_standby=brain.mining.standby.remove(&id).is_some();
                if was_standby {
                    log::info!("auto play: u28_miner_standby_resume tick={now} actor={id} field={field:?}");
                }
                brain.mining.idle_since.remove(&id);
                brain.mining.fields.insert(id,field);
                if !near {brain.mining.journeys.insert(id,(field,from,now));}
                log::info!("auto play: stable_u1_miner_dispatch tick={now} actor={id} field={field:?} haul={} cargo={cargo}",haul(field));
            }
        } else if !current_safe || (harvesting && brain.mining.raid_at(native_field))
            || !harvesting && dest.is_none() {
            // If already parked in a safe lease, do not re-issue Stop or
            // renew the avoidance cooldown on every empty ore scan. A new
            // ore observation can still resume this miner on the next pass.
            let parked=brain.mining.standby.get(&id).is_some_and(|post|
                cell_distance(from,*post)<=2 && current_safe);
            if !parked {
                stand_miner_down(brain,rules,obs,out,id,from,zone,&guns);
                brain.miner_avoid_until.insert(id,now.saturating_add(180));
            }
        }
    }
}



#[cfg(all(test,tests_sim_p_s))]
mod field_feedback_tests {
    use super::*;

    #[test]
    fn ap020_p3_mine_clear_requires_separated_positive_observations(){
        let (a,open)=clear_witness(None,100,true);
        assert!(!open);
        let (b,open)=clear_witness(a,219,true);
        assert!(!open);
        assert!(clear_witness(b,220,true).1);
        assert_eq!(clear_witness(b,220,false),(None,false));
        assert!(!clear_witness(b,1500,true).1);
        assert!(!clear_witness(None,10000,true).1);
    }

    #[test]
    fn ap020_p3_recovery_raid_expiry_does_not_depend_on_visibility(){
        let mut d=Director::default();
        d.note_raid(100,(40,40));
        d.raid_clear_samples.insert((42,42),(220,250));
        d.expire_raids(3699,false);
        assert!(d.raid_at((40,40)));
        d.expire_raids(3700,false);
        assert!(!d.raid_at((40,40)));
        assert!(d.raid_clear_samples.is_empty());
    }

    #[test]
    fn ap020_p3_recovery_fresh_raid_renews_only_its_district(){
        let mut d=Director::default();
        d.note_raid(100,(40,40));
        d.note_raid(100,(80,80));
        d.raid_clear_samples.insert((42,42),(220,250));
        d.note_raid(200,(40,40));
        assert!(!d.raid_clear_samples.contains_key(&(42,42)));
        d.expire_raids(3700,false);
        assert!(d.raid_at((40,40)));
        assert!(!d.raid_at((80,80)));
        d.expire_raids(3800,false);
        assert!(d.raid_districts.is_empty());
    }

    #[test]
    fn ap020_field_mine_district_survives_contact_loss_and_bounds_storage() {
        let mut mining=Director::default();
        mining.note_raid(100,(40,40));
        assert!(mining.raid_at((48,40)));
        assert!(!mining.raid_at((70,40)));
        assert!(!mining.raid_leg((20,42),(65,42)));
        assert!(mining.raid_leg((42,42),(25,42)));
        assert!(!mining.raid_leg((48,42),(40,42)));
        mining.raid_districts.retain(|_,end|3699<*end);
        assert!(mining.raid_at((40,40)));
        mining.raid_districts.retain(|_,end|3700<*end);
        assert!(!mining.raid_at((40,40)));
        for i in 0..1000u16 {mining.note_raid(4000,(i*4,12));}
        assert_eq!(mining.raid_districts.len(),RAID_DISTRICT_CAP);
    }
}
