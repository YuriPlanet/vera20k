//! Borrowed client effects at reached native call sites within one frame,
//! and the frame's bound resources.
//!
//! Process sound and local input owners implement these capabilities.
//! Simulation retains no callback, device or input state. Tooling/replay
//! explicitly omit client effects and consume their recorded commands.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{CommandEnvelope, CommandRecord};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;

use super::{FrameChannel, SimSoundEvent, Simulation};

/// What the frame's client boundaries read of the world at a native call
/// site: read-only, for the length of the call. It holds the owners the
/// client reads and no others, so a boundary sees nothing else of the world.
#[derive(Clone, Copy)]
pub struct ClientWorld<'a> {
    session: &'a ScenarioSession,
    interner: &'a StringInterner,
    houses: &'a Houses,
    house_alliances: &'a HouseAlliances,
    fog: &'a FogState,
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    entities: &'a EntityStore,
    sound_events: &'a [SimSoundEvent],
    super_weapons: &'a SuperWeapons,
}

impl Simulation {
    pub fn client_world(&self) -> ClientWorld<'_> {
        client_world(
            &self.session,
            &self.interner,
            &self.houses,
            &self.house_alliances,
            &self.fog,
            self.map.resolved_terrain.as_ref(),
            &self.substrate.entities,
            &self.sound_events,
            &self.super_weapons,
        )
    }
}

/// The client boundaries' view ([`ClientWorld`]) of these owners.
pub(crate) fn client_world<'a>(
    session: &'a ScenarioSession,
    interner: &'a StringInterner,
    houses: &'a Houses,
    house_alliances: &'a HouseAlliances,
    fog: &'a FogState,
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    entities: &'a EntityStore,
    sound_events: &'a FrameChannel<SimSoundEvent>,
    super_weapons: &'a SuperWeapons,
) -> ClientWorld<'a> {
    ClientWorld {
        session,
        interner,
        houses,
        house_alliances,
        fog,
        resolved_terrain,
        entities,
        sound_events: sound_events.as_slice(),
        super_weapons,
    }
}

impl<'a> ClientWorld<'a> {
    pub fn session(self) -> &'a ScenarioSession {
        self.session
    }

    pub fn interner(self) -> &'a StringInterner {
        self.interner
    }

    pub fn houses(self) -> &'a Houses {
        self.houses
    }

    pub fn house_alliances(self) -> &'a HouseAlliances {
        self.house_alliances
    }

    pub fn fog(self) -> &'a FogState {
        self.fog
    }

    pub fn resolved_terrain(self) -> Option<&'a ResolvedTerrainGrid> {
        self.resolved_terrain
    }

    pub fn entities(self) -> &'a EntityStore {
        self.entities
    }

    pub fn sound_events(self) -> &'a [SimSoundEvent] {
        self.sound_events
    }

    pub fn house_is_human_player(self, owner: InternedId) -> bool {
        super::world_orders::house_is_human_player(self.session, self.houses, owner)
    }

    pub fn local_player_defeated(self) -> bool {
        super::house_defeat::local_player_defeated(self.session, self.houses)
    }

    /// Whether seeing a mobile object needs current sight on its cell
    /// ([`Simulation::requires_local_sight`]).
    pub fn requires_local_sight(self, viewer: InternedId) -> bool {
        self.houses.requires_local_sight(
            viewer,
            super::effective_fog_of_war(self.session, self.houses, Some(viewer)),
        )
    }

    pub fn control_projection(self) -> super::ControlProjection<'a> {
        super::world_orders::control_projection(self.session, self.houses)
    }

    pub fn encode_plan_commit_record(self, owner: InternedId) -> Option<CommandRecord> {
        super::planning::encode_plan_commit_record(self.session, self.houses, owner)
    }

    pub fn super_weapon_available(self, rules: &RuleSet, owner: InternedId, name: &str) -> bool {
        crate::sim::superweapon::super_weapon_available(
            self.entities,
            self.interner,
            self.session,
            self.houses,
            self.super_weapons,
            rules,
            owner,
            name,
        )
    }

    /// The superweapons, for a test that checks a launch's state at its
    /// sound: the client reads them only through
    /// [`Self::super_weapon_available`].
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn super_weapons_for_test(self) -> &'a SuperWeapons {
        self.super_weapons
    }
}

/// Consume the newly reached prefix through the existing process sound owner.
/// Facts remain available to the other frame consumers. Implementations retain
/// only a delivered-prefix count, never the borrowed simulation or events.
pub trait SoundBoundary {
    fn consume(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, events: &[SimSoundEvent]);
    fn delivered(&self) -> usize;

    /// One reached750D40 owner update. Headless/replay has no device handle;
    /// a client reuses its existing handle and the coordinate at this phase.
    fn update_looping_sound(
        &mut self,
        _sim: ClientWorld<'_>,
        _owner: u64,
        _world: crate::sim::anim_class::AnimWorldCoord,
    ) {
    }
}

/// The process-owned Radar656DF0 setter at reached House call sites. The
/// implementation keeps animation/audio state outside the simulation and
/// delivers preceding sound facts before applying the requested transition.
pub trait TacticalRadarBoundary {
    fn set_available(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, available: bool);
}

/// HouseClass::Update4F860F/4F8736 waits before publishing its result
/// and visiting later Houses. Audio and the 120-bucket clock stay with the
/// process; a headless frame has idle Vox and completes immediately.
pub trait OutcomeWaitBoundary {
    /// Process effects that native applies before a later sound or House
    /// wait. Return true only when its existing owner consumed the effect.
    fn apply_prefix_effect(
        &mut self,
        _effect: &crate::sim::trigger_runtime::TriggerEffect,
    ) -> bool {
        false
    }

    fn wait_complete(
        &mut self,
        owner: crate::sim::intern::InternedId,
        kind: crate::sim::house_state::HouseOutcomeKind,
    ) -> bool;
}

/// The local player's Planning Mode (`0x00AC4CF4`), owned by client input.
/// House4FC1EE leaves it before the defeat announcement; its event joins the
/// frame's existing post-Logic dispatcher. TechnoClass::Select's planning-node
/// add (`0x00637840`) reads it. Headless/replay visits have no local planner:
/// Planning Mode is off and there is nothing to leave.
pub trait LocalPlanningBoundary {
    fn leave_planning(&mut self, sim: ClientWorld<'_>, rules: &RuleSet) -> Option<CommandEnvelope>;
    fn planning_active(&self) -> bool;
}

/// A checksum disagreement is a modal network failure, distinct from a
/// missing process owner or malformed callback input (a programming failure).
#[derive(Debug, thiserror::Error)]
pub enum NetworkCommandError {
    #[error(transparent)]
    Mismatch(#[from] crate::sim::command_queue::ChecksumMismatch),
    #[error(transparent)]
    Interrupted(#[from] super::network_commands::NetworkInterruption),
    #[error("{0}")]
    Unavailable(String),
}

/// The process network session owns checksum history and its grace timer.
/// A frame borrows that owner at the native post-Logic queue boundary; no
/// history or transport state is copied into Simulation.
pub trait NetworkCommandBoundary {
    /// `None` keeps diagnostic/replay's already-admitted event route. A live
    /// transport must return its Queue_AI decision and own all local transfer.
    fn exchange_commands(
        &mut self,
        _context: super::network_commands::NetworkQueueContext,
        _queues: &mut super::network_commands::NetworkCommandQueues<'_>,
    ) -> Result<Option<super::network_commands::NetworkQueuePass>, NetworkCommandError> {
        Ok(None)
    }

    fn record_frame_checksum(&mut self, frame: u32, checksum: u32);
    fn compare_frame_info(
        &self,
        record: &crate::sim::command::CommandRecord,
        current_frame: i32,
    ) -> Result<bool, NetworkCommandError>;
}

/// Headless/replay borrows the same checksum owner as the live process. Only
/// the owner instance differs; frame-zero reset, grace and comparison do not.
impl NetworkCommandBoundary for crate::sim::command_queue::FrameChecksumState {
    fn record_frame_checksum(&mut self, frame: u32, checksum: u32) {
        crate::sim::command_queue::FrameChecksumState::record_frame_checksum(self, frame, checksum);
    }

    fn compare_frame_info(
        &self,
        record: &crate::sim::command::CommandRecord,
        current_frame: i32,
    ) -> Result<bool, NetworkCommandError> {
        let info = crate::sim::command_queue::FrameInfo::decode(record).ok_or_else(|| {
            NetworkCommandError::Unavailable("comparison requires FRAMEINFO bytes".to_owned())
        })?;
        crate::sim::command_queue::FrameChecksumState::compare_frame_info(self, info, current_frame)
            .map_err(NetworkCommandError::Mismatch)
    }
}

/// One client owner that lends a frame several roles at once, because those
/// roles share its state (one SFX player and sound queue behind the sound,
/// radar, planning and outcome roles; one record of writes in order). A role
/// it does not lend returns `None`, and a callback it does not take does
/// nothing, exactly as when no owner is lent. A role or callback lent on its
/// own through [`FrameEffects`]'s `with_*` takes precedence over the client's.
pub trait FrameClient {
    fn sound(&mut self) -> Option<&mut dyn SoundBoundary> {
        None
    }
    fn tactical_radar(&mut self) -> Option<&mut dyn TacticalRadarBoundary> {
        None
    }
    fn outcome_wait(&mut self) -> Option<&mut dyn OutcomeWaitBoundary> {
        None
    }
    fn local_planning(&mut self) -> Option<&mut dyn LocalPlanningBoundary> {
        None
    }
    fn network_commands(&mut self) -> Option<&mut dyn NetworkCommandBoundary> {
        None
    }
    /// See [`FrameEffects::with_before_logic`].
    fn before_logic(&mut self, _sim: &Simulation) {}
    /// See [`FrameEffects::with_command_applied`].
    fn command_applied(&mut self, _sim: &Simulation, _command: &CommandRecord, _applied: bool) {}
    /// See [`FrameEffects::with_bounty_text`].
    fn bounty_text(
        &mut self,
        _sim: ClientWorld<'_>,
        _rules: &RuleSet,
        _text: crate::sim::bounty::BountyText,
    ) {
    }
    /// See [`FrameEffects::with_damage_text`].
    fn damage_text(
        &mut self,
        _sim: ClientWorld<'_>,
        _rules: &RuleSet,
        _notice: crate::sim::combat::damage_text::DamageTextNotice,
    ) {
    }
    /// See [`FrameEffects::with_production_request_cleared`].
    fn production_request_cleared(&mut self, _type_id: crate::sim::production::BuildTypeId) {}
}

/// Stack-scoped process effects accompanying this simulation visit. The
/// simulation reaches each lent owner through `&mut`, so a callback cannot
/// re-enter a boundary that is already running: the handle is passed on as
/// `&mut FrameEffects`, and [`Self::reborrow`] lends a narrower copy (a
/// nested receiver context, a replay's own network owner) for one call.
/// Diagnostic observations only. The caller publishes them after frame commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeDeployTraceEvent {
    Receiver { ticket: u64, actor: u64, applied: bool },
    Conversion { ticket: u64, actor: u64, result: u64, via_per_cell: bool },
}

#[derive(Default)]
pub struct FrameEffects<'a> {
    active_deploy_trace: Option<(u64, u64)>,
    deploy_trace_observer: Option<&'a mut dyn FnMut(NativeDeployTraceEvent)>,
    hold_for_trigger_movie: bool,
    sound: Option<&'a mut dyn SoundBoundary>,
    tactical_radar: Option<&'a mut dyn TacticalRadarBoundary>,
    outcome_wait: Option<&'a mut dyn OutcomeWaitBoundary>,
    local_planning: Option<&'a mut dyn LocalPlanningBoundary>,
    selection_voice_suppressed: bool,
    network_commands: Option<&'a mut dyn NetworkCommandBoundary>,
    before_logic: Option<&'a mut dyn FnMut(&Simulation)>,
    command_applied: Option<&'a mut dyn FnMut(&Simulation, &CommandRecord, bool)>,
    bounty_text:
        Option<&'a mut dyn FnMut(ClientWorld<'_>, &RuleSet, crate::sim::bounty::BountyText)>,
    damage_text: Option<
        &'a mut dyn FnMut(
            ClientWorld<'_>,
            &RuleSet,
            crate::sim::combat::damage_text::DamageTextNotice,
        ),
    >,
    production_factories: &'a [crate::sim::production::ProductionFactoryVisit],
    production_sidebar: Option<&'a crate::sim::production::ProductionSidebar>,
    production_request_cleared: Option<&'a mut dyn FnMut(crate::sim::production::BuildTypeId)>,
    client: Option<&'a mut dyn FrameClient>,
}

impl<'a> FrameEffects<'a> {
    pub(crate) fn exchange_commands(
        &mut self,
        context: super::network_commands::NetworkQueueContext,
        queues: &mut super::network_commands::NetworkCommandQueues<'_>,
    ) -> Result<Option<super::network_commands::NetworkQueuePass>, NetworkCommandError> {
        self.network().map_or(Ok(None), |boundary| {
            boundary.exchange_commands(context, queues)
        })
    }

    pub const fn empty() -> Self {
        Self {
            active_deploy_trace: None,
            deploy_trace_observer: None,
            hold_for_trigger_movie: false,
            sound: None,
            tactical_radar: None,
            outcome_wait: None,
            local_planning: None,
            selection_voice_suppressed: false,
            network_commands: None,
            before_logic: None,
            command_applied: None,
            bounty_text: None,
            damage_text: None,
            production_factories: &[],
            production_sidebar: None,
            production_request_cleared: None,
            client: None,
        }
    }

    /// The same lent owners for a shorter borrow: what a nested context
    /// holds by value, or what a caller narrows with a `with_*` for one call.
    pub fn reborrow(&mut self) -> FrameEffects<'_> {
        FrameEffects {
            active_deploy_trace: self.active_deploy_trace,
            deploy_trace_observer: self.deploy_trace_observer.as_deref_mut().map(|f| f as _),
            hold_for_trigger_movie: self.hold_for_trigger_movie,
            sound: self.sound.as_deref_mut().map(|b| b as _),
            tactical_radar: self.tactical_radar.as_deref_mut().map(|b| b as _),
            outcome_wait: self.outcome_wait.as_deref_mut().map(|b| b as _),
            local_planning: self.local_planning.as_deref_mut().map(|b| b as _),
            selection_voice_suppressed: self.selection_voice_suppressed,
            network_commands: self.network_commands.as_deref_mut().map(|b| b as _),
            before_logic: self.before_logic.as_deref_mut().map(|f| f as _),
            command_applied: self.command_applied.as_deref_mut().map(|f| f as _),
            bounty_text: self.bounty_text.as_deref_mut().map(|f| f as _),
            damage_text: self.damage_text.as_deref_mut().map(|f| f as _),
            production_factories: self.production_factories,
            production_sidebar: self.production_sidebar,
            production_request_cleared: self
                .production_request_cleared
                .as_deref_mut()
                .map(|f| f as _),
            client: self.client.as_deref_mut().map(|c| c as _),
        }
    }

    pub(crate) fn holds_for_trigger_movie(&self) -> bool {
        self.hold_for_trigger_movie
    }

    /// The frame's client can service action 10 and return to the same
    /// simulation frame. Headless callers have no wait and play through.
    pub fn with_trigger_movie_hold(self, enabled: bool) -> Self {
        Self {
            hold_for_trigger_movie: enabled,
            ..self
        }
    }

    pub fn for_sound(sound: &'a mut dyn SoundBoundary) -> Self {
        Self {
            sound: Some(sound),
            ..Self::empty()
        }
    }

    /// Lend every role and callback `client` takes ([`FrameClient`]).
    pub fn for_client(client: &'a mut dyn FrameClient) -> Self {
        Self {
            client: Some(client),
            ..Self::empty()
        }
    }

    fn sound(&mut self) -> Option<&mut dyn SoundBoundary> {
        match self.sound.as_deref_mut() {
            Some(sound) => Some(sound),
            None => self.client.as_deref_mut().and_then(FrameClient::sound),
        }
    }

    /// A lent tick records client effects but plays its audio later.
    /// Only look up loop owners when someone takes live sound events.
    #[inline]
    pub(crate) fn has_sound_boundary(&mut self) -> bool {
        self.sound().is_some()
    }

    fn tactical_radar(&mut self) -> Option<&mut dyn TacticalRadarBoundary> {
        match self.tactical_radar.as_deref_mut() {
            Some(radar) => Some(radar),
            None => self
                .client
                .as_deref_mut()
                .and_then(FrameClient::tactical_radar),
        }
    }

    fn outcome_wait(&mut self) -> Option<&mut dyn OutcomeWaitBoundary> {
        match self.outcome_wait.as_deref_mut() {
            Some(wait) => Some(wait),
            None => self
                .client
                .as_deref_mut()
                .and_then(FrameClient::outcome_wait),
        }
    }

    fn local_planning(&mut self) -> Option<&mut dyn LocalPlanningBoundary> {
        match self.local_planning.as_deref_mut() {
            Some(planning) => Some(planning),
            None => self
                .client
                .as_deref_mut()
                .and_then(FrameClient::local_planning),
        }
    }

    fn network(&mut self) -> Option<&mut dyn NetworkCommandBoundary> {
        match self.network_commands.as_deref_mut() {
            Some(network) => Some(network),
            None => self
                .client
                .as_deref_mut()
                .and_then(FrameClient::network_commands),
        }
    }

    pub fn with_tactical_radar(self, boundary: &'a mut dyn TacticalRadarBoundary) -> Self {
        Self {
            tactical_radar: Some(boundary),
            ..self
        }
    }

    /// Client-only display delivery at the reached native call. The core
    /// consumed its pending sum/deadline before this optional observer runs.
    pub fn with_bounty_text(
        self,
        boundary: &'a mut dyn FnMut(ClientWorld<'_>, &RuleSet, crate::sim::bounty::BountyText),
    ) -> Self {
        Self {
            bounty_text: Some(boundary),
            ..self
        }
    }

    /// Client-only damage-number display at the damage-end hook. The
    /// simulation has already committed the damage; the callback only reads
    /// the snapshot.
    pub fn with_damage_text(
        self,
        boundary: &'a mut dyn FnMut(
            ClientWorld<'_>,
            &RuleSet,
            crate::sim::combat::damage_text::DamageTextNotice,
        ),
    ) -> Self {
        Self {
            damage_text: Some(boundary),
            ..self
        }
    }

    pub(crate) fn emit_damage_text(
        &mut self,
        world: ClientWorld<'_>,
        rules: &RuleSet,
        notice: crate::sim::combat::damage_text::DamageTextNotice,
    ) {
        if let Some(boundary) = self.damage_text.as_deref_mut() {
            boundary(world, rules, notice);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.damage_text(world, rules, notice);
        }
    }

    pub(crate) fn emit_bounty_text(
        &mut self,
        world: ClientWorld<'_>,
        rules: &RuleSet,
        text: crate::sim::bounty::BountyText,
    ) {
        if let Some(boundary) = self.bounty_text.as_deref_mut() {
            boundary(world, rules, text);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.bounty_text(world, rules, text);
        }
    }

    pub(crate) fn set_tactical_radar_available(
        &mut self,
        world: ClientWorld<'_>,
        rules: &RuleSet,
        available: bool,
    ) {
        if let Some(boundary) = self.tactical_radar() {
            boundary.set_available(world, rules, available);
        }
    }

    pub fn with_outcome_wait(self, boundary: &'a mut dyn OutcomeWaitBoundary) -> Self {
        Self {
            outcome_wait: Some(boundary),
            ..self
        }
    }

    /// The outcome wait's test of a prefix effect it plays ahead of the
    /// outcome (true: consumed); none without a wait.
    pub(crate) fn prefix_effects_consumer(
        &mut self,
    ) -> Option<impl FnMut(&crate::sim::trigger_runtime::TriggerEffect) -> bool + '_> {
        let boundary = self.outcome_wait()?;
        Some(move |effect: &crate::sim::trigger_runtime::TriggerEffect| {
            boundary.apply_prefix_effect(effect)
        })
    }

    pub(crate) fn outcome_wait_complete(
        &mut self,
        owner: crate::sim::intern::InternedId,
        kind: crate::sim::house_state::HouseOutcomeKind,
    ) -> bool {
        self.outcome_wait()
            .is_none_or(|boundary| boundary.wait_complete(owner, kind))
    }

    pub fn with_local_planning(self, boundary: &'a mut dyn LocalPlanningBoundary) -> Self {
        Self {
            local_planning: Some(boundary),
            ..self
        }
    }

    pub fn with_network_commands(self, boundary: &'a mut dyn NetworkCommandBoundary) -> Self {
        Self {
            network_commands: Some(boundary),
            ..self
        }
    }

    /// MainTick55DBCD's process-owned save runs after local input and Ground
    /// sorting, before Logic55DC9E. The callback may observe, never mutate,
    /// this exact world. It is borrowed for this frame and is not retained.
    pub fn with_before_logic(self, boundary: &'a mut dyn FnMut(&Simulation)) -> Self {
        Self {
            before_logic: Some(boundary),
            ..self
        }
    }

    pub fn with_native_deploy_trace(
        self, observer: &'a mut dyn FnMut(NativeDeployTraceEvent),
    ) -> Self {
        Self { deploy_trace_observer: Some(observer), ..self }
    }

    pub(crate) fn replace_active_deploy_trace(
        &mut self, active: Option<(u64, u64)>,
    ) -> Option<(u64, u64)> {
        std::mem::replace(&mut self.active_deploy_trace, active)
    }

    pub(crate) fn deploy_trace_ticket(&self, actor: u64) -> u64 {
        self.active_deploy_trace.filter(|(_, id)| *id == actor)
            .map_or(0, |(ticket, _)| ticket)
    }

    pub(crate) fn native_deploy_trace_event(&mut self, event: NativeDeployTraceEvent) {
        if let Some(observer) = self.deploy_trace_observer.as_deref_mut() {
            observer(event);
        }
    }

    /// Optional process observation after the gameplay receiver handled a command.
    /// The observer stores no command queue and cannot mutate the simulation.
    pub fn with_command_applied(
        self,
        observer: &'a mut dyn FnMut(&Simulation, &CommandRecord, bool),
    ) -> Self {
        Self {
            command_applied: Some(observer),
            ..self
        }
    }

    pub(crate) fn command_applied(
        &mut self,
        sim: &Simulation,
        command: &CommandRecord,
        applied: bool,
    ) {
        if let Some(observer) = self.command_applied.as_deref_mut() {
            observer(sim, command, applied);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.command_applied(sim, command, applied);
        }
    }

    /// Sidebar6A6140's retained links, in Strip AI6A8DC6 order. A headless
    /// frame has no local strip and publishes no automatic PLACE. Whoever
    /// lends the visits also lends the owner of the request clear
    /// ([`Self::with_production_request_cleared`] or a client), or the strip
    /// keeps a stale request.
    pub fn with_production_strip(
        self,
        visits: &'a [crate::sim::production::ProductionFactoryVisit],
    ) -> Self {
        Self {
            production_factories: visits,
            production_sidebar: None,
            ..self
        }
    }

    /// A local player supplies all retained buttons for cancellation and
    /// only the linked ones for completion. Receivers use the issued events.
    pub fn with_production_sidebar(
        self,
        sidebar: Option<&'a crate::sim::production::ProductionSidebar>,
    ) -> Self {
        Self {
            production_factories: sidebar.map_or(&[], |strip| strip.links.as_slice()),
            production_sidebar: sidebar,
            ..self
        }
    }

    pub(crate) fn production_sidebar(
        &self,
        owner: InternedId,
    ) -> Option<&'a crate::sim::production::ProductionSidebar> {
        self.production_sidebar.filter(|strip| strip.owner == owner)
    }

    /// Clear the same strip entry's request synchronously at6A8F42, even if
    /// OutList is full, before MainTick55DBCD can save the process-owned
    /// sidebar.
    pub fn with_production_request_cleared(
        self,
        clear_request: &'a mut dyn FnMut(crate::sim::production::BuildTypeId),
    ) -> Self {
        Self {
            production_request_cleared: Some(clear_request),
            ..self
        }
    }

    pub(crate) fn production_factories(
        &self,
    ) -> &'a [crate::sim::production::ProductionFactoryVisit] {
        self.production_factories
    }

    pub(crate) fn clear_production_request(
        &mut self,
        type_id: crate::sim::production::BuildTypeId,
    ) {
        if let Some(clear) = self.production_request_cleared.as_deref_mut() {
            clear(type_id);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.production_request_cleared(type_id);
        }
    }

    pub(crate) fn record_frame_checksum(&mut self, frame: u32, checksum: u32) {
        if let Some(boundary) = self.network() {
            boundary.record_frame_checksum(frame, checksum);
        }
    }

    pub(crate) fn compare_frame_info(
        &mut self,
        record: &crate::sim::command::CommandRecord,
        current_frame: i32,
    ) -> Result<bool, NetworkCommandError> {
        self.network()
            .ok_or_else(|| {
                NetworkCommandError::Unavailable(
                    "FRAMEINFO requires the network session checksum owner".to_owned(),
                )
            })?
            .compare_frame_info(record, current_frame)
    }

    pub(crate) fn before_logic(&mut self, sim: &Simulation) {
        if let Some(boundary) = self.before_logic.as_deref_mut() {
            boundary(sim);
        } else if let Some(client) = self.client.as_deref_mut() {
            client.before_logic(sim);
        }
    }

    pub(crate) fn leave_local_planning(
        &mut self,
        world: ClientWorld<'_>,
        rules: &RuleSet,
    ) -> Option<CommandEnvelope> {
        self.local_planning()
            .and_then(|boundary| boundary.leave_planning(world, rules))
    }

    /// Planning Mode byte `0x00AC4CF4`; off without a local planner.
    pub(crate) fn local_planning_active(&mut self) -> bool {
        self.local_planning()
            .is_some_and(|boundary| boundary.planning_active())
    }

    /// Ares clears 0x00822CF2 around a silent Select. Its synchronous tag
    /// actions and any Select they start inherit the same voice setting.
    pub(crate) fn without_selection_voice(&mut self) -> FrameEffects<'_> {
        FrameEffects {
            selection_voice_suppressed: true,
            ..self.reborrow()
        }
    }

    pub(super) fn selection_voice_enabled(&self) -> bool {
        !self.selection_voice_suppressed
    }

    /// Stop/Release must complete at their native call sites before a later
    /// Main draw or object visit. The consumer also delivers earlier sound
    /// facts first, preserving the existing ordered producer channel. The
    /// view is built only for a frame with a sound boundary: most object
    /// turns flush with none (headless, sim-bench, the server).
    pub fn flush_sound<'w>(&mut self, world: impl FnOnce() -> ClientWorld<'w>, rules: &RuleSet) {
        if let Some(sound) = self.sound() {
            Self::deliver_sound(sound, world(), rules);
        }
    }

    fn deliver_sound(sound: &mut dyn SoundBoundary, world: ClientWorld<'_>, rules: &RuleSet) {
        let events = world.sound_events();
        sound.consume(world, rules, events);
        assert_eq!(sound.delivered(), events.len());
    }

    /// Finish preceding PlayAt/Stop/Release operations before the native
    /// positional update; neither the coordinate nor callback is retained.
    pub(crate) fn update_looping_sound<'w>(
        &mut self,
        world: impl FnOnce() -> ClientWorld<'w>,
        rules: &RuleSet,
        owner: u64,
        at: crate::sim::anim_class::AnimWorldCoord,
    ) {
        if let Some(sound) = self.sound() {
            let world = world();
            Self::deliver_sound(&mut *sound, world, rules);
            sound.update_looping_sound(world, owner, at);
        }
    }

    pub(crate) fn delivered_sound_events(&mut self) -> usize {
        self.sound().map_or(0, |sound| sound.delivered())
    }
}
