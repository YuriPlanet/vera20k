//! What each unit has already been told, and when it may be told again.
//!
//! Every other layer here answers "what should this unit do"; this one answers
//! "does it need telling". Those are different questions, and the second one
//! is where this brain was wrong: it re-decided for every unit every frame and
//! sent the answer again, so a command was issued once per frame for as long
//! as the decision stood.
//!
//! That is invisible for a command that sets a destination, and it is a bug
//! for the two kinds that are not: a **toggle** (the D key flips the pose, so a
//! second press undoes the first) and one whose **state lags the command** (a
//! deploying soldier still reads as standing until the animation finishes, so a
//! step that re-reads the state toggles it straight back up). Both were being
//! patched one at a time — a refresh timer here, a cooldown there — and the
//! garrison, which has neither, was re-issued every frame.
//!
//! One owner now holds the answer: an intent is recorded when it is issued,
//! and a layer that asks for the same one is refused until one of three things
//! is true —
//!
//! - **it expired** (each kind gets its own term: a deploy animation is short,
//!   a walk across the map is long);
//! - **the intent changed** (a different kind, or a different target);
//! - **the target moved** past [`REISSUE_CELLS`], which is the case an expiry
//!   alone cannot see: a unit walking at a target that has itself walked away
//!   is still holding a valid-looking intent.
//!
//! The third is why this is a record of *what was said* rather than a timer:
//! the world moves under the order, and only the order's own target knows when
//! it has moved far enough to be worth repeating.
//!
//! Determinism: `BTreeMap` keyed by the unit id, integer frame and integer
//! squared-distance comparisons only.

use std::collections::BTreeMap;

use crate::sim::control::Goal;
use crate::sim::control::brain::{Outbox,ProposalOwner};

/// What a unit has been told to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TrackedKind {
    /// Walk to a cell.
    Move,
    /// Attack one object.
    Attack,
    /// What is in reach *this second*, decided by the micro layer.
    ///
    /// Separate from [`Self::Attack`] because it has to be able to override a
    /// march and be overridden by one: its term is one micro cycle, so the
    /// fight is re-decided every cycle and a unit that has finished fighting
    /// is free again within one.
    Engage,
    /// Attack-move to a cell: engage what is on the way, keep going.
    AttackMove,
    /// Hold the ground it stands on and answer what comes.
    Guard,
    /// Enter a building: a garrison, or the hut whose span is down.
    Enter,
    /// Capture a building: the engineer's and the spy's click.
    Capture,
    /// The D key: take, or leave, the deployed pose.
    Deploy,
    /// Step out of the landing point of a shot already in the air.
    ///
    /// Its own kind because its term is its own: a shell lands in a handful of
    /// frames, and the whole point is to be free to step again the moment the
    /// next one is fired — a march's half-minute term would make a unit dodge
    /// once and stand still through everything after it.
    Dodge,
    /// Step out of a shorter-ranged enemy's reach while reloading.
    ///
    /// One micro cycle: a step is a cell, and the cycle re-reads the reload, so
    /// the next decision comes when the gun is about to be ready again.
    Kite,
    /// Walk around a fight the unit would lose on the way, decided by the
    /// avoidance layer.
    ///
    /// Its own kind because it re-aims a march: a unit half a leg into a detour
    /// must not be re-aimed every micro cycle by the next reading of the same
    /// block, and a march that owns it again has to be a different intent. Two
    /// seconds is one leg of the walk.
    Avoid,
    /// Shoot the wall standing where the walk would go, decided by the
    /// avoidance layer.
    ///
    /// Its own kind because it is not a march and not a target: there is no
    /// object to hold, only a cell, and sharing [`Self::Attack`] would make
    /// every pass that asks "is this unit pushing" believe it is. A wall takes
    /// a few shots to fall, so the unit is left to finish them rather than
    /// being re-aimed at the same cell every frame.
    Breach,
    /// Put an idle harvester back on the ore.
    ///
    /// A harness: the simulation's miner state machine does the work once the
    /// object is on `Harvest`, but a harvester that rolled out of a factory on
    /// its birth posture never starts it. Its own kind so the click is not
    /// repeated every frame while the machine is already running.
    Harvest,
}

/// One micro cycle, in frames: a second at play cadence. The layer that
/// decides what a unit shoots *now* re-decides on this term, so it can both
/// override a march and hand the unit back to it quickly.
pub(super) const MICRO_FRAMES: u64 = 15;

/// How long a refused command is left alone before it is asked again, in
/// frames.
///
/// A command the world refuses leaves no mission behind, so the layer that
/// decided it sees the old state again on the next frame and asks again — for
/// as long as the refusal stands. Two seconds is long enough to stop that
/// storm and short enough that a refusal caused by a passing state (a bay that
/// just filled, a cell a unit has not stepped out of yet) is retried while the
/// unit still matters.
const REFUSED_FRAMES: u64 = 30;

/// How strongly a kind owns the unit's next command. Lower wins.
///
/// The passes each decide one unit's next order, and before this every pass
/// carried its own list of kinds to defer to — so a rule added to one pass was
/// a hole in the next, and fixing one unit's walk broke another's. One ladder,
/// asked by [`Tracker::admits`], is the whole answer: a live intent of a
/// stronger kind is the unit's owner until its term runs, whatever pass would
/// like to say otherwise.
///
/// - A step out from under a shell, a kite step, and a click into a building
///   outrank everything: they are one frame's worth of a decision that cannot
///   wait.
/// - The fight in reach outranks the route: a unit shoots what it can see
///   before it walks anywhere.
/// - A breach outranks a detour: the wall it is shooting is the way through.
/// - The march is the weakest order a unit takes, and a guard weaker still.
pub(in crate::sim::strategy::assist) fn rank(kind: TrackedKind) -> u8 {
    match kind {
        TrackedKind::Dodge => 0,
        TrackedKind::Kite => 1,
        TrackedKind::Enter | TrackedKind::Capture | TrackedKind::Deploy => 2,
        TrackedKind::Engage => 3,
        TrackedKind::Breach => 4,
        TrackedKind::Avoid => 5,
        // A harvester's cycle is a walk and a stop on ore: it is the same
        // family as the march, not below it, or the walk to the field would
        // hold the harvest off for the walk's whole term.
        TrackedKind::Move
        | TrackedKind::Attack
        | TrackedKind::AttackMove
        | TrackedKind::Harvest => 6,
        TrackedKind::Guard => 7,
    }
}

impl TrackedKind {
    /// Whether this intent is a re-evaluated tactical override rather than a
    /// persistent strategic assignment.
    pub(super) fn temporary(self) -> bool {
        matches!(self, Self::Dodge | Self::Kite | Self::Engage | Self::Avoid | Self::Breach)
    }

    /// How long the intent stands before it may be issued again, in frames.
    ///
    /// Each is how long the object needs for the command to be *done* rather
    /// than merely issued: a pose takes its animation, walking into a building
    /// takes the walk. Something that holds ground has no natural end, so it
    /// gets the same term the brain used to refresh an order on.
    fn term(self) -> u64 {
        match self {
            Self::Deploy => 45,
            Self::Engage => MICRO_FRAMES,
            // A step is one cell's worth of walk, and a fast unit crosses it
            // in a handful of frames. Three frames let every new shell pick a
            // new cell, which is the back-and-forth a dog shows under fire;
            // twelve frames is one step committed, not a dance between two
            // cells.
            Self::Dodge => 12,
            Self::Kite => MICRO_FRAMES,
            // One leg of a detour: long enough to walk the few cells to the
            // corner, short enough that a tower that died — or a road that
            // opened — is read again while the unit is still on the way.
            Self::Avoid => 30,
            // A few shots at a wall segment, then read the ground again: the
            // cell may already be open, or the way around it may have.
            Self::Breach => 90,
            Self::Enter | Self::Capture => 300,
            Self::Move | Self::Attack | Self::AttackMove | Self::Guard | Self::Harvest => 450,
        }
    }
}

/// Only goals with repeatable, non-toggle semantics may be restored.
pub(super) fn primary_kind(goal: Goal) -> Option<TrackedKind> {
    match goal {
        Goal::Move { .. } => Some(TrackedKind::Move),
        Goal::AttackMove { .. } => Some(TrackedKind::AttackMove),
        Goal::Attack { .. } => Some(TrackedKind::Attack),
        Goal::Capture { .. } => Some(TrackedKind::Capture),
        Goal::Enter { .. } | Goal::Grind { .. } => Some(TrackedKind::Enter),
        Goal::Harvest { .. } => Some(TrackedKind::Harvest),
        Goal::Guard | Goal::GuardAt { .. } => Some(TrackedKind::Guard),
        _ => None,
    }
}

/// One unit's standing intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UnitRuntime {
    pub(super) kind: TrackedKind,
    /// The object the intent names, when it names one.
    pub(super) target: Option<u64>,
    /// The cell the intent names, when it names one: the thing that can move
    /// out from under the order.
    pub(super) cell: Option<(u16, u16)>,
    /// The frame before which it is not issued again — the commit window.
    pub(super) until: u64,
    /// The frame the order was issued on. Kept apart from `until` so a commit
    /// window can be read as a duration rather than recomputed from the term,
    /// and so a diagnostic can say how long a unit has been on one order.
    pub(super) issued_at: u64,
    /// How many times the world refused this unit's last order. A refusal is
    /// the one fact the decision layer needs and the simulation does not keep:
    /// without it a unit whose every order is dropped looks like a unit that
    /// chose to stand still.
    pub(super) refusals: u8,
    /// Last observed cell while travelling. A moving long-map order remains
    /// in progress; a stationary actor must eventually time out and replan.
    observed_cell: Option<(u16, u16)>,
}

/// How far a target may move before an otherwise-valid intent is worth
/// repeating, in cells. Squared-distance comparisons below; three cells is a
/// target that has visibly walked away, not one that shuffled. At two, a fast
/// unit's next recon sample was far enough to re-issue every time and the
/// walk alternated between two samples.
const REISSUE_CELLS: i32 = 3;

/// A long-term goal suspended by a short-lived tactical intervention.
///
/// We retain only the latest tactical interruption. Tactical maneuvers are
/// recomputed from the current battlefield rather than replayed as stale cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PausedMission {
    pub(super) kind: TrackedKind,
    pub(super) cell: Option<(u16, u16)>,
    pub(super) at: u64,
    pub(super) retries: u8,
}

#[derive(Debug, Clone, Copy)]
struct RestoreRequest {
    goal: Goal,
    paused: PausedMission,
    at: u64,
}

/// Changes made by one not-yet-observed engineer purchase. Roll back
/// only the exact values this proposal installed; later real task changes
/// must not be undone by an unrelated production refusal.
#[derive(Debug)]
struct CaptureReservation {
    target:u64,
    related:bool,
    previous:Option<(u64,u64)>,
    proposed:(u64,u64),
}

/// The small per-actor state that an order proposal may replace. A
/// strategic proposal cannot become a standing primary merely because it
/// was provisionally accepted by Outbox.
#[derive(Debug,Clone,Copy)]
struct OrderState {
    runtime:Option<UnitRuntime>,
    primary:Option<Goal>,
    paused:Option<PausedMission>,
    restoring:Option<RestoreRequest>,
}

#[derive(Debug,Clone,Copy)]
struct PendingOrder {
    at:u64,
    kind:TrackedKind,
    goal:Goal,
    before:OrderState,
    /// The origin of an explicit cooperative L3 proposal, when known.
    /// The native L2 Goal has no source field, so this marker is checked
    /// against the final winner before its provisional state can settle.
    owner:Option<ProposalOwner>,
}

/// Every unit's standing intent, and the units a routine is busy with.
#[derive(Debug, Default)]
pub(super) struct Tracker {
    /// Long-term missions outlive the per-order priority and timeout.
    pub(super) tasks: super::tasks::TaskLedger,
    // target -> (finite purchase window, retry after). One new engineering
    // plan must not indefinitely prevent victory against the last structure.
    capture_purchases: BTreeMap<u64,(u64,u64)>,
    capture_related: BTreeMap<u64,(u64,u64)>,
    capture_provisional:Option<Vec<CaptureReservation>>,
    intents: BTreeMap<u64, UnitRuntime>,
    pending_orders:BTreeMap<u64,PendingOrder>,
    superseded_orders:Vec<(u64,Goal)>,
    /// The standing strategic order beneath temporary tactical overrides.
    ///
    /// Dodge, kite, engage, avoidance and breach may replace the engine's
    /// current mission for a short interval. They must not erase the mission
    /// the unit was assigned before that intervention.
    primary: BTreeMap<u64, Goal>,
    /// Units whose primary objective was interrupted by a tactical action.
    paused: BTreeMap<u64, PausedMission>,
    /// Requests awaiting the control board's same-frame accept/refuse result.
    restoring: BTreeMap<u64, RestoreRequest>,
    /// Units a managed routine owns, and the frame it hands them back on. A
    /// routine is its object's only issuer, so the layers above ask here before
    /// they tell one anything.
    held: BTreeMap<u64, u64>,
    /// Commands the world refused, and the frame before which they are not
    /// asked again. A refused command leaves no mission behind, so without a
    /// term the layer below re-asks it every frame — the command storm.
    refused: BTreeMap<(u64, TrackedKind), u64>,
}

impl Tracker {
    pub(super) fn new() -> Self {
        Self {
            tasks: super::tasks::TaskLedger::new(),
            capture_purchases: BTreeMap::new(),
            capture_related: BTreeMap::new(),
            capture_provisional:None,
            intents: BTreeMap::new(),
            pending_orders:BTreeMap::new(),
            superseded_orders:Vec::new(),
            primary: BTreeMap::new(),
            paused: BTreeMap::new(),
            restoring: BTreeMap::new(),
            held: BTreeMap::new(),
            refused: BTreeMap::new(),
        }
    }

    pub(super) fn capture_purchase_due(&self,now:u64,target:u64)->bool {
        self.capture_purchases.get(&target).is_none_or(|(_,retry)|now>=*retry)
    }

    pub(super) fn capture_purchase_live(&self,now:u64,target:u64)->bool {
        self.capture_purchases.get(&target).is_some_and(|(until,_)|now<*until)
            || self.capture_related.get(&target).is_some_and(|(until,_)|now<*until)
    }

    pub(super) fn begin_capture_proposal(&mut self){
        debug_assert!(self.capture_provisional.is_none());
        self.capture_provisional=Some(Vec::new());
    }

    pub(super) fn settle_capture_proposal(&mut self,confirmed:bool){
        let Some(changes)=self.capture_provisional.take()else{return;};
        if confirmed{return;}
        for change in changes.into_iter().rev(){
            let map=if change.related{&mut self.capture_related}else{&mut self.capture_purchases};
            if map.get(&change.target).copied()!=Some(change.proposed){continue;}
            if let Some(old)=change.previous{map.insert(change.target,old);}
            else{map.remove(&change.target);}
        }
    }

    fn write_capture_reservation(&mut self,target:u64,related:bool,value:(u64,u64)){
        let map=if related{&mut self.capture_related}else{&mut self.capture_purchases};
        let previous=map.insert(target,value);
        if let Some(changes)=self.capture_provisional.as_mut(){
            changes.push(CaptureReservation{target,related,previous,proposed:value});
        }
    }

    pub(super) fn reserve_related_prize(&mut self,now:u64,target:u64,travel:u64) {
        self.capture_related.retain(|_,(_,retry)|now<*retry);
        if self.capture_related.get(&target).is_none_or(|(_,retry)|now>=*retry)
            && self.capture_purchase_due(now,target) {
            let until=now.saturating_add(travel.clamp(900,2250));
            self.write_capture_reservation(target,true,(until,until.saturating_add(900)));
        }
    }

    pub(super) fn reserve_capture_purchase(&mut self,now:u64,target:u64,travel:u64) {
        self.capture_purchases.retain(|_,(_,retry)|now<*retry);
        if self.capture_purchase_due(now,target) {
            let until=now.saturating_add(travel.clamp(900,2250));
            self.write_capture_reservation(target,false,(until,until.saturating_add(900)));
        }
    }

    pub(super) fn cancel_capture_purchase(&mut self,now:u64,target:u64) {
        if self.capture_purchase_live(now,target) {
            self.capture_purchases.insert(target,(now,now.saturating_add(900)));
            self.capture_related.insert(target,(now,now.saturating_add(900)));
        }
    }

    /// Whether `unit` may be told to do `kind` at `target` / `cell` now.
    ///
    /// True when it has not been told anything, when what it was told has
    /// expired, when the intent itself changed, or when its target has moved
    /// far enough that the order is stale.
    pub(super) fn admits(
        &self,
        now: u64,
        unit: u64,
        kind: TrackedKind,
        target: Option<u64>,
        cell: Option<(u16, u16)>,
    ) -> bool {
        if self.held.get(&unit).is_some_and(|until| now < *until) {
            return false;
        }
        if self
            .refused
            .get(&(unit, kind))
            .is_some_and(|until| now < *until)
        {
            return false;
        }
        let Some(tracked) = self.intents.get(&unit) else {
            return true;
        };
        // Whoever owns the unit outranks the asker: a pass may not replace a
        // stronger intent that has not finished. This is the one place the
        // ladder is asked, so every pass inherits the same rule and no pass
        // can learn it differently.
        if tracked.kind != kind && now < tracked.until && rank(tracked.kind) < rank(kind) {
            return false;
        }
        if tracked.kind != kind || tracked.target != target {
            return true;
        }
        if now >= tracked.until {
            return true;
        }
        moved(tracked.cell, cell)
    }

    /// Age of a previously admitted Attack/Engage that actually matches
    /// the native target. A same-frame provisional proposal is not proof.
    pub(super) fn recent_native_attack(&self,now:u64,actor:u64,target:u64)->bool {
        let runtime=if let Some(p)=self.pending_orders.get(&actor) {
            p.before.runtime
        }else{self.intents.get(&actor).copied()};
        runtime.is_some_and(|r|matches!(r.kind,TrackedKind::Attack|TrackedKind::Engage)
            &&r.target==Some(target)&&r.issued_at<now
            &&now.saturating_sub(r.issued_at)<45)
    }

    /// An engineer's first Capture click is provisional until L2 has had a
    /// chance to reject it at the end of the frame. An escort must not be
    /// mobilized just because an unconfirmed L3 request exists.
    pub(super) fn confirmed_capture(&self, now: u64, unit: u64, target: u64) -> bool {
        self.intents.get(&unit).is_some_and(|intent| {
            intent.kind == TrackedKind::Capture
                && intent.target == Some(target)
                && intent.issued_at < now
                && now < intent.until
        })
    }

    /// An Enter request for this transport that has been admitted by L3, but
    /// whose passenger might still be walking to it. Current cargo alone is
    /// insufficient: three soldiers can all be ordered into the last seat
    /// before the first one arrives. Callers exclude units already inside.
    pub(super) fn pending_enterers(&self, now: u64, transport: u64)
        -> impl Iterator<Item = u64> + '_
    {
        self.intents.iter().filter(move |(_, intent)| {
            intent.kind == TrackedKind::Enter
                && intent.target == Some(transport)
                && now < intent.until
        }).map(|(id, _)| *id)
    }

    /// Number of outstanding capture/garrison walks to this building. A
    /// building reports its *current* free seats, not seats already promised
    /// to infantry that have not arrived yet.
    pub(super) fn pending_captures(&self, now: u64, building: u64)
        -> impl Iterator<Item = u64> + '_
    {
        self.intents.iter().filter(move |(_, intent)| {
            intent.kind == TrackedKind::Capture
                && intent.target == Some(building) && now < intent.until
        }).map(|(id, _)| *id)
    }

    /// Whether anyone at all still has a live `kind` intent on `target`.
    ///
    /// The reverse of `admits`, for the orders that are about a *place* rather
    /// than about a unit: one building takes one engineer, and a second
    /// engineer sent at the same one walks to a building that is already being
    /// taken, arrives after it is taken, and stands there. Whoever asks is
    /// holding the answer, so the claim is recorded like any other intent and
    /// released by the same expiry.
    pub(super) fn claimed_by_other(
        &self,
        now: u64,
        kind: TrackedKind,
        target: u64,
        asker: u64,
    ) -> bool {
        self.intents.iter().any(|(owner, tracked)| {
            *owner != asker
                && tracked.kind == kind
                && tracked.target == Some(target)
                && now < tracked.until
        })
    }

    /// Save a replayable primary goal only after an admitted request.
    ///
    /// A new strategic mission supersedes its predecessor. Dodge, Kite, Engage,
    /// Avoid and Breach suspend rather than overwrite it. One-shot commands
    /// (especially Deploy) are never replayed when their original intent ends.
    pub(super) fn record_goal(
        &mut self,
        now: u64,
        unit: u64,
        kind: TrackedKind,
        target: Option<u64>,
        cell: Option<(u16, u16)>,
        goal: Goal,
    ) {
        self.record(now, unit, kind, target, cell);
        if !kind.temporary() && primary_kind(goal) == Some(kind) {
            self.primary.insert(unit, goal);
        }
    }

    fn order_state(&self,id:u64)->OrderState{
        OrderState{
            runtime:self.intents.get(&id).copied(),
            primary:self.primary.get(&id).copied(),
            paused:self.paused.get(&id).copied(),
            restoring:self.restoring.get(&id).copied(),
        }
    }

    fn restore_order_state(&mut self,id:u64,state:OrderState){
        fn restore<T>(map:&mut BTreeMap<u64,T>,id:u64,value:Option<T>){
            if let Some(v)=value{map.insert(id,v);}else{map.remove(&id);}
        }
        restore(&mut self.intents,id,state.runtime);
        restore(&mut self.primary,id,state.primary);
        restore(&mut self.paused,id,state.paused);
        restore(&mut self.restoring,id,state.restoring);
    }

    /// Provisional write after the rank arbiter accepted a request. Later
    /// winners see the provisional state, but a temporary winner may only
    /// suspend the earlier committed primary, not a losing same-frame ask.
    pub(super) fn propose_goal(&mut self,now:u64,id:u64,kind:TrackedKind,
        target:Option<u64>,cell:Option<(u16,u16)>,goal:Goal){
        if let Some(old)=self.pending_orders.remove(&id){
            if old.at==now{
                self.restore_order_state(id,old.before);
                if old.goal!=goal{
                    self.tasks.discard_unsubmitted(now,id,old.goal);
                    self.superseded_orders.push((id,old.goal));
                }
            }
        }
        let before=self.order_state(id);
        self.record_goal(now,id,kind,target,cell,goal);
        self.pending_orders.insert(id,PendingOrder{at:now,kind,goal,before,owner:None});
    }

    /// Attach provenance only after the correct L3 Outbox winner was
    /// identified. A different, stronger same-Goal proposal resets this
    /// marker when it creates its own provisional record.
    pub(super) fn tag_pending_owner(&mut self,now:u64,id:u64,goal:Goal,
        owner:ProposalOwner)->bool {
        let Some(p)=self.pending_orders.get_mut(&id)else{return false;};
        if p.at!=now || p.goal!=goal{return false;}
        p.owner=Some(owner);
        true
    }

    pub(super) fn recorded_kind_for(&self,now:u64,id:u64,goal:Goal)->Option<TrackedKind>{
        if let Some(p)=self.pending_orders.get(&id){
            return (p.at==now&&p.goal==goal).then_some(p.kind);
        }
        let r=self.intents.get(&id)?;
        if r.issued_at!=now||!kinds_for(goal).contains(&r.kind){return None;}
        let same=match goal{
            Goal::Attack{target}|Goal::Capture{target}|Goal::Enter{target}
            |Goal::Grind{target}|Goal::MoveToObject{target}=>r.target==Some(target),
            Goal::Move{cell}|Goal::AttackMove{cell}|Goal::GuardAt{cell}
            |Goal::AttackCell{cell}|Goal::Harvest{cell}=>r.cell==Some(cell),
            Goal::Guard|Goal::Deploy=>true,
            _=>false,
        };
        same.then_some(r.kind)
    }

    pub(super) fn proposal_matches(&self,now:u64,id:u64,goal:Goal)->bool{
        self.pending_orders.get(&id).is_some_and(|p|p.at==now&&p.goal==goal)
    }

    /// A positive L2 receipt only settles the proposal. Native task
    /// completion still belongs to the observation/owner lifecycle.
    pub(super) fn admit_proposal(&mut self,now:u64,id:u64,goal:Goal){
        if self.proposal_matches(now,id,goal){self.pending_orders.remove(&id);}
        self.tasks.settle_request(now,id,goal,true);
    }

    /// The request did not join the queue. Roll back only its exact
    /// provisional tracker state. Do not restore explicit safety releases,
    /// scope changes or separate task ownership.
    pub(super) fn reject_proposal(&mut self,now:u64,id:u64,goal:Goal,refused:bool)->bool{
        if !self.proposal_matches(now,id,goal){return false;}
        let Some(p)=self.pending_orders.remove(&id)else{return false;};
        let resume=self.restoring.get(&id).copied().filter(|r|r.at==now&&r.goal==goal);
        self.restore_order_state(id,p.before);
        if refused{
            // Backoff belongs to the rejected kind, not to the older
            // runtime which has just been restored.
            self.refused.insert((id,p.kind),now.saturating_add(REFUSED_FRAMES));
            if let Some(r)=resume{
                self.restoring.insert(id,r);
                self.restore_refused(now,id,goal);
            }
        }
        self.tasks.discard_unsubmitted(now,id,goal);
        true
    }

    /// Final filters may remove or change a rank winner without L2 ever
    /// seeing it. Settle those requests before leaving think.
    pub(super) fn reconcile_proposals(&mut self,now:u64,
        out:&Outbox)->Vec<(u64,Goal)>{
        let mut superseded=std::mem::take(&mut self.superseded_orders);
        if self.pending_orders.is_empty()&&superseded.is_empty(){return superseded;}
        let output:BTreeMap<_,_>=out.orders.iter().map(|o|(o.actor,o.goal)).collect();
        // A later exact proposal may have returned to the same Goal.
        superseded.retain(|(id,goal)|output.get(id)!=Some(goal));
        let lost:Vec<_>=self.pending_orders.iter().filter_map(|(&id,p)|{
            let final_goal_matches=output.get(&id)==Some(&p.goal);
            let final_owner_matches=p.owner.is_none_or(|owner|
                out.winner_is(id,p.goal,owner));
            (p.at==now&&(!final_goal_matches||!final_owner_matches))
                .then_some((id,p.goal))
        }).collect();
        for &(id,goal) in &lost{self.reject_proposal(now,id,goal,false);}
        superseded.extend(lost);
        superseded
    }

    /// Read the last standing goal, excluding temporary tactical movement.
    pub(super) fn primary_goal(&self, unit: u64) -> Option<Goal> {
        self.primary.get(&unit).copied()
    }

    /// The existing pause ledger is the only source of resume candidates.
    /// Expose its size and IDs without creating a second ownership index.
    pub(super) fn paused_count(&self) -> usize {
        self.paused.len()
    }

    pub(super) fn paused_actors(&self) -> impl Iterator<Item = u64> + '_ {
        self.paused.keys().copied()
    }

    /// Only an interrupted goal whose tactical commitment has expired is a
    /// resume candidate. A managed routine always keeps exclusive ownership.
    pub(super) fn pending_resume(&self, now: u64, unit: u64) -> Option<(Goal, PausedMission)> {
        let paused = *self.paused.get(&unit)?;
        if self.held(now, unit) {
            return None;
        }
        if self.intents.get(&unit).is_some_and(|active| {
            active.kind.temporary() && now < active.until
        }) {
            return None;
        }
        self.primary_goal(unit).map(|goal| (goal, paused))
    }

    /// Shared execution may be finishing a temporary step even when the
    /// owning module has no saved Tracker primary to replay.
    pub(super) fn paused_override(&self,unit:u64)->Option<PausedMission> {
        self.paused.get(&unit).copied()
    }

    /// A native order already doing the primary job does not need replay.
    pub(super) fn complete_resume(&mut self, unit: u64) {
        self.paused.remove(&unit);
    }

    /// Mark a primary resubmission that passed L3, but may yet be refused by L2.
    pub(super) fn restore_requested(
        &mut self,
        now: u64,
        unit: u64,
        goal: Goal,
        paused: PausedMission,
    ) {
        self.restoring.insert(unit, RestoreRequest { goal, paused, at: now });
    }

    /// A L2 rejection must not erase the suspended goal or start a retry storm.
    /// After repeated rejection hand the actor back to ordinary planning.
    pub(super) fn restore_refused(&mut self, now: u64, unit: u64, goal: Goal) -> bool {
        let Some(request) = self.restoring.remove(&unit) else { return false };
        if request.goal != goal || request.at != now {
            // Unrelated feedback must not roll back a newer request.
            self.restoring.insert(unit, request);
            return false;
        }
        if request.paused.retries >= 2 {
            self.forget_primary(unit);
            return true;
        }
        let mut paused = request.paused;
        paused.at = now;
        paused.retries += 1;
        self.paused.insert(unit, paused);
        true
    }

    /// L2 has reported every refusal from the previous tick; the rest were
    /// accepted and must not retain a phantom pending-ack marker.
    pub(super) fn expire_restore_feedback(&mut self, now: u64) {
        self.restoring.retain(|_, request| request.at >= now);
        // Board delivers receipts synchronously. Drop stale metadata if an
        // external test drove think without running the board.
        self.pending_orders.retain(|_,p|p.at>=now);
        self.superseded_orders.clear();
    }

    /// Handoff of one *specific* old strategic goal. Another owner may have
    /// already submitted a higher-priority proposal this tick; its rollback
    /// snapshot must not resurrect our old goal if L2 later refuses it.
    /// A proposal for the same exact goal is presumed to be the newer owner
    /// and is never removed here. Only Attack/Move are retired by ordinary.
    pub(super) fn retire_primary(&mut self, unit: u64, expected: Goal) -> bool {
        if self.primary.get(&unit).copied()!=Some(expected) {return false;}
        if self.pending_orders.get(&unit).is_some_and(|p|p.goal==expected) {
            return false;
        }
        fn matching(runtime:UnitRuntime,goal:Goal)->bool {
            match goal {
                Goal::Attack{target}=>runtime.kind==TrackedKind::Attack
                    && runtime.target==Some(target),
                Goal::Capture{target}=>runtime.kind==TrackedKind::Capture
                    &&runtime.target==Some(target),
                Goal::Enter{target}|Goal::Grind{target}=>runtime.kind==TrackedKind::Enter
                    &&runtime.target==Some(target),
                Goal::Move{cell}=>runtime.kind==TrackedKind::Move
                    && runtime.cell==Some(cell),
                Goal::AttackMove{cell}=>runtime.kind==TrackedKind::AttackMove
                    && runtime.cell==Some(cell),
                Goal::Guard=>runtime.kind==TrackedKind::Guard&&runtime.cell.is_none(),
                Goal::GuardAt{cell}=>runtime.kind==TrackedKind::Guard
                    &&runtime.cell==Some(cell),
                _=>false,
            }
        }
        if let Some(proposal)=self.pending_orders.get_mut(&unit) {
            if proposal.before.primary==Some(expected) {
                proposal.before.primary=None;
                proposal.before.paused=None;
                proposal.before.restoring=None;
                if proposal.before.runtime.is_some_and(|r|matching(r,expected)) {
                    proposal.before.runtime=None;
                }
            }
        }
        let old_runtime=self.pending_orders.get(&unit).is_none()
            && self.intents.get(&unit).is_some_and(|r|matching(*r,expected));
        self.primary.remove(&unit);
        self.paused.remove(&unit);
        self.restoring.remove(&unit);
        if old_runtime {self.intents.remove(&unit);}
        true
    }

    /// A TaskLedger terminal observation/expiry retires its matching
    /// Tracker state, not another strategic primary or a safety interrupt.
    /// Never clear a same-frame proposal here; the receipt owns that journal.
    pub(super) fn retire_ended_job(&mut self,actor:u64,job:super::tasks::Job){
        use super::tasks::JobKind;
        if self.pending_orders.contains_key(&actor){return;}
        let matches=|goal:Goal|match (job.kind,goal){
            (JobKind::Crate|JobKind::Yard|JobKind::Counter,Goal::Move{cell})=>
                job.cell==Some(cell),
            (JobKind::Engineer|JobKind::Bridge|JobKind::Spy|JobKind::Garrison,
                Goal::Capture{target})=>job.target==Some(target),
            (JobKind::Bunker,Goal::Enter{target})=>job.target==Some(target),
            (JobKind::Recycle,Goal::Grind{target})=>job.target==Some(target),
            (JobKind::Disarm|JobKind::Counter,Goal::Attack{target})=>
                job.target==Some(target),
            _=>false,
        };
        if let Some(goal)=self.primary.get(&actor).copied().filter(|g|matches(*g)){
            self.retire_primary(actor,goal);
        }
        let old_runtime=self.intents.get(&actor).is_some_and(|runtime|{
            let goal=match runtime.kind{
                TrackedKind::Move=>runtime.cell.map(|cell|Goal::Move{cell}),
                TrackedKind::Attack|TrackedKind::Engage=>
                    runtime.target.map(|target|Goal::Attack{target}),
                TrackedKind::Capture=>runtime.target.map(|target|Goal::Capture{target}),
                TrackedKind::Enter=>runtime.target.map(|target|
                    if job.kind==JobKind::Recycle{Goal::Grind{target}}else{Goal::Enter{target}}),
                _=>None,
            };
            goal.is_some_and(matches)
        });
        if old_runtime{self.intents.remove(&actor);}
    }

    /// Release only this director's already admitted temporary wall shot.
    /// A different live native order, a new proposal or the old underlying
    /// strategic primary must survive the handoff unchanged.
    pub(super) fn retire_breach(&mut self,unit:u64,cell:(u16,u16))->bool {
        if self.pending_orders.contains_key(&unit){return false;}
        if !self.intents.get(&unit).is_some_and(|r|
            r.kind==TrackedKind::Breach&&r.cell==Some(cell)) {return false;}
        self.intents.remove(&unit);
        if !self.primary.contains_key(&unit){self.paused.remove(&unit);}
        true
    }

    /// Discard all standing primary and pending-proposal state for the actor.
    pub(super) fn forget_primary(&mut self, unit: u64) {
        self.pending_orders.remove(&unit);
        self.primary.remove(&unit);
        self.paused.remove(&unit);
        self.restoring.remove(&unit);
    }

    /// Reconcile the player/script scope even when the actor did not
    /// submit an order this frame. This is an explicit ownership transfer,
    /// never an admission refusal.
    pub(super) fn release_scope(&mut self,actors:&std::collections::BTreeSet<u64>){
        if actors.is_empty(){return;}
        for &id in actors{
            self.cancel_for_safety(id);
            self.held.remove(&id);
        }
        self.refused.retain(|(id,_),_|!actors.contains(id));
    }

    /// A new ownership/relocation lifecycle cannot inherit an old hold
    /// or a rejected command from the actor's previous assignment.
    pub(super) fn reset_actor(&mut self,actor:u64) {
        self.cancel_for_safety(actor);
        self.held.remove(&actor);
        self.refused.retain(|(id,_),_|*id!=actor);
    }

    /// Reject a new proposal without treating a still-running native
    /// mission as failed. The exact primary and timestamp prevent an
    /// unrelated older command from losing its lease.
    pub(super) fn discard_unsubmitted(&mut self,now:u64,actor:u64,goal:Goal){
        if self.reject_proposal(now,actor,goal,false){return;}
        if self.intents.get(&actor).is_some_and(|r|
            r.issued_at==now&&self.primary_goal(actor)==Some(goal)
            &&kinds_for(goal).contains(&r.kind)){
            self.intents.remove(&actor);
            self.forget_primary(actor);
        }
        self.tasks.discard_unsubmitted(now,actor,goal);
    }

    /// A safety abort is not a temporary dodge. Never resume its old target
    /// or keep a task reservation for an order that was vetoed.
    pub(super) fn cancel_for_safety(&mut self, unit: u64) {
        if let Some(p)=self.pending_orders.remove(&unit){
            self.superseded_orders.push((unit,p.goal));
        }
        self.intents.remove(&unit);
        self.forget_primary(unit);
        self.tasks.release(unit);
    }

    /// Drop an intent the world does not show.
    ///
    /// An order that was refused, that had no path, or that a later order
    /// cancelled leaves no trace in the simulation, and the intent table used
    /// to go on believing its own record for the intent's whole term: a Move
    /// that never took held a scout in the yard for 450 frames. That is the
    /// heart of the "it asks once and then assumes" behaviour — the brain had
    /// no feedback at all.
    ///
    /// Callers ask for this when the object's own state contradicts the intent,
    /// before [`Self::admits`], so a refused order is asked again next frame
    /// instead of on the term.
    pub(super) fn void(&mut self, unit: u64, kind: TrackedKind) {
        if self
            .intents
            .get(&unit)
            .is_some_and(|tracked| tracked.kind == kind)
        {
            self.intents.remove(&unit);
            self.pending_orders.remove(&unit);
        }
    }

    /// Leave `kind` alone for `unit` until the refusal cools off.
    ///
    /// Called when the world refused the command: the order left no mission
    /// behind, so the intent table would otherwise let the layer below ask
    /// again on the very next frame. Keyed by kind because a refused walk must
    /// not also silence the dodge that would save the same unit.
    pub(super) fn refuse(&mut self, now: u64, unit: u64, kind: TrackedKind) {
        self.refused
            .insert((unit, kind), now.saturating_add(REFUSED_FRAMES));
        // The refusal belongs to the unit's runtime as well, not only to the
        // cool-off table: "this unit has been refused five times" is what
        // separates a unit that cannot act from one that chose not to.
        if let Some(runtime) = self.intents.get_mut(&unit) {
            runtime.refusals = runtime.refusals.saturating_add(1);
        }
    }

    /// How many units are holding an order the world refused at least once:
    /// the reading that says whether a pass is asking for the impossible.
    pub(super) fn retry_due(&self,now:u64,id:u64,kind:TrackedKind)->bool{
        self.refused.get(&(id,kind)).is_none_or(|until|now>=*until)
    }

    pub(super) fn refused_units(&self) -> usize {
        self.intents
            .values()
            .filter(|runtime| runtime.refusals > 0)
            .count()
    }

    /// Record that `unit` has been told to do `kind` at `frame`.
    pub(super) fn record(
        &mut self,
        now: u64,
        unit: u64,
        kind: TrackedKind,
        target: Option<u64>,
        cell: Option<(u16, u16)>,
    ) {
        // Direct records are observed/legacy records, not the provisional
        // request they may replace.
        self.pending_orders.remove(&unit);
        // A command that was taken is no longer refused: clear the term so a
        // later refusal starts a fresh one.
        self.refused.remove(&(unit, kind));
        if kind.temporary() {
            // A native Harvest or an owner's private Job may have no stored
            // primary click. It still needs the same temporary travel lease.
            let retries = self.paused.get(&unit).map_or(0, |held| held.retries);
            self.paused.insert(unit, PausedMission {
                kind, cell, at: now, retries,
            });
        } else {
            // Legacy callers still record before issuing and have no Goal to
            // save. Their new strategic decision supersedes stale recovery.
            self.forget_primary(unit);
        }
        self.intents.insert(
            unit,
            UnitRuntime {
                kind,
                target,
                cell,
                until: now.saturating_add(kind.term()),
                issued_at: now,
                refusals: 0,
                observed_cell: None,
            },
        );
    }

    /// Extend a long-distance native navigation order only while the unit is
    /// actually improves its closest observed distance to the same destination. An unconditional
    /// 450-tick lease is too short for a huge map, but blindly making it 5000
    /// would trap stuck units. Stationary orders keep their original expiry.
    pub(super) fn observe_travel_progress(
        &mut self, now: u64, unit: u64, at: (u16, u16),
        native_destination: Option<(u16, u16)>,
    ) {
        let Some(intent) = self.intents.get_mut(&unit) else { return; };
        if !matches!(intent.kind, TrackedKind::Move | TrackedKind::AttackMove)
            || intent.cell != native_destination || native_destination.is_none()
        { return; }
        let Some(destination)=native_destination else{return;};
        let distance=|cell:(u16,u16)|{
            let dx=i64::from(cell.0)-i64::from(destination.0);
            let dy=i64::from(cell.1)-i64::from(destination.1);
            dx*dx+dy*dy
        };
        if let Some(best)=intent.observed_cell{
            if distance(at)<distance(best){
                intent.until=intent.until.max(now.saturating_add(180));
                intent.observed_cell=Some(at);
            }
        }else{intent.observed_cell=Some(at);}
    }

    /// Drop the units the house no longer has, so the table stays the size of
    /// the army and a recycled id cannot inherit another unit's intent.
    ///
    /// Returns what each dropped unit was last told to do. A unit vanishing from
    /// the house is a death (a sale or a capture goes through the owner and is
    // not in this table as an intent), and the last intent is the only honest
    /// answer to "what was it doing when it died" — the wishlist's "送死".
    pub(super) fn retain(
        &mut self,
        live: &std::collections::BTreeSet<u64>,
    ) -> Vec<(u64, Option<TrackedKind>)> {
        let dropped: Vec<(u64, Option<TrackedKind>)> = self
            .intents
            .keys()
            .filter(|id| !live.contains(id))
            .map(|id| (*id, self.intents.get(id).map(|tracked| tracked.kind)))
            .collect();
        self.pending_orders.retain(|id,_|live.contains(id));
        self.intents.retain(|id, _| live.contains(id));
        self.primary.retain(|id, _| live.contains(id));
        self.paused.retain(|id, _| live.contains(id));
        self.restoring.retain(|id, _| live.contains(id));
        self.held.retain(|id, _| live.contains(id));
        self.refused.retain(|(id, _), _| live.contains(id));
        dropped
    }

    /// Whether `unit` is still holding an intent of one of `kinds`.
    ///
    /// A layer that wants to know whether another layer already owns the unit
    /// asks this rather than reading the record itself: "the advance step is
    /// pushing it" is a question about the intents above, not about this
    /// unit's mission.
    pub(super) fn stands(&self, now: u64, unit: u64, kinds: &[TrackedKind]) -> bool {
        self.intents
            .get(&unit)
            .is_some_and(|tracked| kinds.contains(&tracked.kind) && now < tracked.until)
    }

    /// The live intent's kind, by name, for the log that asks why a claimed
    /// unit is standing still.
    pub(super) fn live_kind(&self, now: u64, unit: u64) -> Option<TrackedKind> {
        let tracked = self.intents.get(&unit)?;
        (now < tracked.until).then_some(tracked.kind)
    }

    /// The live intent with the target it was recorded against, for the log that
    /// asks why a claimed unit is standing still: the order was given against
    /// this object, and the unit is not walking at it.
    pub(super) fn live_intent(&self, now: u64, unit: u64) -> Option<(TrackedKind, Option<u64>)> {
        let tracked = self.intents.get(&unit)?;
        (now < tracked.until).then_some((tracked.kind, tracked.target))
    }

    /// Whether any layer has claimed `unit` inside the current term: a live
    /// intent, or a routine holding it.
    ///
    /// The question "does anything speak for this unit" rather than "is it
    // moving right now" — the census's idle count answers the second and also
    /// catches an order that is in flight.
    pub(super) fn is_claimed(&self, now: u64, unit: u64) -> bool {
        self.intents
            .get(&unit)
            .is_some_and(|tracked| now < tracked.until)
            || self.held.get(&unit).is_some_and(|until| now < *until)
    }

    /// Hand `unit` to a routine until `until`: the routine is its only issuer
    /// for those frames.
    pub(super) fn hold(&mut self, unit: u64, until: u64) {
        self.held.insert(unit, until);
    }

    /// The rank of the intent that owns `unit` right now, when one does.
    ///
    /// The same ladder [`rank`] gives `admits`, asked by the frame's arbiter:
    /// an order's rank is the rank of the intent its caller recorded.
    pub(super) fn rank_of(&self, now: u64, unit: u64) -> Option<u8> {
        self.intents
            .get(&unit)
            .filter(|tracked| now < tracked.until)
            .map(|tracked| rank(tracked.kind))
    }

    /// Whether a routine owns `unit` right now.
    pub(super) fn held(&self, now: u64, unit: u64) -> bool {
        self.held.get(&unit).is_some_and(|until| now < *until)
    }
}

/// The intents a goal may have been recorded under.
///
/// A goal's possible tracked origins, for the board's refused orders.
///
/// Move can mean a scout march, a kite/dodge/avoidance step, or a crush;
/// Attack can mean a micro engagement or a squad attack. The caller must
/// intersect these possible kinds with the unit's *actual live* intent:
/// refusing all possible origins would suppress emergency behaviours that
/// never tried to issue a command at all.
pub(super) fn kinds_for(goal: Goal) -> &'static [TrackedKind] {
    match goal {
        Goal::Attack { .. } => &[TrackedKind::Engage, TrackedKind::Attack],
        Goal::AttackMove { .. } => &[TrackedKind::AttackMove],
        Goal::Move { .. } | Goal::MoveToObject { .. } => &[
            TrackedKind::Move,
            TrackedKind::Dodge,
            TrackedKind::Kite,
            TrackedKind::Avoid,
            // A tank crush is a Move click made by the Engage pilot.
            TrackedKind::Engage,
        ],
        Goal::Guard | Goal::GuardAt { .. } => &[TrackedKind::Guard],
        Goal::Capture { .. } => &[TrackedKind::Capture],
        Goal::Enter { .. } | Goal::Grind { .. } => &[TrackedKind::Enter],
        Goal::Deploy => &[TrackedKind::Deploy],
        Goal::AttackCell { .. } => &[TrackedKind::Breach],
        Goal::Harvest { .. } => &[TrackedKind::Harvest],
        Goal::Stop | Goal::Scatter | Goal::Unload => &[],
    }
}

/// Whether the target has moved far enough for a standing order to be stale.
fn moved(was: Option<(u16, u16)>, now: Option<(u16, u16)>) -> bool {
    let (Some(was), Some(now)) = (was, now) else {
        return was != now;
    };
    let dx = i64::from(was.0) - i64::from(now.0);
    let dy = i64::from(was.1) - i64::from(now.1);
    dx * dx + dy * dy > i64::from(REISSUE_CELLS).pow(2)
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn ap006_ended_job_only_retires_its_matching_primary(){
        use super::super::tasks::JobKind;
        let mut t=Tracker::new();
        t.tasks.claim(10,7,JobKind::Engineer,Some(42),Some((20,20)),(10,20));
        let job=t.tasks.get(7).unwrap();
        t.tasks.release(7);
        t.record_goal(11,7,TrackedKind::Capture,Some(43),Some((21,20)),Goal::Capture{target:43});
        t.retire_ended_job(7,job);
        assert_eq!(t.primary.get(&7),Some(&Goal::Capture{target:43}));
        t.record_goal(12,7,TrackedKind::Capture,Some(42),Some((20,20)),Goal::Capture{target:42});
        t.retire_ended_job(7,job);
        assert!(!t.primary.contains_key(&7));
        assert!(!t.intents.contains_key(&7));
    }

    #[test]
    fn ap005_aim_window_uses_the_previous_matching_admitted_target(){
        let mut tracker=Tracker::new();
        tracker.record_goal(10,7,TrackedKind::Engage,Some(8),Some((20,20)),
            Goal::Attack{target:8});
        assert!(!tracker.recent_native_attack(10,7,8));
        assert!(tracker.recent_native_attack(11,7,8));
        assert!(tracker.recent_native_attack(54,7,8));
        assert!(!tracker.recent_native_attack(55,7,8));
        assert!(!tracker.recent_native_attack(11,7,9));
        tracker.propose_goal(20,7,TrackedKind::Engage,Some(9),Some((21,20)),
            Goal::Attack{target:9});
        assert!(tracker.recent_native_attack(20,7,8));
        assert!(!tracker.recent_native_attack(20,7,9));
    }

    #[test]
    fn u19_refused_purchase_rolls_back_only_its_own_reservations(){
        let mut t=Tracker::new();
        t.reserve_capture_purchase(100,7,1200);
        t.begin_capture_proposal();
        t.reserve_capture_purchase(101,8,900);
        t.reserve_related_prize(101,9,900);
        t.reserve_related_prize(101,7,900);
        t.settle_capture_proposal(false);
        assert!(t.capture_purchase_live(102,7));
        assert!(!t.capture_purchase_live(102,8));
        assert!(!t.capture_purchase_live(102,9));
        assert!(t.capture_purchase_due(102,8));
        t.begin_capture_proposal();
        t.reserve_capture_purchase(103,8,900);
        t.settle_capture_proposal(true);
        assert!(t.capture_purchase_live(104,8));
    }

    #[test]
    fn v61_capture_plan_is_finite_and_related_prizes_do_not_count_as_purchases() {
        let mut t=Tracker::new();
        t.reserve_capture_purchase(100,7,1200);
        t.reserve_related_prize(100,8,1200);
        assert!(t.capture_purchase_live(1299,7));
        assert!(t.capture_purchase_live(1299,8));
        assert!(!t.capture_purchase_due(1299,7));
        assert!(t.capture_purchase_due(1299,8));
        t.reserve_capture_purchase(1200,7,1200);
        assert!(!t.capture_purchase_live(1300,7));
        assert!(!t.capture_purchase_live(1300,8));
        assert!(!t.capture_purchase_due(2199,7));
        assert!(t.capture_purchase_due(2200,7));
        t.reserve_capture_purchase(2200,7,900);
        assert!(t.capture_purchase_live(2200,7));
        t.cancel_capture_purchase(2300,7);
        assert!(!t.capture_purchase_live(2300,7));
    }

    /// A toggle issued twice is the bug this layer exists for: the second
    /// press undoes the first, so the answer has to be no until the pose has
    /// had time to take.
    #[test]
    fn a_toggle_is_not_issued_twice() {
        let mut tracker = Tracker::new();
        assert!(tracker.admits(0, 7, TrackedKind::Deploy, None, None));
        tracker.record(0, 7, TrackedKind::Deploy, None, None);
        assert!(
            !tracker.admits(10, 7, TrackedKind::Deploy, None, None),
            "the pose is still being taken"
        );
        assert!(
            tracker.admits(60, 7, TrackedKind::Deploy, None, None),
            "and may be asked again once it has"
        );
    }

    /// An order is stale when its target walks away, even though nothing about
    /// the order itself has changed and it has not expired.
    #[test]
    fn an_order_is_repeated_when_its_target_moves() {
        let mut tracker = Tracker::new();
        let target = 9;
        tracker.record(0, 7, TrackedKind::Attack, Some(target), Some((20, 20)));
        assert!(
            !tracker.admits(10, 7, TrackedKind::Attack, Some(target), Some((21, 20))),
            "one cell is a shuffle, not a move"
        );
        assert!(
            tracker.admits(10, 7, TrackedKind::Attack, Some(target), Some((25, 20))),
            "five cells is the target walking away"
        );
    }

    /// A different intent is a new decision, not a repeat of the old one.
    #[test]
    fn a_different_intent_is_admitted_at_once() {
        let mut tracker = Tracker::new();
        tracker.record(0, 7, TrackedKind::Guard, None, None);
        assert!(tracker.admits(1, 7, TrackedKind::Attack, Some(9), None));
    }

    /// A unit a routine owns is not told anything by the layers above it.
    #[test]
    fn a_held_unit_is_left_to_its_routine() {
        let mut tracker = Tracker::new();
        tracker.hold(7, 100);
        assert!(!tracker.admits(10, 7, TrackedKind::Guard, None, None));
        assert!(tracker.admits(101, 7, TrackedKind::Guard, None, None));
    }

    /// A refused command is not asked again on the next frame: the world left
    /// no mission behind, so the refusal term is the only thing holding the
    /// layer back. Without it the same order is re-decided and re-sent every
    /// frame — the command storm.
    #[test]
    fn a_refused_command_cools_off() {
        let mut tracker = Tracker::new();
        tracker.refuse(100, 7, TrackedKind::Move);
        assert!(
            !tracker.admits(101, 7, TrackedKind::Move, None, Some((10, 10))),
            "the refusal still stands"
        );
        assert!(
            tracker.admits(131, 7, TrackedKind::Move, None, Some((10, 10))),
            "and is retried once it has cooled"
        );
    }

    /// A refusal of one kind does not silence another: a walk the world refused
    /// must not also stop the dodge that would keep the unit alive.
    #[test]
    fn a_refusal_is_per_kind() {
        let mut tracker = Tracker::new();
        tracker.refuse(0, 7, TrackedKind::Move);
        assert!(!tracker.admits(10, 7, TrackedKind::Move, None, Some((0, 0))));
        assert!(tracker.admits(10, 7, TrackedKind::Dodge, None, Some((1, 0))));
    }

    /// One ladder for the whole brain: whoever owns the unit outranks the
    /// asker, so no pass has to carry its own list of kinds to defer to.
    /// The lists that used to live in `advance`, `avoidance` and `micro` were
    /// three copies of this rule, and a rule added to one was a hole in the
    /// next — which is why fixing one unit's walk kept breaking another's.
    #[test]
    fn a_stronger_intent_owns_the_unit_until_its_term_runs() {
        let mut tracker = Tracker::new();
        // A kite step outranks the fight it is stepping out of.
        tracker.record(0, 7, TrackedKind::Kite, None, Some((10, 10)));
        assert!(
            !tracker.admits(1, 7, TrackedKind::Engage, Some(9), None),
            "an attack does not interrupt a kite step"
        );
        assert!(
            !tracker.admits(1, 7, TrackedKind::AttackMove, None, Some((20, 20))),
            "nor does a march"
        );
        // A step out from under a shell outranks the kite.
        assert!(tracker.admits(1, 7, TrackedKind::Dodge, None, Some((11, 10))));
        // A guard is the weakest order a unit takes.
        let mut guard = Tracker::new();
        guard.record(0, 7, TrackedKind::Guard, None, None);
        assert!(
            guard.admits(1, 7, TrackedKind::AttackMove, None, Some((20, 20))),
            "a guard does not hold a unit against the march"
        );
        // A breach outranks the detour around the wall it is shooting.
        let mut breach = Tracker::new();
        breach.record(0, 7, TrackedKind::Breach, None, Some((10, 10)));
        assert!(!breach.admits(1, 7, TrackedKind::Avoid, None, Some((11, 10))));
        // And it expires on its own term.
        assert!(breach.admits(90, 7, TrackedKind::Avoid, None, Some((11, 10))));
    }
    /// A tactical response replaces the active engine order without erasing
    /// the strategic destination that should be resumed afterwards.
    #[test]
    fn temporary_overrides_preserve_the_primary_mission() {
        let mut tracker = Tracker::new();
        let primary = crate::sim::control::Goal::AttackMove { cell: (40, 22) };
        tracker.record_goal(
            0, 7, TrackedKind::AttackMove, None, Some((40, 22)), primary,
        );
        tracker.record_goal(
            5, 7, TrackedKind::Dodge, None, Some((12, 10)),
            crate::sim::control::Goal::Move { cell: (12, 10) },
        );
        assert_eq!(tracker.primary_goal(7), Some(primary));

        let replacement = crate::sim::control::Goal::Attack { target: 91 };
        tracker.record_goal(
            20, 7, TrackedKind::Attack, Some(91), None, replacement,
        );
        assert_eq!(
            tracker.primary_goal(7),
            Some(replacement),
            "a new strategic order replaces the old primary"
        );
    }

    /// Two tactical interventions are *re-evaluated*, never stacked as old
    /// movement coordinates. The latest dodge keeps the primary suspended
    /// even after the preceding kite term has elapsed.
    #[test]
    fn nested_overrides_wait_for_the_latest_intervention() {
        let mut tracker = Tracker::new();
        let mission = Goal::AttackMove { cell: (60, 40) };
        tracker.record_goal(
            0, 7, TrackedKind::AttackMove, None, Some((60, 40)), mission,
        );
        tracker.record_goal(
            10, 7, TrackedKind::Kite, None, Some((12, 10)),
            Goal::Move { cell: (12, 10) },
        );
        tracker.record_goal(
            20, 7, TrackedKind::Dodge, None, Some((13, 10)),
            Goal::Move { cell: (13, 10) },
        );
        assert!(tracker.pending_resume(31, 7).is_none());
        assert_eq!(tracker.pending_resume(32, 7).map(|(goal, _)| goal), Some(mission));
        assert_eq!(tracker.primary_goal(7), Some(mission));
        // A legacy strategic order supersedes the pending resume; it carries
        // no Goal, so replaying the previous plan after it would be unsafe.
        tracker.record(33, 7, TrackedKind::Guard, None, None);
        assert!(tracker.pending_resume(33, 7).is_none());
        assert_eq!(tracker.primary_goal(7), None);
    }

    /// The board can refuse a restore after L3 admitted it. Retry only the
    /// saved primary, with the rejected kind's cooldown; repeated refusals
    /// eventually give normal planners a chance to choose a different goal.
    #[test]
    fn a_refused_restore_retries_then_abandons_without_a_command_storm() {
        let mut tracker = Tracker::new();
        let mission = Goal::Move { cell: (40, 40) };
        tracker.record_goal(
            0, 7, TrackedKind::Move, None, Some((40, 40)), mission,
        );
        tracker.record_goal(
            10, 7, TrackedKind::Dodge, None, Some((11, 11)),
            Goal::Move { cell: (11, 11) },
        );
        for (at, retry) in [(22, 1), (54, 2), (86, 3)] {
            let (_, paused) = tracker.pending_resume(at, 7).expect("paused primary");
            tracker.record_goal(
                at, 7, TrackedKind::Move, None, Some((40, 40)), mission,
            );
            tracker.restore_requested(at, 7, mission, paused);
            tracker.void(7, TrackedKind::Move);
            tracker.refuse(at, 7, TrackedKind::Move);
            tracker.restore_refused(at, 7, mission);
            assert!(
                !tracker.admits(at + 1, 7, TrackedKind::Move, None, Some((40, 40))),
                "L2 rejection {retry} must be throttled"
            );
        }
        assert!(tracker.pending_resume(87, 7).is_none());
        assert_eq!(tracker.primary_goal(7), None);
    }

    /// Recoverable orders are deliberately narrower than arbitrary clicks:
    /// D toggles, Scatter and Stop cannot be safely replayed.
    #[test]
    fn one_shot_goals_are_never_stored_as_primary_missions() {
        let mut tracker = Tracker::new();
        tracker.record_goal(0, 7, TrackedKind::Deploy, None, None, Goal::Deploy);
        assert_eq!(tracker.primary_goal(7), None);
        tracker.record_goal(5, 7, TrackedKind::Dodge, None, Some((12, 12)),
            Goal::Move { cell: (12, 12) });
        assert!(tracker.pending_resume(30, 7).is_none());
    }

    /// Removing a unit or handing it back to the player must not leave a stale
    /// strategic order that can be resumed when that id is seen again.
    #[test]
    fn primary_missions_are_forgotten_with_their_actor() {
        let mut tracker = Tracker::new();
        tracker.record_goal(
            0, 7, TrackedKind::Move, None, Some((30, 30)),
            crate::sim::control::Goal::Move { cell: (30, 30) },
        );
        tracker.forget_primary(7);
        assert_eq!(tracker.primary_goal(7), None);
    }


    /// A transport seat has a reservation while its passenger walks there.
    /// Counting current occupants alone loses this race on a crowded frame.
    #[test]
    fn enter_intents_reserve_a_transport_until_refused_or_expired() {
        let mut tracker = Tracker::new();
        for id in [41,42] {
            tracker.record_goal(10,id,TrackedKind::Enter,Some(600),Some((8,8)),
                Goal::Enter { target: 600 });
        }
        let seats: Vec<u64> = tracker.pending_enterers(11,600).collect();
        assert_eq!(seats,vec![41,42]);
        assert_eq!(tracker.pending_enterers(11,601).count(),0);
        tracker.void(41,TrackedKind::Enter);
        assert_eq!(tracker.pending_enterers(11,600).collect::<Vec<_>>(),vec![42]);
        assert_eq!(tracker.pending_enterers(10_000,600).count(),0);
    }

}

#[cfg(all(test, tests_sim_p_s))]
mod v18_garrison_lease_tests {
    use super::*;

    #[test]
    fn garrison_walks_hold_seats_only_while_their_intents_are_live() {
        let mut tracker = Tracker::new();
        tracker.record(100, 7, TrackedKind::Capture, Some(42), Some((4, 4)));
        tracker.record(101, 8, TrackedKind::Capture, Some(42), Some((4, 4)));
        tracker.record(101, 9, TrackedKind::Capture, Some(43), Some((6, 6)));
        let enroute: Vec<_> = tracker.pending_captures(102, 42).collect();
        assert_eq!(enroute, vec![7, 8]);
        tracker.void(7, TrackedKind::Capture);
        assert_eq!(tracker.pending_captures(102, 42).collect::<Vec<_>>(), vec![8]);
        assert!(tracker.pending_captures(100_000, 42).next().is_none());
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v22_long_map_progress_tests {
    use super::*;

    #[test]
    fn progressing_march_keeps_intent_but_stationary_march_expires() {
        let mut moving = Tracker::new();
        moving.record_goal(0, 7, TrackedKind::Move, None, Some((180, 180)),
            Goal::Move { cell: (180, 180) });
        moving.observe_travel_progress(100, 7, (20, 20), Some((180, 180)));
        moving.observe_travel_progress(400, 7, (80, 80), Some((180, 180)));
        assert!(!moving.admits(451, 7, TrackedKind::Move,
            None, Some((180, 180))), "real movement extends the live order");
        assert!(moving.admits(590, 7, TrackedKind::Move,
            None, Some((180, 180))), "it must expire if progress stops");

        let mut stuck = Tracker::new();
        stuck.record_goal(0, 8, TrackedKind::Move, None, Some((180, 180)),
            Goal::Move { cell: (180, 180) });
        stuck.observe_travel_progress(400, 8, (20, 20), Some((180, 180)));
        stuck.observe_travel_progress(500, 8, (20, 20), Some((180, 180)));
        assert!(stuck.admits(500, 8, TrackedKind::Move,
            None, Some((180, 180))), "standing still cannot renew a march");
    }
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn u1_tactical_step_without_primary_is_observable() {
    let mut tracker=Tracker::new();
    tracker.record_goal(100,9,TrackedKind::Dodge,None,Some((12,10)),
        Goal::Move{cell:(12,10)});
    assert_eq!(tracker.primary_goal(9),None);
    assert!(tracker.pending_resume(130,9).is_none());
    let step=tracker.paused_override(9).expect("native owner's temporary step");
    assert_eq!(step.cell,Some((12,10)));
    tracker.complete_resume(9);
    assert!(tracker.paused_override(9).is_none());
}

#[cfg(all(test,tests_sim_p_s))]
mod u23_proposal_regression {
    use super::*;
    #[test]
    fn veto_new_capture_preserves_older_native_job(){
        use super::super::tasks::JobKind;
        let mut t=Tracker::new();
        let old=Goal::Capture{target:101};
        let new=Goal::Capture{target:102};
        t.record_goal(10,1,TrackedKind::Capture,Some(101),Some((2,2)),old);
        t.tasks.claim(10,1,JobKind::Engineer,Some(101),Some((2,2)),(1,1));
        t.discard_unsubmitted(11,1,new);
        assert_eq!(t.primary_goal(1),Some(old));
        assert_eq!(t.tasks.get(1).unwrap().target,Some(101));
        t.record_goal(12,1,TrackedKind::Capture,Some(102),Some((3,3)),new);
        t.tasks.claim_requested(12,1,JobKind::Engineer,Some(102),Some((3,3)),(1,1),new);
        t.discard_unsubmitted(12,1,new);
        assert!(t.primary_goal(1).is_none());
        assert_eq!(t.tasks.get(1).unwrap().target,Some(101));
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod u24_receipt_regression {
    use super::*;
    #[test]
    fn losing_same_frame_primary_never_becomes_the_dodges_resume_target(){
        let mut tracker=Tracker::new();
        let old=Goal::Attack{target:10};
        let new=Goal::Move{cell:(90,90)};
        let dodge=Goal::Move{cell:(12,12)};
        tracker.record_goal(1,7,TrackedKind::Attack,Some(10),Some((40,40)),old);
        tracker.propose_goal(2,7,TrackedKind::Move,None,Some((90,90)),new);
        tracker.propose_goal(2,7,TrackedKind::Dodge,None,Some((12,12)),dodge);
        assert_eq!(tracker.primary_goal(7),Some(old));
        tracker.admit_proposal(2,7,dodge);
        assert!(!tracker.proposal_matches(2,7,dodge));
        assert_eq!(tracker.primary_goal(7),Some(old));
    }

    #[test]
    fn deferred_move_restores_prior_attack_without_new_refusal(){
        let mut tracker=Tracker::new();
        let old=Goal::Attack{target:10};
        let new=Goal::Move{cell:(90,90)};
        tracker.record_goal(1,7,TrackedKind::Attack,Some(10),Some((40,40)),old);
        tracker.propose_goal(2,7,TrackedKind::Move,None,Some((90,90)),new);
        assert!(tracker.reject_proposal(2,7,new,false));
        assert_eq!(tracker.primary_goal(7),Some(old));
        assert!(tracker.stands(2,7,&[TrackedKind::Attack]));
        assert!(!tracker.refused.contains_key(&(7,TrackedKind::Move)));
    }

    #[test]
    fn ordinary_rally_handoff_retires_exact_primary_without_touching_other_goals(){
        let mut t=Tracker::new();
        let old=Goal::Move{cell:(20,20)};
        t.record_goal(10,7,TrackedKind::Move,None,Some((20,20)),old);
        assert!(!t.retire_primary(7,Goal::Move{cell:(30,30)}));
        assert_eq!(t.primary_goal(7),Some(old));
        assert!(t.retire_primary(7,old));
        assert_eq!(t.primary_goal(7),None);
        assert_eq!(t.live_kind(11,7),None);
    }

    #[test]
    fn temporary_rejection_cannot_resurrect_abandoned_rally(){
        let mut t=Tracker::new();
        let old=Goal::Move{cell:(20,20)};
        let dodge=Goal::Move{cell:(12,12)};
        t.record_goal(10,7,TrackedKind::Move,None,Some((20,20)),old);
        t.propose_goal(11,7,TrackedKind::Dodge,None,Some((12,12)),dodge);
        assert!(t.retire_primary(7,old));
        assert!(t.proposal_matches(11,7,dodge));
        assert!(t.reject_proposal(11,7,dodge,true));
        assert_eq!(t.primary_goal(7),None);
        assert_eq!(t.live_kind(12,7),None);
    }

    #[test]
    fn releasing_an_admitted_joint_guard_does_not_leave_a_phantom_hold(){
        let mut t=Tracker::new();
        t.record_goal(10,7,TrackedKind::Guard,None,None,Goal::Guard);
        assert!(t.retire_primary(7,Goal::Guard));
        assert!(t.primary_goal(7).is_none());
        assert_eq!(t.live_kind(11,7),None);
    }

    #[test]
    fn releasing_an_attackmove_preserves_an_unrelated_pending_owner(){
        let mut t=Tracker::new();
        let old=Goal::AttackMove{cell:(20,20)};
        let next=Goal::Move{cell:(30,30)};
        t.record_goal(10,7,TrackedKind::AttackMove,None,Some((20,20)),old);
        t.propose_goal(11,7,TrackedKind::Move,None,Some((30,30)),next);
        assert!(!t.retire_primary(7,old));
        assert_eq!(t.primary_goal(7),Some(next));
        assert!(t.proposal_matches(11,7,next));
        assert!(t.reject_proposal(11,7,next,false));
        assert_eq!(t.primary_goal(7),Some(old));
        assert!(t.retire_primary(7,old));
        assert_eq!(t.live_kind(12,7),None);
    }

    #[test]
    fn release_wall_shot_never_steals_newer_pending_or_old_primary(){
        let mut t=Tracker::new();
        let primary=Goal::AttackMove{cell:(20,20)};
        t.record_goal(10,7,TrackedKind::AttackMove,None,Some((20,20)),primary);
        t.propose_goal(11,7,TrackedKind::Breach,None,Some((40,40)),
            Goal::AttackCell{cell:(40,40)});
        assert!(!t.retire_breach(7,(40,40)),"pending shot cannot be retired");
        t.admit_proposal(11,7,Goal::AttackCell{cell:(40,40)});
        t.propose_goal(12,7,TrackedKind::Move,None,Some((5,5)),
            Goal::Move{cell:(5,5)});
        assert!(!t.retire_breach(7,(40,40)),"a newer pending order owns this actor");
        assert!(t.reject_proposal(12,7,Goal::Move{cell:(5,5)},false));
        assert!(!t.retire_breach(7,(41,40)),"a different wall is not ours");
        assert!(t.retire_breach(7,(40,40)));
        assert_eq!(t.primary_goal(7),Some(primary));
        assert_eq!(t.live_kind(12,7),None);
    }

    #[test]
    fn newer_primary_same_actor_is_not_cancelled_by_old_handoff(){
        let mut t=Tracker::new();
        let old=Goal::Move{cell:(20,20)};
        let new=Goal::Move{cell:(40,40)};
        t.record_goal(10,7,TrackedKind::Move,None,Some((20,20)),old);
        t.propose_goal(11,7,TrackedKind::Move,None,Some((40,40)),new);
        assert!(!t.retire_primary(7,old));
        assert_eq!(t.primary_goal(7),Some(new));
        assert!(t.proposal_matches(11,7,new));
    }

    #[test]
    fn late_refusal_cannot_restore_deliberately_cancelled_owner(){
        let mut tracker=Tracker::new();
        let old=Goal::Attack{target:10};
        let new=Goal::Move{cell:(90,90)};
        tracker.record_goal(1,7,TrackedKind::Attack,Some(10),Some((40,40)),old);
        tracker.propose_goal(2,7,TrackedKind::Move,None,Some((90,90)),new);
        tracker.cancel_for_safety(7);
        assert!(!tracker.reject_proposal(2,7,new,true));
        assert!(tracker.primary_goal(7).is_none());
    }

    #[test]
    fn same_actor_same_native_goal_cannot_settle_another_modules_provisional_state(){
        let mut tracker=Tracker::new();
        let mut out=Outbox::default();
        let goal=Goal::Attack{target:901};
        assert!(out.want(7,6,goal));
        tracker.propose_goal(40,7,TrackedKind::Attack,Some(901),None,goal);
        assert!(out.claim_winner(7,goal,ProposalOwner::Joint));
        assert!(tracker.tag_pending_owner(40,7,goal,ProposalOwner::Joint));
        // The higher rank wins despite producing the SAME click.
        assert!(out.want(7,2,goal));
        out.resolve();
        assert!(!out.winner_is(7,goal,ProposalOwner::Joint));
        assert_eq!(tracker.reconcile_proposals(40,&out),vec![(7,goal)]);
        assert!(!tracker.proposal_matches(40,7,goal));
    }

    #[test]
    fn final_same_goal_rewrite_cannot_admit_the_original_joint_task(){
        let mut tracker=Tracker::new();
        let mut out=Outbox::default();
        let wall=Goal::AttackCell{cell:(44,45)};
        assert!(out.want(8,3,wall));
        tracker.propose_goal(500,8,TrackedKind::Breach,None,Some((44,45)),wall);
        assert!(out.claim_winner(8,wall,ProposalOwner::Joint));
        assert!(tracker.tag_pending_owner(500,8,wall,ProposalOwner::Joint));
        out.resolve();
        // A later reviewer drops and recreates the same native order.
        out.review_retain_orders(|o|o.actor!=8);
        out.review_push_order(crate::sim::control::intent::Order{actor:8,goal:wall});
        assert_eq!(tracker.reconcile_proposals(500,&out),vec![(8,wall)]);
        assert!(!tracker.proposal_matches(500,8,wall));
        assert_eq!(out.orders.len(),1);
    }

    #[test]
    fn final_filter_settles_a_removed_proposal(){
        let mut tracker=Tracker::new();
        let new=Goal::Move{cell:(90,90)};
        tracker.propose_goal(2,7,TrackedKind::Move,None,Some((90,90)),new);
        assert_eq!(tracker.reconcile_proposals(2,&Outbox::default()),vec![(7,new)]);
        assert!(tracker.primary_goal(7).is_none());
        assert!(!tracker.stands(2,7,&[TrackedKind::Move]));
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod u25_progress {
    use super::*;
    #[test]
    fn oscillation_does_not_renew_long_range_movement(){
        let mut t=Tracker::new();
        let dest=(180,180);
        t.record_goal(0,7,TrackedKind::Move,None,Some(dest),Goal::Move{cell:dest});
        t.observe_travel_progress(100,7,(20,20),Some(dest));
        t.observe_travel_progress(400,7,(80,80),Some(dest));
        assert!(t.stands(500,7,&[TrackedKind::Move]));
        t.observe_travel_progress(550,7,(79,79),Some(dest));
        t.observe_travel_progress(575,7,(80,80),Some(dest));
        assert!(!t.stands(581,7,&[TrackedKind::Move]));
    }
    #[test]
    fn scope_transfer_clears_runtime_and_backoff_without_a_proposal(){
        let mut t=Tracker::new();
        t.record_goal(10,7,TrackedKind::Attack,Some(8),Some((30,30)),Goal::Attack{target:8});
        t.hold(7,100);
        t.refuse(10,7,TrackedKind::Move);
        t.release_scope(&std::collections::BTreeSet::from([7]));
        assert!(t.primary_goal(7).is_none());
        assert!(!t.held(11,7));
        assert!(t.retry_due(11,7,TrackedKind::Move));
        assert!(t.live_kind(11,7).is_none());
    }
}
