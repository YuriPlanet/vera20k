//! A5 trusted local player-input preview.
//!
//! Never installed as a simulation module or called by a guest directly.
//! The app/room owner must construct and discard this controller with the
//! match. No independent peer AI writes, new wire opcode or shared UI state.
//! Native admission is not execution confirmation.

use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope, CommandRecord, ProductionEvent};
use crate::sim::intern::InternedId;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::Simulation;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    #[default]
    Disabled,
    OfflineOnly,
    /// Only a trusted room owner may supply this after explicit agreement.
    /// No lobby integration is enabled by this preview.
    RoomApprovedPlayer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Policy,
    /// The match's "Allow automation" switch is off (`AutomationAllowed`).
    AutomationNotAllowed,
    Authority,
    Unsupported,
    GoneOrForeign,
    InputLocked,
    NativeRefused,
    Capacity,
    StaleObservation,
    StaleGrant,
    ManualPriority,
    NotDelegated,
    Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Domain { Production, Placement, Forces, Abilities }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Subject { domain: Domain, actor: Option<u64> }

pub(super) fn network_bookkeeping(entry:&CommandEnvelope)->bool {
    match &entry.payload {
        Command::SynchronizedRecord { record } | Command::PlanningRecord { record } =>
            matches!(record.opcode(), crate::sim::command_queue::FRAMEINFO_EVENT_OPCODE
                | crate::sim::command::FRAME_SYNC_OPCODE | crate::sim::command::TIMING_OPCODE
                | crate::sim::command::PROCESS_TIME_OPCODE),
        _=>false,
    }
}

fn subject(command: &Command) -> Result<Subject, Refusal> {
    use Domain::*;
    let (domain, actor) = match command {
        Command::Move { entity_id, .. } | Command::MoveToObject { entity_id, .. }
        | Command::Stop { entity_id } => (Forces, Some(*entity_id)),
        Command::Attack { attacker_id, .. } | Command::ForceAttackCell { attacker_id, .. } =>
            (Forces, Some(*attacker_id)),
        Command::QueueProduction { .. } | Command::CancelProductionByType { .. } => (Production, None),
        Command::PlaceReadyBuilding { .. } => (Placement, None),
        Command::LaunchSuperWeapon { .. } => (Abilities, None),
        // No raw records, selection writes, game controls or arbitrary
        // semantic mission variants.
        _ => return Err(Refusal::Unsupported),
    };
    Ok(Subject { domain, actor })
}

/// What an order of the player's own takes back from the Copilot.
enum ManualHold<'a> { Nothing, Actors(&'a [u64]), Domain(Domain), Everything }

fn manual_hold(command: &Command) -> ManualHold<'_> {
    use Command as C;
    fn one(id: &u64) -> ManualHold<'_> { ManualHold::Actors(std::slice::from_ref(id)) }
    match command {
        // Selection, menus, chat-like and session events command nothing.
        C::Select { .. } | C::SelectGesture { .. } | C::AssignControlGroup { .. } | C::MoveFlash { .. }
        | C::SetGameSpeed { .. } | C::LiveGameSpeed { .. } | C::SetLatencyFudge { .. } | C::OpenOptions
        | C::Cheer | C::ModuleMessage { .. } | C::Ally { .. } | C::RemovePlayer { .. } => ManualHold::Nothing,
        C::Move { entity_id, .. } | C::MoveToObject { entity_id, .. } | C::Stop { entity_id }
        | C::AttackMove { entity_id, .. } | C::Guard { entity_id, .. } | C::DeployMcv { entity_id }
        | C::UndeployBuilding { entity_id } | C::SellBuilding { entity_id } | C::ToggleRepair { entity_id }
        | C::ToggleInfantryDeploy { entity_id } | C::Scatter { entity_id }
        | C::TogglePrimaryFactory { entity_id } | C::MegaMission { entity_id, .. }
        | C::SetBuildingOnLine { entity_id, .. } | C::ArchiveObject { entity_id, .. } => one(entity_id),
        C::Attack { attacker_id, .. } | C::ForceAttackCell { attacker_id, .. }
        | C::PlantC4 { attacker_id, .. } => one(attacker_id),
        C::CaptureBuilding { engineer_id, .. } => one(engineer_id),
        C::EjectBunker { bunker_id } => one(bunker_id),
        C::UnloadPassengers { transport_id } => one(transport_id),
        C::SetRally { producer_ids, .. } => ManualHold::Actors(producer_ids),
        C::QueueProduction { .. } | C::CancelProductionByType { .. } | C::SuspendProduction { .. }
        | C::CycleProducerFocus { .. } | C::PlaceProducedMobile { .. } | C::QueueProductionAtFactory { .. }
        | C::CancelProductionAtFactory { .. } | C::SuspendProductionAtFactory { .. }
        | C::CameoAtFactory { .. } => ManualHold::Domain(Domain::Production),
        C::PlaceReadyBuilding { .. } | C::SellWallAtCell { .. } => ManualHold::Domain(Domain::Placement),
        C::LaunchSuperWeapon { .. } | C::BeginPaidSuperWeapon { .. } | C::CompletePaidSuperWeapon { .. }
        | C::CancelPaidSuperWeapon { .. } => ManualHold::Domain(Domain::Abilities),
        _ => ManualHold::Everything,
    }
}

/// A local, match-scoped authority binding. The caller cannot supply the
/// wire sender or the House for individual proposals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerAuthority {
    policy: Policy,
    owner: InternedId,
    source: i8,
    mode: ScenarioGameMode,
    seed: u64,
}

impl PlayerAuthority {
    pub fn bind(sim: &Simulation, policy: Policy) -> Result<Self, Refusal> {
        let session = sim.session();
        let network = session.execution_topology().is_lockstep();
        if policy == Policy::Disabled
            || (network && policy != Policy::RoomApprovedPlayer)
            || (!network && session.game_mode() != ScenarioGameMode::Skirmish)
        {
            return Err(Refusal::Policy);
        }
        // Offline, the player's own switch, which also gates
        // `client_send_order` (RFC 0001 6i). A LAN Copilot needs more than
        // that switch: every player accepted this very module.
        if policy == Policy::OfflineOnly && !sim.ext_modules().automation_allowed() {
            return Err(Refusal::AutomationNotAllowed);
        }
        // Shared-house and delegated cross-house grants require a separate
        // reviewed proxy policy. Do not broaden native player authority here.
        if session.watcher() || session.is_observer_view()
            || session.shares_houses() || session.has_custom_control_grants()
        {
            return Err(Refusal::Authority);
        }
        let owner = sim.control_projection().local_command_house().ok_or(Refusal::Authority)?;
        let house = sim.houses().get(&owner).ok_or(Refusal::Authority)?;
        if house.is_defeated() || !house.is_human() { return Err(Refusal::Authority); }
        let index = sim.houses().index_of(owner).ok_or(Refusal::Authority)?;
        let source = i8::try_from(index).map_err(|_| Refusal::Authority)?;
        if network && !session.network_command_timing().is_some_and(|timing| timing.admits_source(source)) {
            return Err(Refusal::Authority);
        }
        if session.network_source_house(source) != Some(index) {
            return Err(Refusal::Authority);
        }
        Ok(Self { policy, owner, source, mode: session.game_mode(), seed: session.seed() as u64 })
    }

    fn check(&self, sim: &Simulation) -> Result<(), Refusal> {
        if Self::bind(sim, self.policy)? != *self { return Err(Refusal::Authority); }
        Ok(())
    }

    pub fn source(&self) -> i8 { self.source }

    pub(super) fn owns_actor(&self, sim: &Simulation, id: u64) -> bool {
        sim.entities().is_active(id)
            && sim.entities().get(id).is_some_and(|entity| entity.owner() == self.owner)
    }

    fn visible_entity(&self, sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
        let Some(index) = sim.houses().index_of(self.owner) else { return false; };
        super::standard_reads::StandardSeatView::new(sim, rules, index)
            .is_some_and(|view| view.sees_object_id(id))
            && sim.entities().is_active(id)
    }

    fn encode(&self, sim: &Simulation, rules: &RuleSet, command: &Command) -> Result<CommandRecord, Refusal> {
        self.check(sim)?;
        if sim.session().input_locked() { return Err(Refusal::InputLocked); }
        let subject = subject(command)?;
        if subject.actor.is_some_and(|actor| !self.owns_actor(sim, actor)) {
            return Err(Refusal::GoneOrForeign);
        }
        if let Command::Attack { target_id, .. } | Command::MoveToObject { target_id, .. } = command {
            if !self.visible_entity(sim, rules, *target_id) { return Err(Refusal::GoneOrForeign); }
        }
        // Use the same local receiver admission as UI. Hidden and absent
        // object targets get the same refusal before the native encoder.
        if !sim.can_issue_local_command(command, rules) { return Err(Refusal::NativeRefused); }
        let record = match command {
            Command::Move { .. } | Command::MoveToObject { .. }
            | Command::Attack { .. } | Command::ForceAttackCell { .. } =>
                sim.encode_megamission_record(self.owner, command),
            Command::Stop { entity_id } => sim.encode_stop_record(self.owner, *entity_id),
            Command::QueueProduction { type_id } => sim.encode_production_record(
                self.owner, ProductionEvent::Produce, *type_id, rules),
            Command::CancelProductionByType { type_id, all } => sim.encode_production_record(
                self.owner, if *all { ProductionEvent::AbandonAll } else { ProductionEvent::Abandon }, *type_id, rules),
            Command::PlaceReadyBuilding { type_id, rx, ry } =>
                sim.encode_place_building_record(self.owner, *type_id, (*rx, *ry), rules),
            Command::LaunchSuperWeapon { .. } => sim.encode_superweapon_record(self.owner, command, rules),
            _ => None,
        }.ok_or(Refusal::NativeRefused)?;
        if record.house_id() != self.source { return Err(Refusal::Authority); }
        Ok(record)
    }

    /// Only the trusted owner path submits a freshly encoded player event.
    /// Transport owns retiming and peers own native execution/admission.
    /// The returned record is evidence of OutList admission, not application.
    pub(super) fn issue(&self, sim: &mut Simulation, rules: &RuleSet, command: &Command) -> Result<CommandRecord, Refusal> {
        let record = self.encode(sim, rules, command)?;
        if !sim.issue_local_command(CommandEnvelope::synchronized(record.clone(), sim.session().tick())) {
            return Err(Refusal::Capacity);
        }
        Ok(record)
    }
}


use std::collections::{BTreeSet, VecDeque};

const MAX_PROPOSALS: usize = 64;
const MAX_SCOPE: usize = 4096;
const MAX_OBSERVATION_LAG: u32 = 600;

/// Explicit operations, independently granted by the player. Unknown bits
/// cannot be manufactured through the public API.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions(u8);

impl Permissions {
    pub const NONE: Self = Self(0);
    pub const PRODUCTION: Self = Self(1);
    pub const PLACEMENT: Self = Self(2);
    pub const FORCES: Self = Self(4);
    pub const ABILITIES: Self = Self(8);
    pub const ALL: Self = Self(15);

    pub const fn union(self, other: Self) -> Self { Self(self.0 | other.0) }
    pub const fn contains(self, other: Self) -> bool { self.0 & other.0 == other.0 }

    fn for_domain(domain: Domain) -> Self {
        match domain {
            Domain::Production => Self::PRODUCTION,
            Domain::Placement => Self::PLACEMENT,
            Domain::Forces => Self::FORCES,
            Domain::Abilities => Self::ABILITIES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForceScope {
    AllOwned,
    Only(BTreeSet<u64>),
}

#[derive(Clone, Debug)]
pub struct Grant {
    pub allowed: Permissions,
    pub forces: ForceScope,
    pub exclude_selected: bool,
}

impl Default for Grant {
    fn default() -> Self {
        Self { allowed: Permissions::NONE, forces: ForceScope::Only(BTreeSet::new()),
            exclude_selected: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProposalTicket {
    pub generation: u64,
    pub sequence: u64,
}

#[derive(Debug)]
pub enum Admission {
    /// Native local OutList admitted the record. No claim that it executed.
    Queued(CommandRecord),
    Refused(Refusal),
}

#[derive(Debug)]
pub struct ProposalResult {
    pub ticket: ProposalTicket,
    pub admission: Admission,
}

struct Staged {
    ticket: ProposalTicket,
    observed_frame: u32,
    subject: Subject,
    command: Command,
    cancelled: bool,
}

/// This is a per-match local host object, deliberately absent from world
/// serialization and peer checksum. The owner schedules `flush` after
/// manual input, before native OutList sealing. Workers may only propose via
/// a separate, trusted broker (not connected in this preview).
pub struct Copilot {
    authority: PlayerAuthority,
    generation: u64,
    next_sequence: u64,
    grant: Grant,
    active: Permissions,
    selected: BTreeSet<u64>,
    manual_actors: BTreeSet<u64>,
    manual_domains: BTreeSet<Domain>,
    staged: VecDeque<Staged>,
    beacons: std::collections::BTreeMap<u64, Beacon>,
    next_beacon: u64,
    revoked: bool,
}

impl Copilot {
    pub fn new(sim: &Simulation, policy: Policy) -> Result<Self, Refusal> {
        Ok(Self { authority: PlayerAuthority::bind(sim, policy)?,
            generation: 1, next_sequence: 0, grant: Grant::default(),
            active: Permissions::NONE, selected: BTreeSet::new(),
            manual_actors: BTreeSet::new(), manual_domains: BTreeSet::new(),
            staged: VecDeque::new(), beacons: Default::default(), next_beacon: 0, revoked: false })
    }

    pub(super) fn advance_generation(&mut self) -> Result<(), Refusal> {
        self.generation = self.generation.checked_add(1).ok_or(Refusal::Capacity)?;
        Ok(())
    }

    pub fn generation(&self) -> u64 { self.generation }

    /// Explicit player regrant, not a timer or a Guest request.
    pub(super) fn regrant_manual(&mut self,scope:&ForceScope) {
        match scope {
            ForceScope::AllOwned=>{ self.manual_actors.clear(); self.manual_domains.clear(); }
            ForceScope::Only(ids)=>{
                for actor in ids { self.manual_actors.remove(actor); }
                self.manual_domains.remove(&Domain::Forces);
            }
        }
    }

    /// Trusted player configuration. Reconfiguration never implicitly enables
    /// a newly allowed operation, and invalidates all prior proposals.
    pub fn configure(&mut self, grant: Grant) -> Result<(), Refusal> {
        if self.revoked { return Err(Refusal::Policy); }
        if matches!(&grant.forces, ForceScope::Only(ids) if ids.len() > MAX_SCOPE) {
            return Err(Refusal::Capacity);
        }
        self.advance_generation()?;
        self.active = Permissions(self.active.0 & grant.allowed.0);
        self.grant = grant;
        Ok(())
    }

    pub fn enable(&mut self, active: Permissions) -> Result<(), Refusal> {
        if self.revoked { return Err(Refusal::Policy); }
        if !self.grant.allowed.contains(active) { return Err(Refusal::NotDelegated); }
        self.advance_generation()?;
        self.active = active;
        Ok(())
    }

    /// Full autoplay is a preset of already granted permissions, not a grant.
    /// Emergency return to manual control invalidates every staged proposal.
    pub fn autoplay(&mut self, enabled: bool) -> Result<(), Refusal> {
        self.enable(if enabled { self.grant.allowed } else { Permissions::NONE })
    }

    /// Room/session shutdown is irreversible on this controller. Construct a
    /// new controller only after fresh trusted room/player admission.
    pub fn revoke(&mut self) {
        self.revoked = true;
        self.active = Permissions::NONE;
    }

    /// Player selection is local UI state. It is not sent over lockstep.
    pub fn selected(&mut self, ids: BTreeSet<u64>) -> Result<(), Refusal> {
        if ids.len() > MAX_SCOPE { return Err(Refusal::Capacity); }
        self.selected = ids;
        if self.grant.exclude_selected {
            for p in &mut self.staged {
                if p.subject.actor.is_some_and(|actor| self.selected.contains(&actor)) {
                    p.cancelled = true;
                }
            }
        }
        Ok(())
    }

    /// Manual override persists until an explicit release; there is no
    /// global timer. Mark older proposals cancelled even if release happens
    /// before flush. Other units/domains are unaffected.
    pub fn hold_actor(&mut self, actor: u64) -> Result<(), Refusal> {
        if self.manual_actors.len() >= MAX_SCOPE && !self.manual_actors.contains(&actor) {
            return Err(Refusal::Capacity);
        }
        self.manual_actors.insert(actor);
        for p in &mut self.staged {
            if p.subject.actor == Some(actor) { p.cancelled = true; }
        }
        Ok(())
    }

    pub fn release_actor(&mut self, actor: u64) { self.manual_actors.remove(&actor); }

    pub fn hold_domain(&mut self, domain: Domain) {
        self.manual_domains.insert(domain);
        for p in &mut self.staged {
            if p.subject.domain == domain { p.cancelled = true; }
        }
    }

    pub fn release_domain(&mut self, domain: Domain) { self.manual_domains.remove(&domain); }

    /// An order of this player's house, whoever queued it.
    pub(super) fn own_order(&self, entry: &CommandEnvelope) -> bool {
        if network_bookkeeping(entry) { return false; }
        match &entry.payload {
            Command::SynchronizedRecord { record } | Command::PlanningRecord { record } =>
                record.house_id() == self.authority.source,
            _ => entry.owner == self.authority.owner,
        }
    }

    /// Explicit manual native orders hold their actor or domain until the
    /// player deliberately restarts/regrants the local controller. Unknown
    /// local command kinds conservatively hold all domains. Selection itself
    /// is a separate temporary exclusion, not a permanent actor hold.
    pub(super) fn hold_manual_order(&mut self, sim: &Simulation, entry: &CommandEnvelope) -> Result<(), Refusal> {
        if !self.own_order(entry) { return Ok(()); }
        match manual_hold(&entry.payload) {
            ManualHold::Nothing => {}
            ManualHold::Actors(actors) => for &actor in actors {
                if self.manual_actors.len() >= MAX_SCOPE {
                    let authority = self.authority;
                    self.manual_actors.retain(|&id| authority.owns_actor(sim, id));
                }
                self.hold_actor(actor)?;
            },
            ManualHold::Domain(domain) => self.hold_domain(domain),
            ManualHold::Everything =>
                for domain in [Domain::Forces, Domain::Production, Domain::Placement, Domain::Abilities] {
                    self.hold_domain(domain);
                },
        }
        Ok(())
    }

    fn check_subject(&self, subject: Subject) -> Result<(), Refusal> {
        if self.revoked { return Err(Refusal::Policy); }
        if !self.active.contains(Permissions::for_domain(subject.domain)) {
            return Err(Refusal::NotDelegated);
        }
        if self.manual_domains.contains(&subject.domain)
            || subject.actor.is_some_and(|a| self.manual_actors.contains(&a)
                || (self.grant.exclude_selected && self.selected.contains(&a)))
        {
            return Err(Refusal::ManualPriority);
        }
        if let (Some(actor), ForceScope::Only(ids)) = (subject.actor, &self.grant.forces) {
            if !ids.contains(&actor) { return Err(Refusal::Scope); }
        }
        Ok(())
    }

    /// Proposals carry the grant observed by the producer. A stale grant is
    /// not refreshed implicitly, even if the same permission was re-enabled.
    /// The owner calls this on its own thread, never while holding a worker lock.
    pub fn stage(&mut self, generation: u64, observed_frame: u32, command: Command)
        -> Result<ProposalTicket, Refusal>
    {
        if generation != self.generation { return Err(Refusal::StaleGrant); }
        let subject = subject(&command)?;
        self.check_subject(subject)?;
        if self.staged.len() >= MAX_PROPOSALS { return Err(Refusal::Capacity); }
        let sequence = self.next_sequence.checked_add(1).ok_or(Refusal::Capacity)?;
        self.next_sequence = sequence;
        let ticket = ProposalTicket { generation, sequence };
        self.staged.push_back(Staged { ticket, observed_frame, subject, command, cancelled: false });
        Ok(ticket)
    }

    /// Existing local/native commands take priority over fresh proxy proposals.
    /// Unknown own-source native records conservatively block all domains.
    /// No deletion from native OutList or DoList: already sealed ordinary
    /// commands belong to the synchronized stream, not this controller.
    fn pending_conflicts(&self, sim: &Simulation, proposed: Subject) -> bool {
        sim.pending_command_snapshot().iter().any(|entry| {
            if network_bookkeeping(entry) { return false; }
            if let Command::SynchronizedRecord { record } | Command::PlanningRecord { record } = &entry.payload {
                return record.house_id() == self.authority.source;
            }
            if entry.owner != self.authority.owner { return false; }
            match subject(&entry.payload) {
                Ok(other) => other.domain == proposed.domain
                    && (proposed.actor.is_none() || other.actor.is_none() || other.actor == proposed.actor),
                Err(_) => !matches!(&entry.payload, Command::Select { .. } | Command::AssignControlGroup { .. }),
            }
        })
    }

    fn check_staged(&self, sim:&Simulation, p:&Staged)->Result<(),Refusal> {
        if self.revoked { return Err(Refusal::Policy); }
        if p.ticket.generation != self.generation { return Err(Refusal::StaleGrant); }
        if p.cancelled { return Err(Refusal::ManualPriority); }
        let frame = sim.session().binary_frame();
        if p.observed_frame > frame || frame - p.observed_frame > MAX_OBSERVATION_LAG {
            return Err(Refusal::StaleObservation);
        }
        self.check_subject(p.subject)?;
        self.authority.check(sim)?;
        if self.pending_conflicts(sim, p.subject) { return Err(Refusal::ManualPriority); }
        Ok(())
    }

    fn admit(&self, sim:&mut Simulation,rules:&RuleSet,p:&Staged)->Result<CommandRecord,Refusal> {
        self.check_staged(sim,p)?;
        self.authority.issue(sim,rules,&p.command)
    }

    /// Network owner adapter: reuse exactly the same staged checks and
    /// native encoder, then atomically arm the transport before admission.
    /// Not exposed to a Wasm Guest.
    pub(super) fn flush_with(&mut self, sim:&mut Simulation,rules:&RuleSet,
        mut enqueue:impl FnMut(&mut Simulation,&CommandRecord)->Result<(),Refusal>)
        ->Vec<ProposalResult> {
        let mut results=Vec::with_capacity(self.staged.len());
        while let Some(p)=self.staged.pop_front() {
            let admission=match self.check_staged(sim,&p)
                .and_then(|()| self.authority.encode(sim,rules,&p.command))
                .and_then(|record| { enqueue(sim,&record)?; Ok(record) }) {
                Ok(record)=>Admission::Queued(record),
                Err(reason)=>Admission::Refused(reason),
            };
            results.push(ProposalResult { ticket:p.ticket, admission });
        }
        results
    }

    /// Bounded drain with exactly one admission result per staged ticket.
    /// A returned Queued record is never retracted by this local object.
    /// Execution-stage epoch cancellation needs an agreed native wire design.
    pub fn flush(&mut self, sim: &mut Simulation, rules: &RuleSet) -> Vec<ProposalResult> {
        let mut results = Vec::with_capacity(self.staged.len());
        while let Some(p) = self.staged.pop_front() {
            let admission = match self.admit(sim, rules, &p) {
                Ok(record) => Admission::Queued(record),
                Err(reason) => Admission::Refused(reason),
            };
            results.push(ProposalResult { ticket: p.ticket, admission });
        }
        results
    }
}


#[derive(Debug)]
pub enum ObservationFailure {
    Refused(Refusal),
    Host(vera20k_wasm_ext::Invalid),
    Status(vera20k_wasm_ext::Status),
}

const MAX_BEACONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeaconKind { Attack, ExpandClaim, AssistProtect }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeaconTarget {
    Entity(u64),
    Cell(u16, u16),
    Region { x: u16, y: u16, width: u16, height: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beacon {
    pub kind: BeaconKind,
    pub target: BeaconTarget,
    /// Local user intent priority, not a simulation scheduling priority.
    pub priority: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeaconView {
    pub id: u64,
    pub kind: BeaconKind,
    pub priority: u8,
    /// Hidden, gone or invalid target yields None, never a live position.
    pub target: Option<BeaconTarget>,
}

impl Copilot {
    pub(super) fn check_local(&self, sim: &Simulation) -> Result<(), Refusal> {
        if self.revoked { return Err(Refusal::Policy); }
        self.authority.check(sim)
    }

    /// Same detached StandardSeatView contract as the bot snapshot, but
    /// bound to the authenticated local player rather than an extra bot seat.
    /// The local selection and beacon store do not enter the peer hash.
    pub fn observe(&self, sim: &Simulation, rules: &RuleSet)
        -> Result<std::sync::Arc<super::snapshot_view::SeatSnapshot>, ObservationFailure>
    {
        self.check_local(sim).map_err(ObservationFailure::Refused)?;
        let index = sim.houses().index_of(self.authority.owner)
            .ok_or(ObservationFailure::Refused(Refusal::Authority))?;
        super::snapshot_view::capture_house_snapshot(sim, rules, index)
            .map_err(ObservationFailure::Host)?.map_err(ObservationFailure::Status)
    }

    /// Capture intent and world projection in one owner call. No live
    /// references or unfiltered target IDs are sent to the Worker.
    pub(super) fn observe_with_intents(&self,sim:&Simulation,rules:&RuleSet)
        ->Result<std::sync::Arc<super::snapshot_view::SeatSnapshot>,ObservationFailure> {
        use vera20k_wasm_ext_abi::copilot_intents_v1 as w;
        let mut image=self.observe(sim,rules)?;
        let views=self.beacon_views(sim,rules).map_err(ObservationFailure::Refused)?;
        let mut actors=Vec::new();
        for row in image.objects() {
            let Ok(actor)=u64::try_from(row.reference) else {continue;};
            if self.authority.owns_actor(sim,actor) &&
                self.check_subject(Subject {domain:Domain::Forces,actor:Some(actor)}).is_ok() {
                if actors.len()==w::MAX_ACTORS {return Err(ObservationFailure::Status(vera20k_wasm_ext::Status::Refused));}
                actors.push(actor);
            }
        }
        let mut bytes=Vec::with_capacity(w::HEADER_BYTES+views.len()*w::ROW_BYTES+actors.len()*8);
        bytes.extend(w::VERSION.to_le_bytes());
        bytes.extend(image.frame().to_le_bytes());
        bytes.extend(self.generation.to_le_bytes());
        bytes.extend(u32::from(self.active.0).to_le_bytes());
        bytes.extend((views.len() as u32).to_le_bytes());
        bytes.extend((actors.len() as u32).to_le_bytes());
        bytes.extend(0u32.to_le_bytes());
        for view in views {
            bytes.extend(view.id.to_le_bytes());
            let kind=match view.kind { BeaconKind::Attack=>1u32,BeaconKind::ExpandClaim=>2,BeaconKind::AssistProtect=>3 };
            bytes.extend(kind.to_le_bytes());
            bytes.extend(u32::from(view.priority).to_le_bytes());
            let (target,payload)=match view.target {
                None=>(0u32,0u64),
                Some(BeaconTarget::Entity(id))=>(1,id),
                Some(BeaconTarget::Cell(x,y))=>(2,super::cell_ref(x,y) as u64),
                Some(BeaconTarget::Region{x,y,width,height})=>(3,u64::from(x)|(u64::from(y)<<16)|(u64::from(width)<<32)|(u64::from(height)<<48)),
            };
            bytes.extend(target.to_le_bytes());
            bytes.extend(0u32.to_le_bytes());
            bytes.extend(payload.to_le_bytes());
        }
        for actor in actors {bytes.extend(actor.to_le_bytes());}
        super::snapshot_view::SeatSnapshot::attach_intents(&mut image,self.generation,bytes)
            .map_err(ObservationFailure::Host)?;
        Ok(image)
    }

    fn valid_target(&self, sim: &Simulation, rules: &RuleSet, target: BeaconTarget) -> bool {
        let cell = |x, y| sim.resolved_terrain().is_some_and(|grid| grid.cell(x, y).is_some());
        match target {
            BeaconTarget::Entity(id) => self.authority.visible_entity(sim, rules, id),
            BeaconTarget::Cell(x, y) => cell(x, y),
            BeaconTarget::Region { x, y, width, height } => {
                width != 0 && height != 0
                    && x.checked_add(width - 1).zip(y.checked_add(height - 1))
                        .is_some_and(|(end_x, end_y)| cell(x, y) && cell(end_x, end_y))
            }
        }
    }

    fn validate_beacon(&self, sim: &Simulation, rules: &RuleSet, beacon: Beacon) -> Result<(), Refusal> {
        self.check_local(sim)?;
        if beacon.priority > 100 { return Err(Refusal::Unsupported); }
        if !self.valid_target(sim, rules, beacon.target) { return Err(Refusal::GoneOrForeign); }
        Ok(())
    }

    /// Stable per-match intent ID, separate from world entity IDs.
    /// The host does not translate these intentions into tactical orders.
    pub fn create_beacon(&mut self, sim: &Simulation, rules: &RuleSet, beacon: Beacon) -> Result<u64, Refusal> {
        self.validate_beacon(sim, rules, beacon)?;
        if self.beacons.len() >= MAX_BEACONS { return Err(Refusal::Capacity); }
        let id = self.next_beacon.checked_add(1).ok_or(Refusal::Capacity)?;
        self.advance_generation()?;
        self.next_beacon = id;
        self.beacons.insert(id, beacon);
        Ok(id)
    }

    pub fn update_beacon(&mut self, sim: &Simulation, rules: &RuleSet, id: u64, beacon: Beacon) -> Result<(), Refusal> {
        self.validate_beacon(sim, rules, beacon)?;
        if !self.beacons.contains_key(&id) {return Err(Refusal::GoneOrForeign);}
        self.advance_generation()?;
        self.beacons.insert(id,beacon);
        Ok(())
    }

    pub fn cancel_beacon(&mut self, id: u64) -> bool {
        if !self.beacons.contains_key(&id) || self.advance_generation().is_err() {return false;}
        self.beacons.remove(&id).is_some()
    }

    pub fn beacon_views(&self, sim: &Simulation, rules: &RuleSet) -> Result<Vec<BeaconView>, Refusal> {
        self.check_local(sim)?;
        Ok(self.beacons.iter().map(|(&id, beacon)| BeaconView {
            id, kind: beacon.kind, priority: beacon.priority,
            target: self.valid_target(sim, rules, beacon.target).then_some(beacon.target),
        }).collect())
    }
}


/// Local trusted player input; never accepted as a Guest import.
pub enum PlayerEdit {
    SetCell(u16,u16), CyclePriority, Clear, Pause, All, Only(BTreeSet<u64>),
}

/// Match-owner handle; not a world component and never serialized. A prior
/// non-returning worker prevents a replacement from leaking more threads.
#[derive(Default)]
pub struct Session {
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    worker: Option<super::offline_async::player_worker::PlayerWorker>,
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    retiring: Option<super::offline_async::player_worker::Retiring>,
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    stopping_network: bool,
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    external_profile_lock:Option<super::bridge_policy::BridgeProfile>,
}

impl Session {
    pub fn edit_intent(&mut self,sim:&Simulation,rules:&RuleSet,edit:PlayerEdit)->Result<String,String> {
        #[cfg(any(target_os="linux",target_os="windows",target_os="macos"))]
        {
            if self.stopping_network {return Err("Copilot retiring".into());}
            self.worker.as_mut().ok_or("Enable Copilot first")?.edit_intent(sim,rules,edit)
        }
        #[cfg(not(any(target_os="linux",target_os="windows",target_os="macos")))]
        {let _=(sim,rules,edit);Err("Copilot requires desktop runtime".into())}
    }

    pub fn active(&self) -> bool {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        { self.worker.is_some() }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        { false }
    }
    pub fn start(&mut self, sim: &Simulation, bytes: &[u8], allowed: Permissions) -> Result<(), String> {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        {
            if self.active() { return Err("Copilot already active".into()); }
            if self.retiring.as_ref().is_some_and(|r| !r.finished()) {
                return Err("Previous Copilot has not returned; restart the game process if stuck".into());
            }
            self.retiring = None;
            self.worker = Some(super::offline_async::player_worker::PlayerWorker::start(sim, bytes, allowed, Default::default())?);
            if self.external_profile_lock.is_none(){self.external_profile_lock=Some(super::bridge_policy::BridgeProfile::default());}
            log::info!(target: "copilot", "enabled permissions={allowed:?}");
            Ok(())
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        { let _ = (sim, bytes, allowed); Err("Copilot requires a desktop runtime".into()) }
    }
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    pub fn start_external(&mut self,sim:&Simulation,program:std::process::Command)->Result<(),String> {
        self.start_external_profile(sim,program,super::bridge_policy::BridgeProfile::default())
    }
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    pub fn start_external_profile(&mut self,sim:&Simulation,program:std::process::Command,profile:super::bridge_policy::BridgeProfile)->Result<(),String> {
        if self.active(){return Err("Copilot already active".into());}
        if self.retiring.as_ref().is_some_and(|r|!r.finished()){return Err("Previous controller still retiring".into());}
        if self.external_profile_lock.is_some_and(|previous|previous!=profile) {
            return Err("Bridge profile is frozen for this controller session".into());
        }
        self.retiring=None;
        self.worker=Some(super::offline_async::player_worker::PlayerWorker::start_external_profile(
            sim,program,Default::default(),std::time::Duration::from_secs(30),profile)?);
        self.external_profile_lock=Some(profile);
        log::info!(target:"copilot","R26 external controller enabled: {}",profile.description());
        Ok(())
    }
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    pub fn start_network(&mut self,sim:&Simulation,live:&mut vera20k_net::net::live_commands::LiveCommandSession,
        bytes:&[u8])->Result<(),String> {
        if self.active() { return Err("Copilot already active".into()); }
        if self.retiring.as_ref().is_some_and(|r| !r.finished()) {
            return Err("Previous Copilot still retiring".into());
        }
        self.retiring=None;
        self.stopping_network=false;
        self.worker=Some(super::offline_async::player_worker::PlayerWorker::start_network(sim,live,bytes,Default::default())?);
        log::info!(target:"copilot","LAN enabled: certified Move only");
        Ok(())
    }
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    pub fn request_network_stop(&mut self,live:&mut vera20k_net::net::live_commands::LiveCommandSession)->Result<bool,String> {
        self.stopping_network=true;
        let Some(worker)=self.worker.as_mut() else { return Ok(true); };
        match worker.revoke_network(live) {
            Ok(false)=>Ok(false),
            Ok(true)=>{ self.stop(); Ok(true) }
            Err(error)=>{
                // The transport has lost authority or is terminally invalid.
                // An armed record cannot silently become an ordinary event.
                live.retire_automation_authority();
                self.stop();
                Err(error)
            }
        }
    }
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    pub fn before_network_frame(&mut self,sim:&mut Simulation,rules:&RuleSet,selected:BTreeSet<u64>,
        manual_busy:bool,live:&mut vera20k_net::net::live_commands::LiveCommandSession) {
        if self.stopping_network {
            if let Err(error)=self.request_network_stop(live) {
                log::warn!(target:"copilot","LAN retirement: {error}");
            }
        } else if let Some(worker)=self.worker.as_mut() {
            if let Err(error)=worker.before_network_frame(sim,rules,selected,manual_busy,live) {
                log::warn!(target:"copilot","LAN worker stopped: {error}");
                if let Err(error)=self.request_network_stop(live) {
                    log::warn!(target:"copilot","LAN retirement: {error}");
                }
            }
        }
    }
    pub fn stop(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        { self.stopping_network=false; }
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        if let Some(worker) = self.worker.take() {
            log::info!(target: "copilot", "disabled: {:?}", worker.diagnostics());
            self.retiring = Some(worker.stop());
        }
    }
    pub fn before_frame(&mut self, sim: &mut Simulation, rules: &RuleSet, selected: BTreeSet<u64>, manual_busy: bool) {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        if let Some(worker) = self.worker.as_mut() {
            if let Err(error) = worker.before_frame(sim, rules, selected, manual_busy) {
                log::warn!(target: "copilot", "{error}; restoring manual control"); self.stop();
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        let _ = (sim, rules, selected, manual_busy);
    }
    pub fn observe_native(&mut self, sim: &Simulation, record: &CommandRecord, applied: bool) {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        if let Some(worker) = self.worker.as_mut() { worker.observe_native(sim, record, applied); }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        let _ = (sim, record, applied);
    }
    pub fn finish_frame(&mut self, committed: bool) {
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        if let Some(worker) = self.worker.as_mut() { worker.finish_frame(committed); }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        let _ = committed;
    }
}
