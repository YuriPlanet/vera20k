//! The master frame: the one `Main_Tick`-shaped transaction that every app,
//! headless, replay and fixture frame runs.
//!
//! [`LOGIC_STEPS`] is the frame's order up to the House tail: command ingress
//! and admission, then `LogicClass::PerTickUpdate @ 0x0055AFB0` up to the
//! Factory sweep. Each [`FrameStep`] names one owner call, and
//! [`Simulation::advance_master_frame`] visits them in that order. The tail
//! follows in [`Simulation::run_late_region`]: the House update, `Queue_AI`'s
//! command exchange and dispatch, the late frame commit and the single
//! pending-delete drain. The tail can suspend the frame (House outcome wait,
//! network wait, checksum modal); a resume re-enters the tail without
//! repeating any earlier step.

use super::*;
use crate::map::overlay::OverlayEntry;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::anim_class::destroy_anim;
use crate::sim::anim_class::presentation_anim_orphaned;
use crate::sim::ares_make_stuff_up::ares_make_stuff_up_logic;
use crate::sim::building_power::ares_refresh_temporal_factories;
use crate::sim::combat::CombatLightRequest;
use crate::sim::combat::ScreenShakeUpdate;
use crate::sim::light_sources::LightingSources;
use crate::sim::world::bridge_orchestrator::refresh_bridges_after_crate_regeneration;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimFireEvent;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::command_schedule::issue_generated_frame_commands;
use crate::sim::world::command_schedule::transfer_local_commands;
use crate::sim::world::gated::FrameStepTrace;
use crate::sim::world::ice::solidify_ice;
use crate::sim::world::ice::tick_ice_growth;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::trace_lifecycle_for_test;
use crate::sim::world::network_commands::network_command_queues;
use crate::sim::world::planning::prune_invalid_planning_nodes;
use crate::sim::world::planning::publish_planning_commands;
use crate::sim::world::shroud_refresh::tick_fog_regrowth;
use crate::sim::world::shroud_refresh::tick_shroud_growth;
use crate::sim::world::sim_frame_upkeep::refresh_fog;
use crate::sim::world::sim_frame_upkeep::{
    WakePass, spawn_wakes_for_frame, wakes_follow_each_mover,
};
use crate::sim::world::sim_map_services::natural_outcome_exit_ready;
use crate::sim::world::sim_map_services::termination_frame_requested;
use crate::sim::world::sim_map_services::tick_ore_growth_rungs;
use crate::sim::world::sim_map_services::tick_scenario_lighting_transition;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_map_services::trace_house_ai_activation_order;
use crate::sim::world::sim_navigation_rebuild::finalize_frame_overlays_and_navigation;
use crate::sim::world::sim_navigation_rebuild::finish_terrain_navigation_changes;
#[cfg(debug_assertions)]
use crate::sim::world::sim_object_admission::debug_assert_factory_invariants;
#[cfg(debug_assertions)]
use crate::sim::world::sim_object_admission::debug_assert_lifecycle_consistent;
use crate::sim::world::sim_state_access::note_revision;
use crate::sim::world::terrain_deformation::finish_terrain_dent;

/// One named step of the master frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameStep {
    /// Frame-ingress commands due this frame (ordinary lane only).
    SessionCommands,
    /// Command admission (ordinary lane only), the display-ground sort
    /// (`MainTick55DBC8`), the pre-Logic save hook (`MainTick55DBCD`) and the
    /// Logic visit output.
    AdmitCommands,
    /// The trigger poll. YR `LogicClass::Update` establishes trigger state
    /// before visiting the live LogicVector, so object work in this frame
    /// observes its actions.
    Triggers,
    /// Shroud growth, the pending conceal at the signed pre-increment frame
    /// boundary (`Logic55B29A/55B2AD`) and fog regrowth.
    Shroud,
    /// The scenario lighting transition.
    Lighting,
    /// The Firestorm ice chain's growth (`Simulation::tick_ice_growth`),
    /// which Firestorm 2.0 LogicClass::AI runs before its tiberium updates.
    IceGrowth,
    /// Ore growth and spread.
    OreGrowth,
    /// Phobos/TS veinhole growth and shrink, after the tiberium rungs.
    Veinhole,
    /// The Firestorm ice chain's solidify pass (`Simulation::solidify_ice`),
    /// after the tiberium updates (LogicClass::AI 0x506f84).
    IceSolidify,
    /// `BombListClass::UpdateAll` (`0x0055B4E1`).
    BombList,
    /// `Kamikaze__Update` (`0x0055B4F0`).
    Kamikaze,
    /// The copied TeamClass AI pass (`0x0055B502..0x0055B59F`, TeamClass
    /// `+0x5C`). It precedes the Disk walk, `LightningStorm::Process`, the
    /// RadSite walk and the LogicClass object vector, so those steps see this
    /// frame's Team actions, and an object's `ReceiveDamage` that arms a
    /// Team's base-defense suspension reaches only the next Team visit.
    TeamScript,
    /// The reverse Disk walk (`0x0055B5A1..0x0055B5BD`), then
    /// `SpotLightClass::UpdateAll @ 0x005FF390` (`0x0055B5BE`, presentation
    /// combat-light flashes) and `LaserDrawClass::UpdateAllAI @ 0x00550150`
    /// (`0x0055B5C3`, the presentation's LaserUpdate).
    DiskLasers,
    /// `LightningStorm::Process @ 0x0053A6C0` (`0x0055B5C8`): the nuke flash,
    /// the Psychic Dominator, the Chronosphere screen effect and the storm.
    LightningStorm,
    /// The reverse RadSite walk (`0x0055B5CD..0x0055B5E7`), then
    /// `UpdateLightConverts` (`0x0055B5EA`) and `EMPulseClass::UpdateAll`
    /// (`0x0055B5F6`), neither of which has a simulation counterpart.
    Radiation,
    /// The live LogicClass object vector (`0x0055B5FB..0x0055B619`).
    LogicVector,
    /// Wake anims under moving units on water.
    Wakes,
    /// The frame's sight projection and Gap Generator cover.
    Vision,
    /// Publish the terrain navigation and smudge changes the object pass left
    /// pending.
    TerrainNavigation,
    /// The local anims' AI (`0x0055B61B..0x0055B649`, AnimClass vt+0x5C):
    /// gamemd walks its local list (`0x00A83E00`) after the LogicClass
    /// vector in LAN and online games, the only ones that fill it. VERA's
    /// presentation particle systems, which no Logic slot holds, run here
    /// too (`Simulation::advance_presented_particle_systems`).
    LocalAnims,
    /// `IonBlastClass::UpdateAll @ 0x0053D310` (`0x0055B64B`), then
    /// `AlphaShapeClass::PurgeDisabled @ 0x00420E90` (`0x0055B650`).
    IonBlasts,
    /// `MapClass__UpdateCrateRegenTimers @ 0x0056BBE0` (`0x0055B65A`).
    CrateRegen,
    /// The FactoryClass sweep (`0x0055B66A..0x0055B68B`).
    Factories,
    /// The tail's House update ([`Simulation::run_late_region`]).
    Houses,
    /// The late native frame commit (`MainTick55DE7E`).
    FrameCommit,
    /// The single end-of-tick `ProcessPendingDelete` drain.
    PendingDelete,
}

/// The master frame's steps before its tail, in the order they run.
pub(crate) const LOGIC_STEPS: [FrameStep; 23] = [
    FrameStep::SessionCommands,
    FrameStep::AdmitCommands,
    FrameStep::Triggers,
    FrameStep::Shroud,
    FrameStep::Lighting,
    FrameStep::IceGrowth,
    FrameStep::OreGrowth,
    FrameStep::Veinhole,
    FrameStep::IceSolidify,
    FrameStep::BombList,
    FrameStep::Kamikaze,
    FrameStep::TeamScript,
    FrameStep::DiskLasers,
    FrameStep::LightningStorm,
    FrameStep::Radiation,
    FrameStep::LogicVector,
    FrameStep::Wakes,
    FrameStep::Vision,
    FrameStep::TerrainNavigation,
    FrameStep::LocalAnims,
    FrameStep::IonBlasts,
    FrameStep::CrateRegen,
    FrameStep::Factories,
];

impl FrameStep {
    /// The profile ledger slot this step's time folds into; a step without
    /// one folds into the next step that has one.
    fn profile_slot(self) -> Option<usize> {
        use crate::sim::frame_profile::phase;
        Some(match self {
            Self::SessionCommands => phase::COMMANDS_INGRESS,
            Self::AdmitCommands => phase::COMMANDS_ADMIT,
            Self::Triggers => phase::TRIGGERS,
            Self::Shroud => phase::SHROUD,
            Self::Lighting => phase::LIGHTING,
            Self::IceGrowth | Self::OreGrowth | Self::Veinhole | Self::IceSolidify => {
                phase::ORE_GROWTH
            }
            Self::BombList => return None,
            // The presentation anims and particle systems, timed with the
            // shared effects the object pass runs.
            Self::LocalAnims => phase::EFFECTS,
            Self::Kamikaze | Self::DiskLasers => phase::BOMBS,
            Self::TeamScript => phase::TEAM_AI,
            Self::LightningStorm => phase::SUPERWEAPONS,
            Self::Radiation => phase::RADIATION,
            Self::LogicVector => phase::UNIT_AI,
            Self::Wakes => phase::WAKES,
            Self::Vision => phase::VISION,
            Self::TerrainNavigation => phase::COMBAT,
            Self::IonBlasts => phase::ION_BLASTS,
            Self::CrateRegen => phase::CRATES,
            Self::Factories => phase::PRODUCTION,
            Self::Houses | Self::FrameCommit | Self::PendingDelete => return None,
        })
    }
}

/// The rules, time and effects bound for one frame visit, and the temporary
/// tube-turn set passed from the object updates to the wake phase.
pub(super) struct FrameInputs<'a> {
    rules: &'a RuleSet,
    overlay_registry: Option<&'a OverlayTypeRegistry>,
    tick_ms: u32,
    effects: FrameEffects<'a>,
    /// Wake producers skipped by this visit's Logic pass. Consumed before
    /// any tail suspension; a resumed tail never repeats the wake pass.
    tube_turns: std::collections::BTreeSet<u64>,
}

impl<'a> FrameInputs<'a> {
    fn bound(rules: &'a RuleSet, tick_ms: u32, effects: FrameEffects<'a>) -> Self {
        Self::new(rules, Some(rules.overlay_registry()), tick_ms, effects)
    }

    pub(super) fn new(
        rules: &'a RuleSet,
        overlay_registry: Option<&'a OverlayTypeRegistry>,
        tick_ms: u32,
        effects: FrameEffects<'a>,
    ) -> Self {
        Self {
            rules,
            overlay_registry,
            tick_ms,
            effects,
            tube_turns: Default::default(),
        }
    }
}

/// The caller's request for the steps before the tail.
#[derive(Clone, Copy)]
struct LogicRequest<'a> {
    ingress: &'a [CommandEnvelope],
    lane: TickLane,
    poll_triggers: bool,
    /// VERA: the dropship loadout phase holds the world; only the command
    /// steps and the network tail run.
    loadout_phase: bool,
}

impl Simulation {
    pub fn has_suspended_frame(&self) -> bool {
        self.frame_continuation.is_some()
    }
}

/// Mark the step the frame enters: it advances the world's revision, and
/// tests observe the step itself.
#[inline]
fn enter_frame_step(revision: &mut u64, frame_step_trace: &mut FrameStepTrace, step: FrameStep) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = frame_step_trace;
    note_revision(revision);
    #[cfg(any(test, feature = "test-support"))]
    frame_step_trace.push(step);
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = step;
}

impl Simulation {
    /// The steps the frames since the last call entered, in order.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn take_frame_step_trace(&mut self) -> Vec<FrameStep> {
        take_frame_step_trace(&mut self.frame_step_trace)
    }
}

/// The steps the frames since the last call entered, in order.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn take_frame_step_trace(frame_step_trace: &mut FrameStepTrace) -> Vec<FrameStep> {
    std::mem::take(&mut *frame_step_trace)
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_master_frame_tick_for_test(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
        lane: TickLane,
        poll_triggers: bool,
        effects: &mut FrameEffects<'_>,
    ) -> Result<TickResult, FrameAdvanceError> {
        self.advance_master_frame(
            commands,
            rules,
            overlay_registry,
            tick_ms,
            lane,
            poll_triggers,
            effects,
        )
        .map(MasterFrameOutput::into_tick)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_master_frame_for_test(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
        lane: TickLane,
        poll_triggers: bool,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {
        self.advance_master_frame(
            commands,
            rules,
            overlay_registry,
            tick_ms,
            lane,
            poll_triggers,
            effects,
        )
        .map(|_| ())
    }

    /// A frame's Dummy stamps are simulation state, so no frame may run on
    /// a thread that holds a detached run of its Dummy, where they would
    /// stamp a private word (the game draw holds one while it draws).
    fn debug_assert_dummy_attached(&self) {
        debug_assert!(
            !self.effective_shared_cell_dummy().detached_on_this_thread(),
            "a simulation frame ran inside a detached run of its Dummy"
        );
    }

    /// Advance exactly one authoritative simulation frame.
    ///
    /// This is the sole Main_Tick-shaped entry point, reached in production
    /// only through `advance_app_frame` (F09), which always polls the trigger
    /// definitions installed at scenario init, with the frame's `rules`. The
    /// fixture-only `advance_tick` adapter and the replay fixture runners are
    /// `#[cfg(test)]`; they and focused frame tests may pass `poll_triggers`
    /// false to leave the poll out, also with map triggers installed, as when
    /// a test isolates the House rung's Tag raise.
    pub(crate) fn advance_master_frame(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
        lane: TickLane,
        poll_triggers: bool,
        effects: &mut FrameEffects<'_>,
    ) -> Result<MasterFrameOutput, FrameAdvanceError> {
        self.debug_assert_dummy_attached();
        if self.frame_continuation.is_some() {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "pending frame must be resumed before another Logic visit".to_owned(),
            ));
        }
        // Nothing an anim or a discovery left for the world waits between
        // frames: the frame's producers applied theirs, and none runs in the
        // pending-delete drain or outside a frame
        // ([`Self::apply_world_follow_ups`]).
        debug_assert!(
            !has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups),
            "an anim or discovery follow-up was left between frames"
        );
        // Nor what a locomotor's stop left: its caller applied it
        // ([`Self::apply_call_follow_ups`]).
        debug_assert!(
            self.substrate.call_follow_ups.is_empty(),
            "a call's follow-up was left between frames"
        );
        // Nor a placement scope a step opened (`0xA8E7AC` is balanced
        // around every native bracket).
        debug_assert_eq!(
            self.object_placement_scope.depth(),
            0,
            "a placement scope was left open between frames"
        );
        // The disabled path reads no clock and does not construct a ledger.
        let frame_clock = self
            .frame_profiling
            .then(crate::sim::frame_profile::FrameClock::start);
        if let Some(terrain) = self.map.resolved_terrain.as_mut() {
            terrain.bind_deck_edge_rule(rules.phobos());
        }
        self.apply_debug_tools(rules);
        self.apply_debug_tools_tick(rules);
        self.begin_dropship_phase();
        if self.deliver_dropship_loadouts(rules, overlay_registry, effects) {
            self.mission_spawned_entities = true;
        }
        let mut inputs = FrameInputs::new(rules, overlay_registry, tick_ms, effects.reborrow());
        // A failed earlier frame never reached collection; drop its value.
        self.frame_sync_checksum = None;
        self.combat_light_requests.discard();
        self.screen_shake_updates.discard();
        // The wrapping native frame counter is committed LATE (the tail's
        // FrameCommit, beside self.session.tick) so every step sees the same
        // pre-increment frame N. execute_tick is fixed here: command
        // scheduling filters on the separate monotonic ordinal.
        //
        // Every step reads the canonical `path_grid` at its point of use, so
        // a mid-frame republish is visible to the next reader. No
        // command-boundary drain: command-applied deaths (sell, MCV/slave
        // deploy-undeploy, engineer capture) stay in the Dying window like
        // combat deaths, freed only by the single end-of-tick drain, matching
        // gamemd's one ProcessPendingDelete at the tail of Main_Tick. The
        // mid-tick raw-store consumers (vision, power, production, movement,
        // miner, aircraft, …) are dying-gated, so a corpse is excluded until
        // that drain.
        let frame = FrameCompletion {
            commands: Vec::new(),
            execute_tick: self.session.tick().saturating_add(1),
            executed_commands: 0,
            spawned_entities: false,
            destroyed_structure: false,
            ownership_changed: false,
            bridge_state_changed: false,
        };
        let request = LogicRequest {
            ingress: commands,
            lane,
            poll_triggers,
            loadout_phase: self.dropship_phase_active(),
        };
        self.run_logic_suffix(&mut inputs, request, frame, 0, None, frame_clock)
    }

    fn run_logic_suffix(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        request: LogicRequest<'_>,
        mut frame: FrameCompletion,
        first_step: usize,
        finishing_step: Option<bool>,
        mut frame_clock: Option<crate::sim::frame_profile::FrameClock>,
    ) -> Result<MasterFrameOutput, FrameAdvanceError> {
        for (logic_step, &step) in LOGIC_STEPS.iter().enumerate().skip(first_step) {
            let mut finish_trigger_modules = step == FrameStep::Triggers;
            if let Some(resume_modules) = finishing_step.filter(|_| logic_step == first_step) {
                finish_trigger_modules = resume_modules;
            } else {
                enter_frame_step(&mut self.revision, &mut self.frame_step_trace, step);
                match frame_clock.as_mut() {
                    Some(clock) if step == FrameStep::LogicVector => {
                        clock.split_object_pass(|| {
                            self.run_logic_step(step, inputs, request, &mut frame)
                        })?
                    }
                    Some(clock) if step == FrameStep::LocalAnims => {
                        clock.split_particle_step(|| {
                            self.run_logic_step(step, inputs, request, &mut frame)
                        })?
                    }
                    _ => self.run_logic_step(step, inputs, request, &mut frame)?,
                }
            }
            if !self.trigger_movie_waiting() && finish_trigger_modules {
                finish_trigger_modules = false;
                // The module phase follows the native Trigger poll, including
                // a poll that continues on return from Play_Movie.
                // Modules start with the battle, not with the loadout phase.
                if !request.loadout_phase && !self.ext_modules.is_empty() {
                    self.run_ext_module_phase(
                        inputs.rules,
                        inputs.overlay_registry,
                        &mut inputs.effects,
                    );
                }
            }
            if !self.trigger_movie_waiting()
                && has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups)
            {
                self.apply_world_follow_ups(inputs.rules, &mut inputs.effects);
            }
            crate::util::observability::sim_progress();
            if self.trigger_movie_waiting() {
                let resume = TriggerMovieResume::Logic {
                    step: logic_step,
                    finish_trigger_modules,
                };
                return Ok(self.complete_or_suspend_frame(
                    frame,
                    FrameTailResult::TriggerMovie(resume),
                    inputs,
                    frame_clock,
                ));
            }
            if let (Some(clock), Some(slot)) = (frame_clock.as_mut(), step.profile_slot()) {
                clock.stamp(slot);
            }
        }
        let tail_result = self.run_late_region(inputs, &mut frame, None)?;
        crate::util::observability::sim_progress();
        if let Some(clock) = frame_clock.as_mut() {
            clock.stamp(crate::sim::frame_profile::phase::LATE_AI);
        }
        Ok(self.complete_or_suspend_frame(frame, tail_result, inputs, frame_clock))
    }

    /// Run one step before the tail. Each arm calls the step's owner.
    fn run_logic_step(
        &mut self,
        step: FrameStep,
        inputs: &mut FrameInputs<'_>,
        request: LogicRequest<'_>,
        frame: &mut FrameCompletion,
    ) -> Result<(), FrameAdvanceError> {
        let FrameInputs {
            rules,
            overlay_registry,
            ref mut effects,
            ..
        } = *inputs;
        if request.loadout_phase
            && !matches!(step, FrameStep::SessionCommands | FrameStep::AdmitCommands)
        {
            return Ok(());
        }
        match step {
            FrameStep::SessionCommands => {
                if request.lane == TickLane::Ordinary {
                    frame.executed_commands += self.apply_due_frame_ingress_commands(
                        request.ingress,
                        rules,
                        frame.execute_tick,
                        effects,
                    );
                }
            }
            FrameStep::AdmitCommands => {
                if request.lane == TickLane::Ordinary {
                    frame.commands = self.admit_frame_commands(request.ingress, rules, effects);
                }
                // MainTick55DBC8 sorts Ground here, before Logic55DC9E. The
                // simulation keeps Ground unordered (`DisplayLayers::submit`);
                // the picture sorts it (`Simulation::ground_draw_order`).
                if rules.folds_original_checksum() {
                    self.sort_original_ground(rules);
                }
                // MainTick55DBCD saves the post-input world before Logic.
                effects.before_logic(self);
                self.lifecycle_outputs.emit(LifecycleOutput::LogicVisit);
            }
            FrameStep::Triggers => {
                // Ares LogicClass_Update_1000 100680F0 heads Logic55AFB0
                // (hook 0x55AFB3), before its trigger poll.
                if rules.ares() {
                    ares_make_stuff_up_logic(
                        &mut self.substrate.entities,
                        &mut self.substrate.anims,
                        &self.interner,
                        &mut self.scenario_rng,
                        self.map.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        rules,
                    );
                }
                if request.poll_triggers {
                    self.poll_triggers_for_master_frame(rules, overlay_registry, effects);
                }
            }
            FrameStep::Shroud => {
                tick_shroud_growth(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.display,
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &mut self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    UninitContext::new(rules).with_effects(effects),
                );
                // Logic55B29A/55B2AD: consume prior pending conceal at the signed
                // pre-increment native frame boundary, before ore, Teams and live objects.
                self.tick_pending_shroud_conceal(UninitContext::new(rules).with_effects(effects));
                tick_fog_regrowth(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.display,
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.anims,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.type_tech_levels,
                    &self.terrain_objects,
                    &mut self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &mut self.map.native_allocated_cell_cursor,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    UninitContext::new(rules).with_effects(effects),
                );
            }
            FrameStep::Lighting => tick_scenario_lighting_transition(
                &mut self.session,
                &mut self.lighting_sources,
                &self.lightning_storm,
                &self.psychic_dominator,
                &mut self.trigger_runtime,
                rules,
            ),
            FrameStep::IceGrowth => tick_ice_growth(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.entities,
                &self.interner,
                &mut self.session,
                &mut self.scenario_rng,
                &mut self.navigation_requests,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &mut self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                &mut self.map.dynamic_terrain_cells,
                self.map.bridge_state.as_ref(),
                &mut self.map.overlay_grid,
                &mut self.dirty_cells,
                rules,
                overlay_registry,
            ),
            FrameStep::OreGrowth => tick_ore_growth_rungs(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.load_objects,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.lighting_sources,
                &mut self.projectiles,
                &self.houses,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                overlay_registry,
            )?,
            FrameStep::Veinhole => {
                if let Some(registry) = overlay_registry {
                    let mut vein_world = crate::sim::veinhole::VeinWorld {
                        placement_scope_depth: self.object_placement_scope.depth(),
                        substrate: &mut self.substrate,
                        interner: &mut self.interner,
                        terrain_objects: &mut self.terrain_objects,
                        ore_growth_config: &self.ore_growth_config,
                        ore_growth_state: &mut self.ore_growth_state,
                        session: &self.session,
                        scenario_rng: &mut self.scenario_rng,
                        native_unique_ids: &mut self.native_unique_ids,
                        lifecycle_test_events: &mut self.lifecycle_test_events,
                        sound_events: &mut self.sound_events,
                        projectiles: &mut self.projectiles,
                        map: &mut self.map,
                        dirty_cells: &mut self.dirty_cells,
                        alpha_shapes: &mut self.alpha_shapes,
                    };
                    crate::sim::veinhole::tick(&mut vein_world, rules, registry);
                }
            }
            FrameStep::IceSolidify => solidify_ice(
                self.playfield_bounds(),
                &self.substrate,
                &self.interner,
                &self.session,
                &mut self.scenario_rng,
                &mut self.navigation_requests,
                &mut self.map.zone_grid,
                &mut self.map.path_grid,
                &mut self.map.structure_navigation_cells,
                &mut self.map.resolved_terrain,
                &mut self.map.dynamic_terrain_cells,
                &mut self.map.ice_cracks,
                self.map.bridge_state.as_ref(),
                &mut self.map.overlay_grid,
                &mut self.dirty_cells,
                rules,
                overlay_registry,
            ),
            // `BombListClass::UpdateAll` follows growth and spread (0x0055B4E1).
            FrameStep::BombList => {
                // Phobos `LogicClass_Update_BeforeAll` (hook 0x55B4E1) runs
                // `ScenarioExt::UpdateAutoDeathObjectsInLimbo`
                // (`Ext/Scenario/Body.cpp:101-110`, `:293-301`) before the
                // object pass; a limboed Ares initial payload is absent from
                // the live walk, so this sweep is its only AutoDeath visit.
                self.update_auto_death_objects_in_limbo(rules, effects);
                if !self.map.ice_charges.is_empty() {
                    frame.bridge_state_changed |=
                        self.tick_ice_charges(rules, overlay_registry, effects);
                }
                Self::bomb_list_update(
                    &self.interner,
                    &mut self.substrate,
                    &self.houses,
                    &self.map.resolved_terrain,
                    &mut self.bombs,
                    &mut self.sound_events,
                    rules,
                )
            }
            FrameStep::Kamikaze => self.kamikaze_update(rules, effects),
            FrameStep::TeamScript => self.run_team_ai_pass(rules, overlay_registry, effects),
            FrameStep::DiskLasers => {
                // FireAt births below wait until next tick.
                frame.bridge_state_changed |=
                    self.tick_disk_lasers(rules, overlay_registry, effects);
                self.lifecycle_outputs.emit(LifecycleOutput::LaserUpdate {
                    frame: self.session.binary_frame() as i32,
                });
            }
            // Runs whatever the superweapons option: a map's NUKE weapon
            // starts the nuke flash without a Super.
            FrameStep::LightningStorm => {
                frame.bridge_state_changed |=
                    crate::sim::superweapon::tick_active_superweapon_effects(
                        self,
                        rules,
                        overlay_registry,
                        effects,
                    );
            }
            FrameStep::Radiation => {
                let mut light_deltas = Vec::new();
                self.radiation.tick_decay(
                    self.session.binary_frame(),
                    rules,
                    self.map.resolved_terrain.as_ref(),
                    &mut light_deltas,
                );
                self.lighting_sources.apply_radiation_deltas(light_deltas);
                // `LightSourceClass::UpdateLightConverts @ 0x00554D50`
                // (0x0055B5EA..0x0055B5F1, a 6 ms budget) applies the cell
                // light converts a deferred light change queued. Every light
                // change passes mode 0 (Enable, Deactivate, ChangeLevels and
                // the destructor all push 0), so the queue stays empty and
                // presentation applies each change at once. `EMPulseClass::UpdateAll
                // @ 0x004C54A0` (0x0055B5F6) expires EMPulses. RESIDUAL:
                // EMPulseClass is not modelled. Its constructor (0x004C52B0)
                // has no caller, so the walk always finds an empty vector: no
                // RNG, timer or detach work is skipped.
            }
            FrameStep::LogicVector => {
                // Interleaved object-AI pass: each object's mission precedes
                // its own locomotion. Unit/Infantry firing and their
                // class-specific tails run in that same slot; newly appended
                // Bullets/Anims join the live walk. Each live object gets its
                // `+0xC4` AI-counter tick, its owner-local queued-mission
                // promotion (Ready→Commence), and its absorbed mission-handler
                // dispatch (Harvest: the miner FSM, timer-gated with the
                // post-handler epilogue write) here. Player commands from
                // frame N-1 are already represented; frame N's EventClass tail
                // is dispatched in the tail. Movement stays before the vision
                // refresh. The live pass commits each object's AI, movement
                // and lifecycle effects before advancing its cursor; later
                // steps need only these outcomes.
                let object_pass =
                    self.advance_live_object_pass(rules, overlay_registry, effects)?;
                frame.ownership_changed |= object_pass.ownership_changed();
                inputs.tube_turns = object_pass.tube_turns;
                self.service_fuel(rules, effects);
                frame.spawned_entities |= std::mem::take(&mut self.mission_spawned_entities);
                frame.destroyed_structure |= object_pass.destroyed_structure;
                frame.bridge_state_changed |= object_pass.bridge_state_changed;
                // Gate Open runs in Building Mission AI; factory clearance
                // runs in the arriving Unit's Per_Cell_Process before
                // Ready/Commence.
            }
            // Native gate and cadence in `spawn_wakes_for_frame`.
            FrameStep::Wakes => {
                if !wakes_follow_each_mover(rules, self.turn_streams_separate()) {
                    spawn_wakes_for_frame(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &self.houses,
                        &mut self.map.resolved_terrain,
                        &self.map.shared_cell_dummy,
                        &mut self.map.overlay_grid,
                        &mut self.map.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        WakePass::Frame(&inputs.tube_turns),
                    );
                }
            }
            FrameStep::Vision => {
                // Sources open, move and close their sight at their own events
                // (Unlimbo, arrival, Limbo), so an object spawned after this
                // pass holds its sight already.
                let vision_config = sight_reveal_config(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.houses,
                    rules,
                );
                refresh_fog(
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.map.path_grid,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    &vision_config,
                    rules,
                );
            }
            FrameStep::TerrainNavigation => {
                // Every class fired in its own live Logic slot (an aircraft
                // in its Mission_Attack dispatch), and each Bullet and Wave
                // committed its damage in its own slot: no combat step
                // follows the object pass. Killed structures/voxels stay in
                // the Dying window through the steps below and are freed only
                // by the single end-of-tick drain (gamemd's one
                // ProcessPendingDelete). Those consumers (production
                // speed/factory-spawn scans, repairs, retaliation, miner,
                // aircraft) are dying-gated.
                //
                // Publish what the pass left pending. Every Foot turn ends
                // with a fire commit, and every damage commit publishes the
                // overlay Recalcs recorded so far
                // (`finish_terrain_navigation_changes`), so this catches only
                // those recorded after the pass's last commit. Live-fire
                // commits leave smudge dirt (a cliff collapse's cleared slots)
                // to this flush.
                // RESIDUAL: native completes each Recalc inside its producer's
                // Logic slot (`publish_tiberium_cells`). Trigger: an overlay
                // Recalc whose producer does not publish it, made in a
                // Building or non-Techno turn. Effect: until the next commit
                // (or this call), path searches read the old cell. Frequency:
                // rare; a harvest, a crate pickup and a destroyed wall happen
                // in a Foot turn or a damage commit.
                finish_terrain_navigation_changes(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    self.object_placement_scope.depth(),
                    &mut self.map.zone_grid,
                    &mut self.map.path_grid,
                    &mut self.map.structure_navigation_cells,
                    self.map.resolved_terrain.as_ref(),
                    self.map.bridge_state.as_ref(),
                    &mut self.map.overlay_grid,
                    &mut self.dirty_cells,
                    rules,
                    &[],
                );
                Self::flush_smudge_dirty(&mut self.map.smudge_grid, &mut self.dirty_cells);
                // Retaliation is not a step: every receiver issues its Mission
                // Override inline (`TechnoClass::ReceiveDamage 0x00702A43`),
                // and passengers board in their class PerCellProcess.
            }
            FrameStep::LocalAnims => {
                let callbacks = self.substrate.anims.advance_local_clocks(
                    &self.interner,
                    rules,
                    self.session.binary_frame(),
                    overlay_registry.is_some(),
                );
                for id in callbacks {
                    // Owner expiry already concealed an attached flash.
                    // Retire it here before another animation step.
                    if presentation_anim_orphaned(
                        &self.substrate.entities,
                        &self.substrate.anims,
                        id,
                    ) {
                        destroy_anim(
                            self.object_placement_scope_depth(),
                            &mut self.substrate,
                            &mut self.interner,
                            &self.building_upgrade_art_names,
                            &mut self.terrain_objects,
                            &self.ore_growth_config,
                            &mut self.ore_growth_state,
                            &self.session,
                            &mut self.scenario_rng,
                            &mut self.native_unique_ids,
                            &mut self.fog,
                            &mut self.lifecycle_test_events,
                            &mut self.sound_events,
                            &mut self.projectiles,
                            &mut self.waves,
                            &mut self.expiry_listeners,
                            &mut self.map.resolved_terrain,
                            &self.map.shared_cell_dummy,
                            &mut self.map.overlay_grid,
                            &mut self.map.smudge_grid,
                            &mut self.dirty_cells,
                            &self.power_states,
                            &mut self.alpha_shapes,
                            id,
                            rules,
                        );
                        continue;
                    }
                    frame.bridge_state_changed |= self
                        .visit_anim(id, rules, overlay_registry, effects)
                        .map_err(|error| {
                            FrameAdvanceError::new(
                                self.session.tick(),
                                self.session.binary_frame(),
                                id,
                                error.to_string(),
                            )
                        })?;
                }
                // The presentation particle systems, which no Logic slot
                // holds, run after it as the presentation anims do.
                self.advance_presented_particle_systems(rules);
            }
            // Follows the object loop.
            FrameStep::IonBlasts => {
                frame.bridge_state_changed |=
                    self.update_ion_blasts(rules, overlay_registry, effects);
                self.alpha_shapes.purge_disabled();
            }
            FrameStep::CrateRegen => {
                // Firestorm's pending terrain dent (Firestorm 2.0 0x51EA50)
                // runs in this slot of its LogicClass::AI.
                finish_terrain_dent(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.building_upgrade_art_names,
                    &self.terrain_objects,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.lighting_sources,
                    &mut self.houses,
                    &mut self.map.zone_grid,
                    &mut self.map.path_grid,
                    &mut self.map.structure_navigation_cells,
                    &mut self.map.resolved_terrain,
                    &mut self.map.dynamic_terrain_cells,
                    &mut self.map.terrain_dent,
                    self.map.bridge_state.as_ref(),
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    rules,
                    effects,
                );
                // Called between `AlphaShapeClass::PurgeDisabled` and the
                // Tactical, Factory and House callbacks, on the
                // pre-increment frame counter this tick's steps have all
                // observed. The `Option` is a Rust availability gate with no
                // native counterpart: `MapClass__UpdateCrateRegenTimers` owns
                // its own two gates and nothing else. The sole production
                // caller (`SimRuntime::advance_frame`) always binds the
                // registry, and `crate_regen_rung_runs_in_every_production_frame`
                // pins that.
                if let Some(overlay_registry) = overlay_registry {
                    let regen = crate::sim::crates::tick_crate_regeneration(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &self.debug_tools,
                        &mut self.object_placement_scope,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.load_objects,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.lighting_sources,
                        &mut self.projectiles,
                        &self.houses,
                        &mut self.map,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        overlay_registry,
                    )
                    .map_err(|error| {
                        FrameAdvanceError::new(
                            self.session.tick(),
                            self.session.binary_frame(),
                            0,
                            error.to_string(),
                        )
                    })?;
                    // Ordinary crates only need the incremental cell updates at
                    // frame end. Rescan for tunnel changes and bridge stamps.
                    if regen.visible != 0
                        && let Some(grid) = self.map.overlay_grid.as_ref()
                        && let Some(terrain) = self.map.resolved_terrain.as_ref()
                    {
                        frame.bridge_state_changed |= refresh_bridges_after_crate_regeneration(
                            self.playfield_bounds(),
                            self.playfield_size_height(),
                            terrain,
                            grid,
                            &mut self.map.bridge_state,
                        );
                    }
                }
            }
            FrameStep::Factories => {
                // The authoritative factory sweep, before the House tail.
                // `step_all` charges each armed factory's per-step cost
                // against the REAL wallet (house.economy.credits) in
                // insertion_seq (temporal) order. Completed heads retain their
                // change flag until the next Strip prefix; its PLACE event
                // tail releases the object and advances the queue-of-record
                // there.
                //
                // Native55AFB0 visits all objects before55B66A's Factory
                // sweep. Depot service spends inside its Building mission
                // visit, so every factory observes the wallet after that
                // object's repair. The tank-bunker install runs in the
                // bunker's Repair mission.
                if rules.ares() || !self.substrate.ares_temporal_factory_refresh().is_empty() {
                    ares_refresh_temporal_factories(&mut self.substrate, &self.interner, rules);
                    // The queue refreshes it left (BuildingExt::
                    // UpdateFactoryQueues `10013250`), before the sweep.
                    self.apply_call_follow_ups(rules, effects);
                }
                production::step_factories_for_frame(
                    &mut self.production,
                    &self.session,
                    &self.debug_tools,
                    &self.ext_modules,
                    &mut self.houses,
                    rules
                        .fixes_original_bugs()
                        .then_some(&self.substrate.entities),
                );
                if rules.finished_units_leave_by_themselves() {
                    production::let_finished_units_leave(self, rules, overlay_registry, effects);
                }
                if rules.general.per_factory_queues {
                    production::publish_completed_per_factory_buildings(self, rules);
                    production::deliver_completed_per_factory_mobiles(
                        self,
                        rules,
                        overlay_registry,
                        effects,
                    );
                    production::pull_waiting_demands(self, rules, effects);
                }
                #[cfg(any(test, feature = "test-support"))]
                trace_house_ai_activation_order(
                    &mut self.house_ai_activation_order_test_trace,
                    HouseAiActivationOrderTestEvent::ProductionCompleted,
                );
            }
            FrameStep::Houses | FrameStep::FrameCommit | FrameStep::PendingDelete => {
                unreachable!("{step:?} runs in the frame tail")
            }
        }
        Ok(())
    }

    /// The frame tail: the House update (incl. defeat), `Queue_AI`'s command
    /// exchange and dispatch, then the late frame commit and pending-delete
    /// drain. Accumulates command placements into `frame`. A House outcome
    /// wait resumes here with its saved `cursor`.
    fn run_late_region(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        frame: &mut FrameCompletion,
        cursor: Option<house_defeat::HouseOutcomeCursor>,
    ) -> Result<FrameTailResult, FrameAdvanceError> {
        let FrameInputs {
            rules,
            overlay_registry,
            ref mut effects,
            ..
        } = *inputs;
        // The loadout phase runs no House update: straight to Queue_AI.
        if cursor.is_none() && self.dropship_phase_active() {
            return self.run_late_queue(inputs, frame);
        }
        if cursor.is_none() {
            enter_frame_step(
                &mut self.revision,
                &mut self.frame_step_trace,
                FrameStep::Houses,
            );
        }
        // The factory sweep has already run. This early House update assesses
        // its services before both defeat processing and strategic AI command
        // generation. Native anger decay is unconditional; only the activation
        // substep needs RuleSet.
        // Defeat detection, strategy and building choice: gamemd evaluates
        // each house's defeat before its AI manage/produce step. The gate
        // reads the house's tracking counts (`house_defeat.rs`), which
        // construction and the frame-end pending-delete drain move: a
        // death reaches the gate on the next frame. Each house's strategy tick
        // (`house_strategy.rs`) and building choice follow its own gate.
        let generated = match self.house_rung(
            rules,
            overlay_registry,
            // The battle's first frame follows a closed loadout phase.
            self.session.tick() > u64::from(self.session.dropship_loadouts().phase_length()),
            effects,
            cursor,
        ) {
            Ok(generated) => generated,
            Err(cursor) if self.trigger_movie_waiting() => {
                return Ok(FrameTailResult::TriggerMovie(
                    TriggerMovieResume::HouseOutcome(cursor),
                ));
            }
            Err(cursor) => return Ok(FrameTailResult::OutcomeWait(cursor)),
        };
        issue_generated_frame_commands(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            self.replaying_recorded_commands,
            generated,
        );
        if self.trigger_movie_waiting() {
            return Ok(FrameTailResult::TriggerMovie(
                TriggerMovieResume::BeforeQueue,
            ));
        }
        self.run_late_queue(inputs, frame)
    }

    fn run_late_queue(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        frame: &mut FrameCompletion,
    ) -> Result<FrameTailResult, FrameAdvanceError> {
        // MainTick55DD9B -> PlanMgr637550 publishes Logic-generated plan
        // events before Queue_AI's CRC and network exchange, even if it waits.
        if inputs.rules.plan_legs_are_recorded() {
            self.planning.drop_pending_legs();
        }
        publish_planning_commands(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            &mut self.planning,
        );
        #[cfg(any(test, feature = "test-support"))]
        if self.session.tick() > 0 {
            trace_house_ai_activation_order(
                &mut self.house_ai_activation_order_test_trace,
                HouseAiActivationOrderTestEvent::DefeatProcessed,
            );
        }

        // `Queue_AI_Multiplayer` computes and stores the sync checksum
        // (`0x00647684`, history `0x00B04474[Frame & 0xFF]`) before any
        // command transfer or dispatch; the single-player body never does.
        // VERA appends money, health and trigger terms to the native fold,
        // except where a recording holds the native one.
        if self.session.execution_topology().command_queue_route() == CommandQueueRoute::Multiplayer
        {
            self.frame_sync_checksum = Some(FrameSyncChecksum {
                frame: self.session.binary_frame(),
                checksum: self.multiplayer_frame_checksum(inputs.rules.folds_original_checksum()),
            });
        }

        let context = if let Some(sync) = &self.frame_sync_checksum {
            let checksum = sync.checksum.as_ref().map_err(|error| {
                FrameAdvanceError::new(
                    self.session.tick(),
                    self.session.binary_frame(),
                    0,
                    format!("multiplayer checksum: {error}"),
                )
            })?;
            inputs
                .effects
                .record_frame_checksum(sync.frame, checksum.value);
            Some(NetworkQueueContext {
                frame: sync.frame,
                checksum: checksum.value,
            })
        } else {
            None
        };

        self.run_network_command_tail(inputs, frame, context)
    }

    /// Resume point inside Queue_AI after Logic and its CRC publication. Both
    /// a first visit and a network wait re-enter this one command/tail owner.
    fn run_network_command_tail(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        frame: &mut FrameCompletion,
        context: Option<NetworkQueueContext>,
    ) -> Result<FrameTailResult, FrameAdvanceError> {
        let FrameInputs {
            rules,
            ref mut effects,
            ..
        } = *inputs;
        let pass = if let Some(context) = context {
            match effects.exchange_commands(
                context,
                &mut network_command_queues(
                    &self.substrate.entities,
                    &mut self.session,
                    &self.houses,
                    &mut self.pending_commands,
                    &mut self.local_commands,
                    &self.dispatch_reserved_slots,
                    &mut self.frame_command_admissions,
                    self.replaying_recorded_commands,
                ),
            ) {
                Ok(pass) => pass,
                Err(NetworkCommandError::Interrupted(reason)) => {
                    frame
                        .commands
                        .extend(std::mem::take(&mut self.frame_command_admissions));
                    return Ok(FrameTailResult::Interrupted(reason));
                }
                Err(error) => {
                    return Err(FrameAdvanceError::new(
                        self.session.tick(),
                        self.session.binary_frame(),
                        0,
                        format!("network exchange: {error}"),
                    ));
                }
            }
        } else {
            None
        };
        if pass == Some(NetworkQueuePass::Waiting) {
            frame
                .commands
                .extend(std::mem::take(&mut self.frame_command_admissions));
            return Ok(FrameTailResult::Waiting(context.expect("network context")));
        }

        // Queue_AI follows Logic, including Strip and House-generated events.
        // Keep local occupancy until this transfer; the earlier app drain is
        // only for already-admitted commands and local frame ingress.
        if pass.is_none() {
            transfer_local_commands(
                &self.session,
                &mut self.pending_commands,
                &mut self.local_commands,
                &self.dispatch_reserved_slots,
                &mut self.frame_command_admissions,
                self.replaying_recorded_commands,
            );
        }

        // EventClass dispatch is a Main_Tick tail rung: the complete live
        // Logic walk observes frame N's pre-command state, so an accepted
        // command first changes that object's AI behavior on frame N+1.
        let result = if pass == Some(NetworkQueuePass::SkipDispatch) {
            Ok((0, false))
        } else {
            // All input is already admitted before Logic or by the network
            // queue view. `frame.commands` now carries only the replay journal,
            // including earlier wait polls; never admit that journal twice.
            self.dispatch_owned_commands(&[], rules, frame.execute_tick, effects)
        };
        // What the commands' anims and discoveries left for the world lands
        // after them ([`Self::apply_world_follow_ups`]).
        if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
            self.apply_world_follow_ups(rules, effects);
        }
        let failure = match result {
            Ok((executed, spawned)) => {
                frame.executed_commands += executed;
                frame.spawned_entities |= spawned;
                None
            }
            Err((NetworkCommandError::Mismatch(failure), executed, spawned)) => {
                frame.executed_commands += executed;
                frame.spawned_entities |= spawned;
                Some(failure)
            }
            Err((NetworkCommandError::Unavailable(cause), _, _)) => {
                return Err(FrameAdvanceError::new(
                    self.session.tick(),
                    self.session.binary_frame(),
                    0,
                    cause,
                ));
            }
            Err((NetworkCommandError::Interrupted(reason), _, _)) => {
                return Ok(FrameTailResult::Interrupted(reason));
            }
        };
        // Wasm modules' house orders follow the player commands in the same
        // step (RFC 0001 section 6g). Without modules this does nothing. While
        // the players choose their dropship loadouts, neither these nor VERA
        // AI's commanders play yet.
        if failure.is_none()
            && pass != Some(NetworkQueuePass::SkipDispatch)
            && !self.dropship_phase_active()
        {
            frame.spawned_entities |= self.run_ext_module_orders(rules, effects);
            if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
                self.apply_world_follow_ups(rules, effects);
            }
            // VERA improvement: VERA AI's commanders give their orders after
            // the players' and the modules' (docs/en/vera-ai.md).
            frame.spawned_entities |= self.run_vera_commanders(rules, effects);
            if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
                self.apply_world_follow_ups(rules, effects);
            }
        }
        frame
            .commands
            .extend(std::mem::take(&mut self.frame_command_admissions));
        self.replaying_recorded_commands = false;
        if failure.is_some() {
            //64CCEB's modal precedes Queue_AI clearing GameActive648266.
            //No retirement, staged MegaMission execution or frame commit yet.
            return Ok(FrameTailResult::Checksum(
                failure.expect("checksum failure"),
            ));
        }
        if self.trigger_movie_waiting() {
            return Ok(FrameTailResult::TriggerMovie(
                TriggerMovieResume::BeforeCommit,
            ));
        }
        Ok(self.commit_frame_tail(inputs, frame.execute_tick))
    }

    /// MainTick55DE7E..55DEA4 is also reached after a CRC modal returns.
    /// Independent victory/defeat/restart/EXIT flags still skip this tail.
    fn commit_frame_tail(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        execute_tick: u64,
    ) -> FrameTailResult {
        // MainTick55DE45 -> PlanMgr637550 publishes command-generated plans
        // after Queue_AI, using any TIMING change it just applied. Native
        // publishes before checking the terminal flags55DE4F..55DE71 too.
        if inputs.rules.plan_legs_are_recorded() {
            self.planning.drop_pending_legs();
        }
        publish_planning_commands(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            &mut self.planning,
        );
        // Main_Tick returns immediately on a terminal result. The wrapping
        // frame commit, pacing tail, and pending-delete drain are all skipped
        // on that same terminating call.
        if termination_frame_requested(&self.session, self.quit_requested, self.connection_lost) {
            return FrameTailResult::Complete(false);
        }

        // Commit the wrapping native frame LATE, after every phase has observed
        // frame N. Stored-start timer consumers therefore capture N, and the
        // next admitted advance begins on N+1. The host's step paces the frame
        // and never sets the session clock, which counts native frames.
        self.session.commit_native_frame(inputs.tick_ms);
        enter_frame_step(
            &mut self.revision,
            &mut self.frame_step_trace,
            FrameStep::FrameCommit,
        );
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::BinaryFrameCommitted,
        );

        // Every producer above applied what its anims and discoveries left for
        // the world: none is saved, so none may wait for the next frame.
        debug_assert!(
            !has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups),
            "an anim or discovery follow-up outlived its frame"
        );
        debug_assert!(
            self.substrate.call_follow_ups.is_empty(),
            "a call's follow-up outlived its frame"
        );

        // The one ordinary ProcessPendingDelete drain follows the native frame
        // commit. Alive queue entries keep their position; ready duplicate IDs
        // collapse and physically finalize exactly once.
        enter_frame_step(
            &mut self.revision,
            &mut self.frame_step_trace,
            FrameStep::PendingDelete,
        );
        self.finish_pending_delete_frame(inputs, execute_tick, None)
    }

    fn finish_pending_delete_frame(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        execute_tick: u64,
        resume: Option<usize>,
    ) -> FrameTailResult {
        if let Some(next) = self.drain_pending_delete_from(
            inputs.rules,
            &mut inputs.effects,
            1,
            self.session.started(),
            resume,
        ) {
            return FrameTailResult::TriggerMovie(TriggerMovieResume::PendingDelete(next));
        }

        // MainTick55DEA4 follows Frame++ and ProcessPendingDelete725C70.
        // Network waits and terminal transitions never enter this tail.
        prune_invalid_planning_nodes(
            &self.substrate.entities,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &mut self.planning,
        );

        // Validate actual membership after the drain. Rebuilding from current
        // phase/terrain would erase legitimate retained Cell list history.
        #[cfg(debug_assertions)]
        if std::env::var("OCCUPANCY_DEBUG").is_ok() {
            debug_assert!(
                self.substrate
                    .occupancy
                    .validate_memberships(&self.substrate.entities)
                    .is_ok()
            );
        }

        // VERA: one completed frame of the dropship loadout phase.
        self.step_dropship_phase(inputs.rules);
        // The separate Rust session tick has no direct native field; preserve
        // its existing post-debug-validation relation.
        self.session.complete_tick(execute_tick);
        FrameTailResult::Complete(true)
    }

    /// Fixture-only frame adapter (F09): unit tests drive one Main_Tick-shaped
    /// frame with explicitly supplied rules/heights/navigation, without the
    /// trigger poll. Production and tooling advance exclusively through
    /// `SimRuntime::advance_frame`, whose resources are bound at construction
    /// and cannot be substituted per call. A fixture that passes no rules runs
    /// the production frame on the rules an empty INI reads to
    /// ([`RuleSet::empty_for_test`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_tick(
        &mut self,
        commands: &[CommandEnvelope],
        rules: Option<&RuleSet>,
        path_grid: Option<&PathGrid>,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
    ) -> TickResult {
        install_fixture_path_grid(&mut self.map.path_grid, path_grid);
        self.advance_master_frame(
            commands,
            rules.unwrap_or(RuleSet::empty_for_test()),
            overlay_registry,
            tick_ms,
            TickLane::Ordinary,
            false,
            &mut FrameEffects::default(),
        )
        .expect("fixture frame must complete")
        .into_tick()
    }

    /// App-facing authoritative frame transaction.
    ///
    /// The app submits commands and immutable map/rules inputs, then consumes
    /// the returned facts instead of reaching back into Simulation-owned
    /// transient queues. `SimRuntime::advance_frame` is the sole production
    /// caller (F09); headless and replay execution go through the runtime.
    /// Every frame polls the installed scenario triggers.
    pub fn advance_app_frame(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        tick_ms: u32,
        lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.advance_and_collect_frame(
            commands,
            rules,
            Some(rules.overlay_registry()),
            tick_ms,
            lane,
            effects,
        )
    }

    fn advance_and_collect_frame(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
        lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        let frame = self.advance_master_frame(
            commands,
            rules,
            overlay_registry,
            tick_ms,
            lane,
            true,
            effects,
        );
        if !self.trigger_movie_waiting() {
            // Derived interest normally lasts one visit, including any
            // remainder of Logic that plays after a fullscreen movie.
            self.unit_voice_visit_interest.clear();
        }
        Ok(self.collect_frame(frame?, effects))
    }

    fn collect_frame(
        &mut self,
        frame: MasterFrameOutput,
        effects: &mut FrameEffects<'_>,
    ) -> SimFrameOutput {
        collect_frame_output(
            &mut self.lifecycle_outputs,
            &mut self.frame_overlay_updates,
            &mut self.frame_overlay_removals,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.fire_events,
            &mut self.combat_light_requests,
            &mut self.screen_shake_updates,
            &mut self.frame_sync_checksum,
            frame,
            effects,
        )
    }

    pub fn resume_after_trigger_movie(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.debug_assert_dummy_attached();
        if !self.trigger_movie_waiting() {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no trigger movie frame is pending".to_owned(),
            ));
        }
        let Some(FrameContinuation::TriggerMovie(pending)) = self.frame_continuation.take() else {
            unreachable!("a playing trigger movie has a suspended Logic frame");
        };
        let mut inputs = FrameInputs::bound(rules, pending.tick_ms, effects.reborrow());
        inputs.tube_turns = pending.tube_turns;
        self.resume_trigger_movie_actions(rules, inputs.overlay_registry, &mut inputs.effects);
        // Logic steps drain their own discoveries and anims. A movie in the
        // tail may create more when its remaining actions run (e.g. reveal
        // a tagged unit). Deliver those at this boundary, before committing.
        if !matches!(pending.resume, TriggerMovieResume::Logic { .. })
            && !self.trigger_movie_waiting()
            && has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups)
        {
            self.apply_world_follow_ups(rules, &mut inputs.effects);
        }
        let mut frame = pending.frame;
        let outcome = if self.trigger_movie_waiting() {
            Ok(self.complete_or_suspend_frame(
                frame,
                FrameTailResult::TriggerMovie(pending.resume),
                &mut inputs,
                None,
            ))
        } else {
            match pending.resume {
                TriggerMovieResume::Logic {
                    step,
                    finish_trigger_modules,
                } => {
                    let request = LogicRequest {
                        ingress: &[],
                        lane: TickLane::Ordinary,
                        poll_triggers: true,
                        // A loadout phase polls no triggers, so plays no movie.
                        loadout_phase: false,
                    };
                    self.run_logic_suffix(
                        &mut inputs,
                        request,
                        frame,
                        step,
                        Some(finish_trigger_modules),
                        None,
                    )
                }
                late => {
                    let tail = match late {
                        TriggerMovieResume::HouseOutcome(cursor) => {
                            self.run_late_region(&mut inputs, &mut frame, Some(cursor))?
                        }
                        TriggerMovieResume::BeforeQueue => {
                            self.run_late_queue(&mut inputs, &mut frame)?
                        }
                        TriggerMovieResume::BeforeCommit => {
                            self.commit_frame_tail(&mut inputs, frame.execute_tick)
                        }
                        TriggerMovieResume::PendingDelete(index) => self
                            .finish_pending_delete_frame(
                                &mut inputs,
                                frame.execute_tick,
                                Some(index),
                            ),
                        TriggerMovieResume::Logic { .. } => unreachable!(),
                    };
                    Ok(self.complete_or_suspend_frame(frame, tail, &mut inputs, None))
                }
            }
        };
        if !self.trigger_movie_waiting() {
            self.unit_voice_visit_interest.clear();
        }
        Ok(self.collect_frame(outcome?, &mut inputs.effects))
    }

    /// HouseClass::Update4F860F/4F8736 has not yet published its request.
    pub fn pending_outcome_wait(&self) -> Option<crate::sim::house_state::HouseOutcomeKind> {
        pending_outcome_wait(&self.frame_continuation)
    }
}

/// HouseClass::Update4F860F/4F8736 has not yet published its request.
pub fn pending_outcome_wait(
    frame_continuation_slot: &Option<crate::sim::world::FrameContinuation>,
) -> Option<crate::sim::house_state::HouseOutcomeKind> {
    match frame_continuation_slot {
        Some(FrameContinuation::Outcome(pending)) => Some(pending.cursor.kind),
        _ => None,
    }
}

impl Simulation {
    pub(crate) fn validate_frame_continuation_for_restore(&self) -> Result<(), &'static str> {
        validate_frame_continuation_for_restore(
            &self.session,
            &self.houses,
            &self.frame_continuation,
        )
    }
}

pub(crate) fn validate_frame_continuation_for_restore(
    session: &ScenarioSession,
    houses: &crate::sim::houses::Houses,
    frame_continuation_slot: &Option<crate::sim::world::FrameContinuation>,
) -> Result<(), &'static str> {
    if let Some(FrameContinuation::Outcome(pending)) = frame_continuation_slot {
        let owner = houses
            .order()
            .get(pending.cursor.index)
            .ok_or("outcome cursor has no House")?;
        let kind = houses.get(owner).and_then(|house| {
            house.pending_outcome(session.binary_frame() as i32, session.rule_policy())
        });
        if kind != Some(pending.cursor.kind) {
            return Err("outcome cursor disagrees with the waiting House result");
        }
        if pending.frame.execute_tick != session.tick().saturating_add(1) {
            return Err("outcome cursor disagrees with the suspended frame");
        }
    }
    Ok(())
}

impl Simulation {
    /// Resume the saved House head, then its suffix and remaining frame.
    /// Earlier object/House visits and input admission are never repeated.
    pub fn resume_outcome_wait(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.debug_assert_dummy_attached();
        if pending_outcome_wait(&self.frame_continuation).is_none() {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no House outcome wait is pending".to_owned(),
            ));
        }
        let Some(FrameContinuation::Outcome(mut pending)) = self.frame_continuation.take() else {
            unreachable!("checked House outcome continuation")
        };
        let mut inputs = FrameInputs::bound(rules, pending.tick_ms, effects.reborrow());
        let result = self.run_late_region(&mut inputs, &mut pending.frame, Some(pending.cursor))?;
        let output = self.complete_or_suspend_frame(pending.frame, result, &mut inputs, None);
        self.unit_voice_visit_interest.clear();
        Ok(collect_frame_output(
            &mut self.lifecycle_outputs,
            &mut self.frame_overlay_updates,
            &mut self.frame_overlay_removals,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.fire_events,
            &mut self.combat_light_requests,
            &mut self.screen_shake_updates,
            &mut self.frame_sync_checksum,
            output,
            &mut inputs.effects,
        ))
    }

    /// The modal is client-owned; this world-owned continuation identifies
    /// the suspended native frame without permitting another Logic pass.
    pub fn pending_network_failure(&self) -> Option<crate::sim::command_queue::ChecksumMismatch> {
        pending_network_failure(self.frame_continuation.as_ref())
    }
}

/// The modal is client-owned; this world-owned continuation identifies
/// the suspended native frame without permitting another Logic pass.
pub fn pending_network_failure(
    frame_continuation: Option<&crate::sim::world::FrameContinuation>,
) -> Option<crate::sim::command_queue::ChecksumMismatch> {
    match frame_continuation {
        Some(FrameContinuation::Checksum(pending)) => Some(pending.failure),
        _ => None,
    }
}

impl Simulation {
    pub fn pending_network_wait(&self) -> bool {
        pending_network_wait(&self.frame_continuation)
    }
}

pub fn pending_network_wait(
    frame_continuation_slot: &Option<crate::sim::world::FrameContinuation>,
) -> bool {
    matches!(
        *frame_continuation_slot,
        Some(FrameContinuation::Waiting(_))
    )
}

impl Simulation {
    pub fn pending_network_interruption(&self) -> Option<NetworkInterruption> {
        pending_network_interruption(self.frame_continuation.as_ref())
    }
}

pub fn pending_network_interruption(
    frame_continuation: Option<&crate::sim::world::FrameContinuation>,
) -> Option<NetworkInterruption> {
    match frame_continuation {
        Some(FrameContinuation::Interrupted(pending)) => Some(pending.interruption),
        _ => None,
    }
}

impl Simulation {
    /// The app's native wait timeout supplies the failure result; no second
    /// Logic pass or attempted command decode runs before its error modal.
    pub fn interrupt_network_wait(&mut self, interruption: NetworkInterruption) -> bool {
        interrupt_network_wait(&mut self.frame_continuation, interruption)
    }
}

/// The app's native wait timeout supplies the failure result; no second
/// Logic pass or attempted command decode runs before its error modal.
pub fn interrupt_network_wait(
    frame_continuation_slot: &mut Option<crate::sim::world::FrameContinuation>,
    interruption: NetworkInterruption,
) -> bool {
    let Some(FrameContinuation::Waiting(_)) = frame_continuation_slot.as_ref() else {
        return false;
    };
    let Some(FrameContinuation::Waiting(pending)) = frame_continuation_slot.take() else {
        unreachable!("checked wait continuation")
    };
    *frame_continuation_slot = Some(FrameContinuation::Interrupted(
        NetworkInterruptionContinuation {
            interruption,
            tick_ms: pending.tick_ms,
            frame: pending.frame,
        },
    ));
    true
}

impl Simulation {
    /// Resume only MainTick's tail after Stop acknowledges64CCEB's modal.
    /// Queue_AI's false result clears GameActive but does not set EXIT; the
    /// caller returns through normal network-shell cleanup after this output.
    pub fn resume_after_network_failure(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.debug_assert_dummy_attached();
        self.resume_failed_network_frame(rules, Some(rules.overlay_registry()), effects)
    }

    /// Resume a diagnostic replay with the same optional table its frame started with.
    #[cfg(any(test, feature = "test-support"))]
    pub fn resume_after_network_failure_for_test(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.resume_failed_network_frame(rules, overlay_registry, effects)
    }

    fn resume_failed_network_frame(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        if !matches!(
            self.frame_continuation,
            Some(FrameContinuation::Checksum(_) | FrameContinuation::Interrupted(_))
        ) {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no checksum modal frame is pending".to_owned(),
            ));
        }
        let (tick_ms, frame) = match self.frame_continuation.take() {
            Some(FrameContinuation::Checksum(pending)) => (pending.tick_ms, pending.frame),
            Some(FrameContinuation::Interrupted(pending)) => (pending.tick_ms, pending.frame),
            _ => unreachable!("checked fatal network continuation"),
        };
        Ok(self.finish_aborted_network_frame(
            frame,
            &mut FrameInputs::new(rules, overlay_registry, tick_ms, effects.reborrow()),
        ))
    }

    /// Wait result8 (Quit Game) has no additional error modal. Native still
    /// returns to MainTick's commit tail before the game exits to the shell.
    pub fn leave_network_wait(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        if !pending_network_wait(&self.frame_continuation) {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no network wait frame is pending".to_owned(),
            ));
        }
        let Some(FrameContinuation::Waiting(pending)) = self.frame_continuation.take() else {
            unreachable!("checked wait continuation")
        };
        Ok(self.finish_aborted_network_frame(
            pending.frame,
            &mut FrameInputs::bound(rules, pending.tick_ms, effects.reborrow()),
        ))
    }

    fn finish_aborted_network_frame(
        &mut self,
        frame: FrameCompletion,
        inputs: &mut FrameInputs<'_>,
    ) -> SimFrameOutput {
        let tail = self.commit_frame_tail(inputs, frame.execute_tick);
        let mut frame = self.complete_or_suspend_frame(frame, tail, inputs, None);
        // This is the terminal match frame even when its native commit ran.
        frame.tick.state_hash = Some(self.recording_hash());
        self.unit_voice_visit_interest.clear();
        collect_frame_output(
            &mut self.lifecycle_outputs,
            &mut self.frame_overlay_updates,
            &mut self.frame_overlay_removals,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.fire_events,
            &mut self.combat_light_requests,
            &mut self.screen_shake_updates,
            &mut self.frame_sync_checksum,
            frame,
            &mut inputs.effects,
        )
    }

    /// Poll the saved post-Logic Queue_AI visit without re-running House,
    /// object updates, CRC publication or command producers. Each returned
    /// output contains only effects not already delivered by earlier polls.
    pub fn resume_network_wait(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.debug_assert_dummy_attached();
        if !pending_network_wait(&self.frame_continuation) {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no network wait frame is pending".to_owned(),
            ));
        }
        let Some(FrameContinuation::Waiting(mut pending)) = self.frame_continuation.take() else {
            unreachable!("checked wait continuation")
        };
        let mut inputs = FrameInputs::bound(rules, pending.tick_ms, effects.reborrow());
        let result =
            self.run_network_command_tail(&mut inputs, &mut pending.frame, Some(pending.context));
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                self.frame_continuation = Some(FrameContinuation::Waiting(pending));
                return Err(error);
            }
        };
        let output = self.complete_or_suspend_frame(pending.frame, result, &mut inputs, None);
        Ok(collect_frame_output(
            &mut self.lifecycle_outputs,
            &mut self.frame_overlay_updates,
            &mut self.frame_overlay_removals,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.fire_events,
            &mut self.combat_light_requests,
            &mut self.screen_shake_updates,
            &mut self.frame_sync_checksum,
            output,
            &mut inputs.effects,
        ))
    }
}

fn collect_frame_output(
    frame_channel: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    frame_overlay_updates: &mut Vec<OverlayEntry>,
    frame_overlay_removals: &mut Vec<(u16, u16)>,
    trigger_effects_owner: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    fire_events_owner: &mut FrameChannel<SimFireEvent>,
    combat_light_requests: &mut FrameChannel<CombatLightRequest>,
    screen_shake_updates_owner: &mut FrameChannel<ScreenShakeUpdate>,
    frame_sync_checksum_slot: &mut Option<crate::sim::world::FrameSyncChecksum>,
    frame: MasterFrameOutput,
    effects: &mut FrameEffects<'_>,
) -> SimFrameOutput {
    let MasterFrameOutput {
        tick,
        admitted_commands,
        actions,
        network_failure,
        network_waiting,
        outcome_waiting,
        trigger_movie_waiting,
    } = frame;
    let logic_waiting = outcome_waiting || trigger_movie_waiting;
    let lighting_events = if logic_waiting {
        Vec::new()
    } else {
        lighting_sources.take_pending()
    };
    let trigger_effects = if outcome_waiting {
        Vec::new()
    } else {
        trigger_effects_owner.take()
    };
    // Preserve the established terminal-frame gate: these are committed
    // light-vector facts and the next admitted frame clears the producer
    // buffer before combat runs.
    let combat_lights = if tick.frame_committed {
        combat_light_requests.take()
    } else {
        Vec::new()
    };
    // Shake writes happen synchronously at the detonation prologue, before
    // a possible later frame wait. They are already-observed process
    // presentation effects, so hand them off even when Logic suspends.
    let screen_shake_updates = screen_shake_updates_owner.take();
    let lifecycle_outputs = if logic_waiting {
        Vec::new()
    } else {
        frame_channel.take()
    };
    let multiplayer_checksum = if logic_waiting {
        None
    } else {
        frame_sync_checksum_slot.take()
    };
    let overlay_updates = if logic_waiting {
        Vec::new()
    } else {
        std::mem::take(&mut *frame_overlay_updates)
    };
    let overlay_removals = if logic_waiting {
        Vec::new()
    } else {
        std::mem::take(&mut *frame_overlay_removals)
    };
    let fire_events = if logic_waiting {
        Vec::new()
    } else {
        fire_events_owner.take()
    };
    let sound_events = sounds.take();
    let sound_events_delivered = effects.delivered_sound_events();
    assert!(sound_events_delivered <= sound_events.len());
    SimFrameOutput {
        network_waiting,
        outcome_waiting,
        trigger_movie_waiting,
        network_failure,
        admitted_commands,
        actions,
        tick,
        trigger_effects,
        lifecycle_outputs,
        overlay_updates,
        overlay_removals,
        sound_events,
        sound_events_delivered,
        fire_events,
        combat_lights,
        screen_shake_updates,
        lighting_events,
        multiplayer_checksum,
    }
}

impl Simulation {
    fn complete_or_suspend_frame(
        &mut self,
        mut frame: FrameCompletion,
        result: FrameTailResult,
        inputs: &mut FrameInputs<'_>,
        frame_clock: Option<crate::sim::frame_profile::FrameClock>,
    ) -> MasterFrameOutput {
        let tick_ms = inputs.tick_ms;
        frame.bridge_state_changed |= self
            .trigger_effects
            .iter()
            .any(|effect| matches!(effect, TriggerEffect::BridgeStateChanged));
        // An owner change outside the object pass (a MindControl shot)
        // reaches the tick's report too.
        frame.ownership_changed |= std::mem::take(&mut self.ownership_changed_since_output);
        let frame_committed = if let FrameTailResult::Complete(committed) = result {
            committed
        } else {
            let tick = TickResult {
                tick: self.session.tick(),
                frame_committed: false,
                executed_commands: frame.executed_commands,
                state_hash: None,
                terminal_score_finalized: false,
                spawned_entities: frame.spawned_entities,
                destroyed_structure: frame.destroyed_structure,
                ownership_changed: frame.ownership_changed,
                bridge_state_changed: frame.bridge_state_changed,
            };
            let trigger_movie_waiting = matches!(result, FrameTailResult::TriggerMovie(_));
            let (network_failure, network_waiting, outcome_waiting) = match result {
                FrameTailResult::Checksum(failure) => {
                    self.frame_continuation =
                        Some(FrameContinuation::Checksum(NetworkFailureContinuation {
                            failure,
                            tick_ms,
                            frame,
                        }));
                    (Some(failure), false, false)
                }
                FrameTailResult::Waiting(context) => {
                    self.frame_continuation =
                        Some(FrameContinuation::Waiting(NetworkWaitContinuation {
                            context,
                            tick_ms,
                            frame,
                        }));
                    (None, true, false)
                }
                FrameTailResult::Interrupted(interruption) => {
                    self.frame_continuation = Some(FrameContinuation::Interrupted(
                        NetworkInterruptionContinuation {
                            interruption,
                            tick_ms,
                            frame,
                        },
                    ));
                    (None, false, false)
                }
                FrameTailResult::OutcomeWait(cursor) => {
                    self.frame_continuation =
                        Some(FrameContinuation::Outcome(HouseOutcomeContinuation {
                            cursor,
                            tick_ms,
                            frame,
                        }));
                    (None, false, true)
                }
                FrameTailResult::TriggerMovie(resume) => {
                    self.frame_continuation = Some(FrameContinuation::TriggerMovie(
                        super::TriggerMovieContinuation {
                            resume,
                            tick_ms,
                            tube_turns: std::mem::take(&mut inputs.tube_turns),
                            frame,
                        },
                    ));
                    (None, false, false)
                }
                FrameTailResult::Complete(_) => unreachable!(),
            };
            return MasterFrameOutput {
                tick,
                admitted_commands: Vec::new(),
                actions: Default::default(),
                network_failure,
                network_waiting,
                outcome_waiting,
                trigger_movie_waiting,
            };
        };
        self.finish_master_frame(frame, frame_committed, inputs, frame_clock)
    }

    /// Finish the same frame after the single commit/pending-delete tail.
    fn finish_master_frame(
        &mut self,
        frame: FrameCompletion,
        frame_committed: bool,
        inputs: &mut FrameInputs<'_>,
        mut frame_clock: Option<crate::sim::frame_profile::FrameClock>,
    ) -> MasterFrameOutput {
        let FrameInputs {
            rules,
            overlay_registry,
            ..
        } = *inputs;
        let FrameCompletion {
            commands,
            execute_tick: _,
            executed_commands,
            mut spawned_entities,
            mut destroyed_structure,
            mut ownership_changed,
            mut bridge_state_changed,
        } = frame;
        macro_rules! profile_phase {
            ($phase:ident) => {
                if let Some(clock) = frame_clock.as_mut() {
                    clock.stamp(crate::sim::frame_profile::phase::$phase);
                }
            };
        }
        spawned_entities |= std::mem::take(&mut self.mission_spawned_entities);
        bridge_state_changed |= self
            .trigger_effects
            .iter()
            .any(|effect| matches!(effect, TriggerEffect::BridgeStateChanged));
        // What the frame's owners asked of navigation, also reported in the
        // tick's result.
        let navigation = self.navigation_requests.take();
        bridge_state_changed |= navigation.bridges;
        destroyed_structure |= navigation.structures;
        self.frame_overlay_updates = finalize_frame_overlays_and_navigation(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.frame_overlay_removals,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            rules,
            overlay_registry,
            navigation.land,
            bridge_state_changed,
            destroyed_structure || spawned_entities,
        );
        profile_phase!(OVERLAYS);
        #[cfg(debug_assertions)]
        self.substrate
            .object_stores(
                &self.terrain_objects,
                &self.projectiles,
                &self.waves,
                self.map.smudge_grid.as_ref(),
            )
            .debug_assert_membership();
        #[cfg(debug_assertions)]
        debug_assert_lifecycle_consistent(&self.substrate, self.map.resolved_terrain.as_ref());
        #[cfg(debug_assertions)]
        debug_assert_factory_invariants(&self.production, self.session.tick());
        profile_phase!(DEBUG_ASSERTS);

        // Living sprite animation state belongs to the committed simulation
        // frame. Keep it inside the authoritative frame transaction so hashed
        // side effects and every snapshot observe the same state. Dying
        // animation advancement remains in the live-object scheduler, which
        // owns the single pending-delete drain above.
        if frame_committed {
            let game_options = *self.session.game_options();
            let binary_frame = self.session.binary_frame();
            animation::tick_non_dying_animations(
                &mut self.substrate.entities,
                rules,
                &game_options,
                &self.interner,
                binary_frame,
            );
        }
        #[cfg(any(test, feature = "test-support"))]
        building_anim::finalize(&mut self.bale_events, &mut self.bunker_wall_events);
        profile_phase!(ANIMS);
        #[cfg(debug_assertions)]
        self.substrate
            .object_stores(
                &self.terrain_objects,
                &self.projectiles,
                &self.waves,
                self.map.smudge_grid.as_ref(),
            )
            .debug_assert_membership();
        #[cfg(debug_assertions)]
        debug_assert_lifecycle_consistent(&self.substrate, self.map.resolved_terrain.as_ref());
        profile_phase!(DEBUG_ASSERTS);
        // Native GameExit mode-0 victory/defeat branches skip both
        // ScoreDialog__FillEntries `0x5C9700` and `ScoreDialog__Run `0x5C9720`.
        // Keep their survivor bonus and Scenario RNG draws out of campaigns;
        // Campaign's standalone result dialog reads its own House statistics.
        let terminal_score_finalized = !self.session.uses_campaign_world()
            && natural_outcome_exit_ready(&self.session)
            && Self::finalize_terminal_score_snapshot(
                &self.session,
                &mut self.scenario_rng,
                &mut self.terminal_score_snapshot,
                &self.houses,
            );
        profile_phase!(SCORE);
        // A frame that ends the match hashes whatever its tick: the replay
        // log records it as its last frame.
        let state_hash = (!frame_committed
            || self
                .state_hash_interval
                .is_some_and(|frames| self.session.tick().is_multiple_of(frames.get())))
        .then(|| self.recording_hash());
        let actions = self.take_frame_actions();
        profile_phase!(HASH);
        if let Some(clock) = frame_clock {
            let particles = clock.particles();
            let (phases, total) = clock.finish();
            self.frame_profile
                .record_with_particles(phases, total, particles);
        }
        // Resuming a suspended frame can transfer ownership in its remaining tail.
        ownership_changed |= std::mem::take(&mut self.ownership_changed_since_output);
        MasterFrameOutput {
            network_failure: None,
            network_waiting: false,
            outcome_waiting: false,
            trigger_movie_waiting: false,
            admitted_commands: commands,
            actions,
            tick: TickResult {
                tick: self.session.tick(),
                frame_committed,
                executed_commands,
                state_hash,
                terminal_score_finalized,
                spawned_entities,
                destroyed_structure,
                ownership_changed,
                bridge_state_changed,
            },
        }
    }
}
