//! Cross-frame specialist ownership, separate from the command debounce table.
//!
//! A Move/Capture/Deploy request is not proof that the crate was collected,
//! the building entered, or the yard deployed. A task remains reserved until
//! the *observable* world confirms its outcome or progress genuinely stops.
//! Only legitimate current observations are used; invisible enemy state is
//! never treated as an execution receipt.

use std::collections::{BTreeMap,BTreeSet};

use crate::rules::ruleset::RuleSet;
use crate::sim::control::Goal;
use crate::sim::intern::InternedId;
use crate::sim::control::observation::Observation;

use super::census::Census;
use super::tracked::TrackedKind;
use super::squared_distance;

pub(super) const CRATE_MAX_TRIP_FRAMES:u64=1800;

/// Same duration for the collector claim and task ledger.
pub(super) fn crate_trip_frames(from:(u16,u16),to:(u16,u16))->u64 {
    let d=from.0.abs_diff(to.0).max(from.1.abs_diff(to.1));
    600u64.saturating_add(u64::from(d).saturating_mul(12))
        .min(CRATE_MAX_TRIP_FRAMES)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum JobKind {
    Crate,
    Engineer,
    Bridge,
    Disarm,
    Spy,
    Garrison,
    Bunker,
    Counter,
    Yard,
    Recycle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Traveling,
    AwaitingResult,
    Interrupted,
}

/// Terminal *observations*, not a claim that the assigned actor caused the
/// effect. These reasons are emitted by the existing ledger, not another
/// task owner. In particular loss of sight or actor disappearance is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndReason {
    EffectObserved,
    ActorUnavailable,
    ScopeReleased,
    TargetChanged,
    Unconfirmed,
    NoProgress,
    RefusalsExhausted,
    SafetyBlocked,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct JobEnd {
    pub actor: u64,
    pub job: Job,
    pub reason: EndReason,
}

impl JobEnd {
    pub(super) fn needs_replan(self) -> bool {
        matches!(self.reason, EndReason::NoProgress|EndReason::RefusalsExhausted|EndReason::SafetyBlocked)
            || self.job.kind==JobKind::Counter && self.reason==EndReason::TargetChanged
    }
}

/// Identity of a task instance within one AssistBrain lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TaskId(pub u64);

#[derive(Debug, Clone, Copy)]
pub(super) struct Job {
    pub id: TaskId,
    pub kind: JobKind,
    pub target: Option<u64>,
    pub cell: Option<(u16, u16)>,
    pub phase: Phase,
    pub assigned_at: u64,
    pub last_progress: u64,
    pub last_cell: (u16, u16),
    pub last_requested: u64,
    pub refusals: u8,
    pub expected_building: Option<InternedId>,
    crate_until:Option<u64>,
    target_hp:Option<i32>,
    last_rearm:Option<i32>,
    last_ammo:Option<i32>,
}

impl Job {
    fn same(&self, kind: JobKind, target: Option<u64>, cell: Option<(u16, u16)>) -> bool {
        self.kind == kind && self.target == target && self.cell == cell
    }

    fn observe_progress(&mut self,now:u64,cell:(u16,u16))->bool {
        if cell==self.last_cell {return false;}
        // A crate's last_cell is the closest reached cell. Oscillation is
        // not progress; a detour may use the existing no-progress allowance.
        if matches!(self.kind,JobKind::Crate|JobKind::Engineer|JobKind::Bridge|JobKind::Disarm|JobKind::Spy
            |JobKind::Garrison|JobKind::Bunker|JobKind::Counter|JobKind::Yard|JobKind::Recycle)
            && !self.cell.is_some_and(|at|
                squared_distance(cell,at)<squared_distance(self.last_cell,at)){return false;}
        self.last_cell=cell;
        self.last_progress=now;
        self.refusals=0;
        self.phase=Phase::Traveling;
        true
    }

    /// A shared target's HP loss can be caused by another member. Only
    /// this actor's observed weapon cycle on the matching target renews
    /// its Counter progress clock. An initial sample is only a baseline.
    fn observe_counter_fire(&mut self,now:u64,rearm:Option<i32>,
        ammo:Option<i32>,matching:bool)->bool{
        let fired=matching&&(rearm.zip(self.last_rearm).is_some_and(|(a,b)|a>b)
            ||ammo.zip(self.last_ammo).is_some_and(|(a,b)|a>=0&&b>=0&&a<b));
        self.last_rearm=rearm;self.last_ammo=ammo;
        if fired{
            self.last_progress=now;
            self.refusals=0;
            self.phase=Phase::AwaitingResult;
        }
        fired
    }

    fn stale(&self, now: u64) -> bool {
        // A long-distance mission must be allowed to travel for as long as it
        // makes progress, not merely for one tracked Move's 450-frame term.
        let no_progress = now.saturating_sub(self.last_progress);
        match self.kind {
            JobKind::Crate => no_progress>=240 || self.crate_until.is_none_or(|until|now>=until),
            JobKind::Garrison|JobKind::Bunker => no_progress>=480,
            JobKind::Engineer|JobKind::Bridge|JobKind::Spy=>no_progress>=450,
            JobKind::Disarm=>no_progress>=240,
            JobKind::Counter=>no_progress>=450,
            JobKind::Yard => no_progress >= 720,
            JobKind::Recycle => no_progress >= 600,
        }
    }
}

#[derive(Clone,Copy,Debug)]
struct JobProposal {
    at:u64,
    goal:Goal,
    before:Option<Job>,
}

// Bound the optional projection independently of the authoritative ledger.
const TARGET_INDEX_MAX_JOBS: usize = 65_536;
const TARGET_INDEX_MIN_JOBS: usize = 32;
type TargetKey = (JobKind,u64);

#[derive(Debug,Default)]
struct TargetAudit {
    pending_queries:u64, reserved_queries:u64,
    indexed:u64, scanned:u64, scan_rows:u64, index_reads:u64, actor_reads:u64,
    pending_sum:u64, reserved_true:u64,
    adds:u64, removes:u64, cap_drops:u64, cap_rearms:u64,
}

/// Task-bound native deploy request; only a native conversion can prove lineage.
#[derive(Debug)]
struct YardWitness {
    task: TaskId,
    queued: bool,
    at:u64,
    site:(u16,u16),
    expected:InternedId,
    attempt:Option<crate::sim::command_feedback::AttemptId>,
}

#[cfg(all(test, tests_sim_p_s))]
fn unique_new_yard(before:&BTreeSet<u64>,candidates:impl Iterator<Item=u64>)->Option<u64> {
    let mut new=candidates.filter(|id|!before.contains(id));
    let first=new.next()?;
    new.next().is_none().then_some(first)
}

fn yard_witness_matches(job:&Job,witness:&YardWitness,now:u64)->bool {
    witness.queued && witness.task == job.id
        && job.kind==JobKind::Yard && job.phase==Phase::AwaitingResult
        && job.last_requested==witness.at && job.cell==Some(witness.site)
        && job.expected_building==Some(witness.expected)
        && now>witness.at && now.saturating_sub(witness.at)<150
}

fn observed_yard_result(obs:&Observation<'_>,actor:u64,job:&Job,
    witness:&YardWitness,now:u64)->Option<u64> {
    if !yard_witness_matches(job,witness,now)
        ||obs.owns_object(actor)||obs.observed_object_cell(actor).is_some()
    {return None;}
    let id = obs.conversion_result(witness.attempt?, actor,
        crate::sim::command_feedback::ConversionKind::Deploy)?;
    obs.own_entities().find(|e| e.entity_id == id && e.type_id == witness.expected
        && e.health > 0 && squared_distance(witness.site, e.cell) <= 4 * 4)
        .map(|e| e.entity_id)
}

#[derive(Debug)]
pub(super) struct TaskLedger {
    jobs: BTreeMap<u64, Job>,
    next_task_id: u64,
    // Same-frame writes caused by an accepted Outbox proposal. An observed
    // native job and a proposed replacement are not interchangeable.
    proposed:BTreeMap<u64,JobProposal>,
    yard_witnesses:BTreeMap<u64,YardWitness>,
    // Derived counts only; no actor or mission is owned by this projection.
    target_index_mode:Option<bool>,
    target_counts:Option<BTreeMap<TargetKey,usize>>,
    target_audit:std::sync::Mutex<TargetAudit>,
}

impl Default for TaskLedger {
    fn default()->Self { Self::with_target_index(super::task_target_index_setting()) }
}

impl TaskLedger {
    pub fn new() -> Self { Self::default() }

    fn with_target_index(mode:Option<bool>)->Self {
        Self {
            jobs:BTreeMap::new(),next_task_id:1,proposed:BTreeMap::new(),
            yard_witnesses:BTreeMap::new(),
            target_index_mode:mode,
            target_counts:(mode==Some(true)).then(BTreeMap::new),
            target_audit:std::sync::Mutex::new(TargetAudit::default()),
        }
    }

    fn key(job:Job)->Option<TargetKey> {job.target.map(|target|(job.kind,target))}

    /// Update only when a row changes its reservation key. Position,
    /// progress, phase and retry updates do not touch the projection.
    fn update_target_key(&mut self,before:Option<TargetKey>,after:Option<TargetKey>) {
        if before==after {return;}
        let Some(counts)=self.target_counts.as_mut() else{return;};
        let audit=self.target_audit.get_mut().expect("task target audit");
        if let Some(key)=before {
            let count=counts.get_mut(&key).expect("indexed task key");
            *count-=1;
            if *count==0 {counts.remove(&key);}
            audit.removes=audit.removes.saturating_add(1);
        }
        if let Some(key)=after {
            *counts.entry(key).or_default()+=1;
            audit.adds=audit.adds.saturating_add(1);
        }
    }

    fn insert_job(&mut self,actor:u64,job:Job) {
        let old=self.jobs.insert(actor,job).and_then(Self::key);
        if self.target_counts.is_some() && self.jobs.len()>TARGET_INDEX_MAX_JOBS {
            // Never retain a partial index. Stay on the exact scan until
            // the authoritative ledger drains; avoid a rebuild spike.
            self.target_counts=None;
            let audit=self.target_audit.get_mut().expect("task target audit");
            audit.cap_drops=audit.cap_drops.saturating_add(1);
        } else {self.update_target_key(old,Self::key(job));}
    }

    fn remove_job(&mut self,actor:u64) {
        self.yard_witnesses.remove(&actor);
        let old=self.jobs.remove(&actor).and_then(Self::key);
        self.update_target_key(old,None);
        if self.target_index_mode==Some(true) && self.target_counts.is_none() && self.jobs.is_empty() {
            self.target_counts=Some(BTreeMap::new());
            let audit=self.target_audit.get_mut().expect("task target audit");
            audit.cap_rearms=audit.cap_rearms.saturating_add(1);
        }
    }

    fn indexed_count(&self,kind:JobKind,target:u64)->Option<usize> {
        if self.jobs.len()<TARGET_INDEX_MIN_JOBS {return None;}
        self.target_counts.as_ref().map(|counts|counts.get(&(kind,target)).copied().unwrap_or(0))
    }

    fn record_target_query(&self,pending:Option<usize>,reserved:Option<bool>,
        indexed:bool,rows:u64,actor_reads:u64) {
        if self.target_index_mode.is_none() {return;}
        let mut a=self.target_audit.lock().expect("task target audit");
        if let Some(value)=pending {
            a.pending_queries=a.pending_queries.saturating_add(1);
            a.pending_sum=a.pending_sum.saturating_add(value as u64);
        }
        if let Some(value)=reserved {
            a.reserved_queries=a.reserved_queries.saturating_add(1);
            a.reserved_true=a.reserved_true.saturating_add(u64::from(value));
        }
        if indexed {
            a.indexed=a.indexed.saturating_add(1);
            a.index_reads=a.index_reads.saturating_add(1);
            a.actor_reads=a.actor_reads.saturating_add(actor_reads);
        } else {
            a.scanned=a.scanned.saturating_add(1);
            a.scan_rows=a.scan_rows.saturating_add(rows);
        }
    }

    pub(super) fn report_target_index(&self,tick:u64) {
        let Some(enabled)=self.target_index_mode else{return;};
        let a=self.target_audit.lock().expect("task target audit");
        let keys=self.target_counts.as_ref().map_or(0,BTreeMap::len);
        log::info!("auto play: ap020_task_target_index tick={} enabled={} pending_queries={} reserved_queries={} indexed={} scanned={} scan_rows={} index_reads={} actor_reads={} pending_sum={} reserved_true={} adds={} removes={} cap_drops={} cap_rearms={} live_jobs={} live_keys={} projection={}",
            tick,enabled,a.pending_queries,a.reserved_queries,a.indexed,a.scanned,
            a.scan_rows,a.index_reads,a.actor_reads,a.pending_sum,a.reserved_true,
            a.adds,a.removes,a.cap_drops,a.cap_rearms,self.jobs.len(),keys,self.target_counts.is_some());
    }

    pub fn get(&self, actor: u64) -> Option<Job> { self.jobs.get(&actor).copied() }

    pub fn entries(&self) -> impl Iterator<Item = (u64, Job)> + '_ {
        self.jobs.iter().map(|(actor, job)| (*actor, *job))
    }

    pub fn reserved(&self, kind: JobKind, target: u64, except: u64) -> bool {
        if let Some(count)=self.indexed_count(kind,target) {
            // More than one matching reservation cannot all belong to the
            // excluded actor. Exactly one needs its authoritative row.
            let (result,actor_reads)=match count {
                0=>(false,0),
                1=>(!self.jobs.get(&except).is_some_and(|job|
                    Self::key(*job)==Some((kind,target))),1),
                _=>(true,0),
            };
            self.record_target_query(None,Some(result),true,0,actor_reads);
            return result;
        }
        if self.target_index_mode.is_none() {
            return self.jobs.iter().any(|(actor,job)| *actor!=except
                && job.kind==kind && job.target==Some(target));
        }
        let mut rows=0u64;
        let result=self.jobs.iter().any(|(actor,job)| {
            rows=rows.saturating_add(1);
            *actor!=except && job.kind==kind && job.target==Some(target)
        });
        self.record_target_query(None,Some(result),false,rows,0);
        result
    }

    pub fn pending_at(&self, kind: JobKind, target: u64) -> usize {
        if let Some(count)=self.indexed_count(kind,target) {
            self.record_target_query(Some(count),None,true,0,0);
            return count;
        }
        let count=self.jobs.values().filter(|job|
            job.kind==kind && job.target==Some(target)).count();
        self.record_target_query(Some(count),None,false,self.jobs.len() as u64,0);
        count
    }

    pub fn active(&self, actor: u64, kind: JobKind) -> bool {
        self.jobs.get(&actor).is_some_and(|job| job.kind == kind)
    }

    pub fn release(&mut self, actor: u64) {
        self.proposed.remove(&actor);
        self.remove_job(actor);
    }

    pub(super) fn begin_request(&mut self,now:u64,actor:u64,goal:Goal){
        if let Some(p)=self.proposed.get(&actor).copied(){
            if p.at==now&&p.goal==goal{return;}
            self.settle_request(p.at,actor,p.goal,false);
        }
        self.proposed.insert(actor,JobProposal{
            at:now,goal,before:self.jobs.get(&actor).copied()});
    }

    /// Settle only the exact request. Explicit owner release has already
    /// removed its journal, and therefore cannot resurrect an ended job.
    pub(super) fn settle_request(&mut self,now:u64,actor:u64,goal:Goal,accepted:bool)->bool{
        let Some(p)=self.proposed.get(&actor).copied()else{return false;};
        if p.at!=now||p.goal!=goal{return false;}
        self.proposed.remove(&actor);
        if !accepted{
            if goal==Goal::Deploy && self.yard_witnesses.get(&actor).is_some_and(|w|w.at==now) {
                self.yard_witnesses.remove(&actor);
            }
            if let Some(job)=p.before{self.insert_job(actor,job);}
            else{self.remove_job(actor);}
        }
        true
    }

    pub(super) fn claim_requested(&mut self,now:u64,actor:u64,kind:JobKind,
        target:Option<u64>,cell:Option<(u16,u16)>,from:(u16,u16),goal:Goal){
        self.begin_request(now,actor,goal);
        self.claim(now,actor,kind,target,cell,from);
    }

    /// Transfer only an existing same-target engineering job, provisionally.
    /// The normal exact Enter receipt settles or restores the original job.
    /// A real scope/safety release clears the journal and cannot resurrect it.
    pub(super) fn yield_engineer_to_ferry(&mut self,now:u64,actor:u64,target:u64,carrier:u64)->bool{
        if self.proposed.contains_key(&actor)||!self.jobs.get(&actor).is_some_and(|j|
            j.kind==JobKind::Engineer&&j.target==Some(target)){return false;}
        self.begin_request(now,actor,Goal::Enter{target:carrier});
        self.remove_job(actor);
        true
    }

    /// Raw proposals (including a yard's Deploy) and tracked orders share
    /// this settlement. A separate explicit owner release always wins.
    pub(super) fn reconcile_requests(&mut self,now:u64,
        orders:&[crate::sim::control::intent::Order])->Vec<(u64,Goal)>{
        if self.proposed.is_empty(){return Vec::new();}
        let final_goals:BTreeMap<_,_>=orders.iter().map(|o|(o.actor,o.goal)).collect();
        let lost:Vec<_>=self.proposed.iter().filter_map(|(&id,p)|
            (p.at==now&&final_goals.get(&id)!=Some(&p.goal)).then_some((id,p.goal))).collect();
        for &(id,goal) in &lost{self.settle_request(now,id,goal,false);}
        lost
    }

    /// Claim a durable job based on observation or on its owner's explicit
    /// planning. Proposal-dependent callers use claim_requested instead.
    pub fn claim(&mut self, now: u64, actor: u64, kind: JobKind,
        target: Option<u64>, cell: Option<(u16, u16)>, from: (u16, u16)) {
        if self.jobs.get(&actor).is_some_and(|job| job.same(kind, target, cell)) {
            if let Some(job) = self.jobs.get_mut(&actor) { job.last_requested = now; }
            return;
        }
        let id = TaskId(self.next_task_id);
        // Exhaustion is not permitted to alias an earlier live identity.
        let Some(next) = self.next_task_id.checked_add(1) else { return; };
        self.next_task_id = next;
        self.insert_job(actor, Job {
            id, kind, target, cell, phase: Phase::Traveling,
            assigned_at: now, last_progress: now, last_cell: from,
            last_requested: now, refusals: 0, expected_building: None,
            crate_until:if kind==JobKind::Crate {
                cell.map(|at|now.saturating_add(crate_trip_frames(from,at)))
            }else{None},
            target_hp:None,
            last_rearm:None,last_ammo:None,
        });
    }

    /// A counter may change from a firing post to direct attack without
    /// restarting its progress clock. Only the owning response pass can
    /// update the approach; all other passes read permits().
    pub(super) fn counter_claim(&mut self,now:u64,actor:u64,target:u64,
        post:(u16,u16),from:(u16,u16),hp:Option<i32>) {
        if let Some(job)=self.jobs.get_mut(&actor)
            &&job.kind==JobKind::Counter&&job.target==Some(target) {
            if job.cell!=Some(post){job.cell=Some(post);job.last_cell=from;}
            job.last_requested=now;
            return;
        }
        self.claim(now,actor,JobKind::Counter,Some(target),Some(post),from);
        if let Some(job)=self.jobs.get_mut(&actor){job.target_hp=hp;}
    }

    pub(super) fn counter_post(&mut self,actor:u64,target:u64,post:(u16,u16),from:(u16,u16)) {
        if let Some(job)=self.jobs.get_mut(&actor)
            &&job.kind==JobKind::Counter&&job.target==Some(target)&&job.cell!=Some(post) {
            job.cell=Some(post);
            job.last_cell=from;
        }
    }

    /// Track which actual building type the mobile yard is expected to deploy.
    /// A missing MCV without that building is not proof of a successful deploy.
    pub fn yard_type(&mut self, actor: u64, ty: InternedId) {
        if let Some(job) = self.jobs.get_mut(&actor)
            && job.kind == JobKind::Yard
        { job.expected_building = Some(ty); }
    }

    pub fn yard_requested(&mut self, now: u64, actor: u64) {
        self.begin_request(now,actor,Goal::Deploy);
        if let Some(job) = self.jobs.get_mut(&actor)
            && job.kind == JobKind::Yard
        { job.last_requested = now; job.phase = Phase::AwaitingResult; }
    }

    /// Snapshot only on a real L3 Deploy proposal. Rejection or final
    /// cancellation clears this witness through the existing job journal.
    pub(super) fn yard_requested_observed(&mut self,now:u64,actor:u64,obs:&Observation<'_>) {
        self.yard_requested(now,actor);
        if !super::p3_asset_enabled(){return;}
        self.yard_witnesses.remove(&actor);
        let Some(job)=self.jobs.get(&actor)else{return;};
        if job.kind!=JobKind::Yard||job.phase!=Phase::AwaitingResult{return;}
        let (Some(site),Some(expected))=(job.cell,job.expected_building)else{return;};
        // The board later binds the exact semantic native request. Do not
        // snapshot unrelated nearby objects or guess lineage from a type.
        let _ = obs;
        self.yard_witnesses.insert(actor, YardWitness {
            task: job.id, queued: false, at: now, site, expected, attempt: None,
        });
    }

    pub(super) fn bind_yard_attempt(&mut self, actor: u64,
        attempt: crate::sim::command_feedback::Attempt)
    {
        if let Some(w) = self.yard_witnesses.get_mut(&actor)
            && w.queued && w.at == attempt.issued_at
            && self.jobs.get(&actor).is_some_and(|j| j.id == w.task)
        { w.attempt = Some(attempt.id); }
    }

    pub(super) fn yard_queue_admitted(&mut self, now: u64, actor: u64) {
        if !self.proposed.get(&actor).is_some_and(|p| p.at == now && p.goal == Goal::Deploy) {
            return;
        }
        if let Some(witness) = self.yard_witnesses.get_mut(&actor)
            && witness.at == now
            && self.jobs.get(&actor).is_some_and(|j| j.id == witness.task)
        { witness.queued = true; }
    }

    /// Read the same accepted witness as reconcile, for the existing
    /// captured-yard director's source-to-result diagnostics.
    pub(super) fn yard_deploy_observed(&self,now:u64,actor:u64,obs:&Observation<'_>)->Option<u64>{
        if self.proposed.contains_key(&actor){return None;}
        observed_yard_result(obs,actor,self.jobs.get(&actor)?,self.yard_witnesses.get(&actor)?,now)
    }

    /// A native Deploy request owns the actual plot during its result window.
    pub(super) fn yard_result_pending(&self,now:u64,actor:u64,submitted_at:Option<u64>)->bool{
        self.jobs.get(&actor).is_some_and(|job|job.kind==JobKind::Yard
            &&job.phase==Phase::AwaitingResult&&Some(job.last_requested)==submitted_at
            &&now.saturating_sub(job.last_requested)<150)
    }

    pub fn yard_retry_due(&self, now: u64, actor: u64) -> bool {
        self.jobs.get(&actor).is_some_and(|job|
            job.kind == JobKind::Yard && job.phase == Phase::AwaitingResult
                && now.saturating_sub(job.last_requested) >= 150)
    }

    /// MCV placement is a multi-command mission: walking to a legal site and
    /// pressing Deploy are steps of one task, not competing assignments.
    pub fn yard_site(&mut self, now: u64, actor: u64,
        cell: (u16, u16), from: (u16, u16)) {
        if let Some(job) = self.jobs.get_mut(&actor)
            && job.kind == JobKind::Yard
        {
            if job.cell!=Some(cell){
                // Explicit plot replacement ends the previous deployment
                // proposal; its late receipt must not restore the old plot.
                self.proposed.remove(&actor);
                self.yard_witnesses.remove(&actor);
                job.cell=Some(cell);
                job.last_cell=from;
                job.last_progress=now;
                job.phase=Phase::Traveling;
                job.refusals=0;
            }
        } else {
            self.claim(now, actor, JobKind::Yard, None, Some(cell), from);
        }
    }

    /// All passes, including generic `issue`, use this gate. A tactical dodge
    /// is a temporary interruption, not permission to erase the assigned job.
    pub fn permits(&self, actor: u64, kind: Option<TrackedKind>, goal: Goal) -> bool {
        let Some(job) = self.jobs.get(&actor) else { return true };
        if matches!(kind,Some(TrackedKind::Dodge|TrackedKind::Avoid))
            ||job.kind==JobKind::Counter&&matches!(kind,Some(TrackedKind::Kite))
        {return true;}
        Self::job_goal(job,goal)
    }

    /// Only a matching journal proves a job mutation was provisional.
    /// A native observation can also create a job in the current tick.
    pub(super) fn discard_unsubmitted(&mut self,now:u64,actor:u64,goal:Goal){
        self.settle_request(now,actor,goal,false);
    }

    /// Called after proposal rollback, so an unrelated previous job cannot
    /// acquire a refusal. Return the actual ended assignment for exact retirement.
    pub fn refused(&mut self, actor: u64, goal: Goal) -> Option<JobEnd> {
        let job = self.jobs.get_mut(&actor)?;
        if !Self::job_goal(job, goal) { return None; }
        job.refusals = job.refusals.saturating_add(1);
        job.phase = Phase::Interrupted;
        if job.refusals < 3 { return None; }
        let end=JobEnd{actor,job:*job,reason:EndReason::RefusalsExhausted};
        self.release(actor);
        Some(end)
    }

    fn job_goal(job: &Job, goal: Goal) -> bool {
        match job.kind {
            JobKind::Crate => matches!(goal, Goal::Move { cell } if Some(cell) == job.cell),
            JobKind::Engineer | JobKind::Bridge | JobKind::Spy | JobKind::Garrison =>
                matches!(goal, Goal::Capture { target } if Some(target) == job.target),
            JobKind::Bunker=>matches!(goal,Goal::Enter{target} if Some(target)==job.target),
            JobKind::Disarm=>matches!(goal,Goal::Attack{target} if Some(target)==job.target),
            JobKind::Counter=>matches!(goal,Goal::Attack{target} if Some(target)==job.target)
                ||matches!(goal,Goal::Move{cell} if Some(cell)==job.cell),
            JobKind::Yard => matches!(goal, Goal::Move { .. } | Goal::Deploy),
            JobKind::Recycle => matches!(goal, Goal::Grind { target }
                if Some(target) == job.target),
        }
    }

    /// A job's own pass may repeat a lost command after tactical interference.
    /// Never repeat while the native destination is still the promised one.
    pub fn needs_retry(&self, now: u64, actor: u64,
        destination: Option<(u16, u16)>) -> bool {
        let Some(job) = self.jobs.get(&actor) else { return false };
        now.saturating_sub(job.last_requested) >= 75
            && destination != job.cell
            && now.saturating_sub(job.last_progress) < 240
    }

    pub fn reconcile(&mut self, now: u64, rules: &RuleSet,
        obs: &Observation<'_>, census: &Census) -> Vec<JobEnd> {
        // Board receipts are synchronous. If an embedding skipped them,
        // do not carry a provisional reservation into a later decision.
        let stale:Vec<_>=self.proposed.iter().filter_map(|(&id,p)|
            (p.at<now).then_some((id,p.at,p.goal))).collect();
        for (id,at,goal) in stale{self.settle_request(at,id,goal,false);}
        let mut ended = Vec::new();
        for (&actor,job) in &mut self.jobs {
            if job.kind==JobKind::Disarm {
                let Some(target)=job.target else{ended.push((actor,EndReason::TargetChanged));continue;};
                if !obs.own_visible_bomb(target)||!obs.owns_object(target){
                    // Indicator disappearance is not proof of defusal:
                    // detector visibility may change. Never credit destruction.
                    if obs.owns_object(target)&&obs.observed_object_cell(target).is_some(){
                        log::info!("auto play: stable_u16_bomb_no_longer_visible tick={now} actor={actor} target={target}");
                    }
                    ended.push((actor,EndReason::Unconfirmed));continue;
                }
                if let Some(cell)=obs.observed_object_cell(target){job.cell=Some(cell);}
            }
            if job.kind==JobKind::Bridge
                &&job.target.is_some_and(|id|obs.visible_bridge_needs_repair(rules,id)==Some(false)){
                log::info!("auto play: stable_u16_bridge_repaired tick={now} actor={actor} hut={:?}",job.target);
                ended.push((actor,EndReason::EffectObserved));continue;
            }
            if job.kind==JobKind::Bunker && obs.own_tank_bunker(actor)==job.target
                && job.target.is_some() {
                log::info!("auto play: stable_u11_bunker_installed tick={now} actor={actor} site={:?}",job.target);
                ended.push((actor,EndReason::EffectObserved));continue;
            }
            if job.kind==JobKind::Garrison && obs.owns_object(actor)
                && job.target.is_some_and(|target|obs.inside_transport(actor)==Some(target)
                    && obs.owns_object(target)
                    && obs.entity_type(rules,target).is_some_and(|ty|
                        ty.category==crate::rules::object_type::ObjectCategory::Building))
            {
                if super::trace_enabled("AUTOPLAY_V56_TRACE") {
                    log::info!("auto play: v56_garrison_confirmed tick={now} actor={actor} target={:?}",job.target);
                }
                ended.push((actor,EndReason::EffectObserved));
                continue;
            }
            // An owned building no longer eligible for entry ends this
            // appointment, including a friendly repair appointment. Do not
            // attribute the ownership change or repair to this engineer.
            if job.kind==JobKind::Engineer && job.target.is_some_and(|id|
                obs.owns_object(id) && !obs.can_take_building(rules,actor,id)) {
                ended.push((actor,EndReason::TargetChanged));continue;
            }
            // A live actor temporarily unavailable during an admitted
            // native conversion must not lose the exact witness. Do not
            // extend the window; a dead/lost/scoped actor is not waiting.
            let waiting_yard=super::p3_asset_enabled()&&job.kind==JobKind::Yard
                &&self.yard_witnesses.get(&actor).is_some_and(|w|yard_witness_matches(job,w,now))
                &&obs.owns_object(actor)&&obs.health(actor).is_some_and(|hp|hp>0)
                &&!obs.owned_by_hand(actor);
            let Some(unit)=census.unit(actor) else {
                if waiting_yard{continue;}
                // Do not call an MCV successful merely because it vanished:
                // verify an owned yard of the *declared* type near the site.
                if job.kind == JobKind::Yard {
                    let confirmed = if super::p3_asset_enabled(){
                        let result=self.yard_witnesses.get(&actor)
                            .and_then(|w|observed_yard_result(obs,actor,job,w,now));
                        if let Some(yard)=result {
                            log::info!("auto play: p3_yard_deploy_observed tick={now} maker={actor} yard={yard}");
                        }
                        result.is_some()
                    }else{job.expected_building.is_some_and(|expected|
                        obs.own_entities().any(|entity| entity.type_id == expected
                            && job.cell.is_some_and(|site|
                                squared_distance(site, entity.cell) <= 4 * 4)))};
                    log::info!("auto play: MCV {actor} ended: yard deployed confirmed={confirmed}");
                    ended.push((actor,if confirmed {EndReason::EffectObserved}else{EndReason::Unconfirmed}));
                    continue;
                }
                // Spy disappearance is likewise not a success receipt.
                ended.push((actor,EndReason::ActorUnavailable));
                continue;
            };
            if unit.hand || !unit.orderable {
                if !unit.hand&&waiting_yard{continue;}
                ended.push((actor,if unit.hand {EndReason::ScopeReleased}else{EndReason::ActorUnavailable}));
                continue;
            }
            if job.kind == JobKind::Garrison && job.target.is_some()
                && obs.inside_transport(actor) == job.target
            {
                ended.push((actor,EndReason::TargetChanged));
                continue;
            }
            if job.kind == JobKind::Recycle {
                // A mind-control release or lost grinder ends the trip;
                // disappearance alone is not a certified refund receipt.
                let grinder_owned = job.target.is_some_and(|id| obs.own_entities().any(|site|
                    site.entity_id == id && site.orderable
                    && obs.entity_type(rules,id).is_some_and(|ty| ty.grinding)));
                if !obs.controlled_by_own_controller(actor) || !grinder_owned {
                    ended.push((actor,EndReason::TargetChanged));
                    continue;
                }
            }
            if job.kind==JobKind::Counter {
                if unit.in_service()||obs.own_repair_service(rules,actor) {
                    ended.push((actor,EndReason::ActorUnavailable));continue;
                }
                let Some(target)=job.target.filter(|id|obs.visible_enemy_contains(*id)) else{
                    ended.push((actor,EndReason::Unconfirmed));continue;
                };
                if !obs.is_hostile(target)
                    || super::tactics::actor_control_reach(rules,obs,target).is_none() {
                    ended.push((actor,EndReason::TargetChanged));continue;
                }
                // Match the actor's native Attack rather than crediting
                // every stationary Counter when one of its partners fires.
                let matching=unit.mission.known()==Some(crate::sim::mission::MissionType::Attack)
                    &&obs.attack_target(actor)==Some(target);
                job.observe_counter_fire(now,obs.own_rearm_start(actor),
                    obs.own_ammo(actor),matching);
                job.target_hp=obs.health(target);
            }
            if job.kind == JobKind::Crate
                && job.cell.is_some_and(|cell| obs.is_cell_visible(cell.0, cell.1)
                    && !obs.visible_crate_at(rules, cell))
            {
                // Even if another unit took the crate, the claim is over.
                ended.push((actor,EndReason::Unconfirmed));
                continue;
            }
            if !job.observe_progress(now,unit.cell) && (
                job.cell.is_some_and(|cell| squared_distance(cell,unit.cell)<=2)
                || job.target.is_some_and(|target|obs.attack_target(actor)==Some(target)))
            {
                job.phase = Phase::AwaitingResult;
            }
            if job.stale(now) {
                log::debug!("auto play: {:?} job for {actor} made no progress; release", job.kind);
                ended.push((actor,EndReason::NoProgress));
            }
        }
        let released:Vec<_>=ended.into_iter().filter_map(|(actor,reason)|
            self.jobs.get(&actor).copied().map(|job|JobEnd{actor,job,reason})).collect();
        for end in &released{self.release(end.actor);}
        let jobs=&self.jobs;
        self.yard_witnesses.retain(|actor,w|jobs.get(actor)
            .is_some_and(|j|yard_witness_matches(j,w,now)));
        released
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    fn assert_target_projection(ledger:&TaskLedger) {
        let mut expected=BTreeMap::<TargetKey,usize>::new();
        for job in ledger.jobs.values() {
            if let Some(key)=TaskLedger::key(*job) {*expected.entry(key).or_default()+=1;}
        }
        assert_eq!(ledger.target_counts.as_ref(),Some(&expected));
    }

    #[test]
    fn ap020_p2_task_target_index_preserves_exclusion_and_key_replacements() {
        let mut l=TaskLedger::with_target_index(Some(true));
        for actor in 1..=40 {l.claim(1,actor,JobKind::Crate,None,Some((1,1)),(0,0));}
        l.claim(2,1,JobKind::Engineer,Some(80),None,(0,0));
        assert_eq!(l.pending_at(JobKind::Engineer,80),1);
        assert!(!l.reserved(JobKind::Engineer,80,1));
        assert!(l.reserved(JobKind::Engineer,80,2));
        l.claim(3,2,JobKind::Engineer,Some(80),None,(0,0));
        assert!(l.reserved(JobKind::Engineer,80,1));
        l.claim(4,2,JobKind::Bridge,Some(80),None,(0,0));
        assert_eq!(l.pending_at(JobKind::Engineer,80),1);
        assert_eq!(l.pending_at(JobKind::Bridge,80),1);
        l.claim(5,2,JobKind::Bridge,Some(80),Some((2,2)),(0,0));
        assert_eq!(l.pending_at(JobKind::Bridge,80),1);
        assert_eq!(l.pending_at(JobKind::Engineer,81),0);
        assert_target_projection(&l);
        l.release(1);
        assert_eq!(l.pending_at(JobKind::Engineer,80),0);
        assert_target_projection(&l);
        assert!(l.target_audit.get_mut().unwrap().indexed>0);
    }

    #[test]
    fn ap020_p2_task_target_index_follows_proposal_rollback_and_terminal_release() {
        let mut l=TaskLedger::with_target_index(Some(true));
        for actor in 1..=40 {l.claim(1,actor,JobKind::Crate,None,Some((1,1)),(0,0));}
        l.claim(2,1,JobKind::Engineer,Some(80),None,(0,0));
        let g=Goal::Capture{target:81};
        l.claim_requested(3,1,JobKind::Engineer,Some(81),None,(0,0),g);
        assert_eq!(l.pending_at(JobKind::Engineer,80),0);
        assert_eq!(l.pending_at(JobKind::Engineer,81),1);
        assert!(!l.settle_request(4,1,g,false));
        assert!(l.settle_request(3,1,g,false));
        assert_eq!(l.pending_at(JobKind::Engineer,80),1);
        assert_eq!(l.pending_at(JobKind::Engineer,81),0);
        assert_target_projection(&l);
        l.claim_requested(4,1,JobKind::Engineer,Some(81),None,(0,0),g);
        assert!(l.settle_request(4,1,g,true));
        assert!(l.refused(1,g).is_none());
        assert!(l.refused(1,g).is_none());
        assert!(l.refused(1,g).is_some());
        assert_eq!(l.pending_at(JobKind::Engineer,81),0);
        assert_target_projection(&l);
        // A new provisional job with no predecessor disappears on rejection.
        l.claim_requested(5,100,JobKind::Engineer,Some(81),None,(0,0),g);
        assert!(l.settle_request(5,100,g,false));
        assert!(l.get(100).is_none());
        l.claim_requested(6,100,JobKind::Engineer,Some(81),None,(0,0),g);
        l.release(100);
        assert!(!l.settle_request(6,100,g,false));
        assert_target_projection(&l);
    }

    #[test]
    fn ap020_p2_task_target_index_bound_rearms_only_after_drain() {
        let mut l=TaskLedger::with_target_index(Some(true));
        for actor in 0..=TARGET_INDEX_MAX_JOBS as u64 {
            l.claim(1,actor,JobKind::Engineer,Some(actor),None,(0,0));
        }
        assert!(l.target_counts.is_none());
        assert_eq!(l.pending_at(JobKind::Engineer,42),1);
        assert!(!l.reserved(JobKind::Engineer,42,42));
        l.release(0);
        assert!(l.target_counts.is_none());
        for actor in 1..=TARGET_INDEX_MAX_JOBS as u64 {l.release(actor);}
        assert_target_projection(&l);
        l.claim(2,1,JobKind::Engineer,Some(42),None,(0,0));
        assert_target_projection(&l);
        let a=l.target_audit.get_mut().unwrap();
        assert_eq!((a.cap_drops,a.cap_rearms),(1,1));
    }

    #[test]
    fn ap016_refusal_terminal_feedback_matches_exact_assignment(){
        let mut l=TaskLedger::new();
        l.claim(10,7,JobKind::Engineer,Some(80),Some((30,30)),(2,2));
        let g=Goal::Capture{target:80};
        assert!(l.refused(7,Goal::Capture{target:81}).is_none());
        assert!(l.refused(7,g).is_none());
        assert!(l.refused(7,g).is_none());
        let end=l.refused(7,g).unwrap();
        assert_eq!(end.actor,7);
        assert_eq!(end.job.target,Some(80));
        assert_eq!(end.reason,EndReason::RefusalsExhausted);
        assert!(end.needs_replan());
        assert!(l.get(7).is_none());
        assert!(l.refused(7,g).is_none());
    }

    #[test]
    fn ap016_unconfirmed_end_is_not_a_retry_or_success(){
        let mut l=TaskLedger::new();
        l.claim(10,7,JobKind::Spy,Some(80),Some((30,30)),(2,2));
        let job=l.get(7).unwrap();
        let end=JobEnd{actor:7,job,reason:EndReason::Unconfirmed};
        assert!(!end.needs_replan());
        assert_ne!(end.reason,EndReason::EffectObserved);
        assert!(!JobEnd{reason:EndReason::ScopeReleased,..end}.needs_replan());
        assert!(JobEnd{reason:EndReason::NoProgress,..end}.needs_replan());
    }

    #[test]
    fn ap006_counter_progress_belongs_to_each_actual_shooter(){
        let mut tasks=TaskLedger::new();
        tasks.counter_claim(0,7,9,(20,20),(10,20),Some(500));
        tasks.counter_claim(0,8,9,(20,20),(10,21),Some(500));
        let a=tasks.jobs.get_mut(&7).unwrap();
        assert!(!a.observe_counter_fire(0,Some(10),Some(5),true));
        assert!(a.observe_counter_fire(400,Some(11),Some(4),true));
        assert!(!a.stale(450));
        let b=tasks.jobs.get_mut(&8).unwrap();
        assert!(!b.observe_counter_fire(0,Some(10),Some(5),true));
        b.target_hp=Some(100); // damage from another actor
        assert!(!b.observe_counter_fire(449,Some(11),Some(4),false));
        assert!(b.stale(450));
    }

    #[test]
    fn u11_specialist_progress_survives_long_travel_but_not_oscillation() {
        let mut tasks=TaskLedger::new();
        tasks.claim(10,8,JobKind::Engineer,Some(20),Some((40,40)),(2,2));
        let job=tasks.jobs.get_mut(&8).unwrap();
        // Simulate sustained progress beyond the old absolute deadline.
        assert!(job.observe_progress(3609,(20,20)));
        assert!(!job.stale(3610));
        assert!(!job.observe_progress(3900,(19,20)));
        assert!(!job.observe_progress(4000,(20,20)));
        assert!(job.stale(4059));
    }

    #[test]
    fn u16_bridge_and_disarm_are_distinct_native_tasks(){
        let mut tasks=TaskLedger::new();
        tasks.claim(10,8,JobKind::Bridge,Some(20),Some((40,40)),(2,2));
        assert!(tasks.permits(8,Some(TrackedKind::Capture),Goal::Capture{target:20}));
        assert!(!tasks.permits(8,Some(TrackedKind::Capture),Goal::Capture{target:21}));
        assert!(!tasks.permits(8,Some(TrackedKind::Attack),Goal::Attack{target:20}));
        assert!(tasks.reserved(JobKind::Bridge,20,9));
        tasks.release(8);
        tasks.claim(20,8,JobKind::Disarm,Some(21),Some((4,4)),(2,2));
        assert!(tasks.permits(8,Some(TrackedKind::Attack),Goal::Attack{target:21}));
        assert!(!tasks.permits(8,Some(TrackedKind::Attack),Goal::Attack{target:22}));
        assert!(!tasks.permits(8,Some(TrackedKind::Capture),Goal::Capture{target:21}));
        assert!(tasks.permits(8,Some(TrackedKind::Avoid),Goal::Move{cell:(1,1)}));
    }

    #[test]
    fn u15_counter_owns_only_its_controller_and_post() {
        let mut tasks=TaskLedger::new();
        tasks.counter_claim(10,8,20,(40,40),(2,2),Some(100));
        assert!(tasks.permits(8,Some(TrackedKind::Engage),Goal::Attack{target:20}));
        assert!(!tasks.permits(8,Some(TrackedKind::Attack),Goal::Attack{target:21}));
        assert!(!tasks.permits(8,Some(TrackedKind::AttackMove),Goal::AttackMove{cell:(40,40)}));
        assert!(tasks.permits(8,Some(TrackedKind::Dodge),Goal::Move{cell:(3,3)}));
        tasks.counter_post(8,20,(41,40),(2,2));
        tasks.counter_claim(400,8,20,(41,40),(2,2),Some(100));
        assert_eq!(tasks.get(8).unwrap().assigned_at,10);
        assert!(tasks.get(8).unwrap().stale(460));
    }

    #[test]
    fn u11_bunker_reservation_is_not_an_infantry_capture_or_combat_job() {
        let mut tasks=TaskLedger::new();
        tasks.claim(10,8,JobKind::Bunker,Some(20),Some((40,40)),(2,2));
        assert!(tasks.permits(8,Some(TrackedKind::Enter),Goal::Enter{target:20}));
        assert!(!tasks.permits(8,Some(TrackedKind::Capture),Goal::Capture{target:20}));
        assert!(!tasks.permits(8,Some(TrackedKind::Attack),Goal::Attack{target:30}));
        assert!(tasks.permits(8,Some(TrackedKind::Dodge),Goal::Move{cell:(3,3)}));
    }

    #[test]
    fn v84_crate_trip_does_not_expire_at_six_hundred_or_renew_on_oscillation() {
        let mut tasks=TaskLedger::new();
        tasks.claim(0,8,JobKind::Crate,None,Some((100,20)),(10,20));
        let job=tasks.jobs.get_mut(&8).unwrap();
        assert_eq!(job.crate_until,Some(crate_trip_frames((10,20),(100,20))));
        assert!(job.observe_progress(500,(30,20)));
        assert!(!job.observe_progress(590,(29,20)));
        assert!(!job.observe_progress(600,(30,20)));
        assert!(!job.stale(600));
        assert!(job.stale(740));
        assert!(job.observe_progress(1679,(99,20)));
        assert!(job.stale(1680));
        assert_eq!(crate_trip_frames((0,0),(200,200)),CRATE_MAX_TRIP_FRAMES);
    }

    #[test]
    fn crate_goal_is_exclusive_except_for_a_short_emergency_step() {
        let mut tasks = TaskLedger::new();
        tasks.claim(20, 8, JobKind::Crate, None, Some((40, 40)), (8, 8));
        assert!(tasks.permits(8, Some(TrackedKind::Move), Goal::Move { cell: (40, 40) }));
        assert!(!tasks.permits(8, Some(TrackedKind::AttackMove),
            Goal::AttackMove { cell: (45, 45) }));
        assert!(!tasks.permits(8, Some(TrackedKind::Move), Goal::Move { cell: (5, 5) }));
        assert!(tasks.permits(8, Some(TrackedKind::Dodge), Goal::Move { cell: (9, 9) }));
        tasks.release(8);
        assert!(tasks.permits(8, Some(TrackedKind::AttackMove),
            Goal::AttackMove { cell: (45, 45) }));
    }

    #[test]
    fn grinder_trip_reserves_the_controlled_unit_but_allows_emergency_dodge() {
        let mut tasks = TaskLedger::new();
        tasks.claim(100, 12, JobKind::Recycle, Some(700), Some((18, 18)), (4, 4));
        assert!(tasks.permits(12, Some(TrackedKind::Enter), Goal::Grind { target: 700 }));
        assert!(!tasks.permits(12, Some(TrackedKind::AttackMove),
            Goal::AttackMove { cell: (25, 25) }));
        assert!(!tasks.permits(12, Some(TrackedKind::Enter), Goal::Grind { target: 701 }));
        assert!(!tasks.permits(12, Some(TrackedKind::Enter), Goal::Enter { target: 700 }));
        assert!(tasks.permits(12, Some(TrackedKind::Dodge),
            Goal::Move { cell: (5, 5) }));
        tasks.release(12);
        assert!(tasks.permits(12, Some(TrackedKind::Guard), Goal::Guard));
    }

    #[test]
    fn ap020_p3_asset_deploy_requires_a_unique_new_yard(){
        let before=BTreeSet::from([11,12]);
        assert_eq!(unique_new_yard(&before,[11,12].into_iter()),None);
        assert_eq!(unique_new_yard(&before,[11,13].into_iter()),Some(13));
        assert_eq!(unique_new_yard(&before,[11,13,14].into_iter()),None);
        assert_eq!(unique_new_yard(&before,std::iter::empty()),None);
    }

    #[test]
    fn ap020_p3_ferry_transfer_rolls_back_exact_engineer_job(){
        let mut l=TaskLedger::with_target_index(Some(true));
        l.claim(10,7,JobKind::Engineer,Some(80),Some((30,30)),(2,2));
        let original=l.get(7).unwrap();
        assert!(!l.yield_engineer_to_ferry(20,7,81,9));
        assert!(l.yield_engineer_to_ferry(20,7,80,9));
        assert!(l.get(7).is_none());
        assert!(!l.yield_engineer_to_ferry(20,7,80,10));
        assert!(!l.settle_request(19,7,Goal::Enter{target:9},true));
        assert!(!l.settle_request(20,7,Goal::Enter{target:10},true));
        assert!(l.settle_request(20,7,Goal::Enter{target:9},false));
        let restored=l.get(7).unwrap();
        assert_eq!(restored.target,original.target);
        assert_eq!(restored.assigned_at,original.assigned_at);
        assert_eq!(restored.last_progress,original.last_progress);
        assert_eq!(restored.phase,original.phase);
        assert_target_projection(&l);
        assert!(l.yield_engineer_to_ferry(30,7,80,9));
        assert!(l.settle_request(30,7,Goal::Enter{target:9},true));
        assert!(l.get(7).is_none());
        assert_target_projection(&l);
    }

    #[test]
    fn ap020_p3_ferry_scope_release_cannot_restore_old_job(){
        let mut l=TaskLedger::new();
        l.claim(10,7,JobKind::Engineer,Some(80),Some((30,30)),(2,2));
        assert!(l.yield_engineer_to_ferry(20,7,80,9));
        l.release(7);
        assert!(!l.settle_request(20,7,Goal::Enter{target:9},false));
        assert!(l.get(7).is_none());
        l.claim(30,7,JobKind::Bridge,Some(80),Some((30,30)),(2,2));
        assert!(!l.yield_engineer_to_ferry(40,7,80,9));
    }

    #[test]
    fn ap020_p3_asset_witness_matches_exact_request_and_expires(){
        let mut l=TaskLedger::new();
        let ty=InternedId::from_index(1);
        let actor=17;
        l.yard_site(10,actor,(30,30),(30,30));
        l.yard_type(actor,ty);
        l.yard_requested(20,actor);
        l.yard_witnesses.insert(actor,YardWitness{
            task: l.jobs[&actor].id, queued: false,
            at:20,site:(30,30),expected:ty,attempt:None});
        let matches=|l:&TaskLedger,now:u64|yard_witness_matches(
            l.jobs.get(&actor).unwrap(),l.yard_witnesses.get(&actor).unwrap(),now);
        assert!(!matches(&l,20));
        assert!(!matches(&l,21), "a proposed deployment is not a queued witness");
        l.yard_queue_admitted(20, actor);
        assert!(matches(&l,21));
        assert!(matches(&l,169));
        assert!(!matches(&l,170));
        assert!(l.settle_request(20,actor,Goal::Deploy,false));
        assert!(!l.yard_witnesses.contains_key(&actor));
        l.yard_requested(25,actor);
        l.yard_witnesses.insert(actor,YardWitness{
            task: l.jobs[&actor].id, queued: false,
            at:25,site:(30,30),expected:ty,attempt:None});
        l.yard_queue_admitted(25, actor);
        assert!(l.settle_request(25,actor,Goal::Deploy,true));
        assert!(matches(&l,26));
        l.yard_site(30,actor,(40,40),(31,31));
        assert!(!l.yard_witnesses.contains_key(&actor));
    }

    #[test]
    fn u19_new_yard_plot_cannot_inherit_an_old_deployment_receipt(){
        let mut ledger=TaskLedger::new();
        ledger.yard_site(10,1,(30,30),(5,5));
        ledger.yard_requested(20,1);
        assert!(ledger.yard_result_pending(21,1,Some(20)));
        ledger.yard_site(30,1,(40,40),(20,20));
        assert!(!ledger.yard_result_pending(31,1,Some(20)));
        assert_eq!(ledger.get(1).unwrap().last_cell,(20,20));
    }

    #[test]
    fn specialist_claim_survives_repeat_order_and_yard_has_multiple_steps() {
        let mut tasks = TaskLedger::new();
        tasks.claim(0, 12, JobKind::Engineer, Some(500), Some((40, 40)), (0, 0));
        tasks.claim(75, 12, JobKind::Engineer, Some(500), Some((40, 40)), (0, 0));
        assert_eq!(tasks.get(12).expect("engineer job").assigned_at, 0);
        assert!(!tasks.permits(12, Some(TrackedKind::Capture), Goal::Capture { target: 501 }));
        assert!(tasks.permits(12, Some(TrackedKind::Capture), Goal::Capture { target: 500 }));
        tasks.yard_site(100, 17, (30, 30), (5, 5));
        assert!(tasks.permits(17, None, Goal::Move { cell: (30, 30) }));
        assert!(tasks.permits(17, None, Goal::Deploy));
        assert!(!tasks.permits(17, None, Goal::AttackMove { cell: (30, 30) }));
    }

    #[test]
    fn u17_arrival_is_not_a_deployment_submission() {
        let mut tasks=TaskLedger::new();
        tasks.yard_site(100,17,(30,30),(30,30));
        tasks.jobs.get_mut(&17).unwrap().phase=Phase::AwaitingResult;
        assert!(!tasks.yard_result_pending(101,17,None));
        tasks.yard_requested(120,17);
        assert!(!tasks.yard_result_pending(121,17,Some(100)));
        assert!(tasks.yard_result_pending(121,17,Some(120)));
        assert!(!tasks.yard_result_pending(270,17,Some(120)));
    }

    #[test]
    fn rejection_releases_only_after_bounded_real_failures() {
        let mut tasks = TaskLedger::new();
        tasks.claim(0, 9, JobKind::Garrison, Some(80), Some((10, 10)), (2, 2));
        for _ in 0..2 { assert!(tasks.refused(9, Goal::Capture { target: 80 }).is_none()); }
        assert!(tasks.active(9, JobKind::Garrison));
        assert!(tasks.refused(9, Goal::Capture { target: 80 }).is_some());
        assert!(!tasks.active(9, JobKind::Garrison));
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod u25_receipts {
    use super::*;

    #[test]
    fn unsubmitted_replacement_restores_the_original_job_and_progress(){
        let mut l=TaskLedger::new();
        l.claim(10,7,JobKind::Engineer,Some(80),Some((30,30)),(2,2));
        l.jobs.get_mut(&7).unwrap().observe_progress(50,(10,10));
        let next=Goal::Capture{target:81};
        l.claim_requested(60,7,JobKind::Engineer,Some(81),Some((40,40)),(10,10),next);
        assert_eq!(l.get(7).unwrap().target,Some(81));
        assert!(l.settle_request(60,7,next,false));
        let j=l.get(7).unwrap();
        assert_eq!(j.target,Some(80));
        assert_eq!(j.assigned_at,10);
        assert_eq!(j.last_progress,50);
        assert_eq!(j.last_cell,(10,10));
    }

    #[test]
    fn rejected_new_job_and_existing_observed_job_are_distinct(){
        let mut l=TaskLedger::new();
        let g=Goal::Capture{target:80};
        l.claim_requested(10,7,JobKind::Engineer,Some(80),Some((30,30)),(2,2),g);
        l.discard_unsubmitted(10,7,g);
        assert!(l.get(7).is_none());
        l.claim(10,7,JobKind::Engineer,Some(80),Some((30,30)),(2,2));
        l.discard_unsubmitted(10,7,g);
        assert!(l.active(7,JobKind::Engineer));
    }

    #[test]
    fn proposed_counter_post_does_not_replace_native_post_on_rejection(){
        let mut l=TaskLedger::new();
        l.counter_claim(10,7,80,(12,12),(2,2),Some(300));
        let g=Goal::Move{cell:(18,18)};
        l.begin_request(15,7,g);
        l.counter_post(7,80,(18,18),(4,4));
        assert!(l.permits(7,Some(TrackedKind::Move),g));
        l.discard_unsubmitted(15,7,g);
        assert_eq!(l.get(7).unwrap().cell,Some((12,12)));
        assert_eq!(l.get(7).unwrap().last_cell,(2,2));
    }

    #[test]
    fn deploy_wait_does_not_become_a_native_result_receipt(){
        let mut l=TaskLedger::new();
        l.yard_site(10,7,(30,30),(30,30));
        l.yard_requested(20,7);
        assert!(l.yard_result_pending(21,7,Some(20)));
        assert!(l.settle_request(20,7,Goal::Deploy,false));
        assert!(!l.yard_result_pending(21,7,Some(20)));
        assert_eq!(l.get(7).unwrap().phase,Phase::Traveling);
        l.yard_requested(22,7);
        l.yard_site(23,7,(40,40),(30,30));
        assert!(!l.settle_request(22,7,Goal::Deploy,false));
        assert_eq!(l.get(7).unwrap().cell,Some((40,40)));
    }

    #[test]
    fn ap021_persistent_task_identity_survives_refresh_and_rollback_not_reacquisition() {
        let mut ledger = TaskLedger::new();
        ledger.claim(10, 7, JobKind::Engineer, Some(80), Some((30, 30)), (2, 2));
        let old = ledger.get(7).unwrap().id;
        ledger.claim(11, 7, JobKind::Engineer, Some(80), Some((30, 30)), (3, 3));
        assert_eq!(ledger.get(7).unwrap().id, old);
        let goal = Goal::Capture { target: 81 };
        ledger.claim_requested(12, 7, JobKind::Engineer, Some(81), Some((40, 40)), (3, 3), goal);
        let proposal = ledger.get(7).unwrap().id;
        assert_ne!(proposal, old);
        assert!(ledger.settle_request(12, 7, goal, false));
        assert_eq!(ledger.get(7).unwrap().id, old);
        ledger.release(7);
        ledger.claim(13, 7, JobKind::Engineer, Some(80), Some((30, 30)), (3, 3));
        assert!(ledger.get(7).unwrap().id > proposal);
        assert!(!ledger.settle_request(12, 7, goal, false));
    }

    #[test]
    fn owner_release_prevents_any_late_job_restoration(){
        let mut l=TaskLedger::new();
        l.claim(10,7,JobKind::Engineer,Some(80),Some((30,30)),(2,2));
        let g=Goal::Capture{target:81};
        l.claim_requested(11,7,JobKind::Engineer,Some(81),Some((40,40)),(2,2),g);
        l.release(7);
        assert!(!l.settle_request(11,7,g,false));
        assert!(l.get(7).is_none());
    }

    #[test]
    fn final_filter_only_removes_the_exact_unsent_job(){
        let mut l=TaskLedger::new();
        let a=Goal::Capture{target:80};
        let b=Goal::Capture{target:81};
        l.claim_requested(20,7,JobKind::Engineer,Some(80),Some((30,30)),(2,2),a);
        l.claim_requested(20,8,JobKind::Engineer,Some(81),Some((40,40)),(2,2),b);
        let orders=[crate::sim::control::intent::Order{actor:8,goal:b}];
        assert_eq!(l.reconcile_requests(20,&orders),vec![(7,a)]);
        assert!(l.get(7).is_none());
        assert!(l.settle_request(20,8,b,true));
        assert_eq!(l.get(8).unwrap().target,Some(81));
    }
}
