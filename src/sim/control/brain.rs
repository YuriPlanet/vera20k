//! The decision port: what a brain is, and the box it answers into.
//!
//! The contract is declared here, on L2's side, so the dependency arrow points
//! one way only: a brain is something L2 drives, and L2 never names a concrete
//! brain. [`crate::sim::strategy`] implements it; an external controller can
//! implement it too without touching anything else (see
//! [`super::external`]).
//!
//! A brain is **read-only over the simulation**. It sees
//! [`Observation`](super::observation::Observation), returns
//! [`Order`](super::intent::Order)s and [`Intent`](super::intent::Intent)s, and
//! writes nothing: the control layer applies what it asks for through the
//! owning modules, in one place, with one admission rule. That is what lets a
//! second brain — a script, a replay, a network — drop in without a second
//! implementation of "may I issue this".

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::ruleset::RuleSet;
use crate::sim::behavior::goal::Goal;
use crate::sim::behavior::managed::{FallbackReason, MicroKind, MicroParams};
use crate::sim::command::Command;
use crate::sim::control::intent::{AdmissionDelay, AdmissionStatus, Intent, IntentReceipt, Order, OrderReceipt, OrderStatus};
use crate::sim::control::observation::Observation;

/// A request to hand one object to a managed routine.
///
/// A brain decides *what* an object should be doing; a routine in
/// [`crate::sim::behavior::managed`] owns *how* it does it across frames (backing
/// off a reload, waiting out a patrol). The table of attached objects is L2's,
/// so a brain cannot attach one itself and asks through this box instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attachment {
    /// The object the routine takes over.
    pub actor: u64,
    pub kind: MicroKind,
    pub params: MicroParams,
    /// A cell the routine works from or towards, when one applies.
    pub post: Option<(u16, u16)>,
}

/// Everything a brain asks for in one frame.
#[derive(Debug, Default)]
pub struct Outbox {
    /// Object orders. Applied through the L1 funnel, in order.
    pub orders: Vec<Order>,
    /// House-scoped requests: production, placement, teams. Applied by the
    /// owning native module, in order.
    pub intents: Vec<Intent>,
    /// Commands named directly, for a source that is not deciding *what to do*
    /// but replaying a command stream: a script, a recorded click sequence, a
    /// test. Admission is unchanged — the domain switch, the budget and the
    /// order gate apply exactly as they do to an order — so this is a shorter
    /// path to the same door, not a second one.
    pub commands:Vec<Command>,
    /// Optional primary selection tied to a specific new queue request.
    /// L2 must not toggle a primary on behalf of a refused purchase.
    pub(crate) primary_for_queue:BTreeMap<u64,crate::sim::intern::InternedId>,
    /// Objects handed to a managed routine this frame. Consumed before the
    /// orders below, so an object a routine just took owns no second issuer.
    pub attachments: Vec<Attachment>,
    /// Destinations the map refused this frame, as `(unit, cell, frame)`.
    ///
    /// A walk the projection will not take is a fact the order gate holds and
    /// the passes cannot see: the unit is left with no mission, and every pass
    /// reads missions. The gate records it here; the obstacle pass answers it
    /// in the same frame.
    pub blocked: Vec<(u64, (u16, u16), u64)>,
    /// The strongest rank each object was asked for this frame, and where its
    /// order sits in `orders` — the arbiter's own record.
    ///
    /// Passes run in a fixed order, and before this the *last* pass to speak
    /// owned the object: a dodge followed by a march was a march, and fixing
    /// one pass's precedence left the next one's hole open. A rank is a fact
    /// about the order, not about who asked first, so the strongest ask wins
    /// wherever it appears in the frame.
    wants: BTreeMap<u64, (u8, usize)>,
    /// Explicit, bounded tactical alternatives. These are not orders, do
    /// not touch L1/L2, and cannot claim Tracker ownership before admission.
    /// Only the strategy that evaluated an alternate can register it.
    pub(crate) backup_attacks: BTreeMap<u64, Vec<BackupAttack>>,
    /// L3-only origin of the *current winning proposal*. The native order
    /// remains the same actor+Goal click. A second issuer cannot receive a
    /// positive receipt for another issuer's identical Goal.
    proposal_owners: BTreeMap<u64,(Goal,ProposalOwner)>,
    pub(crate) disengagements:BTreeMap<u64,Goal>,
    /// A reviewed simultaneous attack needs all of these members. Some
    /// may already stand on the native Attack; the others need admission.
    /// No new command/permission is created by this metadata.
    pub(crate) attack_cohorts:BTreeMap<u64,BTreeSet<u64>>,
}

/// A fully evaluated alternative from an existing tactical decision pass.
/// Kept only for this frame, and only for an immediate visible native shot.
/// L2 knows no strategy-specific rank or new task owner.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(crate) struct BackupAttack {
    pub target: u64,
    pub source: &'static str,
}

/// Restricted provenance for the two cooperative L3 clients of native L2
/// receipts. Never sent to the engine, persisted or exposed as a new issuer.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(crate) enum ProposalOwner { Joint, Fallback }

/// The rank of an order nobody ranked: the march's own. A source that does
/// not name a kind is asking for the ordinary fleet order, never for a dodge.
pub const ORDINARY_RANK: u8 = 6;

impl Outbox {
    /// Record the actual reviewed cohort before any later output changes.
    /// Board rechecks the final target and actor scope; a changed or missing
    /// necessary order fails closed. Metadata does not authorize an attack.
    pub(crate) fn require_attack_cohort(&mut self,target:u64,members:BTreeSet<u64>){
        if members.len()<2{return;}
        // A reviewer can synthesize a necessary Attack after binding the
        // forecast. Keep the membership even if no current proposal uses
        // it yet; Board acts only on a matching final request.
        self.attack_cohorts.entry(target).or_default().extend(members);
    }

    /// Ask for one object order.
    pub fn order(&mut self, actor: u64, goal: Goal) {
        self.want(actor, ORDINARY_RANK, goal);
    }

    /// Ask for one object order, saying how strong the ask is: the smaller the
    /// rank, the more the order owns the object this frame.
    ///
    /// A weaker ask for an object already owned by a stronger one is dropped,
    /// and a stronger ask replaces the one already in `orders` — resolved
    /// before the frame's orders leave, so the engine still sees one order per
    /// object and the winner is the same whichever pass asked first.
    pub fn want(&mut self, actor: u64, rank: u8, goal: Goal) -> bool {
        if self
            .wants
            .get(&actor)
            .is_some_and(|(held, _)| *held <= rank)
        {
            // The object already has an ask at least this strong: this one is
            // not sent, and `false` is what tells the caller not to remember
            // an order the object never received.
            return false;
        }
        // A stronger new ask takes over provenance even if its Goal happens
        // to be byte-for-byte identical to the displaced module's Goal.
        self.proposal_owners.remove(&actor);
        // This permission belongs to the specific winning safety decision,
        // not to an actor/Goal pair which another proposer might reuse.
        self.disengagements.remove(&actor);
        self.orders.push(Order { actor, goal });
        let index = self.orders.len() - 1;
        self.wants.insert(actor, (rank, index));
        true
    }

    /// Record who actually produced the current arbiter winner. Call only
    /// after a successful issue_tracked; a failed/losing ask has no origin.
    /// This must not insert an order or alter its rank.
    pub(crate) fn claim_winner(&mut self,actor:u64,goal:Goal,owner:ProposalOwner)->bool {
        let matched=if let Some((_,at))=self.wants.get(&actor) {
            self.orders.get(*at).is_some_and(|o|o.actor==actor&&o.goal==goal)
        }else{
            self.orders.iter().filter(|o|o.actor==actor).count()==1
                &&self.orders.iter().any(|o|o.actor==actor&&o.goal==goal)
        };
        if matched {self.proposal_owners.insert(actor,(goal,owner));}
        matched
    }

    /// Require both a still-winning native Goal and the correct L3 issuer.
    /// A same-target command from a different strategist is not our receipt.
    pub(crate) fn winner_is(&self,actor:u64,goal:Goal,owner:ProposalOwner)->bool {
        self.proposal_owners.get(&actor)==Some(&(goal,owner))
            &&self.orders.iter().filter(|o|o.actor==actor).count()==1
            &&self.orders.iter().any(|o|o.actor==actor&&o.goal==goal)
    }

    /// Final L3 reviewers run after `resolve` and can delete or replace a
    /// winning order without going back through the rank arbiter. Invalidate
    /// the old issuer on *every* deletion, even if a different reviewer later
    /// writes a byte-identical Goal for the same actor. Goal equality alone
    /// cannot prove who owns the eventual L2 receipt.
    pub(crate) fn review_retain_orders(&mut self,mut keep:impl FnMut(&Order)->bool){
        let mut erased=Vec::new();
        self.orders.retain(|order|{
            let retain=keep(order);
            if !retain{erased.push(order.actor);}
            retain
        });
        for actor in erased {
            self.proposal_owners.remove(&actor);
            self.disengagements.remove(&actor);
        }
    }

    /// Final reviewers may append an emergency/safety replacement. It is
    /// intentionally *not* a rank-based L3 want; the new reviewer did not
    /// inherit the superseded joint/fallback task's provenance.
    pub(crate) fn review_push_order(&mut self,order:Order){
        self.proposal_owners.remove(&order.actor);
        self.disengagements.remove(&order.actor);
        // A final reviewer owns one native command for an actor. A late
        // replacement must not leave an earlier Attack/Move in L2's queue,
        // where both might be admitted in the same frame.
        self.orders.retain(|old|old.actor!=order.actor);
        self.orders.push(order);
    }

    /// Preserve emergency-first order without letting any new emergency
    /// request inherit an earlier issuer's identity, including identical
    /// Attack/Stop goals from separate parts of the review pipeline.
    pub(crate) fn review_prepend_orders(&mut self,mut urgent:Vec<Order>){
        // First emergency request wins for each actor, preserving the native
        // execution order. Remove any old lower-priority native request for
        // those actors before placing the emergency block at the front.
        let mut actors=BTreeSet::new();
        urgent.retain(|order|actors.insert(order.actor));
        for actor in &actors {
            self.proposal_owners.remove(actor);
            self.disengagements.remove(actor);
        }
        self.orders.retain(|order|!actors.contains(&order.actor));
        urgent.append(&mut self.orders);
        self.orders=urgent;
    }

    /// Keep at most two *evaluated* alternative targets for a possible
    /// post-review replay. This is deliberately separate from `want`:
    /// arbitrary losers (engineer movement, retreat, specialist work) must
    /// never automatically become fallback commands.
    pub(crate) fn offer_backup_attack(&mut self,actor:u64,target:u64,
        source:&'static str) {
        let candidates=self.backup_attacks.entry(actor).or_default();
        if candidates.iter().any(|c|c.target==target){return;}
        if candidates.len()<2 { candidates.push(BackupAttack{target,source}); }
    }

    /// Whether this frame already holds an order for `actor`, at any rank.
    pub fn ordered_this_frame(&self, actor: u64) -> bool {
        self.wants.contains_key(&actor)
            ||(self.wants.is_empty()&&self.orders.iter().any(|o|o.actor==actor))
    }

    /// Ephemeral permission for a *specific* safety-selected movement to
    /// interrupt a live shot. A different winning Goal cannot inherit it.
    pub(crate) fn allow_disengagement(&mut self,actor:u64,goal:Goal){
        if matches!(goal,Goal::Move{..}){self.disengagements.insert(actor,goal);}
    }

    /// Drop the orders a stronger ask replaced, leaving one per object.
    ///
    /// Called once, after every pass has had its say and before the frame's
    /// orders are applied. The survivors keep the order they were asked in.
    /// Returns replaced asks for diagnostics. They are *not* L2 refusals:
    /// the winning ask is already in the outbox and should own the tracker.
    /// A rejected winner is reported separately after command admission.
    pub fn resolve(&mut self) -> Vec<(u64, Goal)> {
        if self.wants.is_empty() {
            return Vec::new();
        }
        let mut keep=vec![false;self.orders.len()];
        for (_,index) in self.wants.values() {
            if let Some(slot)=keep.get_mut(*index){*slot=true;}
        }
        let mut index = 0usize;
        let mut dropped = Vec::new();
        self.orders.retain(|order| {
            let held=keep[index];
            index += 1;
            if !held {
                dropped.push((order.actor, order.goal));
            }
            held
        });
        self.wants.clear();
        // Once the rank arbiter has collapsed the frame to one order per
        // actor, only that surviving native Goal may own its source token.
        // Snapshot first to keep the retain borrow separate and linear.
        let surviving:BTreeMap<_,_>=self.orders.iter()
            .map(|o|(o.actor,o.goal)).collect();
        self.proposal_owners.retain(|actor,(goal,_)|
            surviving.get(actor)==Some(goal));
        self.disengagements.retain(|actor,goal|
            surviving.get(actor)==Some(goal));
        dropped
    }

    /// Ask L2 to hand `actor` to a managed routine. The routine becomes that
    /// object's only issuer: the brain's own orders for it are dropped before
    /// admission from this frame on, and its later hand-back is logged by the
    /// control layer.
    pub fn attach(
        &mut self,
        actor: u64,
        kind: MicroKind,
        params: MicroParams,
        post: Option<(u16, u16)>,
    ) {
        self.attachments.push(Attachment {
            actor,
            kind,
            params,
            post,
        });
    }

    /// Ask for one house-scoped request.
    pub fn intent(&mut self, intent: Intent) {
        self.intents.push(intent);
    }

    /// Name one command directly, for a command-level source.
    pub fn command(&mut self, command: Command) {
        self.commands.push(command);
    }

    pub(crate) fn primary_after_queue(&mut self,entity_id:u64,type_id:crate::sim::intern::InternedId){
        self.primary_for_queue.insert(entity_id,type_id);
        self.command(Command::TogglePrimaryFactory{entity_id});
    }

    pub fn is_empty(&self) -> bool {
        self.orders.is_empty()
            && self.intents.is_empty()
            && self.commands.is_empty()
            && self.attachments.is_empty()
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    /// The frame's arbiter: the strongest ask owns the object, whoever made it
    /// and in whatever order. Two passes that disagree are a fact about their
    /// ranks, not about the order the brain happens to run them in.
    #[test]
    fn the_strongest_ask_owns_the_object() {
        let mut out = Outbox::default();
        assert!(out.want(7, 6, Goal::Move { cell: (10, 10) }));
        assert!(
            !out.want(7, 6, Goal::Move { cell: (20, 20) }),
            "an equal ask does not replace the one already sent"
        );
        assert!(
            !out.want(7, 7, Goal::Guard),
            "and a weaker one does not either"
        );
        assert!(
            out.want(7, 3, Goal::Attack { target: 9 }),
            "the fight replaces the march"
        );
        out.resolve();
        assert_eq!(out.orders.len(), 1, "one order per object");
        assert!(
            matches!(out.orders[0].goal, Goal::Attack { target: 9 }),
            "and it is the strongest ask: {:?}",
            out.orders[0].goal
        );
    }

    #[test]
    fn final_review_removal_revokes_origin_even_when_same_goal_is_reinserted(){
        let mut out=Outbox::default();
        let goal=Goal::Attack{target:42};
        assert!(out.want(9,4,goal));
        assert!(out.claim_winner(9,goal,ProposalOwner::Joint));
        out.resolve();
        out.review_retain_orders(|_|false);
        // A completely different safety reviewer may produce the same
        // native Goal. Joint must NOT receive its admission receipt.
        out.review_push_order(Order{actor:9,goal});
        assert!(!out.winner_is(9,goal,ProposalOwner::Joint));
        assert_eq!(out.orders.len(),1);
    }

    #[test]
    fn review_that_only_filters_other_actors_preserves_a_valid_origin(){
        let mut out=Outbox::default();
        let shot=Goal::AttackCell{cell:(9,10)};
        assert!(out.want(9,3,shot));
        assert!(out.claim_winner(9,shot,ProposalOwner::Joint));
        assert!(out.want(10,4,Goal::Guard));
        out.resolve();
        out.review_retain_orders(|o|o.actor!=10);
        assert!(out.winner_is(9,shot,ProposalOwner::Joint));
    }

    #[test]
    fn final_urgent_order_invalidates_a_joint_origin_even_with_identical_goal(){
        let mut out=Outbox::default();
        let shot=Goal::Attack{target:99};
        assert!(out.want(5,3,shot));
        assert!(out.claim_winner(5,shot,ProposalOwner::Joint));
        out.resolve();
        out.review_retain_orders(|o|o.actor!=5);
        out.review_prepend_orders(vec![Order{actor:5,goal:shot}]);
        assert!(!out.winner_is(5,shot,ProposalOwner::Joint));
    }

    #[test]
    fn final_same_goal_review_cannot_inherit_old_disengagement(){
        let mut out=Outbox::default();
        let move_out=Goal::Move{cell:(11,12)};
        assert!(out.want(9,0,move_out));
        out.allow_disengagement(9,move_out);
        out.resolve();
        out.review_retain_orders(|o|o.actor!=9);
        out.review_push_order(Order{actor:9,goal:move_out});
        assert_eq!(out.orders.len(),1);
        assert_eq!(out.disengagements.get(&9),None);
        // The new reviewer may grant its own independent, exact exemption.
        out.allow_disengagement(9,move_out);
        assert_eq!(out.disengagements.get(&9),Some(&move_out));
    }

    #[test]
    fn stronger_same_cell_proposal_does_not_inherit_escape_permit(){
        let mut out=Outbox::default();
        let retreat=Goal::Move{cell:(11,12)};
        assert!(out.want(9,5,retreat));
        out.allow_disengagement(9,retreat);
        assert!(out.want(9,3,retreat));
        assert_eq!(out.disengagements.get(&9),None);
        out.resolve();
        assert_eq!(out.orders.len(),1);
    }

    #[test]
    fn emergency_prepend_and_final_push_keep_one_order_per_actor(){
        let mut out=Outbox::default();
        out.order(7,Goal::Attack{target:42});
        out.order(8,Goal::Guard);
        out.resolve();
        out.review_push_order(Order{actor:7,goal:Goal::Stop});
        assert_eq!(out.orders.iter().filter(|o|o.actor==7).count(),1);
        let escape=Goal::Move{cell:(5,6)};
        out.review_prepend_orders(vec![
            Order{actor:8,goal:escape},
            Order{actor:8,goal:Goal::Stop},
            Order{actor:7,goal:Goal::Move{cell:(1,2)}}]);
        assert_eq!(out.orders.len(),2);
        assert_eq!(out.orders[0].actor,8);
        assert_eq!(out.orders[0].goal,escape);
        assert_eq!(out.orders[1].actor,7);
        assert_eq!(out.orders[1].goal,Goal::Move{cell:(1,2)});
    }

    #[test]
    fn identical_goals_from_different_issuers_do_not_share_a_receipt(){
        let mut out=Outbox::default();
        let shot=Goal::Attack{target:91};
        assert!(out.want(4,6,shot));
        assert!(out.claim_winner(4,shot,ProposalOwner::Joint));
        // A stronger module proposes precisely the same native click.
        assert!(out.want(4,3,shot));
        assert!(!out.winner_is(4,shot,ProposalOwner::Joint));
        out.resolve();
        assert_eq!(out.orders.len(),1);
        assert!(!out.winner_is(4,shot,ProposalOwner::Joint));
        assert!(out.claim_winner(4,shot,ProposalOwner::Fallback));
        assert!(!out.winner_is(4,shot,ProposalOwner::Joint));
        assert!(out.winner_is(4,shot,ProposalOwner::Fallback));
    }

    #[test]
    fn provenance_is_not_an_order_and_cannot_survive_a_different_winner(){
        let mut out=Outbox::default();
        let goal=Goal::AttackCell{cell:(20,20)};
        assert!(out.want(5,6,goal));
        assert!(out.claim_winner(5,goal,ProposalOwner::Joint));
        assert!(out.want(5,0,Goal::Move{cell:(17,17)}));
        out.resolve();
        assert!(!out.winner_is(5,goal,ProposalOwner::Joint));
        assert_eq!(out.orders.len(),1);
        assert_eq!(out.orders[0].goal,Goal::Move{cell:(17,17)});
    }

    /// An alternate is not a command and does not change the winning Goal.
    /// The consumer has to independently recheck it after the final vetoes.
    #[test]
    fn tactical_backup_does_not_steal_the_frame_or_bypass_the_two_target_limit(){
        let mut out=Outbox::default();
        assert!(out.want(7,3,Goal::Attack{target:100}));
        out.offer_backup_attack(7,101,"ordinary-front");
        out.offer_backup_attack(7,101,"ordinary-front");
        out.offer_backup_attack(7,102,"ordinary-front");
        out.offer_backup_attack(7,103,"ordinary-front");
        out.resolve();
        assert_eq!(out.orders.len(),1);
        assert_eq!(out.orders[0].goal,Goal::Attack{target:100});
        assert_eq!(out.backup_attacks.get(&7).unwrap().len(),2);
        assert!(!out.orders.iter().any(|o|o.goal==Goal::Attack{target:101}));
    }

    /// The arbiter reports losing asks for diagnostics. These are not
    /// native refusals and cannot revoke the winning ask's receipt.
    #[test]
    fn a_replaced_ask_comes_back_as_a_refusal() {
        let mut out = Outbox::default();
        assert!(out.want(7, 6, Goal::Move { cell: (10, 10) }));
        assert!(out.want(7, 3, Goal::Attack { target: 9 }));
        let replaced = out.resolve();
        assert_eq!(replaced.len(), 1, "one order was replaced");
        assert!(matches!(replaced[0].1, Goal::Move { .. }));
        assert_eq!(out.orders.len(), 1);
        assert!(matches!(out.orders[0].goal, Goal::Attack { target: 9 }));
    }

    /// A weaker ask that arrives after a stronger one is refused, so the pass
    /// that made it does not record an order the object never received.
    #[test]
    fn a_refused_ask_is_not_sent() {
        let mut out = Outbox::default();
        assert!(out.want(7, 0, Goal::Move { cell: (11, 10) }));
        assert!(!out.want(7, 6, Goal::Move { cell: (30, 30) }));
        out.resolve();
        assert_eq!(out.orders.len(), 1);
        assert!(matches!(out.orders[0].goal, Goal::Move { cell: (11, 10) }));
    }
}

/// A decision source for one house.
pub trait Brain {
    /// A short name, for diagnostics and for the HUD line that names what is
    /// driving the house.
    fn name(&self) -> &'static str;

    /// Called once per frame, before the frame advances. Everything returned in
    /// `out` is considered for that frame's tail.
    ///
    /// Determinism: no clock, no file, no socket, no `f32` in a decision and no
    /// unordered container. Randomness comes from a generator the brain seeds
    /// and owns, never from a simulation stream.
    fn think(&mut self, rules: &RuleSet, obs: &Observation<'_>, out: &mut Outbox);

    /// One admission outcome per surviving explicit actor request. The
    /// compatibility adapter deliberately preserves old batch ordering.
    fn order_receipts(&mut self, receipts: &[OrderReceipt]) {
        let (mut refused, mut deferred, mut queued, mut standing, mut suppressed) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for receipt in receipts {
            let pair = (receipt.order.actor, receipt.order.goal);
            match receipt.status {
                OrderStatus::Queued => queued.push(pair),
                OrderStatus::Standing => standing.push(pair),
                OrderStatus::Refused => refused.push(pair),
                OrderStatus::Deferred | OrderStatus::ManualPriority => deferred.push(pair),
                OrderStatus::SuppressedByScope => suppressed.push(pair),
            }
        }
        if !refused.is_empty() { self.orders_refused(&refused); }
        if !deferred.is_empty() { self.orders_deferred(&deferred); }
        if !suppressed.is_empty() { self.orders_suppressed(&suppressed); }
        if !queued.is_empty() || !standing.is_empty() {
            self.orders_admitted(&queued, &standing);
        }
    }

    /// Exact semantic queue provenance, including direct and managed requests.
    /// Admission and dispatch are distinct; unsupported native packet expansion
    /// is deliberately absent from these ports. Neither port grants authority.
    fn native_admissions(&mut self, _receipts: &[crate::sim::command_feedback::Admission]) {}
    fn native_executions(&mut self, _receipts: &[crate::sim::command_feedback::Execution]) {}
    fn work_scope_changed(&mut self, _production: bool, _forces: bool, _abilities: bool) {}

    /// Explicit actor-scope revision, even if the next frame is paused.
    /// Implementations must not restore withdrawn proposals.
    fn actor_scope_changed(&mut self, _grouped_only: bool, _groups: &std::collections::BTreeSet<u64>) {}

    /// The object orders the gate would not admit, called once after
    /// [`Self::think`] with the orders that never left.
    ///
    /// A brain that remembers what it has told each object needs this: the
    /// frame's budget admits a bounded number of commands, and an order dropped
    /// by it leaves no trace in the simulation. A brain that assumes its order
    /// went out then waits out its own re-issue term — 450 frames for a march —
    /// while the object stands still. The default does nothing, because a brain
    /// that keeps no memory has nothing to forget.
    fn orders_refused(&mut self, _refused: &[(u64, Goal)]) {}

    /// L2 did not send this order: duplicate guard, preservation of a
    /// live shot, native transition wait, or exhausted frame budget.
    /// Neither a successful request nor evidence that the task failed.
    fn orders_deferred(&mut self, _deferred: &[(u64, Goal)]) {}

    /// A command joined the native queue, or the native condition was
    /// already satisfied. These are admission receipts, never proof of
    /// damage, arrival, occupancy, deployment or task completion.
    fn orders_admitted(&mut self, _queued: &[(u64, Goal)], _standing: &[(u64, Goal)]) {}

    /// A managed routine handed control back because its native work stalled
    /// or was refused. Advisory only: the decision layer remains free to
    /// choose another lawful task instead of immediately replaying this one.
    fn managed_fallback(&mut self, _actor: u64, _kind: MicroKind,
        _reason: FallbackReason, _tick: u64) {}

    /// Typed house-intent admission. Implementations consuming this port must
    /// settle only their matching proposal, never treat queue acceptance as
    /// proof of execution. The default preserves legacy policy behavior.
    fn intent_receipts(&mut self, receipts: &[IntentReceipt]) {
        dispatch_legacy_intent_receipts(self, receipts.iter());
    }

    /// Legacy rollback callback. Historically it also receives temporary
    /// waits for non-power intents; it is not evidence of native refusal.
    fn intents_refused(&mut self, _refused: &[Intent]) {}

    /// An L2 or native Capacity wait is not an invalid plan. In particular,
    /// a two-click superweapon must retain its prepared, bounded cohort.
    fn intents_waiting(&mut self, _waiting: &[Intent]) {}

    /// The request really entered the native queue, not necessarily fired.
    /// Two-click powers start click-specific observation clocks here.
    fn intents_queued(&mut self, _queued: &[Intent]) {}

    /// New manual authority over actors, even while the bot is paused and
    /// no order is proposed. Policy-only release: no native Stop is implied.
    fn actors_handed_to_player(&mut self, _actors: &[u64]) {}

    /// L2 deliberately suppressed an order due to a temporary scope change.
    /// No native command was rejected, so a brain may discard the intent
    /// without the backoff it applies to an actual admission failure.
    fn orders_suppressed(&mut self, suppressed: &[(u64, Goal)]) {
        self.orders_refused(suppressed);
    }


}

/// Preserve the old callback batch ordering and rollback semantics until a
/// consumer migrates. Group filtering and dedupe used to be silent; new
/// consumers can see both through intent_receipts without changing old ones.
pub(crate) fn dispatch_legacy_intent_receipts<'a, B: Brain + ?Sized>(
    brain: &mut B,
    receipts: impl Iterator<Item = &'a IntentReceipt>,
) {
    let mut waiting = Vec::new();
    let mut refused = Vec::new();
    let mut queued = Vec::new();
    for receipt in receipts {
        match receipt.status {
            AdmissionStatus::Queued => queued.push(receipt.intent.clone()),
            AdmissionStatus::Deferred(AdmissionDelay::Cooldown)
            | AdmissionStatus::SuppressedByGroup => {}
            AdmissionStatus::Deferred(_) => {
                if matches!(receipt.intent, Intent::LaunchSuperWeapon { .. }) {
                    waiting.push(receipt.intent.clone());
                } else {
                    refused.push(receipt.intent.clone());
                }
            }
            AdmissionStatus::Refused(_) => refused.push(receipt.intent.clone()),
        }
    }
    if !waiting.is_empty() {
        brain.intents_waiting(&waiting);
    }
    if !refused.is_empty() {
        brain.intents_refused(&refused);
    }
    if !queued.is_empty() {
        brain.intents_queued(&queued);
    }
}

#[cfg(all(test,tests_sim_c_g))]
#[test]
fn u19_primary_selection_has_an_exact_queue_dependency(){
    let mut out=Outbox::default();
    let ty=crate::sim::intern::InternedId::from_index(3);
    out.primary_after_queue(77,ty);
    assert_eq!(out.primary_for_queue.get(&77),Some(&ty));
    assert_eq!(out.commands,vec![Command::TogglePrimaryFactory{entity_id:77}]);
    assert!(out.intents.is_empty(),"selection cannot create a purchase");
}

#[cfg(all(test,tests_sim_c_g))]
#[test]
fn u24_disengagement_is_tied_to_the_exact_goal(){
    let mut out=Outbox::default();
    let retreat=Goal::Move{cell:(4,5)};
    out.allow_disengagement(7,retreat);
    assert_eq!(out.disengagements.get(&7),Some(&retreat));
    assert_ne!(out.disengagements.get(&7),Some(&Goal::Move{cell:(8,9)}));
    out.allow_disengagement(8,Goal::Attack{target:20});
    assert!(!out.disengagements.contains_key(&8));
}
