//! The control board: the one place a frame's requests become commands.
//!
//! Per frame, in this order:
//!
//! 1. the brain **thinks** against a fresh projection and answers orders and
//!    intents;
//! 2. what a factory has finished is taken out of it, so a finished build
//!    never blocks its own category;
//! 3. attached objects are stepped — garbage-collected, then the rotation for
//!    this frame — and each routine's answer becomes a goal.
//!
//! Each command passes the domain, budget and actor gates before it is
//! stamped with the house and current tick and submitted to the simulation's
//! command queue. The same admission applies to a retail brain, a script and
//! a managed routine, and a refusal is *counted and
//! reported*, never silent. A unit that stops is either waiting on a native
//! transition (`NotReady`) or has left the house's control (rejected), and the
//! counters say which.
//!
//! Nothing above this file may issue a command on its own — that is the whole
//! contract. The board writes no simulation state except through the owners it
//! calls, and owns no gameplay rule.

use std::collections::{BTreeMap,BTreeSet};

use crate::rules::ruleset::RuleSet;
use crate::sim::behavior::managed::{FallbackReason, MicroKind, MicroParams};
use crate::sim::behavior::order::{ApplyOutcome, Funnel};
use crate::sim::behavior::view::ThreatView;
use crate::sim::behavior::{Goal, MicroStep};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::control::brain::{Brain, Outbox};
use crate::sim::control::budget::Budget;
use crate::sim::control::intent::{
    AdmissionDelay, AdmissionRefusal, AdmissionStatus, Intent, IntentReceipt, Order, OrderReceipt, OrderStatus,
};
use crate::sim::control::micro::{ManagedReceipt, MicroTable};
use crate::sim::control::observation::Observation;
use crate::sim::control::player_authority::PlayerAuthority;
use crate::sim::intern::InternedId;
use crate::sim::production::ProductionCategory;
use crate::sim::world::{LocalCommandAdmission, Simulation};

/// The categories whose product leaves a factory as a unit, and which
/// `Place_Production` therefore takes without a cell: everything a factory
/// makes that is not a building.
const MOBILE_CATEGORIES: [ProductionCategory; 4] = [
    ProductionCategory::Infantry,
    ProductionCategory::Vehicle,
    ProductionCategory::Aircraft,
    ProductionCategory::Ship,
];

/// Three independent work switches plus a *separate* player-control-group scope.
///
/// Global toggles all three work switches together, preserving `grouped_only`.
/// The fifth hotkey alternates "only non-grouped" / "only grouped" without
/// changing any work switch. A production queue or superweapon is house-wide;
/// the scope affects only requests that name one or more controllable actors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoPlayDomains {
    pub production: bool,
    pub forces: bool,
    pub abilities: bool,
    /// `false`: drive only units outside the player's 0–9 control groups.
    /// `true`: drive only units that belong to those groups. These are the
    /// *player's* groups, never `AssistBrain`'s tactical `Squads` roster.
    pub grouped_only: bool,
}

impl AutoPlayDomains {
    pub const ALL: Self = Self {
        production: true,
        forces: true,
        abilities: true,
        grouped_only: false,
    };

    pub const NONE: Self = Self {
        production: false,
        forces: false,
        abilities: false,
        grouped_only: false,
    };

    pub const fn any(&self) -> bool {
        self.production || self.forces || self.abilities
    }

    /// Master key: all three work switches on if any is off, otherwise all
    /// three off. This must *never* reset the scope key.
    pub fn toggle_master(&mut self) {
        let next = !(self.production && self.forces && self.abilities);
        self.production = next;
        self.forces = next;
        self.abilities = next;
    }

    /// An actor-scoped command can only touch the selected kind of player
    /// control group. House-scoped construction and powers remain eligible.
    pub fn admits_actor(&self, actor: u64, player_groups: &BTreeSet<u64>) -> bool {
        player_groups.contains(&actor) == self.grouped_only
    }

    pub fn admits(&self, command: &Command) -> bool {
        if belongs_to_production(command) {
            self.production
        } else if belongs_to_abilities(command) {
            self.abilities
        } else {
            self.forces
        }
    }

    pub fn describe(&self) -> String {
        let mut on: Vec<&str> = Vec::new();
        if self.production {
            on.push("build");
        }
        if self.forces {
            on.push("forces");
        }
        if self.abilities {
            on.push("abilities");
        }
        if on.is_empty() {
            return "paused".to_string();
        }
        on.join(" + ")
    }
}

/// Whether a command is an ability rather than the army's own work.
///
/// A superweapon launch is the house's whole hand out of a sidebar button —
/// the missile, the paradrop, the spy plane — and it is the one kind of order
/// a player may want to keep for themselves while the army runs.
pub(super) fn belongs_to_abilities(command: &Command) -> bool {
    matches!(
        command,
        Command::LaunchSuperWeapon { .. }
            | Command::BeginPaidSuperWeapon { .. }
            | Command::CompletePaidSuperWeapon { .. }
            | Command::CancelPaidSuperWeapon { .. }
    )
}

/// Whether a command is the base's work rather than the troops'.
///
/// Production, placement and the commands that tidy a build up are the base's;
/// everything that moves, aims, fires, captures or launches is the forces'.
/// `DeployMcv` counts as the base's because it is how a base starts.
pub(super) fn belongs_to_production(command: &Command) -> bool {
    matches!(
        command,
        Command::QueueProduction { .. }
            | Command::SuspendProduction { .. }
            | Command::CycleProducerFocus { .. }
            | Command::PlaceReadyBuilding { .. }
            | Command::PlaceProducedMobile { .. }
            | Command::CancelProductionByType { .. }
            | Command::SellBuilding { .. }
            | Command::ToggleRepair { .. }
            | Command::SetRally { .. }
            | Command::TogglePrimaryFactory { .. }
            | Command::DeployMcv { .. }
            | Command::UndeployBuilding { .. }
            | Command::SetBuildingOnLine { .. }
            | Command::SellWallAtCell { .. }
    )
}

/// The fifth key gates object-scoped *intents, direct commands, orders and
/// managed attachments*. Production queues and house powers name no actor and
/// are therefore unaffected by group membership. Return policy-suppressed
/// orders without calling the native rejection/backoff path.
fn filter_group_scope(
    out: &mut Outbox,
    domains: AutoPlayDomains,
    player_groups: &BTreeSet<u64>,
) -> (Vec<(u64, Goal)>, Vec<Intent>) {
    let mut suppressed = Vec::new();
    let mut suppressed_intents = Vec::new();
    out.orders.retain(|order| {
        if domains.admits_actor(order.actor, player_groups) {
            true
        } else {
            suppressed.push((order.actor, order.goal));
            false
        }
    });
    out.attachments
        .retain(|request| domains.admits_actor(request.actor, player_groups));
    out.intents.retain(|intent| {
        let keep = actor_of(&intent.clone().command())
            .is_none_or(|actor| domains.admits_actor(actor, player_groups));
        if !keep {
            suppressed_intents.push(intent.clone());
        }
        keep
    });
    out.commands.retain_mut(|command| {
        if let Command::SetRally { producer_ids, .. } = command {
            producer_ids.retain(|actor| domains.admits_actor(*actor, player_groups));
            return !producer_ids.is_empty();
        }
        actor_of(command).is_none_or(|actor| domains.admits_actor(actor, player_groups))
    });
    (suppressed, suppressed_intents)
}

/// Filter temporary input priority before the normal group/domain gate.
/// Keep attack cohort membership intact: a manual supporter must not allow
/// the remaining guns to bypass the all-or-none admission contract.
fn filter_manual_scope(out: &mut Outbox, held: &BTreeSet<u64>,
    requested: AutoPlayDomains, effective: AutoPlayDomains)
    -> (Vec<(u64, Goal)>, Vec<(u64, Goal)>, Vec<Intent>) {
    let mut suppressed = Vec::new();
    let mut deferred = Vec::new();
    let mut waiting = Vec::new();
    if held.is_empty() && requested == effective { return (suppressed, deferred, waiting); }
    let yields = |command: &Command| requested.admits(command) && !effective.admits(command);
    out.orders.retain(|o| {
        if held.contains(&o.actor) { suppressed.push((o.actor, o.goal)); false }
        else if yields(&o.goal.command(o.actor)) { deferred.push((o.actor, o.goal)); false }
        else { true }
    });
    out.attachments.retain(|a| !held.contains(&a.actor) && !(requested.forces && !effective.forces));
    out.intents.retain(|i| {
        let command = i.clone().command();
        let keep = !yields(&command) && actor_of(&command).is_none_or(|id| !held.contains(&id));
        if !keep { waiting.push(i.clone()); }
        keep
    });
    out.commands.retain_mut(|c| {
        if yields(c) { return false; }
        if let Command::SetRally { producer_ids, .. } = c {
            producer_ids.retain(|id| !held.contains(id));
            return !producer_ids.is_empty();
        }
        actor_of(c).is_none_or(|id| !held.contains(&id))
    });
    (suppressed, deferred, waiting)
}

fn any_held(actors: &[u64], held: &BTreeSet<u64>) -> bool {
    actors.iter().any(|id| held.contains(id))
}

fn bot_command_allowed(command: &Command) -> bool {
    actor_of(command).is_some() || belongs_to_production(command)
        || belongs_to_abilities(command) || matches!(command, Command::Cheer)
}

/// Drives one brain and one house.
pub struct ControlBoard {
    brain: Box<dyn Brain>,
    owner: InternedId,
    domains: AutoPlayDomains,
    budget: Budget,
    micro: MicroTable,
    /// Current members of the player's 0–9 control groups. The scope key
    /// chooses whether these or their complement are eligible for automation.
    player_groups: BTreeSet<u64>,
    player_authority: PlayerAuthority,
    /// Commands the gate dropped, and orders the funnel called not-ready.
    /// Diagnostics: the queue is the authority, not these counts.
    rejected: usize,
    not_ready: usize,
    native_capacity_waits: usize,
    budget_waits: usize,
    /// Object orders the brain asked for recently, and the tick each was
    /// asked on. See [`ORDER_ISSUE_COOLDOWN`].
    recent_orders: Vec<(u64, Goal, u64)>,
    /// Managed native receipt totals since the last 600-tick diagnostic.
    /// [queued, standing, deferred, not-ready, refused, no-progress]
    managed_window: [u64; 6],
    managed_tick: u64,
    /// Accepted Move commands by actor/destination/source in a bounded window.
    /// Only recurring hotspots reach the ordinary INFO log.
    move_window: BTreeMap<(u64,u16,u16,u8),u32>,
    /// House requests the brain asked for recently, and the tick each was
    /// asked on. See [`INTENT_ISSUE_COOLDOWN`].
    recent_intents: Vec<(Intent, u64)>,
    authority_generation: u64,
    accepted_attempts: Vec<crate::sim::command_feedback::Admission>,
    native_applied: u64,
    native_refused: u64,
    native_stale: u64,
}

/// How long the same house request is held before the board lets it through
/// again, in frames.
///
/// A request is a fact about the world — a type the yard is already making,
/// a building already waiting for its cell — and the brain's answer to not
/// seeing it take effect is to ask again next frame. Measured on XMP29U2.MAP:
/// one building type was queued 12,898 times in a 24,736-tick match, at a
/// median spacing of one tick, and the yard never finished it.
///
/// One term: long enough for the state to move, short enough that a request
/// held back for a passing reason is not lost.
pub(crate) const INTENT_ISSUE_COOLDOWN: u64 = 15;
/// The one definition shared by admission and decision-side budgeting.
pub(crate) fn intent_on_cooldown(recent: &[(Intent, u64)], tick: u64, intent: &Intent) -> bool {
    recent.iter().any(|(held, at)| held == intent
        && tick.saturating_sub(*at) < INTENT_ISSUE_COOLDOWN)
}

/// How long the same order to the same object is held before the board lets it
/// through again, in frames.
///
/// The funnel answers a unit that is mid-transition with `NotReady`, and the
/// brain's answer to that is to ask again next frame. Measured on Barrel.mmx:
/// one engineer was sent into the same building 321 times in 12,000 ticks, and
/// one tank was sent to the same cell 150 times. A different goal — a new target,
/// a new cell — is a different order and is never held.
const ORDER_ISSUE_COOLDOWN: u64 = 15;

fn order_history_contains(recent:&[(u64,Goal,u64)],tick:u64,actor:u64,goal:&Goal)->bool {
    // A different intervening request supersedes the old duplicate window.
    // Do not silently treat A -> B -> A as an unchanged A.
    recent.iter().rev().find(|(id,_,_)|*id==actor)
        .is_some_and(|(_,old,at)|old==goal&&tick.saturating_sub(*at)<ORDER_ISSUE_COOLDOWN)
}

// Shared initial thresholds with the pre-existing ordinary-order index.
// These are conservative heuristics, not measured optimal cutoffs.
const ORDER_INDEX_MIN_QUERIES: usize = 8;
const ORDER_INDEX_MIN_HISTORY: usize = 64;

fn order_history_lookup(
    recent: &[(u64, Goal, u64)], tick: u64,
    index: Option<&BTreeMap<u64, Goal>>, actor: u64, goal: &Goal,
) -> bool {
    index.map_or_else(
        || order_history_contains(recent, tick, actor, goal),
        |index| index.get(&actor) == Some(goal),
    )
}

fn issued_actor_index(issued: &[Command]) -> BTreeSet<u64> {
    issued.iter().filter_map(actor_of).collect()
}

fn issued_actor_lookup(issued: &[Command], index: Option<&BTreeSet<u64>>, actor: u64) -> bool {
    index.map_or_else(
        || issued.iter().any(|command| actor_of(command) == Some(actor)),
        |index| index.contains(&actor),
    )
}

fn remember_order(
    recent: &mut Vec<(u64, Goal, u64)>, index: Option<&mut BTreeMap<u64, Goal>>,
    actor: u64, goal: Goal, tick: u64,
) {
    // The authoritative history and its insertion order stay unchanged.
    recent.push((actor, goal, tick));
    if let Some(index) = index { index.insert(actor, goal); }
}

fn order_history_index(recent:&[(u64,Goal,u64)],tick:u64)->BTreeMap<u64,Goal> {
    let mut index=BTreeMap::new();
    for (actor,goal,at) in recent {
        if tick.saturating_sub(*at)<ORDER_ISSUE_COOLDOWN {
            index.insert(*actor,*goal);
        }else{index.remove(actor);}
    }
    index
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum OrderAdmission {
    Queued,
    Standing,
    Deferred,
    Waiting(ApplyOutcome),
    Refused(ApplyOutcome),
}
impl OrderAdmission {
    fn remembers_attempt(self)->bool{
        matches!(self,Self::Queued|Self::Standing|Self::Refused(_))
    }

    /// A deferred duplicate is neither a new native request nor progress.
    /// In particular a capacity/budget wait cannot consume refusal retries.
    fn managed_receipt(self)->ManagedReceipt{
        match self{
            Self::Queued => ManagedReceipt::Queued,
            Self::Standing => ManagedReceipt::Standing,
            Self::Deferred | Self::Waiting(ApplyOutcome::Rejected) => ManagedReceipt::Deferred,
            Self::Waiting(ApplyOutcome::NotReady) => ManagedReceipt::NotReady,
            Self::Waiting(ApplyOutcome::Queued) => ManagedReceipt::Deferred,
            Self::Refused(_) => ManagedReceipt::Refused,
        }
    }
}

fn standing_admission(reason:&str)->OrderAdmission{
    if reason=="firing on a target"{OrderAdmission::Deferred}
    else{OrderAdmission::Standing}
}

impl ControlBoard {
    pub fn new(brain: Box<dyn Brain>, owner: InternedId, max_commands_per_frame: usize) -> Self {
        Self {
            brain,
            owner,
            domains: AutoPlayDomains::ALL,
            budget: Budget::new(max_commands_per_frame),
            player_groups: BTreeSet::new(),
            player_authority: PlayerAuthority::default(),
            micro: MicroTable::default(),
            rejected: 0,
            not_ready: 0,
            native_capacity_waits: 0,
            budget_waits: 0,
            recent_intents: Vec::new(),
            recent_orders: Vec::new(),
            authority_generation: 0,
            accepted_attempts: Vec::new(),
            native_applied: 0,
            native_refused: 0,
            native_stale: 0,
            managed_window: [0; 6],
            managed_tick: 0,
            move_window: BTreeMap::new(),
        }
    }

    /// The house every issued command is stamped with. Not necessarily the
    /// local player's: a computer house can be driven the same way.
    pub fn owner(&self) -> InternedId {
        self.owner
    }

    /// Which halves of the work the board lets through now.
    pub fn domains(&self) -> AutoPlayDomains {
        self.domains
    }

    /// Changing scope is a policy handover: detach routines that are no
    /// longer in scope, so a paused retreat cannot fire after the user takes
    /// the unit back or changes the control-group filter.
    pub fn set_domains(&mut self, domains: AutoPlayDomains) {
        let old = self.domains;
        let changed = old.grouped_only != domains.grouped_only;
        self.domains = domains;
        if old != domains {
            self.authority_generation = self.authority_generation.saturating_add(1);
            self.brain.work_scope_changed(domains.production, domains.forces, domains.abilities);
        }
        self.retain_managed_scope();
        if changed {
            self.actor_scope_changed();
        }
    }

    /// Current player control-group membership (not an AI tactical squad).
    pub fn excluded(&self) -> &BTreeSet<u64> {
        &self.player_groups
    }

    /// Set the full projected group membership for this frame. Historical
    /// callers call this `take_back`: the scope key now decides whether the
    /// grouped units are *handed back* or *handed to the AI*.
    pub fn take_back(&mut self, groups: BTreeSet<u64>) {
        if self.player_groups != groups {
            self.player_groups = groups;
            self.authority_generation = self.authority_generation.saturating_add(1);
            self.retain_managed_scope();
            self.actor_scope_changed();
        }
    }

    fn actor_scope_changed(&mut self) {
        // Decisions are synchronous: no old Outbox survives this call.
        // Clear stale dedupe entries for withdrawn actors without cancelling
        // commands that already entered the native queue.
        let domains = self.domains;
        let groups = &self.player_groups;
        self.recent_orders.retain(|(actor, _, _)| domains.admits_actor(*actor, groups));
        self.recent_intents.retain(|(intent, _)| actor_of(&intent.clone().command())
            .is_none_or(|actor| domains.admits_actor(actor, groups)));
        self.brain.actor_scope_changed(domains.grouped_only, groups);
    }

    fn effective_domains(&self) -> AutoPlayDomains {
        self.player_authority.effective(self.domains)
    }

    fn actor_authorized(&self, actor: u64) -> bool {
        self.domains.admits_actor(actor, &self.player_groups)
            && !self.player_authority.active().contains(&actor)
    }

    fn refresh_player_authority(&mut self, sim: &Simulation) {
        let owner = self.owner;
        self.player_authority.refresh(sim.session().tick(), |id| {
            sim.entities().get(id).is_some_and(|e| e.owner() == owner)
                && sim.entities().is_object_alive(id)
                && sim.entities().health(id).is_some_and(|h| h.current() > 0)
        });
        if !self.player_authority.active().is_empty() {
            self.retain_managed_scope();
            let held = self.player_authority.active();
            self.recent_orders.retain(|(id, _, _)| !held.contains(id));
            self.recent_intents.retain(|(intent, _)| {
                actor_of(&intent.clone().command()).is_none_or(|id| !held.contains(&id))
            });
        }
    }

    fn notify_new_manual_holds(&mut self, before: &BTreeSet<u64>) {
        let handed: Vec<_> = self.player_authority.active().difference(before).copied().collect();
        if self.player_authority.active() != before {
            self.authority_generation = self.authority_generation.saturating_add(1);
        }
        if !handed.is_empty() { self.brain.actors_handed_to_player(&handed); }
    }

    /// Explicit selection reservation, independent of the existing fifth key.
    pub fn toggle_manual_reservation(&mut self, sim: &Simulation, rules: &RuleSet,
        selected: &[u64]) -> Option<(bool, usize)> {
        self.refresh_player_authority(sim);
        let eligible: BTreeSet<u64> = selected.iter().copied().filter(|id| {
            sim.entities().get(*id).is_some_and(|e| e.owner() == self.owner)
                && sim.entities().is_object_alive(*id)
                && sim.entities().health(*id).is_some_and(|h| h.current() > 0)
                && !sim.entities().in_limbo(*id)
                && player_controllable(sim, rules, *id)
        }).collect();
        let before = self.player_authority.active().clone();
        let result = self.player_authority.toggle(&eligible);
        self.refresh_player_authority(sim);
        self.notify_new_manual_holds(&before);
        if let Some((reserved, count)) = result {
            log::info!("auto play: ap018_manual_reservation tick={} reserved={reserved} count={count} total={}",
                sim.session().tick(), self.player_authority.reserved_count());
        }
        result
    }

    /// Called only by the offline GUI host before it adds its own commands.
    /// Headless autonomous matches do not sample their own queue as input.
    pub fn respect_pending_input(&mut self, sim: &Simulation) {
        self.refresh_player_authority(sim);
        let pending = sim.pending_command_snapshot();
        if pending.is_empty() { return; }
        let before = self.player_authority.active().clone();
        for envelope in pending {
            if let Command::SynchronizedRecord { record } = &envelope.payload {
                let sender = sim.session().network_source_house(record.house_id())
                    .and_then(|index| sim.houses().order().get(index).copied());
                if sender == Some(self.owner) {
                    if let Some(decoded) = sim.decode_native_command_record(record, envelope.execute_tick) {
                        self.player_authority.observe_pending(&decoded.payload);
                    } else {
                        self.player_authority.observe_pending(&envelope.payload);
                    }
                }
            } else if envelope.owner == self.owner {
                self.player_authority.observe_pending(&envelope.payload);
            }
        }
        self.refresh_player_authority(sim);
        self.notify_new_manual_holds(&before);
    }

    pub fn manual_counts(&self) -> (usize, usize) {
        (self.player_authority.reserved_count(), self.player_authority.lease_count())
    }

    pub fn effective_work(&self) -> AutoPlayDomains { self.effective_domains() }

    fn retain_managed_scope(&mut self) {
        let domains = self.domains;
        let groups = &self.player_groups;
        let held = self.player_authority.active();
        self.micro.retain_scope(|actor| domains.admits_actor(actor, groups) && !held.contains(&actor));
    }

    /// The brain driving the house, for diagnostics.
    pub fn brain_name(&self) -> &'static str {
        self.brain.name()
    }

    pub fn rejected(&self) -> usize {
        self.rejected
    }

    pub fn not_ready(&self) -> usize {
        self.not_ready
    }

    pub fn managed(&self) -> &MicroTable {
        &self.micro
    }

    /// Put an object under a managed routine, with an optional post. `false`
    /// when it is already managed.
    pub fn attach(
        &mut self,
        entity: u64,
        kind: MicroKind,
        params: MicroParams,
        post: Option<(u16, u16)>,
    ) -> bool {
        self.effective_domains().forces
            && self.actor_authorized(entity)
            && self.micro.attach(entity, kind, params, post)
    }

    /// Return an object to the brain's direct orders.
    pub fn detach(&mut self, entity: u64) -> bool {
        self.micro.detach(entity).is_some()
    }

    /// One frame of auto play. Call it before the frame advances.
    ///
    /// Returns the commands it queued, in issue order. They are the client's
    /// only view of what this hand did: a player's press writes its cameo's
    /// `request1` and predicted clock as it clicks
    /// (`Select6AB0C9..6AB94D`), so the client mirrors the same presentation
    /// writes for these orders. The queue stays the authority for the frame.
    pub fn step(&mut self, sim: &mut Simulation, rules: &RuleSet) -> Vec<Command> {
        self.refresh_player_authority(sim);
        self.step_with_current_authority(sim, rules)
    }

    /// Offline GUI entry: the pending-input pass refreshes authority on both
    /// its empty and nonempty paths. Nothing advances the world between that
    /// pass and decisions, so repeating the same refresh is unnecessary.
    pub(crate) fn step_with_pending_input(
        &mut self, sim: &mut Simulation, rules: &RuleSet,
    ) -> Vec<Command> {
        self.respect_pending_input(sim);
        self.step_with_current_authority(sim, rules)
    }

    /// Only the two entry points above may use the refreshed authority.
    fn step_with_current_authority(
        &mut self, sim: &mut Simulation, rules: &RuleSet,
    ) -> Vec<Command> {
        // Reconcile real dispatches even while the policy is paused. This
        // cannot submit anything or reauthorize a withdrawn task.
        let mut executed = sim.command_feedback.drain(self.owner);
        // Facts remain in the engine, but an older authority generation may
        // not advance a withdrawn policy commitment.
        let total=executed.len();
        executed.retain(|receipt| receipt.attempt.authority == self.authority_generation);
        self.native_stale=self.native_stale.saturating_add((total-executed.len()) as u64);
        for receipt in &executed {
            match receipt.status {
                crate::sim::command_feedback::ExecutionStatus::Applied =>
                    self.native_applied=self.native_applied.saturating_add(1),
                crate::sim::command_feedback::ExecutionStatus::Refused =>
                    self.native_refused=self.native_refused.saturating_add(1),
            }
        }
        if !executed.is_empty() { self.brain.native_executions(&executed); }
        debug_assert!(self.accepted_attempts.is_empty());
        let effective = self.effective_domains();
        if sim.session().input_locked() || !effective.any() {
            return Vec::new();
        }
        let owner = self.owner;
        if !sim.houses().contains_key(&owner) {
            return Vec::new();
        }
        self.budget.begin_frame();
        let owner_name = sim.interner().resolve(owner).to_owned();

        let mut issued = Vec::new();

        // 1. Decisions.
        let mut out = Outbox::default();
        {
            let obs = Observation::new(sim, owner)
                .with_control_scope(&self.player_groups, self.domains.grouped_only)
                .with_manual_scope(self.player_authority.active())
                .with_work_scope(effective.production, effective.forces, effective.abilities)
                .with_decision_context(&self.recent_intents);
            self.brain.think(rules, &obs, &mut out);
        }
        if crate::sim::production::trace::enabled() {
            for intent in &out.intents {
                crate::sim::production::trace::board(sim, owner, &intent.clone().command(), "proposed");
            }
        }
        let tick = sim.session().tick();
        let (mut suppressed, deferred, waiting) = filter_manual_scope(
            &mut out, self.player_authority.active(), self.domains, effective,
        );
        let (group_orders, group_intents) =
            filter_group_scope(&mut out, self.domains, &self.player_groups);
        suppressed.extend(group_orders);
        if !deferred.is_empty() {
            let receipts: Vec<_> = deferred.iter().map(|&(actor, goal)| OrderReceipt {
                tick, order: Order { actor, goal }, status: OrderStatus::ManualPriority,
            }).collect();
            self.brain.order_receipts(&receipts);
        }
        let mut scope_receipts = Vec::with_capacity(waiting.len() + group_intents.len());
        for intent in waiting {
            if crate::sim::production::trace::enabled() {
                crate::sim::production::trace::board(
                    sim, owner, &intent.clone().command(), "scope_yield",
                );
            }
            scope_receipts.push(IntentReceipt {
                tick, intent, status: AdmissionStatus::Deferred(AdmissionDelay::ManualPriority),
            });
        }
        scope_receipts.extend(group_intents.into_iter().map(|intent| IntentReceipt {
            tick, intent, status: AdmissionStatus::SuppressedByGroup,
        }));
        if !scope_receipts.is_empty() {
            self.brain.intent_receipts(&scope_receipts);
        }
        if !suppressed.is_empty() {
            let receipts: Vec<_> = suppressed.iter().map(|&(actor, goal)| OrderReceipt {
                tick, order: Order { actor, goal }, status: OrderStatus::SuppressedByScope,
            }).collect();
            self.brain.order_receipts(&receipts);
        }
        self.managed_tick = tick;
        let mut receipts = Vec::with_capacity(out.intents.len());
        for intent in out.intents {
            let status = if intent_on_cooldown(&self.recent_intents, tick, &intent) {
                if crate::sim::production::trace::enabled() {
                    crate::sim::production::trace::board(
                        sim, owner, &intent.clone().command(), "cooldown",
                    );
                }
                AdmissionStatus::Deferred(AdmissionDelay::Cooldown)
            } else {
                self.admit_receipt(sim, rules, &owner_name, intent.clone().command(), &mut issued)
            };
            receipts.push(IntentReceipt { tick, intent, status });
        }
        if !receipts.is_empty() {
            self.brain.intent_receipts(&receipts);
        }
        for receipt in receipts {
            if receipt.status == AdmissionStatus::Queued {
                self.recent_intents.push((receipt.intent, tick));
            }
        }
        self.recent_intents
            .retain(|(_, at)| tick.saturating_sub(*at) < INTENT_ISSUE_COOLDOWN);
        // Objects the brain hands to a managed routine. Consumed before the
        // orders below, because a routine is its object's only issuer: the
        // order the brain also asked for this frame is dropped by the
        // `is_managed` guard rather than issued and then overwritten.
        for request in out.attachments {
            if !effective.forces
                || !self.actor_authorized(request.actor)
            {
                log::debug!(
                    "auto play: refused by force/scope switch {} (attach {})",
                    request.actor,
                    request.kind.name()
                );
                self.rejected += 1;
                continue;
            }
            if self
                .micro
                .attach(request.actor, request.kind, request.params, request.post)
            {
                log::debug!(
                    "auto play: {} attached to {}",
                    request.actor,
                    request.kind.name()
                );
            }
        }
        for command in out.commands{
            let move_key = match &command {
                Command::Move { entity_id, target_rx, target_ry } =>
                    Some((*entity_id, (*target_rx, *target_ry))),
                _ => None,
            };
            if let Command::TogglePrimaryFactory{entity_id}=command
                &&let Some(type_id)=out.primary_for_queue.get(&entity_id){
                let accepted=issued.iter().any(|c|matches!(c,Command::QueueProduction{type_id:id}
                    if id==type_id));
                if !accepted||!crate::sim::world::autoplay_compat::can_select_factory_primary_sim(sim,rules,entity_id){
                    log::debug!("auto play: stable_u19_primary_without_queue tick={tick} producer={entity_id} accepted={accepted}");
                    continue;
                }
            }
            if self.admit(sim,rules,&owner_name,command,&mut issued) {
                if let Some((actor,cell))=move_key { self.note_move(2,actor,cell); }
            }
        }
        // The orders that never left. A brain keeps its own record of what it
        // has told each object, and an order dropped here — by the per-frame
        // budget, by a routine that owns the object, by the gate — leaves no
        // trace in the simulation for that record to contradict, so the brain
        // is told and forgets it. Without this a budget of eight against an
        // army of a hundred is a hundred units each told once, refused, and
        // held to it for the whole of the intent's term.
        let mut refused: Vec<(u64, Goal)> = Vec::new();
        let mut deferred:Vec<(u64,Goal)>=Vec::new();
        let mut queued:Vec<(u64,Goal)>=Vec::new();
        let mut standing:Vec<(u64,Goal)>=Vec::new();
        let mut asked_orders: Vec<(u64, Goal, u64)> = Vec::new();
        // The history cannot change until the loop ends. Build once for a
        // large batch, not once per actor. The same goals and age predicate
        // are used; actual native admission remains live and uncached.
        let extended_order_index = super::observation::order_index_enabled();
        let large_cohort = extended_order_index && out.attack_cohorts.values()
            .any(|members| members.len() > ORDER_INDEX_MIN_QUERIES);
        let recent_index=if (out.orders.len() > ORDER_INDEX_MIN_QUERIES || large_cohort)
            && self.recent_orders.len() > ORDER_INDEX_MIN_HISTORY {
            Some(order_history_index(&self.recent_orders,tick))
        }else{None};
        // The cohort never mutates recent_orders during preflight. The same
        // frozen history is valid for all its members until this loop ends.
        let cohort_history = if extended_order_index { recent_index.as_ref() } else { None };
        let mut cohort_by_actor=BTreeMap::<u64,u64>::new();
        let mut conflicting=BTreeSet::new();
        for (&target,members) in &out.attack_cohorts{
            for &actor in members{
                if let Some(other)=cohort_by_actor.insert(actor,target)
                    &&other!=target{
                    conflicting.insert(other);conflicting.insert(target);
                }
            }
        }
        let final_goals:BTreeMap<_,_>=if out.attack_cohorts.is_empty(){
            BTreeMap::new()
        }else{
            out.orders.iter().map(|o|(o.actor,o.goal)).collect()
        };
        let mut handled_cohorts=BTreeSet::new();
        for order in &out.orders {
            if let Goal::Attack{target}=order.goal
                &&out.attack_cohorts.get(&target).is_some_and(|m|m.contains(&order.actor))
            {
                if handled_cohorts.insert(target){
                    let members=&out.attack_cohorts[&target];
                    let result=if conflicting.contains(&target){
                        Err((None,OrderAdmission::Deferred))
                    }else{
                        self.admit_attack_cohort(sim,rules,&owner_name,target,members,
                            &final_goals,tick,&mut issued,cohort_history,extended_order_index)
                    };
                    // All explicit requests receive exactly one receipt.
                    // A standing supporter with no new request is not
                    // fabricated as a new admission.
                    if let Err((actor,reason))=&result{
                        log::debug!("auto play: ap006_cohort_wait tick={tick} target={target} members={} blocker={actor:?} reason={reason:?}",members.len());
                    }
                    for &actor in members{
                        let goal=Goal::Attack{target};
                        if final_goals.get(&actor)!=Some(&goal){continue;}
                        let receipt=match &result{
                            Ok(receipts)=>receipts.get(&actor).copied().unwrap_or(OrderAdmission::Deferred),
                            Err((Some(failed),reason)) if *failed==actor=>*reason,
                            Err(_)=>OrderAdmission::Deferred,
                        };
                        if receipt.remembers_attempt(){asked_orders.push((actor,goal,tick));}
                        match receipt{
                            OrderAdmission::Queued=>queued.push((actor,goal)),
                            OrderAdmission::Standing=>standing.push((actor,goal)),
                            OrderAdmission::Waiting(_)|OrderAdmission::Deferred=>deferred.push((actor,goal)),
                            OrderAdmission::Refused(_)=>refused.push((actor,goal)),
                        }
                    }
                }
                continue;
            }
            if !effective.admits(&order.goal.command(order.actor)){
                self.rejected+=1;
                refused.push((order.actor,order.goal));
                continue;
            }
            if self.micro.is_managed(order.actor) {
                refused.push((order.actor, order.goal));
                continue;
            }
            // The same order to the same object inside one term is the brain
            // asking again for a state it has already asked for. A different
            // goal — a new target, a new cell — is a different order.
            if order_history_lookup(&self.recent_orders,tick,
                recent_index.as_ref(),order.actor,&order.goal) {
                // Even a recently accepted command may no longer stand.
                // A cooldown is not a positive receipt for a new task.
                let receipt=order_stands(sim,rules,self.owner,order.actor,&order.goal)
                    .map_or(OrderAdmission::Deferred,standing_admission);
                if receipt==OrderAdmission::Standing{
                    standing.push((order.actor,order.goal));
                }else{deferred.push((order.actor,order.goal));}
                continue;
            }
            let outcome = self.issue(
                sim,rules,&owner_name,order.actor,order.goal,
                out.disengagements.get(&order.actor)==Some(&order.goal),&mut issued,
            );
            if outcome.remembers_attempt(){
                asked_orders.push((order.actor,order.goal,tick));
            }
            if outcome==OrderAdmission::Queued {
                if let Goal::Move { cell }=order.goal { self.note_move(0,order.actor,cell); }
            }
            match outcome{
                OrderAdmission::Queued=>queued.push((order.actor,order.goal)),
                OrderAdmission::Standing=>standing.push((order.actor,order.goal)),
                OrderAdmission::Deferred|OrderAdmission::Waiting(_)=>
                    deferred.push((order.actor,order.goal)),
                OrderAdmission::Refused(_)=>refused.push((order.actor,order.goal)),
            }
        }
        for (actor, goal, at) in asked_orders {
            self.recent_orders.push((actor, goal, at));
        }
        self.recent_orders
            .retain(|(_, _, at)| tick.saturating_sub(*at) < ORDER_ISSUE_COOLDOWN);
        let mut order_receipts = Vec::with_capacity(
            refused.len() + deferred.len() + queued.len() + standing.len(),
        );
        for (status, pairs) in [
            (OrderStatus::Refused, refused), (OrderStatus::Deferred, deferred),
            (OrderStatus::Queued, queued), (OrderStatus::Standing, standing),
        ] {
            order_receipts.extend(pairs.into_iter().map(|(actor, goal)| OrderReceipt {
                tick, order: Order { actor, goal }, status,
            }));
        }
        if !order_receipts.is_empty() { self.brain.order_receipts(&order_receipts); }

        // 2. Delivery: take what the factories have finished out of them. A
        // factory keeps its product until the house takes it, so a build that
        // is never taken leaves the category busy for good.
        // Delivery is also production. If the player disabled that domain,
        // leave held mobile products in their factories instead of retrying
        // a gate-rejected PlaceProducedMobile every tick (and inflating the
        // rejection counter while combat/abilities continue to run).
        if effective.production {
            for category in MOBILE_CATEGORIES {
                let finished = Observation::new(sim, owner)
                    .finished_product(category)
                    .is_some();
                if finished {
                    self.admit(
                        sim,
                        rules,
                        &owner_name,
                        Command::PlaceProducedMobile { category },
                        &mut issued,
                    );
                }
            }
        }

        // 3. Managed objects, when the forces half is on.
        if effective.forces {
            self.step_managed(sim, rules, &owner_name, &mut issued);
        }

        if !self.accepted_attempts.is_empty() {
            self.brain.native_admissions(&self.accepted_attempts);
            self.accepted_attempts.clear();
        }
        let execute_tick = sim.session().tick();
        // One line every ten seconds in the log the client already writes:
        // "the brain does nothing" and "the brain is refused" look the same
        // from the screen, and only these four counts tell them apart.
        if execute_tick % 600 == 0 {
            log::info!("auto play: skylyn_native_receipts tick={execute_tick} applied={} refused={} stale={}",
                self.native_applied,self.native_refused,self.native_stale);
            // A replay has commands but not the module that originated them.
            // This aggregates only *accepted* moves and names their source;
            // no per-frame spam is emitted for ordinary long navigation.
            let hotspots = std::mem::take(&mut self.move_window);
            for ((actor,x,y,source),count) in hotspots {
                if count < 20 { continue; }
                let native_destination = Observation::new(sim,self.owner).destination(actor);
                let native_mission = sim.entities().mission(actor)
                    .map(|m|m.effective().known());
                let label = match source {0=>"brain",1=>"managed",_=>"direct"};
                log::info!("auto play: u28_move_hotspot tick={execute_tick} owner={owner_name} actor={actor} target=({x},{y}) source={label} queued={count} native_destination={native_destination:?} native_mission={native_mission:?}");
            }
            if self.managed_window.iter().any(|count| *count > 0) {
                log::info!(
                    "auto play: u28_managed tick={execute_tick} owner={owner_name} queued={} standing={} deferred={} not_ready={} refused={} no_progress={}",
                    self.managed_window[0], self.managed_window[1], self.managed_window[2],
                    self.managed_window[3], self.managed_window[4], self.managed_window[5],
                );
                self.managed_window = [0; 6];
            }
            let (reserved, leases) = self.manual_counts();
            if reserved != 0 || leases != 0 || effective != self.domains {
                log::info!("auto play: ap018_authority tick={execute_tick} reserved={reserved} leases={leases} requested={:?} effective={effective:?}", self.domains);
            }
            log::info!(
                "auto play: tick={execute_tick} owner={owner_name} production={} forces={} abilities={} grouped_only={} queued={} rejected={} not_ready={} player_group_members={} native_capacity_waits={} budget_waits={}",
                self.domains.production,
                self.domains.forces,
                self.domains.abilities,
                self.domains.grouped_only,
                issued.len(),
                self.rejected,
                self.not_ready,
                self.player_groups.len(),
                self.native_capacity_waits,
                self.budget_waits
            );
        }
        issued
    }

    /// Step this frame's rotation of attached objects and issue what they ask.
    fn step_managed(
        &mut self,
        sim: &mut Simulation,
        rules: &RuleSet,
        owner_name: &str,
        issued: &mut Vec<Command>,
    ) {
        let owner = self.owner;
        for (entity, reason) in self.micro.retain_live(sim, owner) {
            log::info!(
                "retail-ai: {} handed back to the brain ({})",
                entity,
                reason.describe()
            );
        }
        if self.micro.is_empty() {
            return;
        }
        let ids = self
            .micro
            .rotation(self.budget.rotation_start(), self.budget.micro_steps());
        if ids.is_empty() {
            return;
        }

        let mut steps: Vec<(u64, MicroStep)> = Vec::new();
        {
            let threats = ThreatView::new(sim, owner);
            for &entity in &ids {
                if !self.actor_authorized(entity) {
                    continue;
                }
                if let Some(step) = self.micro.step_one(entity, sim, rules, &threats) {
                    steps.push((entity, step));
                }
            }
        }
        if let Some(&last) = ids.last() {
            self.budget.set_rotation_start(last.wrapping_add(1));
        }

        // Unlike the ordinary batch, managed steps append their receipts
        // immediately. Update the local index on exactly those appends.
        let index_tick = sim.session().tick();
        let mut recent_index = if super::observation::order_index_enabled()
            && steps.len() > ORDER_INDEX_MIN_QUERIES
            && self.recent_orders.len() > ORDER_INDEX_MIN_HISTORY {
            Some(order_history_index(&self.recent_orders, index_tick))
        } else { None };
        for (entity, step) in steps {
            match step {
                MicroStep::Wait { .. } => {}
                MicroStep::Done => {
                    self.micro.detach(entity);
                }
                MicroStep::Fallback(reason) => {
                    self.fall_back(entity, reason);
                }
                MicroStep::Goal(goal) => {
                    let tick = sim.session().tick();
                    // Queue admission should not advance the simulation clock.
                    // If an embedding ever does, abandon this local snapshot.
                    if tick != index_tick { recent_index = None; }
                    let Some(current_cell) = sim.entities().get(entity)
                        .map(|unit| (unit.position.rx(), unit.position.ry())) else {
                        self.fall_back(entity, FallbackReason::Gone);
                        continue;
                    };
                    // Independent of whether a command is queued, standing or
                    // deferred: only a physical cell change counts as travel.
                    if let Some(reason) = self.micro.observe_move(entity,goal,current_cell,tick) {
                        self.managed_window[5] = self.managed_window[5].saturating_add(1);
                        log::info!("auto play: u28_managed_stall tick={tick} actor={entity} goal={goal:?} cell={current_cell:?} reason={}",reason.describe());
                        self.fall_back(entity, reason);
                        continue;
                    }
                    let disengage = self.micro.get(entity)
                        .is_some_and(|m| m.kind == MicroKind::Retreat)
                        && matches!(goal, Goal::Move { .. });
                    let outcome = match order_stands(sim,rules,self.owner,entity,&goal) {
                        // Native fire is protected against arbitrary marches.
                        // A vetted casualty retreat is an explicit exception.
                        Some("firing on a target") if disengage => {
                            if order_history_lookup(&self.recent_orders,tick,recent_index.as_ref(),entity,&goal) {
                                OrderAdmission::Deferred
                            } else {
                                self.issue(sim,rules,owner_name,entity,goal,true,issued)
                            }
                        }
                        Some(reason) => standing_admission(reason),
                        None if order_history_lookup(&self.recent_orders,tick,recent_index.as_ref(),entity,&goal) =>
                            OrderAdmission::Deferred,
                        None => self.issue(sim,rules,owner_name,entity,goal,disengage,issued),
                    };
                    if outcome.remembers_attempt() {
                        remember_order(&mut self.recent_orders,recent_index.as_mut(),entity,goal,tick);
                    }
                    if outcome==OrderAdmission::Queued {
                        if let Goal::Move { cell }=goal { self.note_move(1,entity,cell); }
                    }
                    let receipt = outcome.managed_receipt();
                    let slot = match receipt {
                        ManagedReceipt::Queued => 0,
                        ManagedReceipt::Standing => 1,
                        ManagedReceipt::Deferred => 2,
                        ManagedReceipt::NotReady => 3,
                        ManagedReceipt::Refused => 4,
                    };
                    self.managed_window[slot] = self.managed_window[slot].saturating_add(1);
                    log::trace!("auto play: u28_managed_step tick={tick} actor={entity} goal={goal:?} cell={current_cell:?} receipt={receipt:?}");
                    if let Some(reason) = self.micro.record_receipt(entity, receipt) {
                        self.fall_back(entity, reason);
                    }
                }
            }
        }
    }

    /// One bounded counter per accepted Move key; the window is cleared every
    /// 600 ticks. It cannot retain an unbounded list of unique destinations.
    fn note_move(&mut self, source:u8, actor:u64, cell:(u16,u16)) {
        let key=(actor,cell.0,cell.1,source);
        if let Some(count)=self.move_window.get_mut(&key) {
            *count=count.saturating_add(1);
        } else if self.move_window.len()<4096 {
            self.move_window.insert(key,1);
        }
    }

    fn fall_back(&mut self, entity: u64, reason: FallbackReason) {
        if let Some(entry) = self.micro.detach(entity) {
            self.brain.managed_fallback(entity, entry.kind, reason, self.managed_tick);
        }
        log::info!(
            "retail-ai: micro routine on {} handed back to the brain ({})",
            entity,
            reason.describe()
        );
    }

    /// Preflight every necessary contributor before admitting any new
    /// attack. Already standing attacks need no budget or new click.
    /// This port only accepts Attack goals: no arbitrary raw/UI batch can
    /// inherit the cooperative exception, and queue acceptance is not fire.
    fn admit_attack_cohort(&mut self,sim:&mut Simulation,rules:&RuleSet,
        owner_name:&str,target:u64,members:&BTreeSet<u64>,
        goals:&BTreeMap<u64,Goal>,tick:u64,issued:&mut Vec<Command>,
        recent_index:Option<&BTreeMap<u64,Goal>>, extended_order_index:bool)
        ->Result<BTreeMap<u64,OrderAdmission>,(Option<u64>,OrderAdmission)>{
        let goal=Goal::Attack{target};
        let mut receipts=BTreeMap::new();
        let mut commands=Vec::new();
        // issued changes only after successful atomic commit below. A new
        // cohort takes a fresh view, so previous batches are never missed.
        let issued_index = if extended_order_index
            && members.len() > ORDER_INDEX_MIN_QUERIES
            && issued.len() > ORDER_INDEX_MIN_HISTORY {
            Some(issued_actor_index(issued))
        } else { None };
        for &actor in members{
            if goals.get(&actor).is_some_and(|g|*g!=goal)
                ||self.micro.is_managed(actor)
                ||issued_actor_lookup(issued,issued_index.as_ref(),actor){
                return Err((Some(actor),OrderAdmission::Deferred));
            }
            let command=goal.command(actor);
            if !self.actor_authorized(actor) || !self.effective_domains().admits(&command) {
                return Err((Some(actor),OrderAdmission::Deferred));
            }
            if !self.command_gate(sim,rules,owner_name,&command){
                return Err((Some(actor),OrderAdmission::Refused(ApplyOutcome::Rejected)));
            }
            // Require a currently legal hostile target and a controllable
            // actor. In particular, a dead target's old Attack pointer
            // is not a standing receipt for a supporting tank.
            {
                let obs=Observation::new(sim,self.owner)
                    .with_control_scope(&self.player_groups,self.domains.grouped_only)
                    .with_manual_scope(self.player_authority.active());
                if obs.owned_by_hand(actor)||!obs.visible_enemy_contains(target)
                    ||!obs.is_hostile(target)||obs.visible_enemy_invulnerable(target)
                    ||!obs.can_engage(rules,actor,target)
                    ||!obs.can_contribute_attack(rules,actor,target){
                    return Err((Some(actor),OrderAdmission::Deferred));
                }
            }
            if order_stands(sim,rules,self.owner,actor,&goal)==Some("on that target"){
                receipts.insert(actor,OrderAdmission::Standing);
                continue;
            }
            if goals.get(&actor)!=Some(&goal)
                ||order_history_lookup(&self.recent_orders,tick,recent_index,actor,&goal){
                return Err((Some(actor),OrderAdmission::Deferred));
            }
            match Funnel::new(sim,rules,self.owner).prepare(actor,goal){
                Ok(command)=>{commands.push(command);receipts.insert(actor,OrderAdmission::Queued);}
                Err(refusal)=>{
                    let outcome=refusal.outcome();
                    let reason=if outcome==ApplyOutcome::NotReady{
                        self.not_ready+=1;OrderAdmission::Waiting(outcome)
                    }else{
                        self.rejected+=1;OrderAdmission::Refused(outcome)
                    };
                    return Err((Some(actor),reason));
                }
            }
        }
        if commands.is_empty(){return Ok(receipts);}
        if !self.budget.can_commands(commands.len()){
            self.budget_waits=self.budget_waits.saturating_add(1);
            return Err((None,OrderAdmission::Waiting(ApplyOutcome::Rejected)));
        }
        let envelopes=commands.iter().cloned()
            .map(|command|CommandEnvelope::new(self.owner,sim.session().tick(),command))
            .collect::<Vec<_>>();
        let (status, admissions) = sim.issue_tracked_local_commands(&envelopes, self.authority_generation);
        self.accepted_attempts.extend(admissions);
        match status {
            LocalCommandAdmission::Accepted=>{
                // No intervening budget consumer between check and commit.
                let committed=self.budget.try_commands(commands.len());
                debug_assert!(committed);
                log::debug!("auto play: ap006_cohort_queued tick={tick} target={target} contributors={} new={}",members.len(),commands.len());
                issued.extend(commands);
                Ok(receipts)
            }
            LocalCommandAdmission::Capacity=>{
                self.native_capacity_waits=self.native_capacity_waits.saturating_add(1);
                Err((None,OrderAdmission::Waiting(ApplyOutcome::Rejected)))
            }
            LocalCommandAdmission::Rejected=>{
                // Native batch does not identify a failing actor. Don't
                // invent one or send its partners through a single-click path.
                self.rejected+=1;
                Err((None,OrderAdmission::Refused(ApplyOutcome::Rejected)))
            }
        }
    }

    /// Turn one goal into a command and admit it.
    fn issue(
        &mut self,
        sim: &mut Simulation,
        rules: &RuleSet,
        owner_name: &str,
        actor: u64,
        goal: Goal,
        disengage:bool,
        issued: &mut Vec<Command>,
    ) -> OrderAdmission {
        if self.release_conflicts_with_manual_hold(sim, &goal.command(actor)) {
            return OrderAdmission::Deferred;
        }
        // Two orders are not sent: the one the object already stands on, and a
        // march that would delete the gun order it is working.
        //
        // `Set_Destination` re-runs the path, so a destination re-sent every
        // frame is a unit that restarts its walk before it covers a cell —
        // drift, and a command stream the engine has no use for. And
        // `FootClass::Assign_Target_Command` (`0x004DF0E0`) runs
        // `Clear_All_TarCom` for every mission but AttackMove, so a march does
        // not pause an attack: it deletes the target and the unit walks off
        // unarmed. A one-step reposition still preempts — the dodge and kite
        // passes move a unit out from under a shell — so only a destination
        // more than a step away is refused.
        if let Some(standing) = order_stands(sim, rules, self.owner, actor, &goal) {
            let receipt=standing_admission(standing);
            if receipt!=OrderAdmission::Deferred||!disengage{
                log::trace!("auto play: {actor} already {standing}, {goal:?} dropped");
                return receipt;
            }
            // An explicit safe retreat owns the interruption, not an
            // ordinary strategic march. Native admission still follows.
        }
        let funnel = Funnel::new(sim, rules, self.owner);
        match funnel.prepare(actor, goal) {
            Ok(command) => {
                // No native command was tested or submitted when the
                // frame is out of slots. Report a wait, not a failed route.
                if !self.budget.has_command_slot(){
                    self.budget_waits=self.budget_waits.saturating_add(1);
                    return OrderAdmission::Waiting(ApplyOutcome::Rejected);
                }
                // The actor/managed-policy contract remains unchanged while
                // house intents consume the more precise admission status.
                match self.admit_receipt(sim, rules, owner_name, command, issued) {
                    AdmissionStatus::Queued => OrderAdmission::Queued,
                    AdmissionStatus::Deferred(AdmissionDelay::BoardBudget | AdmissionDelay::NativeCapacity) =>
                        OrderAdmission::Waiting(ApplyOutcome::Rejected),
                    AdmissionStatus::Deferred(_) | AdmissionStatus::SuppressedByGroup =>
                        OrderAdmission::Deferred,
                    AdmissionStatus::Refused(_) => OrderAdmission::Refused(ApplyOutcome::Rejected),
                }
            }
            Err(refusal) => {
                let outcome = refusal.outcome();
                if outcome==ApplyOutcome::NotReady{
                    self.not_ready+=1;
                    OrderAdmission::Waiting(outcome)
                }else{
                    self.rejected+=1;
                    OrderAdmission::Refused(outcome)
                }
            }
        }
    }

    /// The gate: budget, domain switch, ownership and the native order gate.
    fn admit(
        &mut self,
        sim: &mut Simulation,
        rules: &RuleSet,
        owner_name: &str,
        command: Command,
        issued: &mut Vec<Command>,
    ) -> bool {
        self.admit_receipt(sim, rules, owner_name, command, issued) == AdmissionStatus::Queued
    }

    /// Shared command/actor gate. Group admission must never bypass any
    /// of these checks simply because L3 approved its firepower forecast.
    fn release_conflicts_with_manual_hold(&self, sim: &Simulation, command: &Command) -> bool {
        let held = self.player_authority.active();
        if held.is_empty() { return false; }
        match command {
            Command::UnloadPassengers { transport_id } => sim.entities().get(*transport_id)
                .is_some_and(|carrier| {
                    let role = carrier.passenger_role();
                    role.cargo().is_some_and(|cargo| any_held(cargo.passengers(), held))
                        || any_held(role.occupants().ids(), held)
                }),
            Command::EjectBunker { bunker_id } => sim.entities().get(*bunker_id)
                .and_then(|bunker| bunker.bunker.occupant()).is_some_and(|id| held.contains(&id)),
            _ => false,
        }
    }

    /// A direct unload/eject also exercises authority over the actors
    /// it releases. Limbo is expected for cargo, so do not test ordinary
    /// map-order admission for the passengers.
    fn release_scope_admits(&self, sim: &Simulation, command: &Command) -> bool {
        let allowed = |id: u64| self.actor_authorized(id)
            && sim.entities().get(id).is_some_and(|e| e.owner() == self.owner);
        match command {
            Command::UnloadPassengers { transport_id } => sim.entities().get(*transport_id)
                .is_some_and(|carrier| {
                    let role = carrier.passenger_role();
                    role.cargo().is_none_or(|cargo| cargo.passengers().iter().copied().all(|id| allowed(id)))
                        && role.occupants().ids().iter().copied().all(|id| allowed(id))
                }),
            Command::EjectBunker { bunker_id } => sim.entities().get(*bunker_id)
                .is_some_and(|bunker| bunker.bunker.occupant().is_none_or(|id| allowed(id))),
            _ => true,
        }
    }

    fn command_gate(&mut self,sim:&Simulation,rules:&RuleSet,owner_name:&str,
        command:&Command)->bool{
        if !bot_command_allowed(command)
            || self.release_conflicts_with_manual_hold(sim, command)
            || !self.effective_domains().admits(command) || !admits(sim, owner_name, command) {
            log::debug!("auto play: refused by the gate {command:?}");
            self.rejected += 1;
            return false;
        }
        // A build the house has no factory for is refused here rather than by
        // the simulation.
        //
        // `HouseClass::Begin_Production` answers false when `FindFactory` finds
        // nothing, and the click that asked for it has already written the
        // cameo's request record: the refusal leaves the button drawing a clock
        // that never starts and never clears. A player cannot reach that state —
        // the sidebar only offers cameos the house can build — but a brain asks
        // for what its plan wants, so it can. The plan is the brain's business;
        // this gate is what keeps its mistakes off the simulation.
        if let Command::QueueProduction { type_id } = *command
            && !has_a_factory_for(sim, rules, self.owner, type_id)
        {
            log::debug!("auto play: refused, no factory builds {type_id:?}");
            self.rejected += 1;
            return false;
        }
        // The fifth switch is a pure scope filter. It applies to an actor
        // regardless of whether the requested work belongs to Forces or
        // Production, including multi-producer rally commands. House-wide
        // queues and powers name no actor and pass this filter unchanged.
        let scoped = match command {
            Command::Cheer => !self.domains.grouped_only && self.player_groups.is_empty()
                && self.player_authority.active().is_empty(),
            Command::SetRally { producer_ids, .. } => {
                !producer_ids.is_empty()
                    && producer_ids.iter().all(|id| {
                        self.actor_authorized(*id)
                            && admits(sim, owner_name, &Command::Stop { entity_id: *id })
                            && player_controllable(sim, rules, *id)
                    })
            }
            _ => actor_of(command).is_none_or(|actor| {
                self.actor_authorized(actor)
            }),
        };
        if !scoped || !self.release_scope_admits(sim, command) {
            log::debug!("auto play: refused by the player group scope {command:?}");
            self.rejected += 1;
            return false;
        }
        // Objects the player never had: `Spawned=yes` units ("created by
        // another object and therefore not player controllable",
        // rulesmd.ini) and `Selectable=no` ones. A click cannot reach them, so
        // neither may auto play — the paradrop transport is the type this is
        // named for.
        if actor_of(command).is_some_and(|actor| !player_controllable(sim, rules, actor)) {
            log::debug!("auto play: refused, not the player's to command {command:?}");
            self.rejected += 1;
            return false;
        }
        true
    }

    fn admit_receipt(
        &mut self,
        sim: &mut Simulation,
        rules: &RuleSet,
        owner_name: &str,
        command: Command,
        issued: &mut Vec<Command>,
    ) -> AdmissionStatus {
        if self.release_conflicts_with_manual_hold(sim, &command) {
            crate::sim::production::trace::board(sim,self.owner,&command,"deferred");
            return AdmissionStatus::Deferred(AdmissionDelay::ManualPriority);
        }
        if !self.command_gate(sim,rules,owner_name,&command){
            crate::sim::production::trace::board(sim,self.owner,&command,"gate_refused");
            return AdmissionStatus::Refused(AdmissionRefusal::ControlGate);
        }
        if !self.budget.try_command() {
            self.budget_waits=self.budget_waits.saturating_add(1);
            crate::sim::production::trace::board(sim,self.owner,&command,"board_budget_wait");
            return AdmissionStatus::Deferred(AdmissionDelay::BoardBudget);
        }
        let envelope = CommandEnvelope::new(self.owner, sim.session().tick(), command.clone());
        let (status, admissions) = sim.issue_tracked_local_commands(&[envelope], self.authority_generation);
        self.accepted_attempts.extend(admissions);
        match status {
            LocalCommandAdmission::Accepted=>{
                crate::sim::production::trace::board(sim,self.owner,&command,"queued");
                issued.push(command);
                AdmissionStatus::Queued
            }
            LocalCommandAdmission::Capacity=>{
                self.native_capacity_waits=self.native_capacity_waits.saturating_add(1);
                crate::sim::production::trace::board(sim,self.owner,&command,"queue_capacity_wait");
                AdmissionStatus::Deferred(AdmissionDelay::NativeCapacity)
            }
            LocalCommandAdmission::Rejected=>{
                crate::sim::production::trace::board(sim,self.owner,&command,"queue_refused");
                log::debug!("auto play: refused by the command queue {command:?}");
                self.rejected+=1;
                AdmissionStatus::Refused(AdmissionRefusal::NativeQueue)
            }
        }
    }
}

/// Whether the house owns any factory that could start `type_id`.
///
/// The production path's own probe, reused rather than restated: the same
/// `FindFactory` `Begin_Production` calls. The question here is narrower than
/// "may it start right now" — a busy line or a full build limit is a wait, not
/// a mistake — so only "is there a producer of the right category at all" is
/// asked.
fn has_a_factory_for(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
) -> bool {
    let Some(object) = sim.interner().object_type(type_id, rules) else {
        return false;
    };
    crate::sim::world::autoplay_compat::find_factory_sim(sim, rules, owner, object, false, false, false).is_some()
}

/// Whether a click could have reached this object: the player's to command.
///
/// `Spawned=` is the retail rules' own word for it — "created by another
/// object and therefore not player controllable" — and `Selectable=no` is the
/// other half, the object that can never join a selection. A type the rules do
/// not name stays controllable, because a missing key is not a refusal.
fn player_controllable(sim: &Simulation, rules: &RuleSet, entity: u64) -> bool {
    let Some(actor) = sim.entities().get(entity) else {
        return false;
    };
    let name = sim.interner().resolve(actor.type_ref());
    match rules.object(name) {
        Some(object) => !object.spawned && object.selectable,
        None => true,
    }
}

/// Whether the house may issue this command: the acting object, when the
/// command names exactly one, must be the house's and must admit orders.
///
/// Both predicates are the production ones, reused rather than restated:
/// `world_commands.rs` documents that the MegaMission receiver resolves its
/// actor independently of the event house, so without the ownership half an
/// agent could order an object it does not own.
fn admits(sim: &Simulation, owner: &str, command: &Command) -> bool {
    match actor_of(command) {
        None => true,
        Some(entity_id) => {
            // `entity_owned_by_id` is now a test fixture, so the ownership half
            // compares the interned name this frame's owner resolved to against
            // the object's owner. Same question, read from the entity store.
            let Some(owner_id) = sim.interner().get(owner) else {
                return false;
            };
            sim.entities()
                .get(entity_id)
                .is_some_and(|entity| entity.owner() == owner_id
                    && entity.seldom.slave.owner().is_none())
                && sim.order_actor_admits(entity_id)
        }
    }
}

/// How far from where a unit stands a movement order may name and still count
/// as a reposition rather than a march, in cells. A dodge or a kite step moves
/// a unit out from under a shell; a march sends it somewhere else entirely.
const REPOSITION_CELLS: u16 = 2;

/// When `goal` is already what `actor` is doing — or a march that would delete
/// the fire order it is working — the reason, for the log; `None` otherwise.
fn order_stands(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    actor: u64,
    goal: &Goal,
) -> Option<&'static str> {
    let entity=sim.entities().get(actor)?;
    if entity.owner()!=owner||entity.seldom.slave.owner().is_some()
        ||!sim.order_actor_admits(actor)||!player_controllable(sim,rules,actor){
        return None;
    }
    let mission=sim.entities().mission(actor).and_then(|m| m.effective().known());
    use crate::sim::mission::MissionType;
    let obs = Observation::new(sim, owner);
    match *goal {
        Goal::Attack { target } => {
            // A target this house may no longer shoot is not an order standing:
            // the object changed hands under the gun, and letting the answer
            // stay `on that target` is how the army keeps firing at its own
            // captured building until the last hit point is gone. Asking
            // `is_hostile` per frame is the whole point — the order has to die
            // with the enmity it was issued under.
            if !obs.is_hostile(target)
                && !obs.can_control_neutral(rules, actor, target)
                && !obs.can_disarm_own_bomb(rules,actor,target)
            {
                return None;
            }
            (mission==Some(MissionType::Attack)
                &&obs.attack_target(actor)==Some(target)).then_some("on that target")
        }
        Goal::Move { cell } | Goal::AttackMove { cell } => {
            let expected=if matches!(*goal,Goal::AttackMove{..}){
                MissionType::AttackMove
            }else{MissionType::Move};
            if mission==Some(expected)&&obs.destination(actor)==Some(cell){
                return Some("walking there");
            }
            let from = (entity.position.rx(), entity.position.ry());
            let steps = from.0.abs_diff(cell.0).max(from.1.abs_diff(cell.1));
            let live_gun = obs.attack_target(actor).is_some_and(|target| {
                obs.is_hostile(target) && obs.engage_error(rules, actor, target).is_none()
            });
            (live_gun && steps > REPOSITION_CELLS).then_some("firing on a target")
        }
        _ => None,
    }
}

/// The object a command acts on, when it names exactly one.
pub(super) fn actor_of(command: &Command) -> Option<u64> {
    Some(match command {
        Command::Move { entity_id, .. }
        | Command::MoveToObject { entity_id, .. }
        | Command::Stop { entity_id }
        | Command::AttackMove { entity_id, .. }
        | Command::Guard { entity_id, .. }
        | Command::DeployMcv { entity_id }
        | Command::UndeployBuilding { entity_id }
        | Command::SellBuilding { entity_id }
        | Command::ToggleRepair { entity_id }
        | Command::UnloadPassengers {
            transport_id: entity_id,
        }
        | Command::ToggleInfantryDeploy { entity_id }
        | Command::Scatter { entity_id }
        | Command::TogglePrimaryFactory { entity_id }
        | Command::MegaMission { entity_id, .. }
        | Command::SetBuildingOnLine { entity_id, .. }
        | Command::ArchiveObject { entity_id, .. } => *entity_id,
        Command::Attack { attacker_id, .. }
        | Command::ForceAttackCell { attacker_id, .. }
        | Command::PlantC4 { attacker_id, .. } => *attacker_id,
        Command::EjectBunker { bunker_id } => *bunker_id,
        Command::CaptureBuilding { engineer_id, .. } => *engineer_id,
        // House-scoped commands: production, sale of a wall cell, superweapon
        // targeting, speed, exit, diplomacy and the rest. Admission belongs to
        // their receivers.
        _ => return None,
    })
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn ap006_batch_budget_cannot_spend_half_a_cohort(){
        let mut budget=Budget::new(3);
        assert!(budget.try_command());
        assert!(!budget.try_commands(3));
        assert!(budget.try_commands(2));
        assert!(!budget.try_command());
        budget.begin_frame();
        assert!(budget.try_commands(3));
    }

    #[test]
    fn ap006_two_attackers_wait_together_for_one_remaining_slot(){
        use crate::sim::arena_fixture::{clear_ground_ini,rival_arena_known};
        struct Pair{actors:[u64;2],target:u64}
        impl Brain for Pair{
            fn name(&self)->&'static str{"ap006-test-pair"}
            fn think(&mut self,_:&RuleSet,_:&Observation<'_>,out:&mut Outbox){
                for actor in self.actors{
                    out.order(actor,Goal::Attack{target:self.target});
                }
                out.resolve();
                out.require_attack_cohort(self.target,self.actors.into_iter().collect());
            }
        }
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=PRIZE\n\
             [TANK]\nStrength=300\nSpeed=5\nArmor=heavy\nPrimary=Gun\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [PRIZE]\nStrength=500\nFoundation=1x1\nArmor=concrete\n\
             [Gun]\nDamage=30\nROF=20\nRange=6\nWarhead=Hit\nProjectile=Bullet\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).expect("cohort fixture");
        let mut sim=rival_arena_known(&rules,0xA606);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let a=sim.spawn_object("TANK","Americans",20,20,255,&rules).unwrap();
        let b=sim.spawn_object("TANK","Americans",20,21,255,&rules).unwrap();
        let target=sim.spawn_object("PRIZE","Russians",23,20,255,&rules).unwrap();
        let mut board=ControlBoard::new(Box::new(Pair{actors:[a,b],target}),owner,1);
        assert!(!board.step(&mut sim,&rules).iter().any(|cmd|matches!(cmd,Command::Attack{..})));
        board.budget=Budget::new(2);
        let admitted=board.step(&mut sim,&rules);
        assert_eq!(admitted.iter().filter(|cmd|matches!(cmd,Command::Attack{..})).count(),2);
    }

    #[test]
    fn ap007_cohort_survives_late_attack_synthesis(){
        let mut out=Outbox::default();
        out.require_attack_cohort(42,BTreeSet::from([7,8]));
        out.order(7,Goal::Attack{target:42});
        out.resolve();
        assert_eq!(out.attack_cohorts[&42],BTreeSet::from([7,8]));
        assert_eq!(out.orders.len(),1);
    }

    #[test]
    fn ap006_scope_suppression_preserves_required_supporters(){
        let mut out=Outbox::default();
        out.order(7,Goal::Attack{target:42});
        out.order(8,Goal::Attack{target:42});
        out.resolve();
        out.require_attack_cohort(42,BTreeSet::from([7,8]));
        let (suppressed, suppressed_intents) = filter_group_scope(&mut out, AutoPlayDomains::ALL, &BTreeSet::from([8]));
        assert!(suppressed_intents.is_empty());
        assert_eq!(suppressed,vec![(8,Goal::Attack{target:42})]);
        assert_eq!(out.attack_cohorts[&42],BTreeSet::from([7,8]));
        assert_eq!(out.orders.len(),1);
    }

    #[test]
    fn non_group_scope_filters_all_unit_issuers_but_keeps_production() {
        let mut out = Outbox::default();
        out.order(7, Goal::Move { cell: (12, 12) });
        out.order(8, Goal::Move { cell: (13, 12) });
        out.attach(7, MicroKind::Retreat, MicroParams::default(), None);
        out.attach(8, MicroKind::Retreat, MicroParams::default(), None);
        out.command(Command::Stop { entity_id: 7 });
        out.command(Command::Stop { entity_id: 8 });
        out.intent(Intent::QueueProduction {
            type_id: InternedId::from_index(0),
        });
        let (suppressed, suppressed_intents) = filter_group_scope(&mut out, AutoPlayDomains::ALL, &BTreeSet::from([8]));
        assert!(suppressed_intents.is_empty());
        assert_eq!(suppressed, vec![(8, Goal::Move { cell: (13, 12) })]);
        assert_eq!(out.orders.len(), 1);
        assert_eq!(out.attachments.len(), 1);
        assert_eq!(out.commands.len(), 1);
        assert_eq!(out.intents.len(), 1);
        assert_eq!(out.orders[0].actor, 7);
        assert_eq!(out.attachments[0].actor, 7);
    }

    /// The fifth switch is not part of Global: even a paused board remembers
    /// which side of the player's control groups will be driven next time.
    #[test]
    fn master_switch_preserves_fifth_key_and_resets_three_domains_together() {
        let mut domains = AutoPlayDomains::ALL;
        domains.grouped_only = true;
        domains.toggle_master();
        assert_eq!(domains, AutoPlayDomains { grouped_only: true, ..AutoPlayDomains::NONE });
        domains.toggle_master();
        assert_eq!(domains, AutoPlayDomains { grouped_only: true, ..AutoPlayDomains::ALL });
        domains.production = false;
        domains.abilities = false;
        domains.toggle_master();
        assert_eq!(domains, AutoPlayDomains { grouped_only: true, ..AutoPlayDomains::ALL });
        domains.grouped_only = false;
        assert!(domains.production && domains.forces && domains.abilities);
    }

    /// A player's numbered control group is the **only** eligible force when
    /// the fifth switch selects groups. Actor-scoped production (selling a
    /// factory) also obeys that scope; house-wide queues and powers do not.
    #[test]
    fn group_only_scope_filters_intents_orders_attachments_and_rally_producers() {
        let type_id = InternedId::from_index(0);
        let mut out = Outbox::default();
        out.order(7, Goal::Move { cell: (12, 12) });
        out.order(8, Goal::Move { cell: (13, 12) });
        out.attach(7, MicroKind::Retreat, MicroParams::default(), None);
        out.attach(8, MicroKind::Retreat, MicroParams::default(), None);
        out.command(Command::Stop { entity_id: 7 });
        out.command(Command::Stop { entity_id: 8 });
        out.command(Command::SetRally { rx: 14, ry: 14, producer_ids: vec![7, 8] });
        out.intent(Intent::SellBuilding { entity_id: 7 });
        out.intent(Intent::SellBuilding { entity_id: 8 });
        out.intent(Intent::QueueProduction { type_id });
        out.intent(Intent::LaunchSuperWeapon { sw_type_id: type_id, cell: (14, 14) });
        let mut domains = AutoPlayDomains::ALL;
        domains.grouped_only = true;
        let (suppressed, suppressed_intents) = filter_group_scope(&mut out, domains, &BTreeSet::from([8]));
        assert_eq!(suppressed_intents, vec![Intent::SellBuilding { entity_id: 7 }]);
        assert_eq!(suppressed, vec![(7, Goal::Move { cell: (12, 12) })]);
        assert_eq!(out.orders.len(), 1);
        assert_eq!(out.orders[0].actor, 8);
        assert_eq!(out.attachments.len(), 1);
        assert_eq!(out.attachments[0].actor, 8);
        assert_eq!(out.intents.len(), 3, "sell 8, house production, house power");
        assert!(!out.intents.contains(&Intent::SellBuilding { entity_id: 7 }));
        assert!(out.intents.contains(&Intent::SellBuilding { entity_id: 8 }));
        assert_eq!(out.commands.len(), 2, "stop 8 and filtered rally");
        assert!(out.commands.iter().any(|command| matches!(command,
            Command::SetRally { producer_ids, .. } if producer_ids.as_slice() == [8]
        )));
    }

    #[test]
    fn empty_player_group_is_not_a_reason_to_enable_fifth_key_forces() {
        let mut group_only = AutoPlayDomains::ALL;
        group_only.grouped_only = true;
        assert!(!group_only.admits_actor(10, &BTreeSet::new()));
        assert!(AutoPlayDomains::ALL.admits_actor(10, &BTreeSet::new()));
        assert!(group_only.admits(&Command::QueueProduction { type_id: InternedId::from_index(0) }));
    }

    fn arena() -> Option<(Simulation, RuleSet)> {
        let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        Some((sim, rules))
    }

    /// The wish list's own example of an object no click can reach: the paradrop
    /// transport. Retail marks it `Spawned=yes` ("created by another object and
    /// therefore not player controllable") and `Selectable=no`, so auto play
    /// must leave it alone while still driving the house's own units.
    #[test]
    fn a_spawned_object_is_not_the_players_to_command() {
        let (mut sim, rules) = arena().expect("retail rules");
        let owner = sim
            .houses()
            .keys()
            .next()
            .map(|owner| sim.interner().resolve(*owner).to_owned())
            .expect("a house");

        let plane = sim
            .spawn_object("PDPLANE", &owner, 20, 20, 0, &rules)
            .expect("the paradrop transport spawns");
        assert!(
            !player_controllable(&sim, &rules, plane),
            "Spawned=yes and Selectable=no: not the player's"
        );

        let tank = sim
            .spawn_object("MTNK", &owner, 21, 21, 0, &rules)
            .expect("a tank spawns");
        assert!(
            player_controllable(&sim, &rules, tank),
            "a player's own tank is the player's"
        );

        assert!(
            !player_controllable(&sim, &rules, 999_999),
            "an absent object cannot be commanded either"
        );
    }

    /// The three switches own three kinds of order, and the abilities switch
    /// owns the superweapon launches alone: a player who takes the missile
    /// back keeps the army, and a player who takes the army back keeps the
    /// missile.
    #[test]
    fn the_switches_own_their_own_kinds_of_order() {
        let launch = Command::LaunchSuperWeapon {
            sw_type_id: crate::sim::intern::InternedId::from_index(0),
            target_rx: 10,
            target_ry: 10,
        };
        let march = Command::Move {
            entity_id: 1,
            target_rx: 10,
            target_ry: 10,
        };
        let queue = Command::QueueProduction {
            type_id: crate::sim::intern::InternedId::from_index(0),
        };

        let abilities_only = AutoPlayDomains {
            grouped_only: false,
            production: false,
            forces: false,
            abilities: true,
        };
        assert!(
            abilities_only.admits(&launch),
            "the missile is the abilities'"
        );
        assert!(!abilities_only.admits(&march), "and not the army's");
        assert!(!abilities_only.admits(&queue), "and not the base's");

        let forces_only = AutoPlayDomains {
            grouped_only: false,
            production: false,
            forces: true,
            abilities: false,
        };
        assert!(forces_only.admits(&march));
        assert!(
            !forces_only.admits(&launch),
            "the missile stays with the player"
        );

        let build_only = AutoPlayDomains {
            grouped_only: false,
            production: true,
            forces: false,
            abilities: false,
        };
        assert!(build_only.admits(&queue));
        assert!(!build_only.admits(&march));
        assert!(!build_only.admits(&launch));

        assert!(AutoPlayDomains::ALL.admits(&launch));
        assert!(
            !AutoPlayDomains::NONE.any(),
            "nothing on is a host driving nothing"
        );
        assert_eq!(
            AutoPlayDomains::ALL.describe(),
            "build + forces + abilities"
        );
        assert_eq!(abilities_only.describe(), "abilities");
        assert_eq!(AutoPlayDomains::NONE.describe(), "paused");
    }
    /// A march does not replace a gun that is firing: `Assign_Target_Command`
    /// clears the target on any mission but AttackMove, so the Move does not
    /// pause the attack — it deletes it. A one-step reposition still preempts,
    /// which is what the dodge and kite passes move a unit with.
    #[test]
    fn a_march_does_not_replace_a_live_fire_order() {
        let Some((mut sim, rules)) = arena() else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        let gi = sim
            .spawn_object("E1", "Americans", 20, 20, 255, &rules)
            .expect("a GI");
        let target = sim
            .spawn_object("E2", "Russians", 21, 20, 255, &rules)
            .expect("a conscript");
        sim.queue_commands([CommandEnvelope::new(
            owner,
            sim.session().tick(),
            Command::Attack {
                attacker_id: gi,
                target_id: target,
            },
        )]);
        sim.advance_tick(&[], Some(&rules), None, None, 33);
        let obs = Observation::new(&sim, owner);
        assert_eq!(obs.attack_target(gi), Some(target), "the target is held");
        assert_eq!(
            order_stands(&sim, &rules, owner, gi, &Goal::Move { cell: (40, 40) }),
            Some("firing on a target")
        );
        assert_eq!(
            order_stands(&sim, &rules, owner, gi, &Goal::Move { cell: (21, 21) }),
            None,
            "a step out from under a shell is still a reposition"
        );
        assert_eq!(
            order_stands(&sim, &rules, owner, gi, &Goal::Attack { target }),
            Some("on that target"),
            "an attack it already holds is not re-sent"
        );
    }

    #[test]
    fn u25_same_destination_is_not_same_mission(){
        use crate::sim::control::observation::Observation;
        let Some((mut sim,rules))=arena() else{return;};
        let owner=sim.interner.intern("Americans");
        let gi=sim.spawn_object("E1","Americans",20,20,255,&rules).unwrap();
        let cell=(26,20);
        sim.queue_commands([CommandEnvelope::new(owner,sim.session().tick(),
            Goal::Move{cell}.command(gi))]);
        sim.advance_tick(&[],Some(&rules),None,None,2);
        let obs=Observation::new(&sim,owner);
        assert_eq!(obs.destination(gi),Some(cell));
        assert_eq!(order_stands(&sim,&rules,owner,gi,&Goal::Move{cell}),Some("walking there"));
        assert_eq!(order_stands(&sim,&rules,owner,gi,&Goal::AttackMove{cell}),None);
    }

    /// A destination the unit already holds is not re-sent: the path is not
    /// re-run, which is what drift looked like from the outside.
    #[test]
    fn a_destination_already_held_is_not_re_sent() {
        let Some((mut sim, rules)) = arena() else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        let gi = sim
            .spawn_object("E1", "Americans", 20, 20, 255, &rules)
            .expect("a GI");
        sim.queue_commands([CommandEnvelope::new(
            owner,
            sim.session().tick(),
            Command::Move {
                entity_id: gi,
                target_rx: 26,
                target_ry: 20,
            },
        )]);
        sim.advance_tick(&[], Some(&rules), None, None, 2);
        let obs = Observation::new(&sim, owner);
        assert_eq!(obs.destination(gi), Some((26, 20)), "it is walking there");
        assert_eq!(
            order_stands(&sim, &rules, owner, gi, &Goal::Move { cell: (26, 20) }),
            Some("walking there")
        );
        assert_eq!(
            order_stands(&sim, &rules, owner, gi, &Goal::Move { cell: (26, 30) }),
            None,
            "a different destination is a new order"
        );
    }

    /// An attack order dies with the enmity it was issued under.
    ///
    /// A capture, an engineer or a mind control turns the thing being shot at
    /// into this house's own building. The gunner never re-reads it, so the
    /// old answer — "already on that target" — kept the order standing and the
    /// army kept firing at its own prize until the last hit point.
    ///
    /// Measured on Arena.mmx seed 0x5EED at 24000 ticks with the death ledger
    /// on: 26 of 41 local losses were under `Attack`, and the roster showed
    /// `CABUNK01:2` — two neutral bunkers the house had taken and was then
    /// shooting at.
    #[test]
    fn an_attack_on_a_building_that_changed_hands_does_not_stand() {
        let Some((mut sim, rules)) = arena() else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        let russian = sim.interner.intern("Russians");
        let tank = sim
            .spawn_object("MTNK", "Americans", 20, 20, 0, &rules)
            .expect("a grizzly");
        let prize = sim
            .spawn_object("NAREFN", "Russians", 22, 20, 0, &rules)
            .expect("an enemy refinery");
        sim.queue_commands([CommandEnvelope::new(
            owner,
            sim.session().tick(),
            Command::Attack {
                attacker_id: tank,
                target_id: prize,
            },
        )]);
        sim.advance_tick(&[], Some(&rules), None, None, 2);
        let obs = Observation::new(&sim, owner);
        assert_eq!(obs.attack_target(tank), Some(prize), "it is shooting at it");
        assert!(
            order_stands(&sim, &rules, owner, tank, &Goal::Attack { target: prize }).is_some(),
            "while the refinery is the enemy's, the order stands"
        );

        // The building changes hands: same object, same gun, different side.
        sim.change_owner_with_rules(
            prize,
            owner,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::empty(),
        );
        let obs = Observation::new(&sim, owner);
        assert!(!obs.is_hostile(prize), "it is the house's own now");
        assert_eq!(
            order_stands(&sim, &rules, owner, tank, &Goal::Attack { target: prize }),
            None,
            "so the order is not lived out and has to be replaced"
        );
        let _ = russian;
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod u6_intent_tests {
    use super::*;

    #[test]
    fn accepted_exact_request_uses_existing_cooldown_boundary() {
        let a = Intent::QueueProduction { type_id: InternedId::from_index(1) };
        let b = Intent::QueueProduction { type_id: InternedId::from_index(2) };
        let recent = [(a.clone(), 100)];
        assert!(intent_on_cooldown(&recent, 114, &a));
        assert!(!intent_on_cooldown(&recent, 115, &a));
        assert!(!intent_on_cooldown(&recent, 101, &b));
        assert!(!intent_on_cooldown(&[], 101, &a));
    }
}

#[cfg(all(test,tests_sim_c_g))]
#[test]
fn u13_order_history_index_matches_exact_cooldown() {
    let old=vec![(7,Goal::Guard,1),(7,Goal::Move{cell:(5,6)},10),
        (8,Goal::Guard,15),(7,Goal::Guard,20),(9,Goal::Guard,50)];
    for tick in [0,15,16,24,25,34,35,65] {
        let index=order_history_index(&old,tick);
        for actor in [7,8,9,10] {
            for goal in [Goal::Guard,Goal::Move{cell:(5,6)},Goal::Move{cell:(6,5)}] {
                assert_eq!(order_history_contains(&old,tick,actor,&goal),
                    index.get(&actor)==Some(&goal));
            }
        }
    }
}

#[cfg(all(test,tests_sim_c_g))]
#[test]
fn ap020_p1_order_index_preserves_latest_attempt_and_expiry() {
    let a = Goal::Guard;
    let b = Goal::Move { cell: (5, 6) };
    // Nonmonotonic entries deliberately exercise the exact latest-record
    // predicate rather than searching backwards for any unexpired match.
    let mut recent = vec![(7, a, 100), (7, b, 80), (8, b, 99)];
    let tick = 105;
    let mut index = order_history_index(&recent, tick);
    let assert_equal = |recent: &[(u64,Goal,u64)], index: &BTreeMap<u64,Goal>| {
        for actor in [7,8,9] {
            for goal in [a,b] {
                assert_eq!(
                    order_history_lookup(recent,tick,Some(index),actor,&goal),
                    order_history_lookup(recent,tick,None,actor,&goal)
                );
            }
        }
    };
    assert_equal(&recent,&index);
    assert!(!order_history_lookup(&recent,tick,Some(&index),7,&a));
    for (actor,goal) in [(7,a),(8,a),(7,b),(9,b),(7,a)] {
        remember_order(&mut recent,Some(&mut index),actor,goal,tick);
        assert_equal(&recent,&index);
    }
    assert!(order_history_lookup(&recent,tick,Some(&index),7,&a));
    assert!(!order_history_lookup(&recent,tick,Some(&index),7,&b));
    let expiry = order_history_index(&recent,tick+ORDER_ISSUE_COOLDOWN);
    assert!(expiry.is_empty());
}

#[cfg(all(test,tests_sim_c_g))]
#[test]
fn ap020_p1_order_index_preserves_exact_issued_actor_scope() {
    let mut issued = vec![
        Command::Stop { entity_id: 7 },
        Command::QueueProduction { type_id: InternedId::from_index(8) },
        Command::Attack { attacker_id: 9, target_id: 12 },
        Command::Stop { entity_id: 7 },
    ];
    let index = issued_actor_index(&issued);
    for actor in [7,8,9,12,13] {
        assert_eq!(issued_actor_lookup(&issued,Some(&index),actor),
            issued_actor_lookup(&issued,None,actor));
    }
    assert_eq!(index,BTreeSet::from([7,9]));
    // A later cohort rebuilds the snapshot after the earlier commit.
    issued.push(Command::Stop { entity_id: 13 });
    let next = issued_actor_index(&issued);
    assert!(issued_actor_lookup(&issued,Some(&next),13));
    assert!(!next.contains(&12)); // attack target is not an issuing actor
}

#[cfg(all(test,tests_sim_c_g))]
#[test]
fn u24_receipt_distinguishes_preserved_fire_from_standing(){
    assert_eq!(standing_admission("firing on a target"),OrderAdmission::Deferred);
    assert_eq!(standing_admission("walking there"),OrderAdmission::Standing);
    assert_eq!(standing_admission("on that target"),OrderAdmission::Standing);
}
#[cfg(all(test,tests_sim_c_g))]
#[test]
fn u24_intervening_goal_is_not_an_unchanged_duplicate(){
    let a=Goal::Move{cell:(10,10)};
    let b=Goal::Move{cell:(20,20)};
    let history=[(7,a,100),(7,b,104)];
    assert!(!order_history_contains(&history,106,7,&a));
    assert!(order_history_contains(&history,106,7,&b));
    assert_eq!(order_history_index(&history,106).get(&7),Some(&b));
}

#[cfg(all(test,tests_sim_c_g))]
#[test]
fn u25_wait_receipts_preserve_managed_outcomes(){
    assert_eq!(OrderAdmission::Waiting(ApplyOutcome::NotReady).managed_receipt(),ManagedReceipt::NotReady);
    assert_eq!(OrderAdmission::Waiting(ApplyOutcome::Rejected).managed_receipt(),ManagedReceipt::Deferred);
    let mut b=Budget::new(1);
    assert!(b.has_command_slot());
    assert!(b.try_command());
    assert!(!b.has_command_slot());
    b.begin_frame();
    assert!(b.has_command_slot());
}

#[cfg(all(test,tests_sim_c_g))]
#[test]
fn u27_waits_do_not_manufacture_a_duplicate_attempt(){
    assert!(!OrderAdmission::Waiting(ApplyOutcome::Rejected).remembers_attempt());
    assert!(!OrderAdmission::Waiting(ApplyOutcome::NotReady).remembers_attempt());
    assert!(!OrderAdmission::Deferred.remembers_attempt());
    assert!(OrderAdmission::Queued.remembers_attempt());
    assert!(OrderAdmission::Standing.remembers_attempt());
    assert!(OrderAdmission::Refused(ApplyOutcome::Rejected).remembers_attempt());
}

#[cfg(all(test, tests_sim_c_g))]
mod ap018_tests {
    use super::*;
    #[test]
    fn ap018_manual_filter_reaches_orders_intents_attachments_and_multi_actor_commands() {
        let mut out = Outbox::default();
        out.order(7, Goal::Attack { target: 20 });
        out.order(8, Goal::Attack { target: 20 });
        out.require_attack_cohort(20, BTreeSet::from([7, 8]));
        out.attach(7, MicroKind::Retreat, MicroParams::default(), None);
        out.intent(Intent::SellBuilding { entity_id: 7 });
        out.command(Command::SetRally { rx: 20, ry: 20, producer_ids: vec![7, 8] });
        out.resolve();
        let (suppressed, deferred, waiting) = filter_manual_scope(&mut out,
            &BTreeSet::from([7]), AutoPlayDomains::ALL, AutoPlayDomains::ALL);
        assert_eq!(suppressed, vec![(7, Goal::Attack { target: 20 })]);
        assert!(deferred.is_empty());
        assert_eq!(waiting, vec![Intent::SellBuilding { entity_id: 7 }]);
        assert!(out.attachments.is_empty());
        assert_eq!(out.orders.len(), 1);
        assert_eq!(out.attack_cohorts[&20], BTreeSet::from([7, 8]));
        assert!(matches!(&out.commands[0], Command::SetRally { producer_ids, .. }
            if producer_ids == &vec![8]));
    }

    #[test]
    fn ap018_manual_domain_yield_defers_without_claiming_native_refusal() {
        let mut out = Outbox::default();
        out.order(7, Goal::Guard);
        out.intent(Intent::LaunchSuperWeapon { sw_type_id: InternedId::from_index(1), cell: (20, 20) });
        out.intent(Intent::QueueProduction { type_id: InternedId::from_index(2) });
        out.resolve();
        let (suppressed, deferred, waiting) = filter_manual_scope(&mut out,
            &BTreeSet::new(), AutoPlayDomains::ALL,
            AutoPlayDomains { forces: false, abilities: false, ..AutoPlayDomains::ALL });
        assert!(suppressed.is_empty());
        assert_eq!(deferred, vec![(7, Goal::Guard)]);
        assert_eq!(waiting.len(), 1);
        assert_eq!(out.intents.len(), 1);
    }

    #[test]
    fn ap019_unload_respects_independent_occupant_reservations() {
        let held = BTreeSet::from([7, 9]);
        assert!(any_held(&[5, 7], &held));
        assert!(any_held(&[9], &held));
        assert!(!any_held(&[5, 8], &held));
        assert!(!any_held(&[], &held));
        assert!(!any_held(&[7], &BTreeSet::new()));
    }

    #[test]
    fn ap018_bot_cannot_rewrite_selection_groups_or_exit_match() {
        assert!(!bot_command_allowed(&Command::AssignControlGroup { group: 0, entity_ids: vec![7] }));
        assert!(!bot_command_allowed(&Command::Select { entity_ids: vec![7], additive: false }));
        assert!(!bot_command_allowed(&Command::ExitMatch));
        assert!(!bot_command_allowed(&Command::Destruct));
        assert!(bot_command_allowed(&Command::Stop { entity_id: 7 }));
        assert!(bot_command_allowed(&Command::QueueProduction { type_id: InternedId::from_index(1) }));
    }

    #[test]
    fn ap018_native_gate_and_observation_share_explicit_reservation() {
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_known};
        struct Pair { a: u64, b: u64 }
        impl Brain for Pair {
            fn name(&self) -> &'static str { "ap018-fixture" }
            fn think(&mut self, _: &RuleSet, obs: &Observation<'_>, out: &mut Outbox) {
                // Deliberately propose both, including a raw typed Stop, to
                // exercise independent final scope instead of trusting the brain.
                assert!(obs.owned_by_hand(self.a));
                assert!(!obs.owned_by_hand(self.b));
                out.command(Command::Stop { entity_id: self.a });
                out.command(Command::Stop { entity_id: self.b });
            }
        }
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\nArmor=heavy\nPrimary=Gun\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [Gun]\nDamage=30\nROF=20\nRange=6\nWarhead=Hit\nProjectile=Bullet\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).expect("ap018 synthetic rules");
        let mut sim = rival_arena_known(&rules, 0xA018);
        sim.intern_rule_type_ids(&rules); sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let a = sim.spawn_object("TANK", "Americans", 20, 20, 255, &rules).unwrap();
        let b = sim.spawn_object("TANK", "Americans", 21, 20, 255, &rules).unwrap();
        let mut board = ControlBoard::new(Box::new(Pair { a, b }), owner, 8);
        assert_eq!(board.toggle_manual_reservation(&sim, &rules, &[a]), Some((true, 1)));
        board.take_back(BTreeSet::from([a, b]));
        board.set_domains(AutoPlayDomains { grouped_only: true, ..AutoPlayDomains::ALL });
        assert!(!board.attach(a, MicroKind::Retreat, MicroParams::default(), None));
        assert_eq!(board.step(&mut sim, &rules), vec![Command::Stop { entity_id: b }]);
        board.set_domains(AutoPlayDomains::NONE);
        assert!(board.step(&mut sim, &rules).is_empty());
        assert_eq!(board.manual_counts().0, 1);
    }

    #[test]
    fn ap018_pending_input_yields_before_think_even_when_paused() {
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_known};
        use std::cell::Cell;
        use std::rc::Rc;
        struct Pair { a: u64, b: u64, notified: Rc<Cell<usize>> }
        impl Brain for Pair {
            fn name(&self) -> &'static str { "ap018-priority-fixture" }
            fn actors_handed_to_player(&mut self, actors: &[u64]) {
                assert_eq!(actors, &[self.a]);
                self.notified.set(self.notified.get() + 1);
            }
            fn think(&mut self, _: &RuleSet, obs: &Observation<'_>, out: &mut Outbox) {
                assert!(obs.owned_by_hand(self.a));
                assert!(!obs.owned_by_hand(self.b));
                out.command(Command::Stop { entity_id: self.a });
                out.command(Command::Stop { entity_id: self.b });
            }
        }
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\nArmor=heavy\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n"
        )).expect("ap018 pending fixture");
        let mut sim = rival_arena_known(&rules, 0xA019);
        sim.intern_rule_type_ids(&rules); sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let a = sim.spawn_object("TANK", "Americans", 20, 20, 255, &rules).unwrap();
        let b = sim.spawn_object("TANK", "Americans", 20, 21, 255, &rules).unwrap();
        let notified = Rc::new(Cell::new(0));
        let mut board = ControlBoard::new(Box::new(Pair { a, b, notified: notified.clone() }), owner, 8);
        board.set_domains(AutoPlayDomains::NONE);
        sim.queue_commands([CommandEnvelope::new(owner, sim.session().tick(), Command::Stop { entity_id: a })]);
        board.respect_pending_input(&sim);
        assert_eq!(notified.get(), 1);
        assert!(board.step(&mut sim, &rules).is_empty());
        board.respect_pending_input(&sim);
        assert_eq!(notified.get(), 1, "repeat observation must not repeat handoff");
        board.set_domains(AutoPlayDomains::ALL);
        assert_eq!(board.step(&mut sim, &rules), vec![Command::Stop { entity_id: b }]);
    }
}
