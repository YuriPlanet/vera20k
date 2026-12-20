//! Production-route owner for the hidden tactical radar checkpoint.
//!
//! The session enters through accepted fixed-Battle startup, schedules only
//! ordinary commands, advances exactly one production step per pump, observes
//! the real renderer, and publishes one transactional final readback. It does
//! not focus the window, inject desktop input, or grant simulation state.

use crate::app::frontend::shell_art::ShellArt;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::util::time::{Duration, Instant};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::diagnostics::state::{DebugOverlay, DebugOverlays};
use crate::app::diagnostics::tactical_capture::evidence::{
    ArtifactEvidence, BitmapFontEvidence, BitmapFontSourceEvidence, FinalFingerprint,
    GraphicsEvidence, SidebarRenderEvidence, SidebarSourceEvidence, build_evidence,
};
use crate::app::diagnostics::tactical_capture::host::{
    TacticalCaptureCommand, TacticalCaptureHost, TacticalCaptureReply, TacticalFrontendView,
    TacticalMatchMut, TacticalMatchView, presentation_frontend_view,
};
use crate::app::diagnostics::tactical_capture::manifest::{
    FrameArtifact, TacticalCaptureManifest, publish_complete, publish_failure,
};
use crate::app::diagnostics::tactical_capture::placement::first_valid_placement;
use crate::app::diagnostics::tactical_capture::profile::{
    CONTRACT_SCHEMA, EMBEDDED_CONTRACT, TacticalCaptureProfile, sha256_file,
};
use crate::app::diagnostics::tactical_capture::request::TacticalCaptureRequest;
use crate::app::diagnostics::tactical_capture::script::{
    BuildOptionObservation, DeploymentContract, ProductionQueueObservation,
    ProductionTargetContract, StageBudget, StructureRole, TacticalAction,
    TacticalEntityObservation, TacticalExpectedLedger, TacticalObservation, TacticalScript,
    TacticalScriptConfig, TacticalScriptStage, TacticalStageBudgets,
};
use crate::app::match_bootstrap::{MatchSeedClock, MatchSeedSource, StartupSessionClassification};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::render::GameRenderOutput;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::types::{CursorId, SIM_TICK_MS};
use crate::render::sidebar_chrome::SidebarTheme;
use crate::sim::command::Command;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::production;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarPart;

#[path = "map_observation.rs"]
mod map_observation;
pub(crate) use map_observation::MapCaptureProfile;
use map_observation::MapObservation;

enum CaptureController {
    Radar(Option<Box<TacticalScript>>),
    Map(Box<MapObservation>),
}

impl CaptureController {
    fn script(&self) -> Option<&TacticalScript> {
        match self {
            Self::Radar(script) => script.as_deref(),
            Self::Map(_) => None,
        }
    }
    fn script_mut(&mut self) -> Option<&mut TacticalScript> {
        match self {
            Self::Radar(script) => script.as_deref_mut(),
            Self::Map(_) => None,
        }
    }
    fn initialized(&self) -> bool {
        match self {
            Self::Radar(script) => script.is_some(),
            Self::Map(map) => map.initial.is_some(),
        }
    }
}

const PRODUCTION_PROGRESS_INTERVALS: u64 = 53;
const CAPTURE_PUMP_INTERVAL: Duration = Duration::from_millis(1);

#[derive(Debug, Clone)]
struct RuntimeInputs {
    config: ArtifactEvidence,
    executable: ArtifactEvidence,
    archive: ArtifactEvidence,
    font_archive: ArtifactEvidence,
}

#[derive(Debug, Clone, Copy)]
struct ControlledSeedClock(u32);

impl MatchSeedClock for ControlledSeedClock {
    fn low_u32(&mut self) -> u32 {
        self.0
    }

    fn source(&self) -> MatchSeedSource {
        MatchSeedSource::Controlled
    }

    fn seed_authority_certifying(&self) -> bool {
        true
    }
}

/// Hidden tactical capture state retained across winit pumps.
pub struct TacticalCaptureSession {
    request: TacticalCaptureRequest,
    started_at: Instant,
    post_l0_started_at: Option<Instant>,
    inputs: Option<RuntimeInputs>,
    map_source_evidence: Option<Value>,
    startup_evidence: Option<Value>,
    controller: CaptureController,
    preparing_random_map: bool,
    exact_step_receipts: Vec<crate::app::match_runtime::sim_tick::ExactStepReceipt>,
    last_render_ready: bool,
    last_render_evidence: Option<Value>,
    capture_requested: bool,
    readback_started: bool,
    fingerprint_before_readback: Option<Value>,
    render_frames: u64,
    focus_violations: u32,
    input_violations: u32,
    failure_stage: String,
    outcome: Option<std::result::Result<(), String>>,
}

impl TacticalCaptureSession {
    pub fn new(request: TacticalCaptureRequest) -> Self {
        let controller = if request.map_profile().is_some() {
            CaptureController::Map(Box::default())
        } else {
            CaptureController::Radar(None)
        };
        Self {
            request,
            started_at: Instant::now(),
            post_l0_started_at: None,
            inputs: None,
            map_source_evidence: None,
            startup_evidence: None,
            controller,
            preparing_random_map: false,
            exact_step_receipts: Vec::new(),
            last_render_ready: false,
            last_render_evidence: None,
            capture_requested: false,
            readback_started: false,
            fingerprint_before_readback: None,
            render_frames: 0,
            focus_violations: 0,
            input_violations: 0,
            failure_stage: "initialization".to_owned(),
            outcome: None,
        }
    }

    pub fn request(&self) -> &TacticalCaptureRequest {
        &self.request
    }

    /// Seal process inputs, verify hidden/no-input launch facts, and enter the
    /// ordinary accepted fixed-Battle loading path with a controlled seed.
    pub fn prepare_state(&mut self, host: &mut impl TacticalCaptureHost) -> Result<()> {
        self.failure_stage = "preflight".to_owned();
        self.request.validate_runtime_environment()?;
        {
            let owners = host.owners();
            ensure!(
                owners.platform.window.is_visible() == Some(false),
                "tactical capture window is not observably hidden"
            );
            ensure!(
                !owners.platform.window.has_focus(),
                "tactical capture window unexpectedly owns focus"
            );
        }

        if self.request.map_profile().is_some() {
            {
                let mut owners = host.owners_mut();
                self.prepare_map_observation(
                    owners.platform,
                    owners.config,
                    owners.renderer,
                    owners.diag,
                    &mut owners.match_state,
                    owners.settings,
                )?;
            }
            let launch = self.request.launch_session();
            if let Some(seed_name) = launch
                .selected_map_file
                .as_deref()
                .filter(|name| crate::map::rmg::is_seed_selection(name))
            {
                // The normal setup accept writes the canonical seed record and
                // owns the unique start-staging token. Drive that owner before
                // launch regeneration; never reconstruct starts from map cells.
                ensure!(
                    seed_name == crate::map::skirmish_scenarios::RANDMAP_SED,
                    "generated capture requires the normal accepted RandMap.Sed record"
                );
                let owners = host.owners_mut();
                let path = crate::map::source::random_map_dir(
                    &owners.config.game_config().unwrap().paths.ra2_dir,
                )
                .join(seed_name);
                let bytes = std::fs::read(&path).context("read capture setup seed")?;
                let ini = crate::rules::ini_parser::IniFile::from_bytes(&bytes)
                    .context("parse capture setup seed")?;
                let ares = owners.process_assets.reads_ares_way();
                let mut options = crate::map::rmg::RmgOptions::default();
                options.apply_sed(&ini, ares);
                options.normalize();
                let mut modal = crate::ui::skirmish_shell::RandomMapSetupModalState::open(
                    options.clone(),
                    None,
                    false,
                );
                modal.ares = ares;
                modal.begin_generate();
                owners
                    .skirmish_shell_state
                    .set_random_map_setup_modal(Some(modal));
                ensure!(
                    crate::app::shell_random_map::start_random_map_generation(
                        owners.chrome,
                        owners.skirmish_shell_state,
                        owners.skirmish_aux,
                        owners.multiplayer_shell_runtime,
                        owners.maps,
                        owners.match_state.session,
                        owners.match_state.sim_runtime,
                        owners.process_assets,
                        owners.random,
                        &options,
                        false
                    ),
                    "cannot start normal random-map setup generation"
                );
                self.preparing_random_map = true;
                self.failure_stage = "random-map-setup".to_owned();
                return Ok(());
            }
            self.begin_accepted_loading(host)?;
            self.failure_stage = "loading".to_owned();
            return Ok(());
        }
        let profile = self.request.profile()?;
        {
            let owners = host.owners_mut();
            profile.check_roster_mode(owners.maps.modes())?;
            let capture = &profile.capture;
            ensure!(
                owners.renderer.gpu.config().width == capture.output_width
                    && owners.renderer.gpu.config().height == capture.output_height,
                "tactical surface is {}x{}, expected {}x{}",
                owners.renderer.gpu.config().width,
                owners.renderer.gpu.config().height,
                capture.output_width,
                capture.output_height
            );
            ensure!(
                capture
                    .surface_formats
                    .contains(&format!("{:?}", owners.renderer.gpu.config().format)),
                "tactical surface format {:?} is outside the sealed profile",
                owners.renderer.gpu.config().format
            );
            ensure!(
                owners
                    .renderer
                    .gpu
                    .config()
                    .usage
                    .contains(wgpu::TextureUsages::COPY_SRC),
                "tactical swapchain lacks COPY_SRC readback usage"
            );
            ensure!(
                owners.match_state.configured_input_delay_ticks
                    == u64::from(profile.launch.input_delay_ticks),
                "configured input delay differs from sealed launch"
            );

            let config = owners
                .config
                .game_config()
                .context("tactical capture requires a loaded VERA.INI")?;
            ensure!(
                config.graphics.extra_animations == capture.extra_animations,
                "live graphics toggles differ from the sealed tactical profile"
            );
            // Sealed profiles record `upscale = false`; captures never zoom.
            ensure!(
                owners.renderer.upscale_pass.is_none(),
                "tactical capture forbids the zoom pass"
            );
            ensure!(
                SIM_TICK_MS == capture.sim_tick_ms,
                "compiled simulation step {SIM_TICK_MS}ms differs from sealed {}ms",
                capture.sim_tick_ms
            );
            let cwd = std::env::current_dir().context("read tactical child working directory")?;
            ensure!(
                cwd.is_absolute(),
                "tactical child working directory is not absolute"
            );
            let config_path = cwd.join("VERA.INI");
            let executable_path =
                std::env::current_exe().context("resolve tactical child executable")?;
            let archive_path = config.paths.ra2_dir.join(&profile.fixture.archive_name);
            let font = &profile.pixel_inputs.bitmap_font;
            let font_archive_path = config.paths.ra2_dir.join(&font.archive_name);

            let config_identity = artifact(&config_path, "VERA.INI")?;
            let executable_identity = artifact(&executable_path, "tactical executable")?;
            let archive_identity = artifact(&archive_path, "retail tactical archive")?;
            let font_archive_identity =
                artifact(&font_archive_path, "tactical bitmap font archive")?;
            require_identity(
                &archive_identity,
                profile.fixture.archive_byte_length,
                "retail archive",
            )?;
            require_identity(
                &font_archive_identity,
                font.archive_byte_length,
                "bitmap font archive",
            )?;
            reject_loose_shadow(&cwd.join(&profile.fixture.logical_map_name))?;
            reject_loose_shadow(&config.paths.ra2_dir.join(&profile.fixture.logical_map_name))?;

            reject_loose_shadow(&cwd.join(&font.logical_name))?;
            reject_loose_shadow(&config.paths.ra2_dir.join(&font.logical_name))?;

            self.inputs = Some(RuntimeInputs {
                config: config_identity,
                executable: executable_identity,
                archive: archive_identity,
                font_archive: font_archive_identity,
            });
            owners.match_state.input.set_cursor_position(
                capture.post_load_cursor.x as f32,
                capture.post_load_cursor.y as f32,
            );
            let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            owners.platform.frame_pacer.reanchor(now_ms);
        }
        self.begin_accepted_loading(host)?;
        self.failure_stage = "loading".to_owned();
        Ok(())
    }

    fn begin_accepted_loading(&mut self, host: &mut impl TacticalCaptureHost) -> Result<()> {
        let launch = self.request.launch_session();
        let accepted = match crate::app::match_bootstrap::classify_startup_session(&launch) {
            StartupSessionClassification::AcceptedExplicitFixedBattle(accepted) => *accepted,
            StartupSessionClassification::UnverifiedLegacy(reason) => {
                bail!("sealed tactical launch was not accepted: {reason:?}")
            }
        };
        let (startup, accepted_random_map) = {
            let owners = host.owners_mut();
            crate::app::frontend::skirmish_session::prepare_external_skirmish_countries(
                owners.process_assets,
                &launch,
            );
            let correlation = owners
                .match_state
                .session
                .next_match_correlation()
                .context("allocate tactical match correlation")?;
            let mut clock = ControlledSeedClock(self.request.seed());
            let startup = crate::app::match_bootstrap::prepare_match_startup(
                correlation,
                accepted,
                &mut clock,
            );
            ensure!(
                startup.seed.value == self.request.seed()
                    && startup.seed.source == MatchSeedSource::Controlled
                    && startup.seed.seed_authority_certifying,
                "controlled tactical seed did not survive startup preparation"
            );
            self.startup_evidence = Some(json!({
                "correlation": correlation.get(),
                "seed": startup.seed.value,
                "seed_source": "Controlled",
                "seed_authority_certifying": startup.seed.seed_authority_certifying,
                "classification": "AcceptedExplicitFixedBattle",
            }));

            owners
                .chrome
                .set_shell_route(crate::app::shell_route::ShellRoute::MainMenu);
            owners.chrome.set_first_paint_slide(None);
            owners.shell_art.clear_map_preview();
            let accepted_random_map = owners
                .skirmish_aux
                .random_map_retention_mut()
                .take_acceptance_for_loading(launch.selected_map_file.as_deref());
            (startup, accepted_random_map)
        };
        let reply = host.dispatch(TacticalCaptureCommand::BeginAcceptedSkirmishLoading {
            startup: Box::new(startup),
            accepted_random_map: accepted_random_map.map(Box::new),
        })?;
        ensure!(
            matches!(reply, TacticalCaptureReply::Done),
            "unexpected reply for tactical loading start"
        );
        host.owners_mut().match_state.input.set_zoom_immediate(1.0);
        Ok(())
    }

    /// Record and reject any attempt by the hidden capture window to gain focus.
    pub fn record_focus_violation(&mut self) {
        self.focus_violations = self.focus_violations.saturating_add(1);
        self.fail("hidden tactical capture window gained focus");
    }

    /// Record and reject all keyboard, pointer, gesture, IME, and touch input.
    pub fn record_input_violation(&mut self, kind: &str) {
        self.input_violations = self.input_violations.saturating_add(1);
        self.fail(format!("hidden tactical capture received {kind} input"));
    }

    /// Drive one condition-led script observation and, unless the script has
    /// frozen on capture, exactly one production simulation step.
    pub fn drive_before_render(&mut self, host: &mut impl TacticalCaptureHost) -> Result<()> {
        ensure!(
            self.outcome.is_none(),
            "tactical session drove after terminal outcome"
        );
        self.check_process_timeout()?;
        if host.owners().platform.window.has_focus() {
            self.record_focus_violation();
            bail!("hidden tactical capture window gained focus");
        }

        if self.preparing_random_map {
            let reply = host.dispatch(TacticalCaptureCommand::PollRandomMapGeneration)?;
            ensure!(
                matches!(reply, TacticalCaptureReply::Done),
                "unexpected reply for random-map poll"
            );
            {
                let owners = host.owners();
                if owners.skirmish_aux.random_map_generation().is_some() {
                    return Ok(());
                }
                ensure!(
                    matches!(
                        owners
                            .skirmish_shell_state
                            .random_map_setup_modal()
                            .as_ref()
                            .map(|modal| modal.accept()),
                        Some(crate::ui::skirmish_shell::AcceptOutcome::Commit(_))
                    ),
                    "random-map setup did not produce an accepted candidate"
                );
            }
            let reply = host.dispatch(TacticalCaptureCommand::AcceptRandomMapSetup)?;
            ensure!(
                matches!(reply, TacticalCaptureReply::Done),
                "unexpected reply for random-map accept"
            );
            self.preparing_random_map = false;
            self.begin_accepted_loading(host)?;
            self.failure_stage = "loading".to_owned();
            return Ok(());
        }

        {
            let owners = host.owners();
            match owners.frontend.chrome.screen() {
                GameScreen::Loading => return Ok(()),
                GameScreen::InGame => {}
                GameScreen::MissionResult { title, detail } => bail!("{title}: {detail}"),
                _ if !self.controller.initialized() => {
                    bail!("tactical startup left Loading before accepted InGame installation")
                }
                _ => bail!("tactical match left InGame before capture completion"),
            }
        }

        if self.request.map_profile().is_some() {
            return self.drive_map_observation(host);
        }
        if !self.controller.initialized() {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            );
            self.initialize_script_at_rust_l0(
                &owners.frontend,
                &owners.match_state,
                rules,
                owners.process_assets,
            )?;
        }
        let observation = {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            );
            self.build_observation(
                &owners.frontend,
                &owners.match_state,
                rules,
                crate::app::shell_rules::active_overlays(
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                ),
                false,
            )?
        };
        let action = self
            .controller
            .script_mut()
            .context("tactical script missing after initialization")?
            .next_action(&observation);

        match action {
            Some(TacticalAction::DeployMcv {
                action_id,
                owner,
                entity_id,
                ..
            }) => {
                {
                    let mut owners = host.owners_mut();
                    self.schedule_action(
                        &mut owners.match_state,
                        action_id,
                        observation.tick,
                        &owner,
                        Command::DeployMcv { entity_id },
                    )?;
                }
                self.advance_exact_step(host)?;
            }
            Some(TacticalAction::QueueExactType {
                action_id,
                owner,
                type_id,
                ..
            }) => {
                {
                    let mut owners = host.owners_mut();
                    let type_ref = {
                        let sim = owners
                            .match_state
                            .sim_runtime
                            .write_sim(SimWrite::Debug)
                            .map(|rt| &mut rt.simulation)
                            .context("queue action requires live simulation")?;
                        sim.intern(&type_id)
                    };
                    self.schedule_action(
                        &mut owners.match_state,
                        action_id,
                        observation.tick,
                        &owner,
                        Command::QueueProduction { type_id: type_ref },
                    )?;
                }
                self.advance_exact_step(host)?;
            }
            Some(TacticalAction::PlaceExactType {
                action_id,
                owner,
                choice,
                ..
            }) => {
                {
                    let mut owners = host.owners_mut();
                    let type_ref = {
                        let sim = owners
                            .match_state
                            .sim_runtime
                            .write_sim(SimWrite::Debug)
                            .map(|rt| &mut rt.simulation)
                            .context("placement action requires live simulation")?;
                        sim.intern(&choice.type_id)
                    };
                    self.schedule_action(
                        &mut owners.match_state,
                        action_id,
                        observation.tick,
                        &owner,
                        Command::PlaceReadyBuilding {
                            type_id: type_ref,
                            rx: choice.cell.0,
                            ry: choice.cell.1,
                        },
                    )?;
                }
                self.advance_exact_step(host)?;
            }
            Some(TacticalAction::Capture) => {
                ensure!(
                    !self.capture_requested && !self.readback_started,
                    "tactical script requested more than one capture"
                );
                self.capture_requested = true;
                self.failure_stage = "final-render".to_owned();
            }
            Some(TacticalAction::Complete) => {
                bail!("tactical script completed before GPU readback")
            }
            Some(TacticalAction::Fail { failure }) => {
                bail!(
                    "tactical script failed at {:?} tick {}: {}",
                    failure.stage,
                    failure.tick,
                    failure.message
                )
            }
            None => {
                let stage = self.controller.script().expect("script exists").stage();
                if stage != TacticalScriptStage::CaptureRequested {
                    self.advance_exact_step(host)?;
                }
            }
        }
        Ok(())
    }

    fn schedule_action(
        &mut self,
        match_state: &mut TacticalMatchMut<'_>,
        action_id: u64,
        scheduled_tick: u64,
        owner: &str,
        command: Command,
    ) -> Result<()> {
        let execute_tick = match_state.try_schedule_command(owner, command);
        let script = self
            .controller
            .script_mut()
            .context("tactical script missing")?;
        match execute_tick {
            Some(execute_tick) => script
                .record_scheduled(action_id, scheduled_tick, execute_tick)
                .map_err(|failure| anyhow::anyhow!(failure.message)),
            None => {
                let failure = script.record_schedule_rejected(action_id, scheduled_tick);
                bail!("{}", failure.message)
            }
        }
    }

    fn advance_exact_step(&mut self, host: &mut impl TacticalCaptureHost) -> Result<()> {
        let receipt = match host
            .dispatch(TacticalCaptureCommand::AdvanceExactStep)
            .context("advance hidden tactical production step")?
        {
            TacticalCaptureReply::ExactStep(receipt) => receipt,
            _ => bail!("unexpected reply for tactical exact step"),
        };
        self.exact_step_receipts.push(receipt);
        Ok(())
    }

    fn initialize_script_at_rust_l0(
        &mut self,
        frontend: &TacticalFrontendView<'_>,
        match_state: &TacticalMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
    ) -> Result<()> {
        self.failure_stage = "rust-l0".to_owned();
        self.validate_rust_l0(frontend, match_state, rules, process_assets)?;
        let profile = self.request.profile()?;
        let sim = match_state
            .sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .context("Rust L0 requires live simulation")?;
        let rules = rules.context("Rust L0 requires live rules")?;
        let owner = &profile.launch.player_name;

        let deployers: Vec<_> = sim
            .entities()
            .iter_sorted()
            .filter(|&(id, entity)| {
                sim.entities().is_active(id)
                    && (sim.interner().resolve(entity.owner()) == owner
                        || sim.house_display_name(entity.owner()) == owner)
                    && sim
                        .interner()
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.deploys_into.is_some())
            })
            .collect();
        ensure!(
            deployers.len() == 1,
            "Rust L0 expected one local MCV deployer, observed {}",
            deployers.len()
        );
        let mcv = deployers[0].1;
        let mcv_type_id = sim.interner().resolve(mcv.type_ref()).to_owned();
        let mcv_rule = rules
            .object(&mcv_type_id)
            .context("local MCV has no merged rule")?;
        let yard_type_id = mcv_rule
            .deploys_into
            .clone()
            .context("local MCV lacks DeploysInto")?;
        let yard_rule = rules
            .object(&yard_type_id)
            .context("MCV DeploysInto target has no merged rule")?;

        let ledger = &profile.budgets.expected_ledger;
        // Offline commands are observed one frame after their raw issue stamp.
        let result_delay = 1;
        let power_rate = derive_rate(
            ledger.power_ready,
            ledger.yard_active,
            result_delay,
            "power",
        )?;
        let refinery_rate = derive_rate(
            ledger.refinery_ready,
            ledger.power_active,
            result_delay,
            "refinery",
        )?;
        let radar_rate = derive_rate(
            ledger.radar_ready,
            ledger.refinery_active,
            result_delay,
            "radar",
        )?;
        // The place command runs one frame after the ready observation; the
        // building then builds up for its type's Buildup control, on a human
        // player's placement route.
        let construction_ticks = |type_id: &str| -> Result<u64> {
            let frames = crate::sim::building_construction::player_placement_frames_to_complete(
                rules.buildup_control(type_id),
                sim.session().game_options(),
            )
            .with_context(|| format!("{type_id} build-up never completes"))?;
            Ok(result_delay + u64::try_from(frames)?)
        };
        let stage = |index: usize| StageBudget {
            max_ticks: u64::from(profile.budgets.stages[index].tick_cap),
            max_wall_ms: u64::from(profile.budgets.stages[index].wall_seconds) * 1000,
        };
        let config = TacticalScriptConfig {
            owner: owner.clone(),
            deployment: DeploymentContract {
                mcv_type_id,
                yard_type_id,
                deploy_facing: yard_rule.deploy_facing,
            },
            power: ProductionTargetContract {
                role: StructureRole::Power,
                type_id: profile.capture.build_targets.power.clone(),
                expected_rate_frames: power_rate,
                expected_ready_tick: ledger.power_ready,
                expected_active_tick: ledger.power_active,
                construction_ticks: construction_ticks(&profile.capture.build_targets.power)?,
            },
            refinery: ProductionTargetContract {
                role: StructureRole::Refinery,
                type_id: profile.capture.build_targets.refinery.clone(),
                expected_rate_frames: refinery_rate,
                expected_ready_tick: ledger.refinery_ready,
                expected_active_tick: ledger.refinery_active,
                construction_ticks: construction_ticks(&profile.capture.build_targets.refinery)?,
            },
            radar: ProductionTargetContract {
                role: StructureRole::Radar,
                type_id: profile.capture.build_targets.radar.clone(),
                expected_rate_frames: radar_rate,
                expected_ready_tick: ledger.radar_ready,
                expected_active_tick: ledger.radar_active,
                construction_ticks: construction_ticks(&profile.capture.build_targets.radar)?,
            },
            refinery_harvester_type_id: profile
                .capture
                .build_targets
                .refinery_spawned_harvester
                .clone(),
            placement_radius: u16::try_from(profile.capture.placement_radius)
                .context("placement radius exceeds u16")?,
            warm_frames: u16::try_from(profile.capture.warm_frames)
                .context("warm-frame count exceeds u16")?,
            overall_tick_cap: u64::from(profile.budgets.overall_tick_cap),
            budgets: TacticalStageBudgets {
                deploy_yard: stage(0),
                power_production: stage(1),
                power_placement: stage(2),
                refinery_production: stage(3),
                refinery_placement: stage(4),
                radar_production: stage(5),
                radar_placement: stage(6),
                radar_opening: stage(7),
                stable_frames: stage(8),
            },
            expected: TacticalExpectedLedger {
                yard_active_tick: ledger.yard_active,
            },
        };
        self.controller = CaptureController::Radar(Some(Box::new(
            TacticalScript::new(config).context("build tactical script")?,
        )));
        self.post_l0_started_at = Some(Instant::now());
        self.failure_stage = "production-script".to_owned();
        Ok(())
    }

    fn validate_rust_l0(
        &mut self,
        frontend: &TacticalFrontendView<'_>,
        match_state: &TacticalMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
    ) -> Result<()> {
        let profile = self.request.profile()?;
        ensure!(
            *frontend.chrome.screen() == GameScreen::InGame,
            "Rust L0 is not InGame"
        );
        ensure!(
            match_state.local_player_owner() == Some(profile.launch.player_name.as_str()),
            "local owner differs from sealed tactical launch"
        );
        let startup = match_state
            .startup
            .startup()
            .context("accepted loaded startup is absent")?;
        let receipt = match_state
            .startup
            .receipt()
            .context("Rust L0 receipt is absent")?;
        ensure!(
            crate::app::match_bootstrap::accepted_tick_is_admitted(Some(startup), Some(receipt)),
            "loaded startup and Rust L0 receipt do not admit ticks"
        );
        ensure!(
            receipt.seed == profile.launch.seed
                && receipt.seed_source == MatchSeedSource::Controlled
                && receipt.seed_authority_certifying
                && receipt.tick == 0
                && receipt.total_sim_ms == 0
                && receipt.binary_frame == 0,
            "Rust L0 receipt differs from the controlled tick-zero contract"
        );
        ensure!(
            receipt.session.launch_session() == &self.request.launch_session(),
            "Rust L0 launch session differs from the sealed profile"
        );

        let sim = match_state
            .sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .context("Rust L0 simulation is absent")?;
        ensure!(
            sim.session().tick() == 0
                && sim.session().total_sim_ms() == 0
                && sim.session().binary_frame() == 0
                && sim.session().seed() == u64::from(profile.launch.seed)
                && sim.input_delay_ticks() == u64::from(profile.launch.input_delay_ticks),
            "live simulation is not the sealed tick-zero session"
        );
        ensure!(
            sim.session()
                .map_name()
                .eq_ignore_ascii_case(&profile.fixture.logical_map_name)
                && sim
                    .session()
                    .theater()
                    .eq_ignore_ascii_case(&profile.fixture.theater)
                && sim.session().mp_start_waypoints().len()
                    == profile.fixture.start_waypoint_count as usize,
            "live map/session identity differs from the sealed fixture"
        );
        let bounds = sim
            .playfield_bounds()
            .context("Rust L0 playfield bounds are absent")?;
        ensure!(
            bounds.base == profile.fixture.map_size.width as i32
                && bounds.off_104 == profile.fixture.local_size.width as i32
                && bounds.off_108 == profile.fixture.local_size.height as i32,
            "live raw map/playfield bounds differ from the sealed fixture"
        );
        validate_game_options(sim, &self.request.launch_session())?;
        validate_houses_and_slots(sim, profile, rules.context("loaded Rules missing")?)?;

        validate_loaded_resources(match_state, rules, process_assets)?;
        ensure!(
            match_state
                .match_presentation
                .atlases()
                .software_cursor()
                .and_then(|cursor| cursor.get(CursorId::Default))
                .is_some(),
            "Rust L0 lacks the Default software cursor sequence"
        );
        ensure!(
            match_state.input.cursor_x() == profile.capture.post_load_cursor.x as f32
                && match_state.input.cursor_y() == profile.capture.post_load_cursor.y as f32,
            "post-load cursor differs from the sealed neutral point: ({}, {})",
            match_state.input.cursor_x(),
            match_state.input.cursor_y()
        );

        let loaded = match_state
            .map_source
            .context("loaded map source evidence is absent")?;
        let (logical_name, source_archive, entry_id, payload_len, payload_sha256) = match loaded {
            crate::map::source::LoadedMapSource::Mix {
                logical_name,
                source_archive,
                entry_id,
                payload_len,
                source_sha256,
            } => (
                logical_name,
                source_archive,
                *entry_id as u32,
                *payload_len,
                source_sha256,
            ),
            other => bail!("tactical fixture was not loaded from MIX: {other:?}"),
        };
        ensure!(
            logical_name.eq_ignore_ascii_case(&profile.fixture.logical_map_name)
                && source_archive.eq_ignore_ascii_case(&profile.fixture.archive_name)
                && entry_id == profile.fixture.mix_entry_id
                && payload_len as u64 == profile.fixture.entry_payload_byte_length,
            "loaded map source differs from sealed MIX provenance"
        );
        self.map_source_evidence = Some(json!({
            "archive_name": profile.fixture.archive_name,
            "logical_map_name": profile.fixture.logical_map_name,
            "mix_entry_id": profile.fixture.mix_entry_id,
            "payload_byte_length": profile.fixture.entry_payload_byte_length,
            "payload_sha256": payload_sha256,
            "entry_digest_authority": profile.fixture.entry_digest_authority,
            "loose_shadow_rejected": true,
            "loaded_source": loaded,
        }));
        Ok(())
    }

    fn build_observation(
        &self,
        frontend: &TacticalFrontendView<'_>,
        match_state: &TacticalMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        capture_complete: bool,
    ) -> Result<TacticalObservation> {
        let profile = self.request.profile()?;
        let owner = profile.launch.player_name.clone();
        let sim = match_state
            .sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .context("tactical observation requires live simulation")?;
        let rules = rules.context("tactical observation requires live rules")?;
        let entities = sim
            .entities()
            .iter_with_hot()
            .map(|(id, entity, hot)| {
                let status = hot.status();
                TacticalEntityObservation {
                    stable_id: id,
                    owner: sim.house_display_name(entity.owner()).to_owned(),
                    type_id: sim.interner().resolve(entity.type_ref()).to_owned(),
                    cell: (entity.position.rx(), entity.position.ry()),
                    facing: sim
                        .entities()
                        .body_facing_byte(id, sim.session().binary_frame())
                        .unwrap_or(0),
                    active: status.is_active(),
                    dying: status.is_dying(),
                    building_up: entity.building_up(hot.mission()),
                }
            })
            .collect();
        let build_options = production::build_options_for_owner(sim, rules, &owner)
            .into_iter()
            .map(|option| BuildOptionObservation {
                type_id: sim.interner().resolve(option.type_id).to_owned(),
                enabled: option.enabled,
            })
            .collect();
        let owner_id = sim.interner().get(&owner).unwrap_or_default();
        let mut queued_production = Vec::new();
        for factory in sim.production().factories().iter_insertion_ordered() {
            if factory.owner() != owner_id {
                continue;
            }
            // A completed building remains attached to its factory until
            // placement. It belongs to ready_buildings, not the in-flight list.
            if let Some(object) = factory.object()
                && factory.progress() < crate::sim::production::PRODUCTION_STEPS
            {
                queued_production.push(ProductionQueueObservation {
                    type_id: sim.interner().resolve(object.type_id).to_owned(),
                    resolved_rate_frames: factory.step_rate_frames(),
                });
            }
            for queued in factory.queue() {
                queued_production.push(ProductionQueueObservation {
                    type_id: sim.interner().resolve(queued.type_id).to_owned(),
                    resolved_rate_frames: 0,
                });
            }
        }
        let ready_buildings: Vec<String> =
            production::ready_buildings_for_owner(sim.interner(), sim.production(), rules, &owner)
                .iter()
                .map(|ready| sim.interner().resolve(ready.type_id).to_owned())
                .collect();
        let placement_choice = self
            .controller
            .script()
            .and_then(|script| script.structure_bindings().yard.as_ref())
            .and_then(|yard| {
                ready_buildings.first().map(|ready| {
                    let path_grid = sim
                        .path_grid()
                        .context("ready building lacks production PathGrid")?;
                    first_valid_placement(
                        sim,
                        rules,
                        &owner,
                        ready,
                        yard.stable_id,
                        yard.cell,
                        u16::try_from(profile.capture.placement_radius)
                            .context("placement radius exceeds u16")?,
                        path_grid,
                        overlay_registry,
                    )
                    .map_err(anyhow::Error::from)
                })
            })
            .transpose()?;
        let (power_output, power_drain) = production::power_balance_for_owner(sim, rules, &owner);
        let power_state = sim.power_states().get(&owner_id);
        let power_authority_sufficient = power_output >= power_drain
            && power_state.is_some_and(|power| {
                !power.is_low_power() && power.blackout_remaining(sim.session().binary_frame()) == 0
            });
        let radar_authority_active = crate::sim::radar::has_radar_for_owner(sim, rules, &owner);
        let radar_online = match_state
            .match_presentation
            .radar()
            .radar_anim()
            .is_some_and(|radar| radar.is_minimap_visible());
        let match_ended = sim
            .houses()
            .get(&owner_id)
            .is_some_and(|house| house.is_defeated() || house.has_won() || house.has_lost());
        let wall_elapsed_ms = self
            .post_l0_started_at
            .unwrap_or(self.started_at)
            .elapsed()
            .as_millis()
            .try_into()
            .unwrap_or(u64::MAX);

        Ok(TacticalObservation {
            tick: sim.session().tick(),
            total_sim_ms: sim.session().total_sim_ms(),
            binary_frame: sim.session().binary_frame(),
            wall_elapsed_ms,
            accepted_rust_l0: crate::app::match_bootstrap::accepted_tick_is_admitted(
                match_state.startup.startup(),
                match_state.startup.receipt(),
            ),
            in_game: *frontend.chrome.screen() == GameScreen::InGame,
            local_owner: owner.clone(),
            match_ended,
            entities,
            build_options,
            queued_production,
            ready_buildings,
            placement_choice,
            power_authority_sufficient,
            radar_authority_active,
            radar_online,
            readiness_complete: self.last_render_ready,
            capture_complete,
        })
    }

    /// Observe the completed production game render and arm one readback
    /// only when the full player-visible tuple is true.
    pub fn observe_after_render(
        &mut self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        shell_art: &ShellArt,
        frontend: &TacticalFrontendView<'_>,
        match_state: &mut TacticalMatchMut<'_>,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        settings: &RetailOptionsProfile,
        output: &GameRenderOutput,
    ) -> Result<bool> {
        self.render_frames = self.render_frames.saturating_add(1);
        if self.request.map_profile().is_some() {
            let match_view = match_state.as_view();
            self.observe_map_draw(diag, &match_view, &renderer.gpu, output)?;
        }
        if !self.controller.initialized() {
            return Ok(false);
        }
        ensure!(
            *frontend.chrome.screen() == GameScreen::InGame,
            "tactical render observation is not InGame"
        );
        let (ready, render_evidence) = if self.request.map_profile().is_some() {
            self.map_render_readiness(
                platform,
                config,
                renderer,
                diag,
                shell_art,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                settings,
                output,
            )?
        } else {
            let match_view = match_state.as_view();
            self.render_readiness(
                platform,
                config,
                renderer,
                &diag.overlays,
                shell_art,
                frontend,
                &match_view,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_view.sim_runtime.rules(),
                ),
                crate::app::shell_rules::active_overlays(
                    shell_rules,
                    match_view.sim_runtime.rules(),
                ),
                settings,
                output,
            )?
        };
        self.last_render_ready = ready;
        self.last_render_evidence = Some(render_evidence);

        if self.capture_requested {
            ensure!(ready, "final tactical render readiness tuple is incomplete");
            ensure!(
                !self.readback_started,
                "tactical readback was already armed"
            );
            let match_view = match_state.as_view();
            self.fingerprint_before_readback = Some(self.build_fingerprint(
                platform,
                config,
                renderer,
                frontend,
                &match_view,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_view.sim_runtime.rules(),
                ),
                crate::app::shell_rules::active_overlays(
                    shell_rules,
                    match_view.sim_runtime.rules(),
                ),
                settings,
            )?);
            self.readback_started = true;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn render_readiness(
        &self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        overlays: &DebugOverlays,
        shell_art: &ShellArt,
        frontend: &TacticalFrontendView<'_>,
        match_state: &TacticalMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        settings: &RetailOptionsProfile,
        output: &GameRenderOutput,
    ) -> Result<(bool, Value)> {
        let profile = self.request.profile()?;
        // The profile seals the original sidebar geometry, which a layout
        // file in the game folder or a mod MIX would move.
        ensure!(
            match_state
                .match_presentation
                .sidebar()
                .match_layouts()
                .is_original(),
            "tactical capture requires the original interface: remove {} from the game files",
            crate::ui::match_layout::FILE_NAME
        );
        let sim = match_state
            .sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .context("render readiness requires live simulation")?;
        let owner = &profile.launch.player_name;
        let owner_id = sim.interner().get(owner).unwrap_or_default();
        let expected_theme = match profile.launch.local.country {
            crate::app::diagnostics::tactical_capture::profile::TacticalCountry::Russia => {
                SidebarTheme::Soviet
            }
            crate::app::diagnostics::tactical_capture::profile::TacticalCountry::Yuri => {
                SidebarTheme::Yuri
            }
        };
        let actual_theme = crate::app::presentation::sidebar_render::current_sidebar_theme(
            match_state.presentation_view(),
            rules,
        );
        let radar_phase_online = match_state
            .match_presentation
            .radar()
            .radar_anim()
            .is_some_and(|radar| radar.is_minimap_visible());
        let radar_source = match_state
            .match_presentation
            .radar()
            .radar_animation_source()
            .context("radar animation lacks construction provenance")?;
        let source_evidence = SidebarSourceEvidence::from_identity(radar_source);
        let aperture = crate::app::presentation::sidebar_render::active_minimap_screen_rect(
            platform,
            renderer,
            frontend.chrome.screen(),
            match_state.sim_runtime,
            match_state.match_presentation,
            rules,
            settings,
        );
        let insets = match_state
            .match_presentation
            .radar()
            .radar_content_insets()
            .context("radar content insets are absent")?;
        let drawn_sidebar = output.drawn_sidebar_view(match_state.match_presentation);
        let render_evidence = SidebarRenderEvidence::from_render_output(
            output,
            drawn_sidebar,
            aperture,
            insets,
            [
                renderer.render_width(frontend.chrome.screen()),
                renderer.render_height(frontend.chrome.screen()),
            ],
        )?;
        let sidebar = drawn_sidebar.context("production render emitted no SidebarView")?;
        let spec = match_state.match_presentation.sidebar_layout_spec();
        let top_of = |part: SidebarPart| sidebar.layout.origin(spec, part)[1];
        let panel_contains_aperture = aperture.x >= sidebar.panel_rect.x
            && aperture.y >= 0.0
            && aperture.x + aperture.w <= sidebar.panel_rect.x + sidebar.panel_rect.w
            && aperture.y + aperture.h <= renderer.render_height(frontend.chrome.screen()) as f32;
        let cursor_id = match_state
            .current_cursor_feedback_kind(
                platform,
                config,
                renderer,
                frontend,
                rules,
                overlay_registry,
                settings,
                &match_state.cursor_targets(config, rules),
            )
            .and_then(crate::app::input::cursor::cursor_id_for_feedback)
            .unwrap_or(CursorId::Default);
        let cursor_ready = match_state
            .software_cursor_active(platform, renderer, shell_art, frontend, rules, settings)
            && cursor_id == CursorId::Default
            && match_state.input.cursor_x() == profile.capture.post_load_cursor.x as f32
            && match_state.input.cursor_y() == profile.capture.post_load_cursor.y as f32;
        let power = sim.power_states().get(&owner_id);
        let power_ready = power.is_some_and(|power| {
            power.total_output() >= power.total_drain()
                && !power.is_low_power()
                && power.blackout_remaining(sim.session().binary_frame()) == 0
        });
        let radar_authority =
            rules.is_some_and(|rules| crate::sim::radar::has_radar_for_owner(sim, rules, owner));
        let bound_structures_ready = self.bound_structures_ready(match_state.sim_runtime)?;
        let no_modal_or_debug = !match_state.paused()
            && !frontend.main_menu_dialog_open()
            && !overlays.shows(DebugOverlay::TerrainCosts)
            && !overlays.shows(DebugOverlay::CellGrid)
            && !overlays.shows(DebugOverlay::Heightmap)
            && match_state.input.targeting_mode().is_none()
            && match_state.input.building_placement_preview().is_none()
            && match_state.input.only_planning_keys_held()
            && !match_state.input.minimap_press_active()
            && !match_state
                .match_presentation
                .sidebar()
                .gadgets()
                .repair_mode_on
            && !match_state
                .match_presentation
                .sidebar()
                .gadgets()
                .sell_mode_on;
        let counts_ready = output.instance_counts.minimap > 0
            && output.instance_counts.viewport_rect > 0
            && output.instance_counts.radar_animation > 0;
        let sidebar_values_ready = sidebar.power_produced >= sidebar.power_drained
            && sidebar.credits
                == crate::app::presentation::sidebar_render::counter_credits(sim, owner);
        let font = renderer.bit_font.capture_observation();
        let expected_font = &profile.pixel_inputs.bitmap_font;
        let bitmap_font_ready = font
            .source_identity
            .is_some_and(|consumed| consumed.byte_length == expected_font.payload_byte_length)
            && font
                .atlas_dimensions
                .is_some_and(|extent| extent[0] > 0 && extent[1] > 0)
            && font.glyph_count > 0
            && font.cell_height == 17
            && font.bitmap_rows == 16
            && font.missing_glyph_present
            && font.darken_texture_present
            && output.instance_counts.sidebar_text > 0;
        let source_matches_owner = radar_source.requested_theme == expected_theme
            && radar_source.actual_theme == expected_theme
            && radar_source.atlas.atlas_theme == expected_theme;

        let ready = bound_structures_ready
            && power_ready
            && radar_authority
            && match_state.match_presentation.radar().has_radar()
            && radar_phase_online
            && actual_theme == expected_theme
            && source_matches_owner
            && drawn_sidebar.is_some()
            && panel_contains_aperture
            && counts_ready
            && sidebar_values_ready
            && cursor_ready
            && no_modal_or_debug
            && bitmap_font_ready
            && self.focus_violations == 0
            && self.input_violations == 0;
        Ok((
            ready,
            json!({
                "ready": ready,
                "theme": format!("{actual_theme:?}"),
                "expected_theme": format!("{expected_theme:?}"),
                "radar_phase": if radar_phase_online { "Online" } else { "NotOnline" },
                "radar_authority_active": radar_authority,
                "app_has_radar": match_state.match_presentation.radar().has_radar(),
                "power_ready": power_ready,
                "bound_structures_ready": bound_structures_ready,
                "cursor_id": format!("{cursor_id:?}"),
                "cursor": {"x": match_state.input.cursor_x(), "y": match_state.input.cursor_y()},
                "no_modal_or_debug": no_modal_or_debug,
                "panel_contains_aperture": panel_contains_aperture,
                "sidebar_values_ready": sidebar_values_ready,
                "bitmap_font_ready": bitmap_font_ready,
                "radar_animation_source": source_evidence,
                "production_render": render_evidence,
                "sidebar": {
                    "credits": sidebar.credits,
                    "power_produced": sidebar.power_produced,
                    "power_drained": sidebar.power_drained,
                    "low_power": sidebar.low_power,
                    "layout": {
                        "sidebar_x": sidebar.layout.sidebar_x,
                        "radar_y": top_of(SidebarPart::Radar),
                        "side1_y": top_of(SidebarPart::Middle),
                        "tabs_y": top_of(SidebarPart::Tabs),
                        "cameo_grid_top": sidebar.layout.cameo_grid_top,
                        "cameo_grid_bottom": sidebar.layout.cameo_grid_bottom,
                        "side3_y": sidebar.layout.side3_y,
                        "side2_tile_count": sidebar.layout.side2_tile_count,
                    }
                }
            }),
        ))
    }

    fn bound_structures_ready(&self, sim_runtime: &SimHost) -> Result<bool> {
        let script = self
            .controller
            .script()
            .context("tactical script missing")?;
        let sim = sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .context("structure readiness requires live simulation")?;
        let bindings = script.structure_bindings();
        let required = [
            bindings.yard.as_ref(),
            bindings.power.as_ref(),
            bindings.refinery.as_ref(),
            bindings.radar.as_ref(),
        ];
        if required.iter().any(|binding| binding.is_none()) {
            return Ok(false);
        }
        for binding in required.into_iter().flatten() {
            let Some((entity, hot)) = sim.entities().get_with_hot(binding.stable_id) else {
                return Ok(false);
            };
            let status = hot.status();
            if !status.is_active()
                || status.is_dying()
                || entity.building_up(hot.mission())
                || (sim.interner().resolve(entity.owner())
                    != self.request.profile()?.launch.player_name
                    && sim.house_display_name(entity.owner())
                        != self.request.profile()?.launch.player_name)
                || !sim
                    .interner()
                    .resolve(entity.type_ref())
                    .eq_ignore_ascii_case(&binding.type_id)
                || (entity.position.rx(), entity.position.ry()) != binding.cell
            {
                return Ok(false);
            }
        }
        if let Some(expected_harvester) = self
            .request
            .profile()?
            .capture
            .build_targets
            .refinery_spawned_harvester
            .as_deref()
        {
            let Some(observed) = script.harvester_observation() else {
                return Ok(false);
            };
            let Some((entity, status)) = sim.entities().get_with_status(observed.stable_id) else {
                return Ok(false);
            };
            if !status.is_active()
                || !sim
                    .interner()
                    .resolve(entity.type_ref())
                    .eq_ignore_ascii_case(expected_harvester)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn build_fingerprint(
        &self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        frontend: &TacticalFrontendView<'_>,
        match_state: &TacticalMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        settings: &RetailOptionsProfile,
    ) -> Result<Value> {
        if self.request.map_profile().is_some() {
            return self.map_fingerprint(match_state.sim_runtime);
        }
        let profile = self.request.profile()?;
        let owner = &profile.launch.player_name;
        let sim = match_state
            .sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .context("fingerprint requires live simulation")?;
        let owner_id = sim.interner().get(owner).unwrap_or_default();
        let house = sim
            .houses()
            .get(&owner_id)
            .context("fingerprint local house is absent")?;
        let power = sim
            .power_states()
            .get(&owner_id)
            .context("fingerprint local power state is absent")?;
        let script = self
            .controller
            .script()
            .context("fingerprint script is absent")?;
        let render = self
            .last_render_evidence
            .clone()
            .context("fingerprint render evidence is absent")?;
        let core = FinalFingerprint {
            simulation_tick: sim.session().tick(),
            total_simulation_ms: sim.session().total_sim_ms(),
            binary_frame: sim.session().binary_frame(),
            deterministic_state_hash: sim.state_hash(),
        };
        Ok(json!({
            "core": core,
            "wallet": {
                "credits": house.economy().credits(),
                "spent_credits": house.economy().spent_credits(),
                "score": house.economy().score(),
            },
            "power": {
                "output": power.total_output(),
                "drain": power.total_drain(),
                "is_low_power": power.is_low_power(),
                "blackout_remaining": power.blackout_remaining(sim.session().binary_frame()),
            },
            "radar": {
                "authority_active": rules.is_some_and(|rules| {
                    crate::sim::radar::has_radar_for_owner(sim, rules, owner)
                }),
                "app_has_radar": match_state.match_presentation.radar().has_radar(),
                "phase": match_state.match_presentation.radar().radar_anim().map(|radar| format!("{:?}", radar.phase())),
            },
            "script": {
                "stage": script.stage(),
                "commands": script.command_ledger(),
                "placements": script.placement_ledger(),
                "bindings": script.structure_bindings(),
                "harvester": script.harvester_observation(),
                "observed_ledger": script.observed_ledger(),
            },
            "render": render,
            "cursor": {
                "x": match_state.input.cursor_x(),
                "y": match_state.input.cursor_y(),
                "id": format!(
                    "{:?}",
                    match_state
                        .current_cursor_feedback_kind(
                            platform,
                            config,
                            renderer,
                            frontend,
                            rules,
                            overlay_registry,
                            settings,
                            &match_state.cursor_targets(config, rules),
                        )
                        .and_then(crate::app::input::cursor::cursor_id_for_feedback)
                        .unwrap_or(CursorId::Default)
                ),
            }
        }))
    }

    pub fn readback_timeout(&self) -> Result<Duration> {
        ensure!(
            self.readback_started,
            "tactical readback timeout requested before arming"
        );
        let timeout = Duration::from_secs(u64::from(self.request.child_timeout_seconds()));
        let remaining = timeout
            .checked_sub(self.started_at.elapsed())
            .context("tactical child timeout expired before GPU readback")?;
        ensure!(
            !remaining.is_zero(),
            "tactical child timeout expired before GPU readback"
        );
        Ok(remaining)
    }

    /// Revalidate the exact pre-encode fingerprint after present/readback, mark
    /// the script complete at the frozen capture tick, and publish atomically.
    pub fn complete_after_readback(
        &mut self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        frontend: &TacticalFrontendView<'_>,
        match_state: &TacticalMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        process_assets: &ProcessAssets,
        settings: &RetailOptionsProfile,
        surface_format: wgpu::TextureFormat,
        pixels: &[u8],
    ) -> Result<()> {
        self.failure_stage = "readback-publication".to_owned();
        ensure!(
            self.readback_started && self.capture_requested,
            "tactical readback completed before capture was armed"
        );
        ensure!(
            self.outcome.is_none(),
            "tactical outcome was already recorded"
        );
        let before = self
            .fingerprint_before_readback
            .as_ref()
            .context("pre-readback fingerprint is absent")?;
        let after = self.build_fingerprint(
            platform,
            config,
            renderer,
            frontend,
            match_state,
            rules,
            overlay_registry,
            settings,
        )?;
        ensure!(
            before == &after,
            "tactical state changed between encode and readback completion"
        );

        if self.request.map_profile().is_some() {
            self.publish_map_observation(
                platform,
                match_state.sim_runtime,
                surface_format,
                pixels,
            )?;
            self.outcome = Some(Ok(()));
            return Ok(());
        }
        let completed_observation =
            self.build_observation(frontend, match_state, rules, overlay_registry, true)?;
        let action = self
            .controller
            .script_mut()
            .context("tactical script is absent at readback completion")?
            .next_action(&completed_observation);
        ensure!(
            matches!(action, Some(TacticalAction::Complete)),
            "tactical script did not complete at readback: {action:?}"
        );

        let evidence = self.build_manifest_evidence(platform, renderer, process_assets)?;
        let frame = FrameArtifact::from_bgra(
            self.request.width(),
            self.request.height(),
            format!("{surface_format:?}"),
            pixels,
        )?;
        let manifest = TacticalCaptureManifest::complete(
            self.request.sealed_profile()?,
            self.request.sealed_contract(),
            frame,
            evidence,
        )?;
        publish_complete(self.request.output_dir(), &manifest, pixels)?;
        self.outcome = Some(Ok(()));
        Ok(())
    }

    fn bitmap_font_evidence(
        &self,
        process_assets: &ProcessAssets,
        bit_font: &crate::render::bit_font::BitFont,
    ) -> Result<BitmapFontEvidence> {
        let font = &self.request.profile()?.pixel_inputs.bitmap_font;
        let selected = process_assets
            .manager()
            .context("bitmap font evidence requires the production asset manager")?
            .resolve_ref(&font.logical_name)
            .context("GAME.FNT is absent from the production asset lookup")?;
        ensure!(
            selected.source_archive == font.source_archive
                && selected.entry_id == font.entry_id
                && selected.bytes.len() as u64 == font.payload_byte_length,
            "production GAME.FNT winner differs from the sealed bitmap source"
        );
        let payload_sha256 = super::profile::sha256_hex(selected.bytes);
        BitmapFontEvidence::from_observations(
            bit_font.capture_observation(),
            BitmapFontSourceEvidence {
                logical_name: font.logical_name.clone(),
                source_archive: selected.source_archive.to_owned(),
                entry_id: selected.entry_id,
                payload_byte_length: selected.bytes.len() as u64,
                payload_sha256,
            },
        )
    }

    fn build_manifest_evidence(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        process_assets: &ProcessAssets,
    ) -> Result<Value> {
        let inputs = self
            .inputs
            .as_ref()
            .context("manifest input identities are absent")?;
        let profile = self.request.profile()?;
        let bitmap_font = self.bitmap_font_evidence(process_assets, &renderer.bit_font)?;
        let graphics = GraphicsEvidence::from_observations(
            renderer.gpu.capture_adapter_observation(),
            platform.window.scale_factor(),
            format!("{:?}", renderer.gpu.config().format),
            [renderer.gpu.config().width, renderer.gpu.config().height],
            bitmap_font,
        )?;
        let script = self
            .controller
            .script()
            .context("manifest script is absent")?;
        ensure!(
            script.stage() == TacticalScriptStage::Complete,
            "manifest script is not complete"
        );
        let stable = json!({
            "inputs": {
                "config": inputs.config,
                "executable": inputs.executable,
                "archive": inputs.archive,
                "font_archive": inputs.font_archive,
            },
            "map_source": self.map_source_evidence,
            "lifecycle": {
                "window_hidden": platform.window.is_visible() == Some(false),
                "window_focused": platform.window.has_focus(),
                "focus_violations": self.focus_violations,
                "input_violations": self.input_violations,
            },
            "graphics": graphics,
            "contract": {
                "schema_version": CONTRACT_SCHEMA,
                "sha256": self.request.sealed_contract().sha256,
                "embedded_bytes_equal":
                    self.request.sealed_contract().bytes == EMBEDDED_CONTRACT.as_bytes(),
            },
            "profile": {
                "profile_id": profile.profile_id,
                "checkpoint": profile.checkpoint,
                "fixture_entry_sha256": profile.fixture.entry_payload_sha256,
            },
            "startup": self.startup_evidence,
            "production": {
                "exact_step_count": self.exact_step_receipts.len(),
                "first_exact_step": self.exact_step_receipts.first(),
                "last_exact_step": self.exact_step_receipts.last(),
                "command_ledger": script.command_ledger(),
                "placement_ledger": script.placement_ledger(),
                "structure_bindings": script.structure_bindings(),
                "harvester": script.harvester_observation(),
                "observed_ledger": script.observed_ledger(),
            },
            "render": self.last_render_evidence,
            "final_fingerprint": self.fingerprint_before_readback,
            "known_residuals": [
                "Native pixels and whole-game parity remain unverified."
            ],
        });
        let run = json!({
            "process_id": std::process::id(),
            "elapsed_ms": self.started_at.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
            "render_frames": self.render_frames,
            "exact_steps": self.exact_step_receipts.len(),
        });
        build_evidence(stable, run)
    }

    fn check_process_timeout(&self) -> Result<()> {
        let child_timeout = Duration::from_secs(u64::from(self.request.child_timeout_seconds()));
        ensure!(
            self.started_at.elapsed() <= child_timeout,
            "tactical child exceeded {} seconds",
            child_timeout.as_secs()
        );
        if let Some(post_l0) = self.post_l0_started_at {
            let post_l0_timeout =
                Duration::from_secs(u64::from(self.request.post_l0_timeout_seconds()));
            ensure!(
                post_l0.elapsed() <= post_l0_timeout,
                "tactical post-L0 loop exceeded {} seconds",
                post_l0_timeout.as_secs()
            );
        }
        Ok(())
    }

    pub fn is_finished(&self) -> bool {
        self.outcome.is_some()
    }

    pub fn next_wake_deadline(&self) -> Instant {
        Instant::now() + CAPTURE_PUMP_INTERVAL
    }

    pub fn fail(&mut self, error: impl std::fmt::Display) {
        if self.outcome.is_none() {
            self.outcome = Some(Err(error.to_string()));
        }
    }

    /// Return the terminal child outcome. A failed run still publishes a typed
    /// immutable FAILED manifest when no prior complete directory exists.
    pub fn take_outcome(&mut self) -> Result<()> {
        match self.outcome.take() {
            Some(Ok(())) => Ok(()),
            Some(Err(error)) => {
                if self.request.map_profile().is_some() {
                    return match self.publish_map_failure(&error) {
                        Ok(()) => Err(anyhow::anyhow!(error)),
                        Err(publish_error) => Err(anyhow::anyhow!(
                            "{error}; failed to publish FAILED manifest: {publish_error:#}"
                        )),
                    };
                }
                let failed = TacticalCaptureManifest::failed(
                    self.request.sealed_profile()?,
                    self.request.sealed_contract(),
                    self.failure_stage.clone(),
                    error.clone(),
                )
                .and_then(|manifest| publish_failure(self.request.output_dir(), &manifest));
                match failed {
                    Ok(()) => bail!("{error}"),
                    Err(publish_error) => {
                        bail!("{error}; failed to publish FAILED manifest: {publish_error:#}")
                    }
                }
            }
            None => bail!("tactical capture event loop exited without a terminal outcome"),
        }
    }
}

fn validate_loaded_resources(
    match_state: &TacticalMatchView<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
) -> Result<()> {
    let sim = &match_state
        .sim_runtime
        .runtime()
        .context("simulation is absent")?
        .simulation;
    ensure!(
        rules.is_some()
            && match_state
                .match_presentation
                .atlases()
                .tile_atlas()
                .is_some()
            && match_state
                .match_presentation
                .map_view()
                .terrain_grid()
                .is_some()
            && match_state.terrain_template().is_some()
            && match_state
                .match_presentation
                .atlases()
                .palette_set()
                .is_some()
            && match_state
                .match_presentation
                .atlases()
                .sprite_atlas()
                .is_some()
            && match_state
                .match_presentation
                .atlases()
                .overlay_atlas()
                .is_some()
            && match_state.match_presentation.radar().minimap().is_some()
            && match_state
                .match_presentation
                .atlases()
                .sidebar_chrome()
                .is_some()
            && match_state
                .match_presentation
                .atlases()
                .software_cursor()
                .is_some()
            && sim.path_grid().is_some()
            && process_assets.is_available(),
        "Rust L0 is missing one or more production render/simulation resources"
    );
    Ok(())
}

fn artifact(path: &Path, label: &str) -> Result<ArtifactEvidence> {
    ensure!(path.is_absolute(), "{label} path must be absolute");
    let digest = sha256_file(path, label)?;
    Ok(ArtifactEvidence::from_path_digest(path, &digest))
}

fn require_identity(identity: &ArtifactEvidence, expected_length: u64, label: &str) -> Result<()> {
    ensure!(
        identity.byte_length == expected_length,
        "{label} identity differs from sealed profile"
    );
    Ok(())
}

fn reject_loose_shadow(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => bail!(
            "loose tactical input shadow must be absent: {}",
            path.display()
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error)
            .with_context(|| format!("inspect loose tactical input shadow {}", path.display())),
    }
}

fn derive_rate(
    ready_tick: u64,
    prior_active_tick: u64,
    result_delay_ticks: u64,
    label: &str,
) -> Result<u16> {
    let progress_ticks = ready_tick
        .checked_sub(prior_active_tick)
        .and_then(|value| value.checked_sub(result_delay_ticks))
        .and_then(|value| value.checked_sub(1))
        .with_context(|| format!("{label} ledger underflow"))?;
    ensure!(
        progress_ticks % PRODUCTION_PROGRESS_INTERVALS == 0,
        "{label} ledger is not divisible by {PRODUCTION_PROGRESS_INTERVALS}"
    );
    u16::try_from(progress_ticks / PRODUCTION_PROGRESS_INTERVALS)
        .with_context(|| format!("{label} rate exceeds u16"))
}

fn validate_game_options(
    sim: &crate::sim::world::Simulation,
    launch: &crate::skirmish_launch::SkirmishLaunchSession,
) -> Result<()> {
    ensure!(
        crate::skirmish_launch::SkirmishLaunchOptions::from_game_options(
            sim.session().game_options()
        ) == launch.options
            && sim.session().game_options().ai_players == launch.ai_player_count,
        "live GameOptions differ from the requested tactical launch"
    );
    Ok(())
}

fn validate_houses_and_slots(
    sim: &crate::sim::world::Simulation,
    profile: &TacticalCaptureProfile,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<()> {
    let local_name = &profile.launch.player_name;
    let local_id = sim
        .interner()
        .get(local_name)
        .context("sealed local house is absent")?;
    let local = sim
        .houses()
        .get(&local_id)
        .context("local HouseState is absent")?;
    let local_country = local
        .country()
        .map(|country| sim.interner().resolve(country))
        .context("local country is absent")?;
    let expected_local_country = rules
        .country_name(profile.launch.local.country.launch_country().index())
        .context("local Country index missing")?;
    ensure!(
        local.is_human()
            && local.side_index()
                == rules
                    .country_side_index_raw(expected_local_country)
                    .context("local Side missing")?
            && local_country == expected_local_country
            && local.difficulty() == HouseDifficulty::Normal
            && local.economy().credits() == profile.launch.options.starting_credits,
        "local HouseState differs from sealed slot"
    );

    ensure!(
        profile.launch.opponents.len() == 1,
        "tactical v2 requires one AI"
    );
    let ai_name = "Computer1";
    let ai_id = sim.interner().get(ai_name).context("Computer1 is absent")?;
    let ai = sim
        .houses()
        .get(&ai_id)
        .context("Computer1 HouseState is absent")?;
    let ai_country = ai
        .country()
        .map(|country| sim.interner().resolve(country))
        .context("Computer1 country is absent")?;
    let expected_ai_country = rules
        .country_name(profile.launch.opponents[0].country.launch_country().index())
        .context("AI Country index missing")?;
    // The sealed fixture uses Easy, zero starting units and stock RULESMD
    // MultiplayerAICM=400,0,0. Post_Map_Init @ 0x00686A52..0x00686A6B
    // therefore adds no opening grant (scenario_bootstrap's native evidence).
    ensure!(
        !ai.is_human()
            && ai.side_index()
                == rules
                    .country_side_index_raw(expected_ai_country)
                    .context("AI Side missing")?
            && ai_country == expected_ai_country
            && ai.difficulty() == HouseDifficulty::Easy
            && ai.economy().credits() == profile.launch.options.starting_credits,
        "Computer1 HouseState differs from sealed slot: credits={}, difficulty={:?}",
        ai.economy().credits(),
        ai.difficulty()
    );
    ensure!(
        sim.session().start_slot_houses().len() == 2
            && sim
                .session()
                .start_slot_houses()
                .get(&u32::from(profile.launch.local.start_position))
                == Some(&local_id)
            && sim
                .session()
                .start_slot_houses()
                .get(&u32::from(profile.launch.opponents[0].start_position))
                == Some(&ai_id),
        "start-slot house table differs from sealed positions"
    );
    Ok(())
}

#[cfg(all(test, tests_app_tactical_capture))]
mod tests {
    use super::derive_rate;

    #[test]
    fn sealed_ledgers_derive_current_production_rates() {
        assert_eq!(derive_rate(617, 32, 1, "power").unwrap(), 11);
        assert_eq!(derive_rate(2611, 648, 1, "refinery").unwrap(), 37);
        assert_eq!(derive_rate(3598, 2642, 1, "radar").unwrap(), 18);
    }

    #[test]
    fn non_integral_rate_fails_closed() {
        assert!(derive_rate(620, 32, 1, "power").is_err());
    }
}
