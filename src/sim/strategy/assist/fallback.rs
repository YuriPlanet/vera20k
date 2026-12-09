//! One-frame, bounded fallback for ordinary *ready-to-fire* attacks.
//!
//! L3 still owns target evaluation, L2 still owns command admission, and L1
//! still owns execution. A rejected winner must not silently revive an
//! engineer trip, retreat, assault charge or a chase into hostile territory.
//! These are only explicit alternatives from ordinary/local-contact passes.

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::ruleset::RuleSet;
use crate::sim::control::Goal;
use crate::sim::control::brain::{BackupAttack, Outbox, ProposalOwner};
use crate::sim::control::observation::{Engage, EnemyEntity, Observation};

use super::{AssistBrain, advanced, factory_handoff, orders, safety, super_ops, tactics};
use super::tracked::TrackedKind;

const MAX_ACTORS_REVIEWED: usize = 32;
const MAX_RECOVERED: usize = 8;

/// A short-lived audit of fallback *proposals*, not another combat owner.
/// L2 returns one of these distinct outcomes synchronously after think().
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) enum ReceiptKind { Queued, Standing, Deferred, Refused, Suppressed }

impl ReceiptKind {
    fn label(self)->&'static str { match self {
        Self::Queued=>"queued",Self::Standing=>"standing",
        Self::Deferred=>"deferred",Self::Refused=>"refused",
        Self::Suppressed=>"suppressed",
    }}
    fn index(self)->usize {match self {
        Self::Queued=>0,Self::Standing=>1,Self::Deferred=>2,
        Self::Refused=>3,Self::Suppressed=>4,
    }}
}

#[derive(Debug,Default)]
pub(super) struct ReceiptLedger {
    pending:BTreeMap<u64,(u64,BackupAttack)>,
    counts:[u64;5],
    no_receipt:u64,
}

impl ReceiptLedger {
    pub(super) fn begin_frame(&mut self,now:u64) {
        let before=self.pending.len();
        self.pending.retain(|_,(at,_)|*at>=now);
        self.no_receipt=self.no_receipt.saturating_add(
            (before-self.pending.len()) as u64);
        if now%600==0 {
            log::info!("auto play: rc12_r6_fallback_receipts tick={now} queued={} standing={} deferred={} refused={} scope_suppressed={} no_receipt={}",
                self.counts[0],self.counts[1],self.counts[2],
                self.counts[3],self.counts[4],self.no_receipt);
            self.counts=[0;5];self.no_receipt=0;
        }
    }
    fn propose(&mut self,now:u64,actor:u64,alternative:BackupAttack) {
        self.pending.insert(actor,(now,alternative));
    }
    pub(super) fn observe(&mut self,now:u64,received:&[(u64,Goal)],kind:ReceiptKind) {
        for &(actor,goal) in received {
            let Some((at,backup))=self.pending.get(&actor).copied() else {continue;};
            if at!=now || !matches!(goal,Goal::Attack{target} if target==backup.target) {continue;}
            self.pending.remove(&actor);
            self.counts[kind.index()]=self.counts[kind.index()].saturating_add(1);
            log::debug!("auto play: rc12_r6_fallback_receipt tick={now} actor={actor} target={} source={} status={}",
                backup.target,backup.source,kind.label());
        }
    }
}

/// A fallback can only follow a disappeared Attack winner, never a valid
/// safety replacement, a native manoeuvre or a standalone specialist order.
fn can_replace_vetoed_attack(previous:Option<Goal>,occupied:bool,target:u64)->bool {
    !occupied && matches!(previous,Some(Goal::Attack{target:old}) if old!=target)
}

fn ready_safe_backup(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    actor:u64,target:u64,visible:&[EnemyEntity])->bool {
    let Some(unit)=brain.census.unit(actor)else{return false;};
    let now=obs.tick();
    if !brain.census.main_available(unit) || unit.in_service()
        || unit.traits.suicide || unit.traits.irreplaceable
        || unit.traits.engineer || unit.traits.spy || unit.traits.captures
        || brain.tracked.held(now,actor)
        || brain.tracked.tasks.get(actor).is_some()
        || brain.safety.reserved(rules,obs,unit)
        || brain.joint_ops.reserves(actor)
        || brain.asset_ops.has_muster(actor)
        || brain.specialist_waypoints.contains_key(&actor)
        || brain.crate_claims.contains_key(&actor)
        || brain.crate_returns.contains_key(&actor)
        || super_ops::transitioning(brain,obs,actor)
        || obs.owned_by_hand(actor)
        || obs.out_of_ammo(actor)
        || obs.own_factory_handoff(rules,actor).is_some()
    {return false;}
    // Never retarget a current useful native shot just because another
    // layer's same-frame winner was withdrawn.
    if obs.attack_target(actor).is_some_and(|old|
        obs.engage(rules,actor,old)==Engage::Ready && obs.can_hurt(rules,actor,old))
    {return false;}
    let Some(enemy)=visible.iter().find(|e|e.entity_id==target).copied()
        else{return false;};
    if !obs.is_hostile(target) || obs.visible_enemy_invulnerable(target)
        || obs.engage(rules,actor,target)!=Engage::Ready
        || !obs.can_contribute_attack(rules,actor,target)
        || !obs.can_hurt(rules,actor,target)
        || !orders::admits(rules,obs,actor,&Goal::Attack{target})
        || orders::active_capture_prize(brain,rules,obs,enemy)
        || orders::protected_neutral(rules,obs,target)
        || advanced::protect_controlled_friend(brain,rules,obs,actor,target)
        || tactics::unfavourable_direct_trade(rules,obs,actor,target)
    {return false;}
    // The general capture-prize review includes splash effects. A fallback
    // is not a license to evade that review: conservatively decline any shot
    // near a live prize instead of guessing an unmodelled warhead radius.
    if visible.iter().any(|e|super::advance::cell_distance(e.cell,enemy.cell)<=16
        && orders::active_capture_prize(brain,rules,obs,*e))
    {return false;}
    // Normally the existing safety director decides whether to enter gun
    // envelopes. A fallback only fires *from here*. Permit a supported,
    // currently ready battery contact, never a speculative approach.
    if !brain.safety.known_control_leg(rules,obs,actor,unit.cell,unit.cell,false){return false;}
    if !safety::safe_attack_leg(rules,obs,unit,unit.cell,visible)
        && !safety::ready_battery_contact(rules,obs,unit,
            brain.census.units.iter(),Goal::Attack{target})
    {return false;}
    true
}

/// The only second-chance insertion point, after all strategic and safety
/// reviewers have had their say but before Tracker reconciliation and L2.
/// All denied candidates disappear with this frame's Outbox.
pub(super) fn restore(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&mut Outbox,pre_review:&BTreeMap<u64,Goal>) {
    if !obs.forces_enabled() || out.backup_attacks.is_empty(){return;}
    let mut occupied:BTreeSet<u64>=out.orders.iter().map(|o|o.actor).collect();
    occupied.extend(out.attachments.iter().map(|a|a.actor));
    occupied.extend(out.commands.iter().filter_map(factory_handoff::command_actor));
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut examined=0usize;
    let mut recovered=0usize;
    // Snapshot at most 32 bounded entries before mutating the Outbox via
    // issue_tracked. Borrowing the candidate map while writing orders would
    // conflict; scanning more is unnecessary once the review cap is reached.
    let proposals:Vec<_>=out.backup_attacks.iter().take(MAX_ACTORS_REVIEWED)
        .map(|(&actor,candidates)|(actor,candidates.clone())).collect();
    for (actor,candidates) in proposals {
        if recovered>=MAX_RECOVERED {break;}
        examined+=1;
        for candidate in candidates {
            if !can_replace_vetoed_attack(pre_review.get(&actor).copied(),
                occupied.contains(&actor),candidate.target) {continue;}
            if !ready_safe_backup(brain,rules,obs,actor,candidate.target,&visible) {continue;}
            // Do not bypass the same provisional Tracker journal that all
            // other native requests use: a Deferred/Refused gate must restore
            // the previous owner, and Queued/Standing settles this exact ask.
            if !orders::issue_tracked(&mut brain.tracked,brain.trace,out,
                rules,obs,actor,TrackedKind::Engage,Some(candidate.target),None,
                Goal::Attack{target:candidate.target}) {continue;}
            if !out.claim_winner(actor,Goal::Attack{target:candidate.target},
                ProposalOwner::Fallback) {continue;}
            brain.tracked.tag_pending_owner(obs.tick(),actor,
                Goal::Attack{target:candidate.target},ProposalOwner::Fallback);
            brain.fallback_receipts.propose(obs.tick(),actor,candidate);
            occupied.insert(actor);
            recovered+=1;
            log::debug!("auto play: rc12_r6_backup_proposed tick={} actor={} target={} source={} reason=earlier-winner-vetoed",
                obs.tick(),actor,candidate.target,candidate.source);
            break;
        }
    }
    if obs.tick()%600==0 && examined>0 {
        log::info!("auto play: rc12_r6_backup_review tick={} reviewed={} recovered={}",
            obs.tick(),examined,recovered);
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::control::intent::Order;

    #[test]
    fn only_a_vetoed_attack_can_recover_a_distinct_ready_alternative(){
        assert!(can_replace_vetoed_attack(Some(Goal::Attack{target:7}),false,8));
        assert!(!can_replace_vetoed_attack(Some(Goal::Attack{target:7}),false,7));
        assert!(!can_replace_vetoed_attack(Some(Goal::AttackMove{cell:(7,7)}),false,8));
        assert!(!can_replace_vetoed_attack(Some(Goal::Capture{target:7}),false,8));
        assert!(!can_replace_vetoed_attack(None,false,8));
    }

    #[test]
    fn fallback_receipt_ledger_only_settles_the_exact_native_goal(){
        let mut ledger=ReceiptLedger::default();
        ledger.propose(100,7,BackupAttack{target:9,source:"local"});
        ledger.observe(100,&[(7,Goal::Attack{target:10})],ReceiptKind::Queued);
        assert_eq!(ledger.pending.len(),1);
        ledger.observe(100,&[(7,Goal::Attack{target:9})],ReceiptKind::Deferred);
        assert_eq!(ledger.pending.len(),0);
        assert_eq!(ledger.counts,[0,0,1,0,0]);
        ledger.propose(101,7,BackupAttack{target:11,source:"front"});
        ledger.observe(101,&[(7,Goal::Attack{target:11})],ReceiptKind::Queued);
        assert_eq!(ledger.counts,[1,0,1,0,0]);
    }

    #[test]
    fn stale_unconfirmed_fallback_never_impersonates_a_later_receipt(){
        let mut ledger=ReceiptLedger::default();
        ledger.propose(100,7,BackupAttack{target:9,source:"local"});
        ledger.begin_frame(101);
        assert!(ledger.pending.is_empty());
        ledger.observe(101,&[(7,Goal::Attack{target:9})],ReceiptKind::Queued);
        assert_eq!(ledger.counts,[0;5]);
        assert_eq!(ledger.no_receipt,1);
    }

    #[test]
    fn emergency_replacement_or_higher_priority_order_forbids_replay(){
        assert!(!can_replace_vetoed_attack(Some(Goal::Attack{target:7}),true,8));
        // The existing L2 request remains authoritative. A fallback never
        // inserts a second order for an already assigned actor.
        let mut out=Outbox::default();
        out.offer_backup_attack(20,8,"ordinary-front");
        out.orders.push(Order{actor:20,goal:Goal::Move{cell:(4,4)}});
        let occupied=out.orders.iter().any(|o|o.actor==20);
        assert!(!can_replace_vetoed_attack(Some(Goal::Attack{target:7}),occupied,8));
    }
}
