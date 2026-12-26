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
    Authority,
    Unsupported,
    GoneOrForeign,
    InputLocked,
    NativeRefused,
    Capacity,
    StaleGrant,
    ManualPriority,
    NotDelegated,
    Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Domain { Production, Placement, Forces, Abilities }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Subject { domain: Domain, actor: Option<u64> }

fn subject(command: &Command) -> Result<Subject, Refusal> {
    use Domain::*;
    let (domain, actor) = match command {
        Command::Move { entity_id, .. } | Command::Stop { entity_id } => (Forces, Some(*entity_id)),
        Command::QueueProduction { .. } | Command::CancelProductionByType { .. } => (Production, None),
        Command::PlaceReadyBuilding { .. } => (Placement, None),
        Command::LaunchSuperWeapon { .. } => (Abilities, None),
        // No raw records, selection writes, game controls or arbitrary
        // object targets: the latter need a seat-filtered observation seam.
        _ => return Err(Refusal::Unsupported),
    };
    Ok(Subject { domain, actor })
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

    fn owns_actor(&self, sim: &Simulation, id: u64) -> bool {
        sim.entities().is_active(id)
            && sim.entities().get(id).is_some_and(|entity| entity.owner() == self.owner)
    }

    fn encode(&self, sim: &Simulation, rules: &RuleSet, command: &Command) -> Result<CommandRecord, Refusal> {
        self.check(sim)?;
        if sim.session().input_locked() { return Err(Refusal::InputLocked); }
        let subject = subject(command)?;
        if subject.actor.is_some_and(|actor| !self.owns_actor(sim, actor)) {
            return Err(Refusal::GoneOrForeign);
        }
        // Cell-only targets; no hidden object IDs or raw native records
        // supplied by the proxy. Use the same local receiver admission as UI.
        if !sim.can_issue_local_command(command, rules) { return Err(Refusal::NativeRefused); }
        let record = match command {
            Command::Move { .. } => sim.encode_megamission_record(self.owner, command),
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
