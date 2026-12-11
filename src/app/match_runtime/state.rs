//! Match owner (F12 `MatchState`): the aggregate for everything scoped to a
//! single running match — the authoritative `SimRuntime`, the app-side input,
//! presentation, audio, and diagnostics owners, plus the scenario identity and
//! pacing facts that accompany them.
//!
//! App-side only: nothing here is serialized, hashed, or read by the
//! deterministic simulation except through `SimRuntime` itself.

use crate::map::basic::BasicSection;

pub(crate) struct MatchState {
    pub(crate) startup: super::startup::MatchStartup,
    /// Live session owner: gamemd's `SessionClass` at `0x00A8B238` (who
    /// holds `GameMode`, participants, local participant, host). Written by
    /// the shell, the launch path and the saved-game restore; read by the app
    /// loop only. Read `GameMode` through [`Self::session_mode`].
    pub(crate) session: super::session::MatchSession,
    /// The in-match connection wait and its dialog 0xEA
    /// (`Wait_For_Players 0x00648710`).
    pub(crate) network_wait: super::network_match::NetworkMatchWait,
    /// Input state for ExecuteDoList's blocking checksum-error message box.
    /// The suspended frame and mismatch remain owned by Simulation.
    pub(crate) network_failure: Option<super::network_failure::NetworkFailureModal>,
    /// VERA-only: a network frame failed before commit (`FrameAdvanceError`).
    /// The world keeps partial writes, so it never advances again; the same
    /// checksum box ends the match instead of resuming a suspended frame, with
    /// a body that calls it an error rather than a desync.
    pub(crate) frame_stopped: bool,
    /// Physical byte transport and packet progress for an installed match.
    /// Session owns the accepted participant roster; `sim_runtime` (`SimHost`)
    /// owns the checksum history.
    pub(crate) live_network: Option<crate::net::live_commands::LiveCommandSession>,
    /// LAN visit transport before the match, then discovery metadata while the
    /// same sockets are owned by live_network. Session owns admitted endpoints.
    pub(crate) lan_service: Option<crate::app::lan_service::LanService>,
    /// The process-lifetime simulation host and its installed runtime, if
    /// any. Reads take `runtime()`; writes name a
    /// [`SimWrite`](super::sim_host::SimWrite) route.
    pub(crate) sim_runtime: super::sim_host::SimHost,
    /// Match input owner (F12): camera, zoom, cursor, keys, hotkeys.
    pub(crate) input: crate::app::input::state::MatchInputState,
    /// Closed owner for in-match messages, chat, and touch-chat timers.
    pub(crate) messages: crate::app::input::messages::MatchMessagesState,
    /// Match presentation owner (F12), part 1: per-match atlases + cursor.
    pub(crate) match_presentation: crate::app::presentation::state::MatchPresentationState,
    /// Per-match audio owner (F11): sound event queue + EVA latches; resets
    /// on every match install and on leaving a match for the shell.
    pub(crate) match_audio: crate::app::match_audio::MatchAudioState,
    /// App-owned diagnostic recording (F10) — never inside the simulation, so
    /// no load/install path can silently drop an unflushed segment.
    pub(crate) match_diagnostics: crate::app::match_diagnostics::MatchDiagnosticsState,
    /// Online match network quality record; wall-clock, never simulation input.
    pub(crate) network_quality: super::network_quality::NetworkQualityStats,
    /// Read-only process measurements; never inputs to the simulation.
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_timing: super::telemetry::TickTimingRing,
    /// Whole-match 1 Hz timeline; recorded whether or not a dashboard client
    /// is attached, so a late client can backfill.
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_history: super::telemetry::MatchHistory,
    /// Report-grade 5 s samples; each one renders the same report as the live
    /// view, including the time before a client attached.
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) report_history: super::telemetry::ReportHistory,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_tick_rate: super::telemetry::TickRateMeter,
    pub(crate) map_basic: BasicSection,
    /// Resolved Full_Init mission strings; retained independently of the
    /// current CSF and outside deterministic simulation state.
    pub(crate) campaign_names: crate::rules::campaign_loading::CampaignScenarioNames,
    /// Parsed `[Ranking]` values used by the campaign victory page.
    pub(crate) map_ranking: crate::map::ranking::RankingSection,
    /// Exact source whose bytes produced the active parsed map.
    pub(crate) loaded_map_source: Option<crate::map::source::LoadedMapSource>,
    /// Deterministic digest of the parsed source map INI. `None` only for
    /// generated/fallback worlds without an authoritative source-map payload.
    pub(crate) loaded_map_hash: Option<u64>,
    /// App-owned wall-clock House Vox drain. HouseState owns pending flags
    /// and SavourDelay; ScenarioSession retains the admitted result request.
    pub(crate) scenario_outcome:
        Option<crate::app::match_runtime::scenario_exit::ScenarioOutcomeVoiceWait>,
    /// Active running-scenario audio teardown. While present the tactical
    /// frame remains visible but simulation is frozen; its destination is
    /// committed only after the retail fade/voice-wait sequence completes.
    pub(crate) scenario_exit: Option<crate::app::match_runtime::scenario_exit::ScenarioExitCascade>,
    /// `g_bScenarioRestartRequested` `0x008B41C0`: B6 Restart raised it and
    /// the termination router consumes it before the next simulation frame.
    pub(crate) scenario_restart_requested: bool,
    /// Match elapsed wall time for the retail score screen. App-local and never
    /// serialized, hashed, or read by deterministic simulation.
    pub(crate) scenario_elapsed_clock: crate::app::match_runtime::frame_pacer::ScenarioElapsedClock,
    /// Config-sourced input delay — copied to each new Simulation instance at game start.
    pub(crate) configured_input_delay_ticks: u64,
    /// Seeded empty-map sandbox keeps full map visibility while still locking control.
    pub(crate) sandbox_full_visibility: bool,
    /// The debug pause (`J` hotkey): the simulation is frozen
    /// without an in-scenario modal. Every modal transition ends it.
    pub(crate) debug_pause: bool,
    /// The match's client extension modules (`ui.wasm`, RFC 0001 section
    /// 10) and their nodes; `None` for a match without any, which then
    /// pays nothing for them. Built when the world is installed, dropped
    /// with it ([`crate::app::ui_modules`]).
    pub(crate) ui_modules: Option<crate::app::ui_modules::UiModules>,
    /// The pre-match hold a dashboard launch takes (`app::match_hold`): the
    /// match is loaded and rendered at tick zero, but the world does not
    /// advance until a dashboard asks it to. It is a pause for the same
    /// reasons the debug pause is — the credit clock, the audio pump and the
    /// simulation all read [`MatchState::paused`] — but it is not a modal and
    /// nothing but the start request (or leaving the match) clears it.
    pub(crate) spectate_hold: bool,
    /// A dashboard's pause (`vera-match.pause`): the same pause as the hold,
    /// taken mid-match by an operator watching the stream, and cleared by
    /// `vera-match.resume` or by leaving the match. Kept apart from
    /// [`Self::spectate_hold`] so the console can tell "waiting to start"
    /// from "paused while running".
    pub(crate) spectate_pause: bool,
    /// Floating offline Cheat Panel UI state (`app::cheat_panel`). Never
    /// serialized or admitted in online play.
    pub(crate) cheat_panel: crate::app::cheat_panel::CheatPanelState,
}

impl MatchState {
    pub(crate) fn cheat_panel(&self) -> &crate::app::cheat_panel::CheatPanelState {
        &self.cheat_panel
    }

    pub(crate) fn cheat_panel_mut(&mut self) -> &mut crate::app::cheat_panel::CheatPanelState {
        &mut self.cheat_panel
    }

    pub(crate) fn input_and_cheat_panel_mut(
        &mut self,
    ) -> (
        &crate::app::input::state::MatchInputState,
        &mut crate::app::cheat_panel::CheatPanelState,
    ) {
        (&self.input, &mut self.cheat_panel)
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn cheat_service_parts_mut(
        &mut self,
    ) -> (
        &mut super::sim_host::SimHost,
        &mut crate::app::match_diagnostics::MatchDiagnosticsState,
        &mut crate::app::input::state::MatchInputState,
        &crate::map::houses::HouseColorMap,
        &mut bool,
        &mut crate::app::cheat_panel::CheatPanelState,
    ) {
        (
            &mut self.sim_runtime,
            &mut self.match_diagnostics,
            &mut self.input,
            &self.match_presentation.house_color_map,
            &mut self.sandbox_full_visibility,
            &mut self.cheat_panel,
        )
    }

    pub(crate) fn cheat_input_parts_mut(
        &mut self,
    ) -> (
        &super::sim_host::SimHost,
        &mut crate::app::input::state::MatchInputState,
        &mut crate::app::cheat_panel::CheatPanelState,
    ) {
        (&self.sim_runtime, &mut self.input, &mut self.cheat_panel)
    }

    pub(crate) fn cheat_admission_facts(&self) -> crate::app::cheat_panel_runtime::AdmissionFacts {
        crate::app::cheat_panel_runtime::AdmissionFacts {
            session_mode: self.session_mode(),
            live_network_active: self.live_network.is_some(),
            replay_playback: self.match_diagnostics.is_replay_playback(),
            watching_active: self.is_watching(),
            frame_stopped: self.frame_stopped,
            scenario_exiting: self.scenario_exit.is_some() || self.scenario_outcome.is_some(),
        }
    }
    /// Shared ScenarioPause684060 audio hold, independent of menu/debug pause.
    /// Main_Tick55D82C also gates offline world admission on its counter.
    pub(crate) fn presentation_paused(&self, screen: &crate::ui::game_screen::GameScreen) -> bool {
        presentation_pause_for_screen(
            screen,
            self.paused(),
            self.sim_runtime.runtime().map(|rt| rt.simulation.session()),
        )
    }
    /// Native elapsed-clock intent excludes the relay hold and network
    /// menus: those menus never stop the score clock. Audio still combines
    /// every physical pause through presentation_paused.
    pub(crate) fn elapsed_clock_paused(&self, screen: &crate::ui::game_screen::GameScreen) -> bool {
        self.match_presentation.narrative_sync.pending()
            || elapsed_clock_pause_for_screen(
                screen,
                self.session_mode(),
                self.match_presentation.in_game_menu.is_open(),
                self.match_presentation
                    .radar_anim
                    .as_ref()
                    .is_some_and(|radar| radar.movie_pause()),
                self.sim_runtime
                    .runtime()
                    .is_some_and(|runtime| runtime.simulation.session().scenario_paused()),
                self.match_presentation.commander_feedback.result_waits(),
            )
    }

    pub(crate) fn paused(&self) -> bool {
        self.debug_pause || self.paused_excluding_debug_pause()
    }

    pub(crate) fn local_paused(&self) -> bool {
        self.debug_pause || self.local_paused_excluding_debug_pause()
    }

    fn local_paused_excluding_debug_pause(&self) -> bool {
        local_pause_excluding_debug_pause(
            self.match_presentation.in_game_menu.is_open(),
            self.match_presentation.narrative_sync.pending(),
            self.spectate_hold,
            self.spectate_pause,
            self.match_presentation
                .radar_anim
                .as_ref()
                .is_some_and(|radar| radar.movie_pause()),
        )
    }

    /// Whether any pause reason other than `debug_pause` currently holds the match.
    pub(crate) fn paused_excluding_debug_pause(&self) -> bool {
        self.local_paused_excluding_debug_pause() || self.multiplayer_paused()
    }

    /// The relay's marker applies after the entire barrier frame, including a
    /// retained post-Logic transaction. This is a view of network authority,
    /// not an app-owned pause flag or a Scenario pause credit.
    pub(crate) fn multiplayer_paused(&self) -> bool {
        self.live_network
            .as_ref()
            .and_then(|live| live.multiplayer_pause())
            .zip(self.sim_runtime.runtime())
            .is_some_and(|(pause, runtime)| {
                multiplayer_pause_reached(
                    pause,
                    runtime.simulation.session().binary_frame(),
                    runtime.simulation.pending_network_wait(),
                )
            })
    }

    pub(crate) fn sync_multiplayer_pause_clock(&mut self, wall_ms: u64) {
        let paused = self.multiplayer_paused();
        self.scenario_elapsed_clock
            .set_multiplayer_paused(paused, wall_ms);
    }

    /// Main_Tick (`0x0055D360`) is not running. A LAN/WOL modal's pump
    /// `0x00623120` keeps calling it in GameMode 3/4, so what Main_Tick
    /// drives keeps going under the dialog: `MessageListClass::Manage`
    /// (`0x005D4430`, its only caller) ages the rows. Debug pause remains a
    /// local diagnostic gate; native offline Scenario62C gates all its holds.
    pub(crate) fn main_tick_frozen(&self) -> bool {
        self.sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.pending_network_failure().is_some())
            || self.debug_pause
            || self.multiplayer_paused()
            || self.match_presentation.narrative_sync.pending()
            || super::scenario_pause::blocks_main_tick(
                self.session_mode(),
                self.sim_runtime
                    .runtime()
                    .is_some_and(|rt| rt.simulation.session().scenario_paused()),
            )
            || (self.match_presentation.in_game_menu.is_open() && !self.session_mode().is_network())
    }

    /// `GameMode` (`0x00A8B238`) from whichever side holds it: the installed
    /// world's saved ScenarioSession from install until the shell writes it
    /// again, otherwise the shell (see `MatchSession`).
    pub(crate) fn session_mode(&self) -> super::session::SessionMode {
        held_session_mode(
            &self.session,
            self.sim_runtime.runtime().map(|rt| rt.simulation.session()),
        )
    }

    /// The live scenario's pinned player, including a successfully restored save.
    pub(crate) fn local_player_owner(&self) -> Option<&str> {
        self.sim_runtime.local_player_owner()
    }

    /// Whether Scenario input lock or single-player scenario pause currently
    /// blocks tactical commands and cursors (`Layer::Input` uses `campaign_input::is_locked`).
    pub(crate) fn is_input_locked(&self) -> bool {
        crate::app::input::campaign_input::is_locked(&self.sim_runtime, self.session_mode())
    }

    /// Whether this game watches its match instead of playing in it.
    pub(crate) fn is_watching(&self) -> bool {
        super::watching::active_parts(&self.session, self.live_network.is_some())
    }

    /// Whether the viewer sees the whole map in the observer's view.
    pub(crate) fn watching_whole_map(&self) -> bool {
        super::watching::whole_map_parts(
            &self.sim_runtime,
            &self.session,
            self.live_network.is_some(),
        )
    }

    /// Whether a live watcher is catching up to the relay's stream.
    pub(crate) fn watcher_catching_up(&self, now_ms: u32) -> bool {
        super::watching::catching_up_parts(
            &self.session,
            self.live_network.as_ref(),
            &self.sim_runtime,
            now_ms,
        )
    }

    /// Read-only view for camera queries, scrolling, and clamping (`Layer::Input`).
    pub(crate) fn camera_world(&self) -> crate::app::input::camera::CameraWorld<'_> {
        crate::app::input::camera::CameraWorld {
            sim_runtime: &self.sim_runtime,
            sidebar_layout_spec: &self.match_presentation.sidebar_layout_spec,
            terrain_rect: self
                .match_presentation
                .terrain_grid
                .as_ref()
                .map(|grid| (grid.origin_x, grid.origin_y, grid.world_width, grid.world_height)),
            scroll_rate: self.match_presentation.in_game_options.scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
            cheat_panel_dragging: self.cheat_panel.is_dragging(),
        }
    }

    /// Split-borrow `&mut MatchInputState` alongside [`CameraWorld`] for camera
    /// mutations (`Layer::Input`).
    pub(crate) fn camera_mut(
        &mut self,
    ) -> (
        &mut crate::app::input::state::MatchInputState,
        crate::app::input::camera::CameraWorld<'_>,
    ) {
        let world = crate::app::input::camera::CameraWorld {
            sim_runtime: &self.sim_runtime,
            sidebar_layout_spec: &self.match_presentation.sidebar_layout_spec,
            terrain_rect: self
                .match_presentation
                .terrain_grid
                .as_ref()
                .map(|grid| (grid.origin_x, grid.origin_y, grid.world_width, grid.world_height)),
            scroll_rate: self.match_presentation.in_game_options.scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
            cheat_panel_dragging: self.cheat_panel.is_dragging(),
        };
        (&mut self.input, world)
    }

    /// Whether any live HUD chrome control sits at the current cursor pixel.
    pub(crate) fn pointer_over_chrome(&self) -> bool {
        let (px, py) = self.input.cursor_px();
        crate::app::input::chrome_input::control_at(&self.match_presentation, px, py)
    }

    /// Ordered effect emitted after the authoritative Scenario lock mutation
    /// (`Layer::Entry` coordinator over `chrome_input`, `campaign_input`, and
    /// `sidebar_render`).
    #[allow(clippy::too_many_arguments, reason = "entry coordinator matches caller arguments")]
    pub(crate) fn apply_lock_effect(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &crate::app::process_assets::ProcessAssets,
        strings: &crate::app::strings::Strings,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        locked: bool,
        was_locked: bool,
    ) {
        if locked {
            crate::app::input::chrome_input::cancel(&mut self.match_presentation);
            self.cheat_panel.cancel_gesture();
        }
        crate::app::input::campaign_input::apply_input_lock_transition(
            &mut self.input,
            locked,
            was_locked,
        );
        crate::app::presentation::sidebar_render::refresh_sidebar_projection(
            platform,
            renderer,
            diag,
            frontend,
            self,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
    }

    pub(crate) fn enter_pause(
        &mut self,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        duration: i32,
        outermost: bool,
        wall_ms: u64,
    ) {
        let mode = self.session_mode();
        crate::app::match_runtime::scenario_pause::enter_with_owners(
            &mut self.match_presentation.scenario_pause,
            &mut self.scenario_elapsed_clock,
            mode,
            audio.sfx_player.as_mut(),
            duration,
            outermost,
            wall_ms,
        );
    }

    pub(crate) fn resume_pause(
        &mut self,
        screen: &crate::ui::game_screen::GameScreen,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        wall_ms: u64,
    ) {
        let elapsed_paused = self.elapsed_clock_paused(screen);
        let audio_paused = self.presentation_paused(screen);
        crate::app::match_runtime::scenario_pause::resume_with_owners(
            &mut self.scenario_elapsed_clock,
            audio.sfx_player.as_mut(),
            elapsed_paused,
            audio_paused,
            wall_ms,
        );
    }

    #[allow(clippy::too_many_arguments, reason = "entry coordinator matches caller arguments")]
    pub(crate) fn poll_pause(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &crate::app::process_assets::ProcessAssets,
        strings: &crate::app::strings::Strings,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        wall_ms: u64,
    ) {
        if crate::app::match_runtime::scenario_pause::timed_pause_due(
            self.session_mode(),
            &self.match_presentation.scenario_pause,
            &self.sim_runtime,
            wall_ms,
        ) {
            self.apply_pause_service(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
                crate::sim::replay::ScenarioPauseInput::ExpireTimedPause,
            );
        }
    }

    #[allow(clippy::too_many_arguments, reason = "entry coordinator matches caller arguments")]
    pub(crate) fn apply_pause_service(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &crate::app::process_assets::ProcessAssets,
        strings: &crate::app::strings::Strings,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        input: crate::sim::replay::ScenarioPauseInput,
    ) {
        use crate::sim::scenario_session::ScenarioPauseChange;
        let change = crate::app::match_runtime::scenario_pause::apply_pause_transition(
            &mut self.sim_runtime,
            &mut self.match_diagnostics,
            input,
        );
        match change {
            ScenarioPauseChange::NoEffect => {}
            ScenarioPauseChange::Pause {
                duration,
                outermost,
                lock_input: should_lock,
            } => {
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                self.enter_pause(audio, duration, outermost, now);
                if should_lock {
                    self.apply_lock_effect(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        rules_source,
                        shell_rules,
                        process_assets,
                        strings,
                        audio,
                        settings,
                        true,
                        false,
                    );
                }
            }
            ScenarioPauseChange::Resume { unlock_input } => {
                if let Some(was_locked) = unlock_input {
                    self.apply_lock_effect(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        rules_source,
                        shell_rules,
                        process_assets,
                        strings,
                        audio,
                        settings,
                        false,
                        was_locked,
                    );
                }
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                self.resume_pause(&frontend.screen, audio, now);
            }
        }
    }

    /// Narrow borrowed command-scheduling bus (`Layer::Input`) built from
    /// disjoint fields of this match state.
    pub(crate) fn command_bus<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> crate::app::input::commands::CommandBus<'a> {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let message_env = crate::app::input::messages::MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules_source,
            shell_rules,
            settings,
        );
        crate::app::input::commands::CommandBus {
            sim_runtime: &mut self.sim_runtime,
            match_diagnostics: &self.match_diagnostics,
            live_network: self.live_network.as_ref(),
            messages: &mut self.messages,
            message_env,
        }
    }

    /// Split-borrow `&mut MatchInputState`, `&mut MatchAudioState`, and
    /// [`CommandBus`] simultaneously from disjoint fields.
    pub(crate) fn input_command_bus<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> (
        &'a mut crate::app::input::state::MatchInputState,
        &'a mut crate::app::match_audio::MatchAudioState,
        crate::app::input::commands::CommandBus<'a>,
    ) {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let message_env = crate::app::input::messages::MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules_source,
            shell_rules,
            settings,
        );
        let bus = crate::app::input::commands::CommandBus {
            sim_runtime: &mut self.sim_runtime,
            match_diagnostics: &self.match_diagnostics,
            live_network: self.live_network.as_ref(),
            messages: &mut self.messages,
            message_env,
        };
        (&mut self.input, &mut self.match_audio, bus)
    }

    /// Split-borrow [`SelectionCtx`] from disjoint match fields (`Layer::Input`).
    pub(crate) fn selection_ctx<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> crate::app::input::dispatch::SelectionCtx<'a> {
        let (ctx, _, _) = self.selection_and_gadgets_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        ctx
    }

    /// Split-borrow [`SelectionCtx`] alongside sidebar gadget state and target
    /// lines from disjoint fields (`Layer::Input`).
    pub(crate) fn selection_and_gadgets_ctx<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> (
        crate::app::input::dispatch::SelectionCtx<'a>,
        &'a mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
        &'a mut crate::app::match_runtime::tactical_queries::TargetLineState,
    ) {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let message_env = crate::app::input::messages::MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules_source,
            shell_rules,
            settings,
        );
        let show_flash_on_selecting = self.match_presentation.show_flash_on_selecting();
        let bus = crate::app::input::commands::CommandBus {
            sim_runtime: &mut self.sim_runtime,
            match_diagnostics: &self.match_diagnostics,
            live_network: self.live_network.as_ref(),
            messages: &mut self.messages,
            message_env,
        };
        let ctx = crate::app::input::dispatch::SelectionCtx {
            input: &mut self.input,
            bus,
            match_audio: &mut self.match_audio,
            beacons: &mut self.match_presentation.beacons,
            show_flash_on_selecting,
        };
        (
            ctx,
            &mut self.match_presentation.sidebar_gadget_state,
            &mut self.match_presentation.target_lines,
        )
    }

    /// Split-borrow owners for beacon placement (`Layer::Input`).
    pub(crate) fn beacon_place_ctx<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> (
        crate::app::input::dispatch::SelectionCtx<'a>,
        &'a mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
        &'a mut super::session::MatchSession,
        super::session::SessionMode,
    ) {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let message_env = crate::app::input::messages::MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules_source,
            shell_rules,
            settings,
        );
        let show_flash_on_selecting = self.match_presentation.show_flash_on_selecting();
        let bus = crate::app::input::commands::CommandBus {
            sim_runtime: &mut self.sim_runtime,
            match_diagnostics: &self.match_diagnostics,
            live_network: self.live_network.as_ref(),
            messages: &mut self.messages,
            message_env,
        };
        let ctx = crate::app::input::dispatch::SelectionCtx {
            input: &mut self.input,
            bus,
            match_audio: &mut self.match_audio,
            beacons: &mut self.match_presentation.beacons,
            show_flash_on_selecting,
        };
        (
            ctx,
            &mut self.match_presentation.sidebar_gadget_state,
            &mut self.session,
            mode,
        )
    }

    /// Split-borrow read-only picking inputs alongside [`CommandBus`] for
    /// repair/sell and power-mode clicks (`Layer::Input`).
    pub(crate) fn pick_command_bus<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> (
        &'a crate::app::input::state::MatchInputState,
        &'a crate::app::types::PaintedAnchors,
        bool,
        &'a crate::ui::sidebar::gadget_flash::SidebarGadgetState,
        crate::app::input::commands::CommandBus<'a>,
    ) {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let message_env = crate::app::input::messages::MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules_source,
            shell_rules,
            settings,
        );
        let bus = crate::app::input::commands::CommandBus {
            sim_runtime: &mut self.sim_runtime,
            match_diagnostics: &self.match_diagnostics,
            live_network: self.live_network.as_ref(),
            messages: &mut self.messages,
            message_env,
        };
        (
            &self.input,
            self.match_presentation.unit_motion.painted_anchors(),
            self.sandbox_full_visibility,
            &self.match_presentation.sidebar_gadget_state,
            bus,
        )
    }

    /// Queue one ordinary deterministic command on this match state.
    pub(crate) fn try_schedule_command(
        &mut self,
        owner: &str,
        payload: crate::sim::command::Command,
    ) -> Option<u64> {
        crate::app::input::commands::try_schedule_command(
            &mut self.sim_runtime,
            &self.match_diagnostics,
            self.live_network.as_ref(),
            owner,
            payload,
        )
    }

    /// Queue one ordinary deterministic command, posting backpressure HUD
    /// feedback if the local command queue is full.
    #[allow(clippy::too_many_arguments, reason = "entry helper forwards caller arguments")]
    pub(crate) fn schedule_command(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        sounds: &mut crate::app::ui_sound::UiSounds,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        owner: &str,
        payload: crate::sim::command::Command,
    ) {
        let mut bus = self.command_bus(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        bus.schedule(sounds, owner, payload);
    }

    /// Split-borrow `&mut MatchInputState`, [`CommandBus`], `&mut MatchAudioState`,
    /// and `&SidebarChromeLayoutSpec` for `Layer::Input` planning helpers.
    #[allow(clippy::too_many_arguments, reason = "entry helper forwards caller arguments")]
    pub(crate) fn planning_ctx<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> (
        &'a mut crate::app::input::state::MatchInputState,
        crate::app::input::commands::CommandBus<'a>,
        &'a mut crate::app::match_audio::MatchAudioState,
        &'a crate::ui::sidebar::SidebarChromeLayoutSpec,
    ) {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let message_env = crate::app::input::messages::MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules_source,
            shell_rules,
            settings,
        );
        let bus = crate::app::input::commands::CommandBus {
            sim_runtime: &mut self.sim_runtime,
            match_diagnostics: &self.match_diagnostics,
            live_network: self.live_network.as_ref(),
            messages: &mut self.messages,
            message_env,
        };
        (
            &mut self.input,
            bus,
            &mut self.match_audio,
            &self.match_presentation.sidebar_layout_spec,
        )
    }

    /// Split-borrow disjoint match owners for `Layer::Input` context orders and
    /// formation lines.
    #[allow(clippy::too_many_arguments, reason = "entry helper forwards caller arguments")]
    #[allow(clippy::type_complexity, reason = "disjoint tuple of borrowed match owners")]
    pub(crate) fn context_order_ctx<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> (
        &'a mut crate::app::input::state::MatchInputState,
        &'a crate::app::types::PaintedAnchors,
        bool,
        crate::app::input::commands::CommandBus<'a>,
        &'a mut crate::app::match_audio::MatchAudioState,
        &'a mut crate::app::match_runtime::tactical_queries::TargetLineState,
    ) {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let message_env = crate::app::input::messages::MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules_source,
            shell_rules,
            settings,
        );
        let bus = crate::app::input::commands::CommandBus {
            sim_runtime: &mut self.sim_runtime,
            match_diagnostics: &self.match_diagnostics,
            live_network: self.live_network.as_ref(),
            messages: &mut self.messages,
            message_env,
        };
        (
            &mut self.input,
            self.match_presentation.unit_motion.painted_anchors(),
            self.sandbox_full_visibility,
            bus,
            &mut self.match_audio,
            &mut self.match_presentation.target_lines,
        )
    }

    fn radar_aperture_for_hit(
        &self,
        frame: crate::ui::sidebar::SidebarFrame,
    ) -> Option<crate::ui::sidebar::Rect> {
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        {
            self.match_presentation.radar_aperture(frame)
        }
        #[cfg(not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )))]
        {
            let _ = frame;
            None
        }
    }

    /// Snapshot read-only presentation minimap hit-test facts for `Layer::Input`.
    pub(crate) fn radar_cursor_snapshot(
        &self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> crate::app::input::radar::RadarCursorSnapshot {
        use crate::app::presentation::sidebar_render as sidebar;
        let over_radar_gadget =
            sidebar::is_cursor_over_radar_gadget(platform, renderer, frontend, self, rules, settings);
        let minimap_shown = sidebar::minimap_shown(&self.match_presentation);
        let over_minimap_image =
            sidebar::is_cursor_over_minimap(platform, renderer, frontend, self, rules, settings);
        let target = if over_minimap_image {
            sidebar::minimap_input_target(platform, renderer, frontend, self, rules, settings)
        } else {
            None
        };
        crate::app::input::radar::RadarCursorSnapshot {
            over_radar_gadget,
            minimap_shown,
            over_minimap_image,
            target,
        }
    }

    /// Centre the camera on the minimap pixel under the cursor (if over the
    /// online minimap image and not on the empty Cell `(0, 0)`), resetting the
    /// native Z seed as `RadarClass::Action` does (`0x00653D7A..0x00653EBA`).
    #[allow(clippy::too_many_arguments, reason = "entry helper forwards caller arguments")]
    pub(crate) fn centre_view_from_minimap_cursor(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &mut crate::app::renderer_state::RendererState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) {
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            self.sim_runtime.rules(),
        );
        let snapshot = self.radar_cursor_snapshot(platform, renderer, frontend, rules, settings);
        if !crate::app::input::radar::should_centre_view_on_pick(snapshot) {
            return;
        }
        crate::app::presentation::sidebar_render::update_camera_from_minimap_cursor(
            platform,
            renderer,
            frontend,
            self,
            rules_source,
            shell_rules,
            settings,
        );
        // A complete redraw, and the Z seed back to DEFAULT_Z (`0x00653EA5..0x00653EBA`).
        renderer.native_z_seed.reset();
    }

    /// Snapshot presentation-side cursor hit-test facts for `Layer::Input`.
    pub(crate) fn cursor_presentation_facts<'a>(
        &'a self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> crate::app::input::cursor::CursorPresentationFacts<'a> {
        let in_game_menu_open = self.match_presentation.in_game_menu.is_open();
        let over_radar_top_button =
            crate::app::presentation::sidebar_render::current_sidebar_view(&self.match_presentation)
                .is_some_and(|view| {
                    crate::app::input::cursor::top_button_hit(
                        crate::app::presentation::sidebar_surface::sidebar_frame(
                            platform,
                            settings,
                            renderer,
                            &frontend.screen,
                            &self.match_presentation.sidebar_layout_spec,
                        ),
                        view.top_buttons.iter().map(|button| button.rect),
                        self.input.cursor_x(),
                        self.input.cursor_y(),
                    )
                });
        let radar_snapshot = self.radar_cursor_snapshot(platform, renderer, frontend, rules, settings);
        let over_sidebar_view = crate::app::input::cursor::current_sidebar_view_hit(
            platform,
            renderer,
            &frontend.screen,
            &self.input,
            &self.match_presentation.sidebar_layout_spec,
            |frame| self.radar_aperture_for_hit(frame),
            settings,
        );
        let over_left_sw_bar = self
            .match_presentation
            .sidebar_projection
            .view()
            .is_some()
            && self
                .match_presentation
                .left_sw_bar
                .contains_point(self.input.cursor_x(), self.input.cursor_y());
        let (timer_x, timer_y) = crate::app::presentation::super_timers::cursor_in_view(
            platform,
            renderer,
            &frontend.screen,
            self,
            settings,
        );
        let over_super_timer_toggle = self
            .match_presentation
            .super_timer_dock
            .over_toggle(timer_x, timer_y);
        crate::app::input::cursor::CursorPresentationFacts {
            in_game_menu_open,
            over_radar_top_button,
            radar_snapshot,
            over_sidebar_view,
            over_left_sw_bar,
            over_super_timer_toggle,
            pointer_over_chrome: self.pointer_over_chrome(),
            pointer_over_cheat_panel: crate::app::cheat_panel_runtime::pointer_over_panel(
                renderer,
                &frontend.screen,
                &self.input,
                &self.cheat_panel,
                false,
            ),
            gadgets: &self.match_presentation.sidebar_gadget_state,
            beacons: &self.match_presentation.beacons,
            painted_anchors: self.match_presentation.unit_motion.painted_anchors(),
            camera_world: self.camera_world(),
        }
    }

    /// Read or reuse the kept cursor selection and hover targets (`sim_host::home_answer`).
    pub(crate) fn cursor_targets(
        &self,
        config: &crate::app::config::Config,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> crate::app::input::cursor::CursorTargets {
        crate::app::input::cursor::CursorTargets::read(
            &self.input,
            &self.sim_runtime,
            rules,
            || self.cursor_hover_object(config, rules),
        )
    }

    /// Resolve cursor feedback for `targets`, reusing the kept answer beside a
    /// lent simulation tick.
    #[allow(clippy::too_many_arguments, reason = "entry helper forwards caller arguments")]
    pub(crate) fn current_cursor_feedback_kind(
        &self,
        platform: &crate::app::PlatformState,
        config: &crate::app::config::Config,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        targets: &crate::app::input::cursor::CursorTargets,
    ) -> Option<crate::app::types::CursorFeedbackKind> {
        crate::app::input::cursor::current_cursor_feedback_kind(
            platform,
            config,
            renderer,
            &frontend.screen,
            &self.input,
            &self.sim_runtime,
            self.sandbox_full_visibility,
            || self.cursor_presentation_facts(platform, renderer, frontend, rules, settings),
            rules,
            overlay_registry,
            settings,
            targets,
        )
    }

    /// Ask, with the world home, every kept question a draw answers beside a
    /// lent tick (`sim_host::home_answer`): cursor targets/feedback, ferry and
    /// guard-zone clicks, planning hover, and tactical tooltip.
    #[allow(clippy::too_many_arguments, reason = "entry helper forwards caller arguments")]
    pub(crate) fn answer_kept_questions(
        &self,
        platform: &crate::app::PlatformState,
        config: &crate::app::config::Config,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        strings: &crate::app::strings::Strings,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) {
        let targets = self.cursor_targets(config, rules);
        self.current_cursor_feedback_kind(
            platform,
            config,
            renderer,
            frontend,
            rules,
            overlay_registry,
            settings,
            &targets,
        );
        crate::app::input::ferry::armed_click_accepted(&self.input, &self.sim_runtime);
        crate::app::input::guard_zone::armed_click_accepted(&self.input, &self.sim_runtime);
        crate::app::input::planning_mode::hover_node(
            platform,
            renderer,
            &frontend.screen,
            &self.input,
            &self.sim_runtime,
            &self.match_presentation.sidebar_layout_spec,
            rules,
            settings,
        );
        crate::app::input::tooltips::answer_kept_tactical_tip(
            platform,
            config,
            renderer,
            frontend,
            self,
            rules,
            strings,
            settings,
        );
    }

    /// Whether the current cursor sits over the minimap or any live sidebar view.
    pub(crate) fn cursor_over_minimap_or_sidebar(
        &self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> bool {
        crate::app::presentation::sidebar_render::is_cursor_over_minimap(
            platform,
            renderer,
            frontend,
            self,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                self.sim_runtime.rules(),
            ),
            settings,
        ) || crate::app::input::cursor::current_sidebar_view_hit(
            platform,
            renderer,
            &frontend.screen,
            &self.input,
            &self.match_presentation.sidebar_layout_spec,
            |frame| self.radar_aperture_for_hit(frame),
            settings,
        )
    }

    /// Apply beacon HUD and minimap effects returned by `Layer::Match`/`Layer::Input`.
    #[allow(clippy::too_many_arguments, reason = "entry helper applies beacon presentation effects")]
    pub(crate) fn apply_beacon_effects(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        strings: &crate::app::strings::Strings,
        sounds: &mut crate::app::ui_sound::UiSounds,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        effects: super::beacons::BeaconEffects,
    ) {
        for message in effects.hud_messages {
            let mut ctx = self.message_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::messages::post_hud_message(&mut ctx, strings, sounds, message);
        }
        self.apply_beacon_minimap_effects(super::beacons::BeaconEffects {
            hud_messages: Vec::new(),
            radar_event: effects.radar_event,
            erase_minimap_coord: effects.erase_minimap_coord,
        });
    }

    /// Apply minimap radar-event and beacon-erase effects returned by `Layer::Input`.
    pub(crate) fn apply_beacon_minimap_effects(&mut self, effects: super::beacons::BeaconEffects) {
        if let Some(((rx, ry), eva)) = effects.radar_event
            && let Some(runtime) = self.sim_runtime.runtime()
        {
            let tick = runtime.simulation.session().tick();
            let rules = &runtime.resources.rules;
            if self
                .match_presentation
                .minimap
                .as_mut()
                .is_some_and(|minimap| {
                    minimap.admit_radar_event(
                        crate::sim::radar::RadarEventRequest::new(
                            crate::sim::radar::RadarEventType::BeaconPlaced,
                            rx,
                            ry,
                        ),
                        tick,
                        Some(rules),
                    )
                })
                && let Some(eva) = eva
            {
                self.match_audio.push_local_eva(eva);
            }
        }
        if let Some(coord) = effects.erase_minimap_coord
            && let Some(art) = &self.match_presentation.beacon_art
            && let Some(minimap) = &mut self.match_presentation.minimap
        {
            minimap.erase_beacon(art, coord);
        }
    }

    /// Tactical pick source bound to this match's last presented unit anchors
    /// and translucent-fog viewer (`Layer::Input` takes narrow borrows).
    pub(crate) fn presented_world<'a>(
        &'a self,
        config: &'a crate::app::config::Config,
        rules: Option<&'a crate::rules::ruleset::RuleSet>,
        sim: &'a crate::sim::world::Simulation,
    ) -> crate::app::input::entity_pick::PresentedWorld<'a> {
        crate::app::input::entity_pick::presented_for(
            config,
            &self.sim_runtime,
            self.sandbox_full_visibility,
            Some(self.match_presentation.unit_motion.painted_anchors()),
            rules,
            sim,
        )
    }

    /// One-frame tactical pick at the cursor for the local player, using the
    /// home frame's pre-filtered screen spans when the world is home.
    pub(crate) fn cursor_hover_object(
        &self,
        config: &crate::app::config::Config,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Option<crate::app::input::entity_pick::HoverObject> {
        let host = &self.sim_runtime;
        let sim = &host.runtime()?.simulation;
        let frame = (!host.is_lent())
            .then(|| self.match_presentation.frame(host))
            .flatten();
        let spans = frame
            .as_deref()
            .map(|frame| frame.display_members(sim).pick_spans());
        let owner = self.local_player_owner()?;
        let (world_x, world_y) = crate::app::input::camera::screen_point_to_world(
            &self.input,
            self.input.cursor_x(),
            self.input.cursor_y(),
        );
        crate::app::input::entity_pick::tactical_hover_object_at_point(
            self.presented_world(config, rules, sim),
            spans,
            world_x,
            world_y,
            owner,
            self.sandbox_full_visibility,
            self.sim_runtime.campaign_input_locked(self.session_mode()),
        )
    }

    /// Narrow borrowed message-posting context (`Layer::Messages`) built from
    /// disjoint fields of this match state and its shell inputs.
    pub(crate) fn message_ctx<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> crate::app::input::messages::MessageCtx<'a> {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            self.sim_runtime.rules(),
        );
        crate::app::input::messages::MessageCtx::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules,
            &mut self.messages,
            settings,
        )
    }

    /// Narrow borrowed message-posting context when the caller does not have
    /// `ShellRules` (falls back to the active match's rules).
    pub(crate) fn message_ctx_match_rules<'a>(
        &'a mut self,
        platform: &crate::app::PlatformState,
        renderer: &'a crate::app::renderer_state::RendererState,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        frontend: &crate::app::frontend::state::FrontendState,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> crate::app::input::messages::MessageCtx<'a> {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let rules = self.sim_runtime.rules();
        crate::app::input::messages::MessageCtx::from_parts(
            platform,
            renderer,
            diag,
            &frontend.screen,
            scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            &self.match_diagnostics,
            &self.sim_runtime,
            &self.match_presentation.house_color_map,
            rules,
            &mut self.messages,
            settings,
        )
    }

    /// Immutable view of the running simulation (F10): the read boundary
    /// presentation cones consume. `None` outside a match. Sites that also
    /// hold `&mut` match parts keep the `sim_runtime` field chain and call
    /// `rt.view()` directly for split borrows.
    pub(crate) fn sim_view(&self) -> Option<crate::sim::runtime::SimView<'_>> {
        self.sim_runtime.runtime().map(|rt| rt.view())
    }

    /// Current terrain authority, replaced together with the running world on
    /// map load and restore. No presentation height projection is retained.
    pub(crate) fn resolved_terrain(
        &self,
    ) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim_runtime.runtime()?.simulation.resolved_terrain()
    }

    /// The immutable base resolved-terrain template for the active match
    /// (static rendering + restore); never the live sim grid.
    pub(crate) fn terrain_template(
        &self,
    ) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim_runtime
            .runtime()
            .and_then(|rt| rt.resources.terrain_template.as_ref())
    }

    /// Bring VERA's colour override up to date with the world, as the local
    /// house sees it: the relation bands (Alt+A) or the team bands (Alt+T),
    /// whichever toggle is on.
    pub(crate) fn refresh_relation_colors(&mut self) {
        // Teams are the match's REAL launch teams and never change, while the
        // alliance graph does; cache them the first time a team-colour view
        // asks, and never rebuild per frame.
        if self.match_presentation.team_colors && self.match_presentation.team_by_owner.is_none() {
            let teams = self.launch_teams_by_owner();
            self.match_presentation.team_by_owner = Some(teams);
        }
        let Some(runtime) = self.sim_runtime.runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        let local = if sim.session().replay_observer() {
            None
        } else {
            scenario_local_owner(sim)
        };
        let map = self.match_presentation.colour_override(
            sim,
            local,
            self.match_presentation.team_by_owner.as_ref(),
            &runtime.resources.rules.enemy_team_palette,
        );
        self.match_presentation.set_colour_override(map);
    }

    /// Each launched House's real team, keyed by its owner name in upper case.
    /// `normalized_launch_slots`' `owner_name` is exactly the name the sim
    /// interner registered for that house. An observer's seat carries no team:
    /// it has no side to colour.
    fn launch_teams_by_owner(&self) -> std::collections::HashMap<String, Option<u8>> {
        let launch = self
            .session
            .network_setup()
            .or_else(|| self.startup.offline_launch());
        let mut teams = std::collections::HashMap::new();
        let Some(launch) = launch else {
            return teams;
        };
        for slot in crate::sim::scenario_bootstrap::normalized_launch_slots(launch) {
            let team = match slot.team() {
                crate::skirmish_launch::LaunchTeam::Team(team) => Some(team),
                crate::skirmish_launch::LaunchTeam::None => None,
            };
            teams.insert(
                slot.owner_name.to_ascii_uppercase(),
                if slot.observer { None } else { team },
            );
        }
        teams
    }
}

fn multiplayer_pause_reached(
    pause: crate::net::live_commands::MultiplayerPauseStatus,
    next_frame: u32,
    transaction_pending: bool,
) -> bool {
    pause.available && pause.paused && next_frame > pause.frame && !transaction_pending
}

/// `result_waits` is VERA's: a published result the exit router leaves
/// waiting for a commander clip. Native routes a result after the frame that
/// publishes it, so its score time ends on that frame; the clip's own pause
/// and resume must not restart the clock.
fn elapsed_clock_pause_for_screen(
    screen: &crate::ui::game_screen::GameScreen,
    mode: super::session::SessionMode,
    menu_open: bool,
    movie_paused: bool,
    scenario_paused: bool,
    result_waits: bool,
) -> bool {
    matches!(screen, crate::ui::game_screen::GameScreen::InGame)
        && (movie_paused
            || result_waits
            || (menu_open && !mode.is_network())
            || super::scenario_pause::blocks_main_tick(mode, scenario_paused))
}

/// A retained runtime can outlive its tactical screen. This is a physical
/// audio/presentation query; it never retires saved simulation pause credits.
fn presentation_pause_for_screen(
    screen: &crate::ui::game_screen::GameScreen,
    local_pause: bool,
    scenario: Option<&crate::sim::scenario_session::ScenarioSession>,
) -> bool {
    matches!(screen, crate::ui::game_screen::GameScreen::InGame)
        && (local_pause || scenario.is_some_and(|session| session.scenario_paused()))
}

fn held_session_mode(
    session: &super::session::MatchSession,
    world: Option<&crate::sim::scenario_session::ScenarioSession>,
) -> super::session::SessionMode {
    session.shell_mode().unwrap_or_else(|| {
        world
            .expect("only an installed world holds GameMode")
            .game_mode()
    })
}

#[cfg(all(test, tests_app_match_host))]
mod tests {
    use super::{
        elapsed_clock_pause_for_screen, held_session_mode, multiplayer_pause_reached,
        presentation_pause_for_screen,
    };
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext, SessionMode};
    use crate::sim::world::Simulation;
    use crate::ui::game_screen::GameScreen;

    #[test]
    fn shared_pause_waits_for_the_complete_barrier_and_survives_pending_resume() {
        let mut pause = crate::net::live_commands::MultiplayerPauseStatus {
            available: true,
            paused: true,
            frame: 42,
            epoch: 1,
            pending: false,
        };
        assert!(!multiplayer_pause_reached(pause, 42, false));
        assert!(!multiplayer_pause_reached(pause, 43, true));
        assert!(multiplayer_pause_reached(pause, 43, false));
        pause.pending = true;
        assert!(multiplayer_pause_reached(pause, 43, false));
        pause.paused = false;
        assert!(!multiplayer_pause_reached(pause, 43, false));
    }

    #[test]
    fn game_mode_reads_from_its_one_holder() {
        let mut session = MatchSession::default();
        let mut world = Simulation::with_seed(0);
        world.install_session_mode(SessionMode::Skirmish);
        // Process start: the shell holds 0 even beside a retained world.
        assert_eq!(held_session_mode(&session, None), SessionMode::Campaign);
        assert_eq!(
            held_session_mode(&session, Some(world.session())),
            SessionMode::Campaign
        );
        session.begin_offline(SessionMode::Skirmish, None);
        session.hand_mode_to_world(world.session().game_mode());
        assert_eq!(
            held_session_mode(&session, Some(world.session())),
            SessionMode::Skirmish
        );
        // A shell write after the match takes it back from the finished world.
        session.enter_network(NetworkReturnContext::Wol);
        assert_eq!(
            held_session_mode(&session, Some(world.session())),
            SessionMode::Wol
        );
    }

    /// A result the exit router leaves waiting for a commander clip keeps the
    /// score clock stopped, although the clip itself does not pause the match.
    #[test]
    fn a_result_waiting_for_a_clip_keeps_the_score_clock_stopped() {
        let paused = |result_waits| {
            elapsed_clock_pause_for_screen(
                &GameScreen::InGame,
                SessionMode::Skirmish,
                false,
                false,
                false,
                result_waits,
            )
        };
        assert!(!paused(false));
        assert!(paused(true));
    }

    #[test]
    fn retained_pause_does_not_leak_into_result_or_shell_audio() {
        assert!(elapsed_clock_pause_for_screen(
            &GameScreen::InGame,
            SessionMode::Skirmish,
            true,
            false,
            false,
            false
        ));
        assert!(!elapsed_clock_pause_for_screen(
            &GameScreen::InGame,
            SessionMode::Wol,
            true,
            false,
            true,
            false
        ));
        assert!(elapsed_clock_pause_for_screen(
            &GameScreen::InGame,
            SessionMode::Wol,
            true,
            true,
            false,
            false
        ));
        let mut sim = Simulation::with_seed(0);
        sim.publish_scenario_started();
        sim.pause_scenario_for_test(2);
        assert!(presentation_pause_for_screen(
            &GameScreen::InGame,
            false,
            Some(sim.session())
        ));
        // Score entry retains ScenarioStarted until Continue; it is not the
        // presentation-lifetime boundary. Shell return retains the runtime too.
        for screen in [
            GameScreen::MissionResult {
                title: String::new(),
                detail: String::new(),
            },
            GameScreen::MainMenu,
            GameScreen::Loading,
        ] {
            assert!(
                !presentation_pause_for_screen(&screen, false, Some(sim.session())),
                "{screen:?}"
            );
        }
        // A failed load returning to the current world must retain the hold.
        assert!(sim.session().scenario_pause_timed());
        assert!(presentation_pause_for_screen(
            &GameScreen::InGame,
            false,
            Some(sim.session())
        ));
        sim.expire_scenario_pause_for_test();
        assert!(!presentation_pause_for_screen(
            &GameScreen::InGame,
            false,
            Some(sim.session())
        ));
        assert!(presentation_pause_for_screen(
            &GameScreen::InGame,
            true,
            Some(sim.session())
        ));
    }

    /// Root crate tests must keep the inline-tick guarantee even though
    /// `SimHost` lives in `vera20k-app-match` (compiled with `test-support`
    /// rather than `cfg(test)`).
    #[test]
    fn root_tests_keep_sim_host_inline_tick_policy() {
        let host = super::super::sim_host::SimHost::new();
        assert!(!host.thread_enabled());
        assert!(!super::super::sim_host::sim_thread_always());
    }

    /// Releasing `debug_pause` while another pause reason (e.g. an open menu,
    /// radar movie, or spectate hold) still holds the match must keep the match
    /// paused and must not reset the frame pacer.
    #[cfg(feature = "dev-overlays")]
    #[test]
    fn paused_excluding_debug_pause_preserves_overlapping_pause_reasons() {
        assert!(!super::local_pause_excluding_debug_pause(
            false, false, false, false, false
        ));
        assert!(super::local_pause_excluding_debug_pause(
            true, false, false, false, false
        ));
        assert!(super::local_pause_excluding_debug_pause(
            false, false, false, true, false
        ));
        assert!(super::local_pause_excluding_debug_pause(
            false, false, false, false, true
        ));

        let mut debug_pause = true;
        let mut pacer = crate::app::match_runtime::frame_pacer::LocalFramePacer::default();
        pacer.record_admitted_frame(1_000);
        assert_eq!(pacer.last_frame_start(1_050), Some(1_000));

        // Overlapping pause (menu open) stays true independent of `debug_pause`.
        let other_paused = super::local_pause_excluding_debug_pause(true, false, false, false, false);
        assert!(other_paused);
        crate::app::input::dispatch::toggle_debug_pause_flags(
            &mut pacer,
            &mut debug_pause,
            other_paused,
        );
        assert!(!debug_pause);
        assert!(
            debug_pause || other_paused,
            "overlapping pause must remain active"
        );
        assert_eq!(
            pacer.last_frame_start(1_050),
            Some(1_000),
            "pacer must not reset while another pause reason still holds the match"
        );

        // Once the overlapping pause clears, releasing a sole debug pause resets the pacer.
        debug_pause = true;
        let other_paused =
            super::local_pause_excluding_debug_pause(false, false, false, false, false);
        assert!(!other_paused);
        crate::app::input::dispatch::toggle_debug_pause_flags(
            &mut pacer,
            &mut debug_pause,
            other_paused,
        );
        assert!(!(debug_pause || other_paused));
        assert_eq!(pacer.last_frame_start(1_050), None);
    }
}

fn local_pause_excluding_debug_pause(
    menu_open: bool,
    narrative_sync: bool,
    spectate_hold: bool,
    spectate_pause: bool,
    radar_movie_pause: bool,
) -> bool {
    menu_open || narrative_sync || spectate_hold || spectate_pause || radar_movie_pause
}

/// Native current House A83D4C is saved67F802, loaded67F9F3 and swizzled67FA0E.
/// Do not retain a separate app owner across Simulation replacement or infer it
/// from selection/human flags. Save validation owns reference validity.
pub(crate) fn scenario_local_owner(simulation: &crate::sim::world::Simulation) -> Option<&str> {
    simulation
        .session()
        .current_house()
        .map(|owner| simulation.interner().resolve(owner))
}
