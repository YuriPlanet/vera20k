//! The hidden runs the app drives itself, with no player and no window
//! anyone sees: a tactical capture, or a map picture for the setup screens'
//! previews. Both render offscreen at a fixed size, are pumped from
//! `about_to_wait`, get no simulation step from the ordinary frame loop, read
//! back the frames they ask for, and end the process with one outcome.

use std::fmt::Display;

use anyhow::{Context, Result};
use winit::dpi::PhysicalSize;

use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::diagnostics::tactical_capture::host::{
    DropshipLoadoutCapture, DropshipPointerStep, TacticalCaptureCommand, TacticalCaptureHost,
    TacticalCaptureOwners, TacticalCaptureOwnersMut, TacticalCaptureReply, TacticalFrontendView,
    TacticalMatchMut, TacticalMatchView,
};
use crate::app::diagnostics::tactical_capture::session::TacticalCaptureSession;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::state::FrontendState;
use crate::app::map_picture::session::MapPictureSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::render::GameRenderOutput;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::util::time::{Duration, Instant};

/// A run only a desktop process starts (`crate::entry`'s capture and
/// map-picture launches): a shell capture, or a [`HiddenRun`]. The browser
/// build starts neither, so there it always reports none, which leaves the
/// runs' code out of the browser package.
pub(crate) struct DesktopRun<T>(Option<T>);

/// The browser build: it has no command line to start a desktop run from.
const BROWSER: bool = cfg!(all(
    feature = "wasm",
    target_arch = "wasm32",
    target_os = "unknown"
));

impl<T> DesktopRun<T> {
    pub(crate) const NONE: Self = Self(None);

    pub(crate) fn new(run: T) -> Self {
        Self(Some(run))
    }

    pub(crate) fn as_ref(&self) -> Option<&T> {
        if BROWSER { None } else { self.0.as_ref() }
    }

    pub(crate) fn as_mut(&mut self) -> Option<&mut T> {
        if BROWSER { None } else { self.0.as_mut() }
    }

    pub(crate) fn is_some(&self) -> bool {
        self.as_ref().is_some()
    }

    pub(crate) fn is_none(&self) -> bool {
        self.as_ref().is_none()
    }
}

pub(crate) enum HiddenRun {
    Capture(Box<TacticalCaptureSession>),
    Picture(Box<MapPictureSession>),
    /// Replay a recorded match to an MP4 of the real game picture.
    #[cfg(feature = "video")]
    ReplayVideo(Box<crate::app::diagnostics::replay_video::session::ReplayVideoSession>),
}

impl HiddenRun {
    /// The fixed size of the hidden window's frame.
    pub(crate) fn size(&self) -> (u32, u32) {
        match self {
            Self::Capture(session) => (session.request().width(), session.request().height()),
            Self::Picture(session) => session.size(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.size(),
        }
    }

    /// The Ares setting a capture's `--ares` gives its start, if any.
    pub(crate) fn ares_setting(&self) -> Option<crate::util::ares_launch::AresSetting> {
        match self {
            Self::Capture(session) => session.request().ares_setting(),
            Self::Picture(_) => None,
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => None,
        }
    }

    /// The Phobos setting a capture's `--phobos` gives its start, if any.
    pub(crate) fn phobos_setting(&self) -> Option<crate::util::phobos_launch::PhobosSetting> {
        match self {
            Self::Capture(session) => session.request().phobos_setting(),
            Self::Picture(_) => None,
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => None,
        }
    }

    /// What the run is called in its failure messages.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Capture(_) => "tactical capture",
            Self::Picture(_) => "map picture",
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => "replay video",
        }
    }

    pub(crate) fn prepare_state(&mut self, state: &mut AppState) -> Result<()> {
        match self {
            Self::Capture(session) => session.prepare_state(&mut EntryTacticalCaptureHost(state)),
            Self::Picture(session) => {
                let request = session.prepare(
                    &mut state.platform,
                    &mut state.renderer.batch_renderer,
                    state
                        .shell_rules
                        .rules()
                        .is_some_and(|rules| rules.art().declares_any_picture()),
                    &state.config,
                    &state.maps,
                    &mut state.process_assets,
                )?;
                crate::app::loading::pump::begin_loading(state, request);
                state.match_state.input.set_zoom_immediate(1.0);
                Ok(())
            }
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => {
                let loading = {
                    let prepared =
                        session.validate_and_startup(&state.platform, &state.renderer)?;
                    crate::app::loading::pump::LoadingRequest::replay(
                        prepared.startup,
                        prepared.map_beside,
                    )?
                };
                session.begin_playback(&mut state.match_state.match_diagnostics);
                crate::app::loading::pump::begin_loading(state, loading);
                session.start_capture(
                    &state.platform,
                    &mut state.renderer,
                    &mut state.audio,
                    &mut state.match_state.input,
                )?;
                Ok(())
            }
        }
    }

    pub(crate) fn drive_before_render(&mut self, state: &mut AppState) -> Result<()> {
        match self {
            Self::Capture(session) => {
                session.drive_before_render(&mut EntryTacticalCaptureHost(state))
            }
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => {
                let world = crate::app::input::camera::CameraWorld {
                    sim_runtime: &state.match_state.sim_runtime,
                    sidebar_layout_spec: state.match_state.match_presentation.sidebar_layout_spec(),
                    terrain_rect: state
                        .match_state
                        .match_presentation
                        .map_view()
                        .terrain_rect(),
                    scroll_rate: state
                        .match_state
                        .match_presentation
                        .in_game_options()
                        .scroll_rate,
                    is_replay: state.match_state.match_diagnostics.is_replay_playback(),
                    panel_dragged: state.match_state.panel_dragged(),
                };
                if let Some(clock_ms) = session.begin_render_step(
                    &state.platform,
                    &mut state.renderer,
                    state.frontend.chrome.screen(),
                    &mut state.match_state.input,
                    world,
                    &state.match_state.match_diagnostics,
                    &state.settings,
                )? {
                    crate::app::match_runtime::sim_tick_driver::advance_in_game_runtime(
                        state, clock_ms, false, false,
                    );
                    session.finish_render_step(state.match_state.match_diagnostics.playback_failure())?;
                }
                Ok(())
            }
            Self::Picture(session) => session.drive_before_render(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.match_state,
                &state.settings,
            ),
        }
    }

    /// Whether to read this frame back.
    pub(crate) fn observe_after_render(
        &mut self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        shell_art: &ShellArt,
        frontend: &FrontendState,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        settings: &RetailOptionsProfile,
        output: &GameRenderOutput,
    ) -> Result<bool> {
        match self {
            Self::Capture(session) => {
                let frontend_view = tactical_frontend_view(frontend);
                let mut match_mut = tactical_match_mut(match_state);
                session.observe_after_render(
                    platform,
                    config,
                    renderer,
                    diag,
                    shell_art,
                    &frontend_view,
                    &mut match_mut,
                    rules_source,
                    shell_rules,
                    process_assets,
                    settings,
                    output,
                )
            }
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.observe_after_render(),
            Self::Picture(session) => session.observe_after_render(
                platform.capture.world_only_preview(),
                frontend,
                match_state,
                output,
            ),
        }
    }

    pub(crate) fn readback_timeout(&self) -> Result<Duration> {
        match self {
            Self::Capture(session) => session.readback_timeout(),
            Self::Picture(session) => session.readback_timeout(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.readback_timeout(),
        }
    }

    /// Take the frame read back; true once the run is over.
    pub(crate) fn complete_after_readback(
        &mut self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        process_assets: &ProcessAssets,
        settings: &RetailOptionsProfile,
        format: wgpu::TextureFormat,
        pixels: &[u8],
    ) -> Result<bool> {
        match self {
            Self::Capture(session) => {
                let frontend_view = tactical_frontend_view(frontend);
                let match_view = tactical_match_view(match_state);
                session
                    .complete_after_readback(
                        platform,
                        config,
                        renderer,
                        &frontend_view,
                        &match_view,
                        rules,
                        overlay_registry,
                        process_assets,
                        settings,
                        format,
                        pixels,
                    )
                    .map(|()| true)
            }
            Self::Picture(session) => session.complete_after_readback(
                renderer,
                match_state,
                overlay_registry,
                process_assets,
                format,
                pixels,
            ),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => {
                session.complete_after_readback(
                    &match_state.sim_runtime,
                    &match_state.match_diagnostics,
                    pixels,
                )?;
                Ok(session.is_finished())
            }
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        match self {
            Self::Capture(session) => session.is_finished(),
            Self::Picture(session) => session.is_finished(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.is_finished(),
        }
    }

    pub(crate) fn next_wake_deadline(&self) -> Instant {
        match self {
            Self::Capture(session) => session.next_wake_deadline(),
            Self::Picture(session) => session.next_wake_deadline(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.next_wake_deadline(),
        }
    }

    pub(crate) fn fail(&mut self, error: impl Display) {
        match self {
            Self::Capture(session) => session.fail(error),
            Self::Picture(session) => session.fail(error),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.fail(error),
        }
    }

    pub(crate) fn take_outcome(&mut self) -> Result<()> {
        match self {
            Self::Capture(session) => session.take_outcome(),
            Self::Picture(session) => session.take_outcome(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.take_outcome(),
        }
    }

    pub(crate) fn close_requested(&mut self) {
        match self {
            Self::Capture(session) => {
                session.fail("tactical-capture window closed before bundle completion")
            }
            Self::Picture(session) => session.fail("the map-picture window was closed"),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.close_requested(),
        }
    }

    /// Whether the surface may take this size; a refused one ends the run.
    pub(crate) fn accepts_size(&mut self, size: PhysicalSize<u32>) -> bool {
        let (width, height) = self.size();
        if size == PhysicalSize::new(width, height) {
            return true;
        }
        let kind = match self {
            Self::Capture(_) => "tactical-capture",
            Self::Picture(_) => "map-picture",
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => "replay-video",
        };
        self.fail(format!(
            "{kind} surface resized to {}x{}, expected {width}x{height}",
            size.width, size.height
        ));
        false
    }

    /// The hidden window gained focus. A capture admits no focus and ends;
    /// a map picture ignores it. True when the run ends.
    pub(crate) fn reject_focus(&mut self) -> bool {
        match self {
            Self::Capture(session) => {
                session.record_focus_violation();
                true
            }
            Self::Picture(_) => false,
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => false,
        }
    }

    /// Input reached the hidden window. It is never dispatched: a capture
    /// counts it as a violation and ends, a map picture drops it. True when
    /// the run ends.
    pub(crate) fn reject_input(&mut self, kind: &str) -> bool {
        match self {
            Self::Capture(session) => {
                session.record_input_violation(kind);
                true
            }
            Self::Picture(_) => false,
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => false,
        }
    }
}

fn tactical_frontend_view(frontend: &FrontendState) -> TacticalFrontendView<'_> {
    TacticalFrontendView {
        chrome: &frontend.chrome,
        main_menu: &frontend.main_menu,
        multiplayer_shell_runtime: &frontend.multiplayer_shell_runtime,
        main_menu_dialog_open: frontend.main_menu_dialog_open(),
        replays_playing: frontend.replays.playing(),
    }
}

fn tactical_match_view(match_state: &MatchState) -> TacticalMatchView<'_> {
    TacticalMatchView {
        startup: &match_state.startup,
        session: &match_state.session,
        session_mode: match_state.session_mode(),
        sim_runtime: &match_state.sim_runtime,
        input: &match_state.input,
        messages: &match_state.messages,
        match_presentation: &match_state.match_presentation,
        match_audio: &match_state.match_audio,
        match_diagnostics: &match_state.match_diagnostics,
        menus: &match_state.menus,
        live_network: match_state.live_network.as_ref(),
        ui_modules: match_state.ui_modules.as_ref(),
        cheat_panel: &match_state.cheat_panel,
        map_source: match_state.map_meta.source(),
        paused: match_state.paused(),
        configured_input_delay_ticks: match_state.control.configured_input_delay_ticks(),
        presentation_flags: match_state.presentation_flags(),
    }
}

fn tactical_match_mut(match_state: &mut MatchState) -> TacticalMatchMut<'_> {
    let session_mode = match_state.session_mode();
    let paused = match_state.paused();
    let configured_input_delay_ticks = match_state.control.configured_input_delay_ticks();
    let presentation_flags = match_state.presentation_flags();
    TacticalMatchMut {
        startup: &match_state.startup,
        session: &mut match_state.session,
        session_mode,
        sim_runtime: &mut match_state.sim_runtime,
        input: &mut match_state.input,
        messages: &mut match_state.messages,
        match_presentation: &mut match_state.match_presentation,
        match_audio: &mut match_state.match_audio,
        match_diagnostics: &mut match_state.match_diagnostics,
        menus: &match_state.menus,
        live_network: match_state.live_network.as_ref(),
        ui_modules: &mut match_state.ui_modules,
        scenario_elapsed_clock: &mut match_state.scenario_elapsed_clock,
        cheat_panel: &match_state.cheat_panel,
        map_source: match_state.map_meta.source(),
        paused,
        configured_input_delay_ticks,
        presentation_flags,
    }
}

struct EntryTacticalCaptureHost<'a>(&'a mut AppState);

impl TacticalCaptureHost for EntryTacticalCaptureHost<'_> {
    fn owners(&self) -> TacticalCaptureOwners<'_> {
        let state = &*self.0;
        TacticalCaptureOwners {
            platform: &state.platform,
            renderer: &state.renderer,
            frontend: tactical_frontend_view(&state.frontend),
            skirmish_shell_state: &state.frontend.skirmish_shell_state,
            skirmish_aux: &state.frontend.skirmish_aux,
            shell_rules: &state.shell_rules,
            process_assets: &state.process_assets,
            settings: &state.settings,
            audio: &state.audio,
            match_state: tactical_match_view(&state.match_state),
        }
    }

    fn owners_mut(&mut self) -> TacticalCaptureOwnersMut<'_> {
        let state = &mut *self.0;
        let main_menu_dialog_open = state.frontend.main_menu_dialog_open();
        let replays_playing = state.frontend.replays.playing();
        TacticalCaptureOwnersMut {
            platform: &mut state.platform,
            config: &state.config,
            renderer: &mut state.renderer,
            diag: &mut state.diag,
            shell_art: &mut state.shell_art,
            chrome: &mut state.frontend.chrome,
            main_menu: &state.frontend.main_menu,
            skirmish_shell_state: &mut state.frontend.skirmish_shell_state,
            skirmish_aux: &mut state.frontend.skirmish_aux,
            multiplayer_shell_runtime: &mut state.frontend.multiplayer_shell_runtime,
            main_menu_dialog_open,
            replays_playing,
            maps: &state.maps,
            shell_rules: &state.shell_rules,
            process_assets: &mut state.process_assets,
            strings: &state.strings,
            settings: &state.settings,
            audio: &mut state.audio,
            random: &state.random,
            match_state: tactical_match_mut(&mut state.match_state),
        }
    }

    fn dispatch(&mut self, command: TacticalCaptureCommand) -> Result<TacticalCaptureReply> {
        let state = &mut *self.0;
        match command {
            TacticalCaptureCommand::BeginAcceptedSkirmishLoading {
                startup,
                accepted_random_map,
            } => {
                let request =
                    crate::app::loading::pump::LoadingRequest::accepted_skirmish(*startup)
                        .with_accepted_random_map(accepted_random_map.map(|map| *map));
                crate::app::App::prepare_skirmish_loading_handoff(
                    &mut state.frontend.chrome,
                    &mut state.shell_art,
                    &mut state.match_state.input,
                    crate::app::shell_route::ShellRoute::MainMenu,
                );
                crate::app::loading::pump::begin_loading(state, request);
                Ok(TacticalCaptureReply::Done)
            }
            TacticalCaptureCommand::PollRandomMapGeneration => {
                let _ = crate::app::App::random_map(
                    state,
                    crate::app::shell_driver::RandomMapStep::Poll,
                );
                Ok(TacticalCaptureReply::Done)
            }
            TacticalCaptureCommand::AcceptRandomMapSetup => {
                crate::app::App::random_map(state, crate::app::shell_driver::RandomMapStep::Accept);
                Ok(TacticalCaptureReply::Done)
            }
            TacticalCaptureCommand::AdvanceExactStep => {
                let receipt =
                    crate::app::match_runtime::sim_tick_driver::advance_in_game_runtime_exact_step(
                        state,
                    )?;
                Ok(TacticalCaptureReply::ExactStep(receipt))
            }
            TacticalCaptureCommand::CursorMovedInGame => {
                crate::app::input_driver::handle_cursor_moved_in_game(state);
                Ok(TacticalCaptureReply::Done)
            }
            TacticalCaptureCommand::MouseInput { button, state: btn } => {
                crate::app::input_driver::handle_mouse_input(state, button, btn);
                Ok(TacticalCaptureReply::Done)
            }
            TacticalCaptureCommand::InGameKeyEdge {
                physical,
                logical,
                location,
                state: edge_state,
                repeat,
            } => {
                crate::app::input_driver::in_game_key_edge(
                    state,
                    crate::app::types::InGameKeyEdge {
                        physical,
                        logical: &logical,
                        unmodified: &logical,
                        location,
                        state: edge_state,
                        repeat,
                        text: None,
                    },
                    false,
                );
                Ok(TacticalCaptureReply::Done)
            }
            TacticalCaptureCommand::PumpSavedGameLoad => {
                let result = crate::app::persistence::commands::pump_saved_game_load(state);
                Ok(TacticalCaptureReply::SavedGameLoad(result))
            }
        }
    }

    /// One map observation's dropship loadout capture: the open screen's pixels,
    /// the profile's picks and pointer messages applied to the draft, the pixels
    /// after them, the committed loadout and the modal closed again. This lives in
    /// the Entry shell because the loadout screen's renderer and modal transition
    /// are owned here.
    fn capture_dropship_loadout(
        &mut self,
        picks: &[String],
        pointer: &[DropshipPointerStep],
        width: u32,
        height: u32,
    ) -> Result<DropshipLoadoutCapture> {
        let state = &mut *self.0;
        use crate::ui::pause_menu::InGameMenuState;
        anyhow::ensure!(
            state.match_state.menus.in_game_menu() == InGameMenuState::DropshipLoadout
                && state.match_state.dropship_screen.is_some(),
            "dropship_loadout requires the open dropship modal"
        );
        let open = read_dropship_screen(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.strings,
            &mut state.match_state,
            [width, height],
        )?;
        let (candidates, visible_candidates, money_before, money_after, accepted, attempts) = {
            let runtime = state
                .match_state
                .sim_runtime
                .runtime()
                .context("dropship loadout simulation absent")?;
            let keys = runtime.simulation.session().dropship_loadouts();
            let rules = &runtime.resources.rules;
            let screen = state
                .match_state
                .dropship_screen
                .as_mut()
                .context("dropship screen disappeared")?;
            let candidates = screen
                .candidate_ids()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let visible_candidates = screen
                .candidate_ids()
                .skip(screen.first_visible())
                .take(8)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let money_before = screen.money();
            let mut accepted = Vec::new();
            let mut attempts = Vec::new();
            for id in picks {
                let did_add = screen.buy(id, keys, rules);
                if did_add {
                    accepted.push(id.clone());
                }
                attempts.push(serde_json::json!({"type_id": id, "accepted": did_add}));
            }
            let size = [width as i32, height as i32];
            for step in pointer {
                match step.button.as_str() {
                    "right" => screen.right_click(step.at, size, keys, rules),
                    button => {
                        let down = match button {
                            "down" => Some(true),
                            "up" => Some(false),
                            _ => None,
                        };
                        screen.pointer(step.at, size, down, keys, rules);
                    }
                }
            }
            (
                candidates,
                visible_candidates,
                money_before,
                screen.money(),
                accepted,
                attempts,
            )
        };
        let picked = read_dropship_screen(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.strings,
            &mut state.match_state,
            [width, height],
        )?;
        crate::app::dropship_driver::commit(&mut state.match_state);
        // The capture skips the start countdown.
        state.match_state.dropship_screen = None;
        let source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        crate::app::App::enter_in_game_menu_state(
            &mut state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &mut state.match_state,
            source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.persistence,
            &mut state.settings,
            InGameMenuState::Closed,
        );
        anyhow::ensure!(
            state.match_state.menus.in_game_menu() == InGameMenuState::Closed,
            "dropship modal did not close"
        );
        Ok(DropshipLoadoutCapture {
            open,
            picked,
            receipt: serde_json::json!({
                "candidates": candidates,
                "visible_candidates": visible_candidates,
                "money_before": money_before,
                "money_after": money_after,
                "picks_accepted": accepted,
                "attempts": attempts,
            }),
        })
    }
}

/// Renders the open dropship loadout screen into an offscreen texture and
/// reads its pixels back for a map observation.
fn read_dropship_screen(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    page: &crate::app::GameScreen,
    strings: &crate::app::strings::Strings,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    [width, height]: [u32; 2],
) -> Result<Vec<u8>> {
    let texture = renderer
        .gpu
        .device()
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Map observation dropship screen"),
            texture_binding_view_dimension: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: renderer.gpu.surface_format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
    let mut encoder = renderer
        .gpu
        .device()
        .create_command_encoder(&Default::default());
    crate::app::dropship_driver::render(
        platform,
        renderer,
        page,
        strings,
        match_state,
        &mut encoder,
        &texture,
    );
    let gpu = &renderer.gpu;
    let read = crate::render::frame_readback::PendingTextureReadback::encode(
        gpu.device(),
        &mut encoder,
        &texture,
        gpu.config().format,
        width,
        height,
    )?;
    let submission = gpu.queue().submit([encoder.finish()]);
    Ok(read.finish(gpu.device(), submission, std::time::Duration::from_secs(20))?)
}
