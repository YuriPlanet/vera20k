//! Persistent strategic commitments. This book owns evidence and scheduling,
//! not money, native production lines, actor commands or a second allocator.
use std::collections::BTreeSet;
use crate::rules::ruleset::RuleSet;
use crate::sim::{command::Command, command_feedback::{Admission, AttemptId, Execution, ExecutionStatus},
    control::observation::Observation, intern::InternedId, production::ProductionCategory};
use super::{AssistBrain, expand};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose { RestoreConstruction, RestoreIncome, ProtectCore, CrossRegion }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RecoveryPath { ObservedMaker, Purchase, CaptureOrObserve, Rebuild, Defend }

#[derive(Debug)]
struct Goal {
    id: u64,
    purpose: Purpose,
    target: Option<u64>,
    since: u64,
    path: RecoveryPath,
}

#[derive(Debug)]
pub(super) struct DeliveryProgress {
    requested: usize,
    held: BTreeSet<u64>,
    delivered: BTreeSet<u64>,
}
impl DeliveryProgress {
    pub(super) fn new(requested: usize) -> Self {
        Self { requested, held: BTreeSet::new(), delivered: BTreeSet::new() }
    }
    pub(super) fn remaining(&self) -> usize { self.requested.saturating_sub(self.delivered.len()) }
    pub(super) fn delivered(&self) -> usize { self.delivered.len() }
    pub(super) fn observe_holder(&mut self, actor: u64) -> bool {
        if self.held.len() >= self.remaining() || self.delivered.contains(&actor) { return false; }
        self.held.insert(actor)
    }
    pub(super) fn lose_holder(&mut self, actor: u64) { self.held.remove(&actor); }
    pub(super) fn observe_delivery(&mut self, actor: u64) -> bool {
        self.held.remove(&actor) && self.delivered.insert(actor)
    }
}

#[derive(Debug)]
struct Pending {
    at: u64,
    type_id: InternedId,
    category: ProductionCategory,
    attempt: Option<AttemptId>,
    product: Option<u64>,
}
#[derive(Debug)]
struct Batch {
    goal: Goal,
    progress: DeliveryProgress,
    pending: Option<Pending>,
    review_after: u64,
}

#[derive(Debug, Default)]
pub(super) struct Director {
    next_id: u64,
    recovery: [Option<Goal>; 3],
    cross: Option<Batch>,
    support_after: u64,
    backup: Option<Pending>,
    recovery_review_after: u64,
    capture_review_after: u64,
    last_maker_present: bool,
}

fn open(next: &mut u64, purpose: Purpose, target: Option<u64>, now: u64, path: RecoveryPath) -> Goal {
    *next = next.saturating_add(1);
    let id = *next;
    log::info!("auto play: skylyn_operation tick={now} id={id} purpose={purpose:?} target={target:?} state=open path={path:?}");
    Goal { id, purpose, target, since: now, path }
}
fn close(goal: Goal, now: u64, state: &str) {
    log::info!("auto play: skylyn_operation tick={now} id={} purpose={:?} target={:?} state={state} age={}",
        goal.id, goal.purpose, goal.target, now.saturating_sub(goal.since));
}

impl Director {
    fn recovery_goal(&mut self, index: usize, purpose: Purpose, path: Option<RecoveryPath>, now: u64, allowed: bool) {
        let slot = &mut self.recovery[index];
        if !allowed || path.is_none() {
            if let Some(goal) = slot.take() { close(goal, now, if allowed { "no_longer_required" } else { "withdrawn" }); }
        } else if let Some(path) = path {
            if let Some(goal) = slot {
                if goal.path != path {
                    log::info!("auto play: skylyn_operation tick={now} id={} purpose={purpose:?} state=replanned path={path:?}",goal.id);
                    goal.path = path;
                }
            } else { *slot = Some(open(&mut self.next_id, purpose, None, now, path)); }
        }
    }

    pub(super) fn scope_changed(&mut self, now: u64, production: bool, forces: bool) {
        if !production || !forces { self.sync_cross(None, now); self.backup=None; }
        if !production && !forces {
            for goal in &mut self.recovery {
                if let Some(goal) = goal.take() { close(goal, now, "withdrawn"); }
            }
        }
    }
    pub(super) fn sync_cross(&mut self, target: Option<u64>, now: u64) {
        if self.cross.as_ref().is_some_and(|batch| batch.goal.target != target) {
            if let Some(batch) = self.cross.take() { close(batch.goal, now, "withdrawn"); }
        }
        if let Some(target) = target {
            if self.cross.as_ref().is_some_and(|b| b.progress.remaining() == 0 && now >= b.review_after) {
                if let Some(batch) = self.cross.take() { close(batch.goal, now, "delivered"); }
            }
            if self.cross.is_none() {
                self.cross = Some(Batch {
                    goal: open(&mut self.next_id, Purpose::CrossRegion, Some(target), now, RecoveryPath::Purchase),
                    progress: DeliveryProgress::new(2), pending: None, review_after: now,
                });
            }
        }
    }
    pub(super) fn cross_due(&mut self, now: u64) -> bool {
        let Some(batch) = &mut self.cross else { return false; };
        if batch.pending.is_some() || batch.progress.remaining() == 0 || now < batch.review_after { return false; }
        batch.review_after = now.saturating_add(120);
        true
    }
    pub(super) fn propose(&mut self, now: u64, category: ProductionCategory, type_id: InternedId) {
        if let Some(batch) = &mut self.cross {
            if batch.pending.is_none() && batch.progress.remaining() > 0 {
                batch.pending = Some(Pending { at: now, type_id, category, attempt: None, product: None });
            }
        }
    }
    pub(super) fn reserve_backup(&mut self,now:u64,type_id:InternedId) {
        self.backup=Some(Pending{at:now,type_id,category:ProductionCategory::Vehicle,attempt:None,product:None});
    }
    pub(super) fn release_actor(&mut self,actor:u64) {
        if self.backup_actor(actor) {self.backup=None;}
    }
    pub(super) fn backup_pending(&self)->bool { self.backup.is_some() }
    pub(super) fn backup_actor(&self,actor:u64)->bool {
        self.backup.as_ref().is_some_and(|p|p.product==Some(actor))
    }
    pub(super) fn admitted(&mut self, receipt: &Admission) {
        if let Some(p)=&mut self.backup {
            if p.at==receipt.attempt.issued_at && matches!(receipt.command,
                Command::QueueProduction{type_id} if type_id==p.type_id) {p.attempt=Some(receipt.attempt.id);}
        }
        let Some(batch) = &mut self.cross else { return; };
        let Some(p) = &mut batch.pending else { return; };
        if p.at == receipt.attempt.issued_at && matches!(receipt.command,
            Command::QueueProduction { type_id } if type_id == p.type_id) {
            p.attempt = Some(receipt.attempt.id);
        }
    }
    pub(super) fn executed(&mut self, receipt: &Execution) {
        if self.backup.as_ref().is_some_and(|p|p.attempt==Some(receipt.attempt.id)) {
            if receipt.status==ExecutionStatus::Applied && receipt.product.is_some() {
                if let Some(p)=&mut self.backup {p.product=receipt.product;}
                log::info!("auto play: skylyn_backup_bound tick={} product={:?}",receipt.tick,receipt.product);
            } else {self.backup=None;}
        }
        let Some(batch) = &mut self.cross else { return; };
        let Some(p) = &mut batch.pending else { return; };
        if p.attempt != Some(receipt.attempt.id) { return; }
        if receipt.status == ExecutionStatus::Applied {
            if let Some(product) = receipt.product {
                if batch.progress.observe_holder(product) { p.product = Some(product); }
            }
        }
        if p.product.is_none() {
            // Unknown or refused is not delivery. Rest; never cancel a native
            // line or refund money based on this observer.
            batch.pending = None;
            batch.review_after = receipt.tick.saturating_add(450);
            log::info!("auto play: skylyn_operation tick={} id={} state=unconfirmed status={:?}",
                receipt.tick,batch.goal.id,receipt.status);
        }
    }
    fn observe_batch(&mut self, brain_census: &super::census::Census, obs: &Observation<'_>) {
        let now = obs.tick();
        let Some(batch) = &mut self.cross else { return; };
        let Some(p) = &batch.pending else { return; };
        if let Some(actor) = p.product {
            let holder = obs.factory_line(p.category).is_some_and(|f|f.product_entity == Some(actor))
                || brain_census.factory_handoffs.contains_key(&actor);
            let delivered = !holder && brain_census.unit(actor).is_some_and(|u|
                u.type_id == p.type_id && u.controllable());
            if delivered {
                if batch.progress.observe_delivery(actor) {
                    log::info!("auto play: skylyn_operation_delivery tick={now} id={} actor={actor} delivered={} remaining={}",
                        batch.goal.id,batch.progress.delivered(),batch.progress.remaining());
                }
                batch.pending = None;
                batch.review_after = now.saturating_add(if batch.progress.remaining() == 0 { 600 } else { 120 });
            } else if !obs.owns_object(actor) || obs.owned_by_hand(actor) || now.saturating_sub(p.at) >= 3600 {
                batch.progress.lose_holder(actor);
                batch.pending = None;
                batch.review_after = now.saturating_add(450);
                log::info!("auto play: skylyn_operation tick={now} id={} state=holder_lost actor={actor}",batch.goal.id);
            }
        } else if now.saturating_sub(p.at) >= if p.attempt.is_some() { 450 } else { 90 } {
            batch.pending = None;
            batch.review_after = now.saturating_add(120);
            log::info!("auto play: skylyn_operation tick={now} id={} state=receipt_expired",batch.goal.id);
        }
    }
    pub(super) fn capture_due(&mut self, now: u64) -> bool {
        if now < self.capture_review_after { return false; }
        self.capture_review_after = now.saturating_add(30);
        true
    }
    pub(super) fn support_due(&mut self, now: u64) -> bool {
        if now < self.support_after { return false; }
        self.support_after = now.saturating_add(600);
        true
    }
}

pub(super) fn observe(brain: &mut AssistBrain, rules: &RuleSet, obs: &Observation<'_>) {
    let now = obs.tick();
    let allowed = obs.production_enabled() || obs.forces_enabled();
    let lost_yard = !brain.director.field_operation() && !expand::yard_stands(&brain.census);
    // Query only while the goal actually needs recovery. Native checks still
    // arbitrate every purchase, and another operation owns the wallet.
    let has_maker=expand::owns_yard_maker(&brain.census);
    let changed=has_maker!=brain.operations.last_maker_present;
    brain.operations.last_maker_present=has_maker;
    let yard_path = if !lost_yard { None } else if has_maker { Some(RecoveryPath::ObservedMaker) }
        else if changed || brain.operations.recovery[0].is_none() || now>=brain.operations.recovery_review_after {
            brain.operations.recovery_review_after=now.saturating_add(120);
            Some(if expand::yard_maker(rules, obs).is_some_and(|(ty,_)|
                obs.can_build(rules,ty,true)==crate::sim::production::CanBuild::Yes && obs.has_producer(rules,ty)) {
                RecoveryPath::Purchase
            } else { RecoveryPath::CaptureOrObserve })
        } else { brain.operations.recovery[0].as_ref().map(|g|g.path) };
    let income_path = brain.director.recovering_income().then_some(
        if brain.census.yards > 0 { RecoveryPath::Rebuild } else { RecoveryPath::CaptureOrObserve });
    brain.operations.recovery_goal(0,Purpose::RestoreConstruction,yard_path,now,allowed);
    brain.operations.recovery_goal(1,Purpose::RestoreIncome,income_path,now,allowed);
    brain.operations.recovery_goal(2,Purpose::ProtectCore,brain.board.core_at_risk().then_some(RecoveryPath::Defend),now,obs.forces_enabled());
    if !obs.production_enabled() || !obs.forces_enabled() || brain.board.core_at_risk()
        || brain.director.under_attack_now() || brain.director.recovering_income() {
        brain.operations.sync_cross(None,now);
    }
    brain.operations.observe_batch(&brain.census,obs);
    if brain.operations.backup.as_ref().is_some_and(|p| {
        if let Some(id)=p.product { !obs.owns_object(id) || obs.owned_by_hand(id) }
        else {now.saturating_sub(p.at)>=450}
    }) {brain.operations.backup=None;}
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn ap022_batch_distinct_delivery_and_lost_holder_conserve_quantity() {
    let mut d = DeliveryProgress::new(10);
    for id in 1..=6 {
        assert!(d.observe_holder(id));
        assert!(d.observe_delivery(id));
        assert!(!d.observe_delivery(id));
        assert!(!d.observe_holder(id));
    }
    assert_eq!(d.remaining(),4);
    assert!(d.observe_holder(7));
    d.lose_holder(7);
    assert_eq!(d.remaining(),4);
    assert_eq!(d.delivered(),6);
}

#[cfg(all(test, tests_sim_p_s))]
#[test]
fn ap022_cross_operation_target_change_retires_old_attempt() {
    let mut d=Director::default();
    d.sync_cross(Some(7),10);
    assert!(d.cross_due(10));
    let first=d.cross.as_ref().unwrap().goal.id;
    d.propose(10,ProductionCategory::Vehicle,InternedId::from_index(1));
    assert!(!d.cross_due(130));
    d.sync_cross(Some(8),130);
    assert_ne!(d.cross.as_ref().unwrap().goal.id,first);
    assert!(d.cross_due(130));
    d.scope_changed(131,false,true);
    assert!(d.cross.is_none());
}
