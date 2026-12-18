//! A tick that borrows no app state (docs/en/sim-thread.md, phase 1).
//!
//! [`super::frame_effects::FrameClientBoundary`] lends the tick the app's
//! sound, radar, planning, sidebar and outcome owners, so the tick must run
//! where they live. [`DeferredClientEffects`] instead carries what the tick
//! reads from them, taken before it starts, and records what it would write.
//! [`DeferredClientEffects::apply`] then writes the record on the main
//! thread, in order. The simulation thread of phase 4 runs ticks this way.
//!
//! Only presentation moves: sound plays after the tick through the frame
//! tail, and the radar cue, the sidebar request clear and Ares bounty text
//! follow the tick instead of interleaving with it. What the tick itself
//! reads keeps its value:
//! - the planning flag, taken before the tick; leaving Planning Mode issues
//!   the same PLANCOMMIT;
//! - the outcome-voice wait, polled on a copy with the voice state taken
//!   before the tick. That wait moves only wall time, never a frame's
//!   result or hash.
//!
//! A network frame stops at Queue_AI instead
//! ([`DeferredClientEffects::hands_off_queue`]): the live session stays on
//! the main thread, which resumes the frame there as it resumes a network
//! wait. Its checksum is recorded for the main thread's history before that
//! exchange compares FRAMEINFO against it.
//!
//! Replay, a campaign's initial save and command observation still need the
//! lent owners, so those frames stay on the borrowing path.

use crate::rules::ruleset::RuleSet;
use crate::sim::command::{CommandEnvelope, CommandRecord};
use crate::sim::intern::InternedId;
use crate::sim::world::{
    ClientWorld, FrameClient, LocalPlanningBoundary, NetworkCommandBoundary, NetworkCommandError,
    NetworkCommandQueues, NetworkQueueContext, NetworkQueuePass, OutcomeWaitBoundary,
    TacticalRadarBoundary,
};

use super::scenario_exit::ScenarioOutcomeVoiceWait;

/// One write the tick asked of a client owner, in the order it asked.
#[derive(Debug, Clone, PartialEq)]
pub enum DeferredEffect {
    /// `Radar656DF0`: the local radar became available or unavailable.
    TacticalRadar(bool),
    /// `Planning__EndMode`: the tick left Planning Mode.
    PlanningLeft,
    /// `Strip6A8F42`: the production strip's request for this type cleared.
    ProductionRequestCleared(crate::sim::production::BuildTypeId),
    /// Ares bounty text reached its native call.
    Bounty(crate::sim::bounty::BountyText),
    /// Kratos damage text reached the damage-end hook.
    DamageText(crate::sim::combat::damage_text::DamageTextNotice),
    /// `Queue_AI_Multiplayer` stored this frame's checksum (history
    /// `0x00B04474[Frame & 0xFF]`).
    FrameChecksum { frame: u32, checksum: u32 },
}

/// What a tick reads from the client, taken before it, and what it writes,
/// recorded for [`Self::apply`].
#[derive(Debug)]
pub struct DeferredClientEffects {
    planning_active: bool,
    voices_active: bool,
    defer_verdict_to_clip: bool,
    queue_handoff: bool,
    outcome_wait: Option<ScenarioOutcomeVoiceWait>,
    recorded: Vec<DeferredEffect>,
}

/// `Planning__EndMode` commit command (`PLANCOMMIT`) for the local command
/// house, when one exists.
pub fn plan_commit_command(sim: ClientWorld<'_>) -> Option<CommandEnvelope> {
    let owner = sim.control_projection().local_command_house()?;
    let record = sim.encode_plan_commit_record(owner)?;
    Some(CommandEnvelope::synchronized(record, sim.session().tick()))
}

impl DeferredClientEffects {
    /// Whether the next ordinary offline frame can run without the lent
    /// owners. The simulation thread ticks this way, and so does every such
    /// frame it does not take, wherever the thread exists. A network frame
    /// needs its exchange, which only [`Self::hands_off_queue`] leaves to the
    /// main thread.
    pub fn applies(
        sim_runtime: &super::sim_host::SimHost,
        has_live_network: bool,
        replaying: bool,
        observing_commands: bool,
        initial_save: bool,
    ) -> bool {
        sim_runtime.thread_enabled()
            && !replaying
            && !observing_commands
            && !initial_save
            && !has_live_network
            && !sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.session().game_mode().is_network())
    }

    /// Take what the tick will read from the client owners. With
    /// `queue_handoff` the tick stops at Queue_AI ([`Self::hands_off_queue`]).
    pub fn take(
        planning_active: bool,
        sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
        assets: &crate::app::process_assets::ProcessAssets,
        outcome_wait: &Option<ScenarioOutcomeVoiceWait>,
        defer_verdict_to_clip: bool,
        queue_handoff: bool,
    ) -> Self {
        let voices_active = match (sfx, assets.manager(), assets.audio_catalog()) {
            (Some(sfx), Some(manager), Some(catalog)) => {
                sfx.pump_and_check_voices(catalog.eva(), manager, catalog.index())
            }
            _ => false,
        };
        Self {
            planning_active,
            voices_active,
            defer_verdict_to_clip,
            queue_handoff,
            outcome_wait: outcome_wait.clone(),
            recorded: Vec::new(),
        }
    }

    /// Whether this network frame waits at Queue_AI for the main thread,
    /// where the live session runs the exchange and the frame's rest.
    pub fn hands_off_queue(&self) -> bool {
        self.queue_handoff
    }

    fn record(&mut self, effect: DeferredEffect) {
        self.recorded.push(effect);
    }

    /// The writes recorded so far, in order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn recorded(&self) -> &[DeferredEffect] {
        &self.recorded
    }

    /// Consume the recorded outcome wait and deferred client effects so the
    /// main thread's entry driver (`frame_effects::apply_deferred_effects`)
    /// can apply them in order.
    pub fn into_parts(self) -> (Option<ScenarioOutcomeVoiceWait>, Vec<DeferredEffect>) {
        (self.outcome_wait, self.recorded)
    }
}

/// Every role but sound, which plays from the frame tail; the network role
/// only for a frame that stops at Queue_AI ([`Self::hands_off_queue`]).
impl FrameClient for DeferredClientEffects {
    fn tactical_radar(&mut self) -> Option<&mut dyn TacticalRadarBoundary> {
        Some(self)
    }

    fn outcome_wait(&mut self) -> Option<&mut dyn OutcomeWaitBoundary> {
        Some(self)
    }

    fn local_planning(&mut self) -> Option<&mut dyn LocalPlanningBoundary> {
        Some(self)
    }

    fn network_commands(&mut self) -> Option<&mut dyn NetworkCommandBoundary> {
        if self.queue_handoff { Some(self) } else { None }
    }

    fn production_request_cleared(&mut self, type_id: crate::sim::production::BuildTypeId) {
        self.record(DeferredEffect::ProductionRequestCleared(type_id));
    }

    // Only Ares bounty or ProduceCashDisplay sums emit text, so this runs in every game.
    fn bounty_text(
        &mut self,
        _sim: ClientWorld<'_>,
        _rules: &RuleSet,
        text: crate::sim::bounty::BountyText,
    ) {
        self.record(DeferredEffect::Bounty(text));
    }

    // Only Kratos DamageText emits damage notices.
    fn damage_text(
        &mut self,
        _sim: ClientWorld<'_>,
        _rules: &RuleSet,
        notice: crate::sim::combat::damage_text::DamageTextNotice,
    ) {
        self.record(DeferredEffect::DamageText(notice));
    }
}

impl TacticalRadarBoundary for DeferredClientEffects {
    fn set_available(&mut self, _sim: ClientWorld<'_>, _rules: &RuleSet, available: bool) {
        self.record(DeferredEffect::TacticalRadar(available));
    }
}

impl LocalPlanningBoundary for DeferredClientEffects {
    fn leave_planning(
        &mut self,
        sim: ClientWorld<'_>,
        _rules: &RuleSet,
    ) -> Option<CommandEnvelope> {
        if !std::mem::replace(&mut self.planning_active, false) {
            return None;
        }
        self.record(DeferredEffect::PlanningLeft);
        plan_commit_command(sim)
    }

    fn planning_active(&self) -> bool {
        self.planning_active
    }
}

impl OutcomeWaitBoundary for DeferredClientEffects {
    fn wait_complete(
        &mut self,
        _owner: InternedId,
        kind: crate::sim::house_state::HouseOutcomeKind,
    ) -> bool {
        // As FrameClientBoundary: a line held for the commander's clip waits
        // on a frozen clip, so the wait ends now. Only wall time changes.
        if self.defer_verdict_to_clip {
            self.outcome_wait = None;
            return true;
        }
        ScenarioOutcomeVoiceWait::poll_pending(
            &mut self.outcome_wait,
            kind,
            super::frame_pacer::wall_clock_ms(),
            self.voices_active,
        )
    }
}

/// Queue_AI on the simulation thread: the frame suspends after Logic and its
/// checksum, before any transfer or dispatch, and the main thread resumes it
/// through the live session ([`super::frame_effects::FrameClientBoundary`]).
impl NetworkCommandBoundary for DeferredClientEffects {
    fn exchange_commands(
        &mut self,
        _context: NetworkQueueContext,
        _queues: &mut NetworkCommandQueues<'_>,
    ) -> Result<Option<NetworkQueuePass>, NetworkCommandError> {
        Ok(Some(NetworkQueuePass::Waiting))
    }

    fn record_frame_checksum(&mut self, frame: u32, checksum: u32) {
        self.record(DeferredEffect::FrameChecksum { frame, checksum });
    }

    fn compare_frame_info(
        &self,
        _record: &CommandRecord,
        _current_frame: i32,
    ) -> Result<bool, NetworkCommandError> {
        Err(NetworkCommandError::Unavailable(
            "FRAMEINFO compares after the main thread's exchange".to_owned(),
        ))
    }
}

// Phase 4 moves the record to the simulation thread and back.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<DeferredClientEffects>();
};

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::sim::world::Simulation;

    fn deferred(planning_active: bool, defer_verdict_to_clip: bool) -> DeferredClientEffects {
        DeferredClientEffects {
            planning_active,
            voices_active: false,
            defer_verdict_to_clip,
            queue_handoff: false,
            outcome_wait: None,
            recorded: Vec::new(),
        }
    }

    #[test]
    fn records_client_writes_in_order_and_leaves_planning_once() {
        let mut sim = Simulation::with_seed(7);
        let owner = sim.intern("Human");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let rules = RuleSet::empty_for_test();
        let mut effects = deferred(true, false);

        effects.set_available(sim.client_world(), rules, false);
        assert!(effects.planning_active());
        let commit = effects.leave_planning(sim.client_world(), rules);
        assert_eq!(
            commit,
            plan_commit_command(sim.client_world()),
            "the same PLANCOMMIT the lent planner issues"
        );
        assert!(!effects.planning_active());
        assert_eq!(effects.leave_planning(sim.client_world(), rules), None);
        effects.set_available(sim.client_world(), rules, true);
        assert_eq!(
            effects.recorded(),
            [
                DeferredEffect::TacticalRadar(false),
                DeferredEffect::PlanningLeft,
                DeferredEffect::TacticalRadar(true),
            ]
        );
    }

    #[test]
    fn a_clip_held_verdict_ends_the_outcome_wait_on_the_copy() {
        let mut effects = deferred(false, true);
        effects.outcome_wait = Some(ScenarioOutcomeVoiceWait::start(
            0,
            crate::sim::house_state::HouseOutcomeKind::Victory,
        ));
        assert!(effects.wait_complete(
            InternedId::default(),
            crate::sim::house_state::HouseOutcomeKind::Victory
        ));
        assert!(effects.outcome_wait.is_none());
    }
}
