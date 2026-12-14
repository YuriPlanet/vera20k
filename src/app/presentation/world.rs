//! Narrow presentation-layer borrow views (`Layer::Presentation`).
//!
//! Replaces upward `&MatchState` / `&mut MatchState` and `&FrontendState`
//! parameters across `Layer::Presentation` with disjoint borrows of
//! `Layer::Leaf`, `Layer::Match`, `Layer::Input`, and `Layer::Presentation`
//! owners plus plain scalar state facts from `Layer::Entry`.

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::input::camera::CameraWorld;
use crate::app::input::commands::CommandBus;
use crate::app::input::dispatch::SelectionCtx;
use crate::app::input::messages::{MatchMessagesState, MessageCtx, MessageEnv};
use crate::app::input::state::MatchInputState;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::frame_pacer::ScenarioElapsedClock;
use crate::app::match_runtime::scenario_pause::{
    elapsed_clock_pause_for_screen, held_session_mode, local_pause_excluding_debug_pause,
    multiplayer_pause_reached, presentation_pause_for_screen,
};
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::startup::MatchStartup;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::shell_rules::{RulesSource, ShellRules, active_rules};
use crate::app::ui_modules::UiModules;
use crate::net::live_commands::LiveCommandSession;
use crate::ui::game_screen::GameScreen;

/// Narrow read-only shell/frontend facts consumed by `Layer::Presentation`.
#[derive(Clone, Copy)]
pub struct PresentationFrontend<'a> {
    pub screen: &'a GameScreen,
    pub rules_source: RulesSource,
    pub scroll_text: bool,
    pub replays_playing: bool,
    pub keyboard_dialog_open: bool,
    /// An online match whose service pages players outside it (VERA's chat
    /// box sends its PMs to them as pages).
    pub online_pages: bool,
}

/// Plain scalar match flags projected from `Layer::Entry` (`MatchState` + `MatchMenusState`)
/// for `Layer::Presentation` without naming `MatchState` or `Layer::Menus`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PresentationMatchFlags {
    pub sandbox_full_visibility: bool,
    pub debug_pause: bool,
    pub spectate_hold: bool,
    pub spectate_pause: bool,
    pub menu_open: bool,
    pub surrender_menu_open: bool,
    pub has_scenario_exit: bool,
    pub scenario_exit_verdict: Option<crate::sim::house_state::HouseOutcomeKind>,
    pub pointer_over_cheat_panel: bool,
    pub cheat_panel_dragging: bool,
}

/// Shared read-only view of disjoint lower-layer match owners for `Layer::Presentation`.
#[derive(Clone, Copy)]
pub struct PresentationMatch<'a> {
    pub session: &'a MatchSession,
    pub sim_runtime: &'a SimHost,
    pub input: &'a MatchInputState,
    pub messages: &'a MatchMessagesState,
    pub match_presentation: &'a MatchPresentationState,
    pub match_diagnostics: &'a MatchDiagnosticsState,
    pub live_network: Option<&'a LiveCommandSession>,
    pub ui_modules: Option<&'a UiModules>,
    pub flags: PresentationMatchFlags,
}

/// Disjoint mutable borrow bundle of lower-layer match owners for `Layer::Presentation`.
pub struct PresentationMatchMut<'a> {
    pub startup: &'a MatchStartup,
    pub session: &'a MatchSession,
    pub sim_runtime: &'a mut SimHost,
    pub input: &'a mut MatchInputState,
    pub messages: &'a mut MatchMessagesState,
    pub match_presentation: &'a mut MatchPresentationState,
    pub match_audio: &'a mut MatchAudioState,
    pub match_diagnostics: &'a mut MatchDiagnosticsState,
    pub live_network: Option<&'a LiveCommandSession>,
    pub ui_modules: &'a mut Option<UiModules>,
    pub scenario_elapsed_clock: &'a mut ScenarioElapsedClock,
    pub flags: PresentationMatchFlags,
}

impl<'a> PresentationMatch<'a> {
    pub(crate) fn sandbox_full_visibility(&self) -> bool {
        self.flags.sandbox_full_visibility
    }

    pub(crate) fn menu_open(&self) -> bool {
        self.flags.menu_open
    }

    pub fn surrender_menu_open(&self) -> bool {
        self.flags.surrender_menu_open
    }

    pub(crate) fn has_scenario_exit(&self) -> bool {
        self.flags.has_scenario_exit
    }

    pub(crate) fn scenario_exit_verdict(&self) -> Option<crate::sim::house_state::HouseOutcomeKind> {
        self.flags.scenario_exit_verdict
    }

    pub(crate) fn radar_aperture_for_hit(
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

    pub(crate) fn session_mode(&self) -> SessionMode {
        held_session_mode(
            self.session,
            self.sim_runtime.runtime().map(|rt| rt.simulation.session()),
        )
    }

    pub(crate) fn local_player_owner(&self) -> Option<&str> {
        self.sim_runtime.local_player_owner()
    }

    pub(crate) fn is_input_locked(&self) -> bool {
        crate::app::input::campaign_input::is_locked(self.sim_runtime, self.session_mode())
    }

    pub(crate) fn is_watching(&self) -> bool {
        crate::app::match_runtime::watching::active_parts(self.session, self.live_network.is_some())
    }

    pub(crate) fn watching_whole_map(&self) -> bool {
        crate::app::match_runtime::watching::whole_map_parts(
            self.sim_runtime,
            self.session,
            self.live_network.is_some(),
        )
    }

    pub(crate) fn watcher_catching_up(&self, now_ms: u32) -> bool {
        crate::app::match_runtime::watching::catching_up_parts(
            self.session,
            self.live_network,
            self.sim_runtime,
            now_ms,
        )
    }

    pub(crate) fn local_paused(&self) -> bool {
        self.flags.debug_pause
            || local_pause_excluding_debug_pause(
                self.flags.menu_open,
                self.match_presentation.effects().narrative_sync().pending(),
                self.flags.spectate_hold,
                self.flags.spectate_pause,
                self.match_presentation
                    .radar()
                    .radar_anim()
                    .is_some_and(|radar| radar.movie_pause()),
            )
    }

    pub(crate) fn multiplayer_paused(&self) -> bool {
        self.live_network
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

    pub(crate) fn paused(&self) -> bool {
        self.local_paused() || self.multiplayer_paused()
    }

    pub(crate) fn presentation_paused(&self, screen: &GameScreen) -> bool {
        presentation_pause_for_screen(
            screen,
            self.paused(),
            self.sim_runtime.runtime().map(|rt| rt.simulation.session()),
        )
    }

    pub(crate) fn elapsed_clock_paused(&self, screen: &GameScreen) -> bool {
        self.match_presentation.effects().narrative_sync().pending()
            || elapsed_clock_pause_for_screen(
                screen,
                self.session_mode(),
                self.flags.menu_open,
                self.match_presentation
                    .radar()
                    .radar_anim()
                    .is_some_and(|radar| radar.movie_pause()),
                self.sim_runtime
                    .runtime()
                    .is_some_and(|runtime| runtime.simulation.session().scenario_paused()),
                self.match_presentation
                    .effects()
                    .commander_feedback()
                    .result_waits(),
            )
    }

    pub(crate) fn camera_world(self) -> CameraWorld<'a> {
        CameraWorld {
            sim_runtime: self.sim_runtime,
            sidebar_layout_spec: self.match_presentation.sidebar_layout_spec(),
            terrain_rect: self.match_presentation.map_view().terrain_rect(),
            scroll_rate: self.match_presentation.in_game_options().scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
            cheat_panel_dragging: self.flags.cheat_panel_dragging,
        }
    }

    pub(crate) fn pointer_over_chrome(&self) -> bool {
        let (px, py) = self.input.cursor_px();
        crate::app::input::chrome_input::control_at(self.match_presentation, px, py)
    }

    pub(crate) fn sim_view(&self) -> Option<crate::sim::runtime::SimView<'_>> {
        self.sim_runtime.runtime().map(|rt| rt.view())
    }

    pub(crate) fn resolved_terrain(
        &self,
    ) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim_runtime.runtime()?.simulation.resolved_terrain()
    }

    pub(crate) fn terrain_template(
        &self,
    ) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim_runtime
            .runtime()
            .and_then(|rt| rt.resources.terrain_template.as_ref())
    }

    pub(crate) fn presented_world<'b>(
        &'b self,
        config: &'b crate::app::config::Config,
        rules: Option<&'b crate::rules::ruleset::RuleSet>,
        sim: &'b crate::sim::world::Simulation,
    ) -> crate::app::input::entity_pick::PresentedWorld<'b> {
        crate::app::input::entity_pick::presented_for(
            config,
            self.sim_runtime,
            self.flags.sandbox_full_visibility,
            Some(self.match_presentation.effects().unit_motion().painted_anchors()),
            rules,
            sim,
        )
    }

    pub(crate) fn cursor_hover_object(
        &self,
        config: &crate::app::config::Config,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Option<crate::app::input::entity_pick::HoverObject> {
        let host = self.sim_runtime;
        let sim = &host.runtime()?.simulation;
        let frame = (!host.is_lent())
            .then(|| self.match_presentation.frame(host))
            .flatten();
        let spans = frame
            .as_deref()
            .map(|frame| frame.display_members(sim).pick_spans());
        let owner = self.local_player_owner()?;
        let (world_x, world_y) = crate::app::input::camera::screen_point_to_world(
            self.input,
            self.input.cursor_x(),
            self.input.cursor_y(),
        );
        crate::app::input::entity_pick::tactical_hover_object_at_point(
            self.presented_world(config, rules, sim),
            spans,
            world_x,
            world_y,
            owner,
            self.flags.sandbox_full_visibility,
            self.sim_runtime.campaign_input_locked(self.session_mode()),
        )
    }

    pub fn radar_cursor_snapshot(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        screen: &GameScreen,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> crate::app::input::radar::RadarCursorSnapshot {
        use crate::app::presentation::sidebar_render as sidebar;
        let over_radar_gadget = sidebar::is_cursor_over_radar_gadget(
            platform,
            renderer,
            screen,
            self.sim_runtime,
            self.input,
            self.match_presentation,
            rules,
            settings,
        );
        let minimap_shown = sidebar::minimap_shown(self.match_presentation);
        let over_minimap_image = sidebar::is_cursor_over_minimap(
            platform,
            renderer,
            screen,
            self.sim_runtime,
            self.input,
            self.match_presentation,
            rules,
            settings,
        );
        let target = if over_minimap_image {
            sidebar::minimap_input_target(
                platform,
                renderer,
                screen,
                self.sim_runtime,
                self.input,
                self.match_presentation,
                rules,
                settings,
            )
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

    pub fn cursor_presentation_facts(
        self,
        platform: &PlatformState,
        renderer: &RendererState,
        screen: &GameScreen,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> crate::app::input::cursor::CursorPresentationFacts<'a> {
        let in_game_menu_open = self.flags.menu_open;
        let over_radar_top_button =
            crate::app::presentation::sidebar_render::current_sidebar_view(self.match_presentation)
                .is_some_and(|view| {
                    crate::app::input::cursor::top_button_hit(
                        crate::app::presentation::sidebar_surface::sidebar_frame(
                            platform,
                            settings,
                            renderer,
                            screen,
                            self.match_presentation.sidebar_layout_spec(),
                        ),
                        view.top_buttons.iter().map(|button| button.rect),
                        self.input.cursor_x(),
                        self.input.cursor_y(),
                    )
                });
        let radar_snapshot = self.radar_cursor_snapshot(platform, renderer, screen, rules, settings);
        let over_sidebar_view = crate::app::input::cursor::current_sidebar_view_hit(
            platform,
            renderer,
            screen,
            self.input,
            self.match_presentation.sidebar_layout_spec(),
            |frame| self.radar_aperture_for_hit(frame),
            settings,
        );
        let over_left_sw_bar = (self
            .match_presentation
            .sidebar()
            .projection()
            .view()
            .is_some()
            && self
                .match_presentation
                .sidebar()
                .left_sw_bar()
                .contains_point(self.input.cursor_x(), self.input.cursor_y()))
            || self
                .match_presentation
                .sidebar()
                .watcher_offer()
                .contains_point(self.input.cursor_x(), self.input.cursor_y());
        let (timer_x, timer_y) = crate::app::presentation::super_timers::cursor_in_view(
            platform,
            renderer,
            screen,
            self,
            settings,
        );
        let over_super_timer_toggle = self
            .match_presentation
            .super_timers()
            .dock()
            .over_toggle(timer_x, timer_y);
        crate::app::input::cursor::CursorPresentationFacts {
            in_game_menu_open,
            over_radar_top_button,
            radar_snapshot,
            over_sidebar_view,
            over_left_sw_bar,
            over_super_timer_toggle,
            pointer_over_chrome: self.pointer_over_chrome(),
            pointer_over_cheat_panel: self.flags.pointer_over_cheat_panel,
            gadgets: self.match_presentation.sidebar().gadgets(),
            beacons: self.match_presentation.beacons(),
            painted_anchors: self.match_presentation.effects().unit_motion().painted_anchors(),
            camera_world: self.camera_world(),
        }
    }

    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub fn current_cursor_feedback_kind(
        &self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        screen: &GameScreen,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        settings: &RetailOptionsProfile,
        targets: &crate::app::input::cursor::CursorTargets,
    ) -> Option<crate::app::types::CursorFeedbackKind> {
        crate::app::input::cursor::current_cursor_feedback_kind(
            platform,
            config,
            renderer,
            screen,
            self.input,
            self.sim_runtime,
            self.flags.sandbox_full_visibility,
            || self.cursor_presentation_facts(platform, renderer, screen, rules, settings),
            rules,
            overlay_registry,
            settings,
            targets,
        )
    }

    pub fn cursor_targets(
        &self,
        config: &crate::app::config::Config,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> crate::app::input::cursor::CursorTargets {
        crate::app::input::cursor::CursorTargets::read(
            self.input,
            self.sim_runtime,
            rules,
            || self.cursor_hover_object(config, rules),
        )
    }
}

impl<'a> PresentationMatchMut<'a> {
    pub(crate) fn as_view(&self) -> PresentationMatch<'_> {
        PresentationMatch {
            session: self.session,
            sim_runtime: self.sim_runtime,
            input: self.input,
            messages: self.messages,
            match_presentation: self.match_presentation,
            match_diagnostics: self.match_diagnostics,
            live_network: self.live_network,
            ui_modules: self.ui_modules.as_ref(),
            flags: self.flags,
        }
    }

    pub(crate) fn session_mode(&self) -> SessionMode {
        self.as_view().session_mode()
    }

    pub(crate) fn sandbox_full_visibility(&self) -> bool {
        self.flags.sandbox_full_visibility
    }

    pub(crate) fn paused(&self) -> bool {
        self.as_view().paused()
    }

    pub(crate) fn is_input_locked(&self) -> bool {
        self.as_view().is_input_locked()
    }

    pub(crate) fn presentation_paused(&self, screen: &GameScreen) -> bool {
        self.as_view().presentation_paused(screen)
    }

    pub(crate) fn elapsed_clock_paused(&self, screen: &GameScreen) -> bool {
        self.as_view().elapsed_clock_paused(screen)
    }

    pub(crate) fn camera_world(&self) -> CameraWorld<'_> {
        CameraWorld {
            sim_runtime: self.sim_runtime,
            sidebar_layout_spec: self.match_presentation.sidebar_layout_spec(),
            terrain_rect: self.match_presentation.map_view().terrain_rect(),
            scroll_rate: self.match_presentation.in_game_options().scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
            cheat_panel_dragging: self.flags.cheat_panel_dragging,
        }
    }

    pub(crate) fn camera_mut(&mut self) -> (&mut MatchInputState, CameraWorld<'_>) {
        let world = CameraWorld {
            sim_runtime: self.sim_runtime,
            sidebar_layout_spec: self.match_presentation.sidebar_layout_spec(),
            terrain_rect: self.match_presentation.map_view().terrain_rect(),
            scroll_rate: self.match_presentation.in_game_options().scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
            cheat_panel_dragging: self.flags.cheat_panel_dragging,
        };
        (self.input, world)
    }

    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub(crate) fn command_bus<'b>(
        &'b mut self,
        platform: &PlatformState,
        renderer: &'b RendererState,
        diag: &DiagnosticsState,
        frontend: PresentationFrontend<'_>,
        shell_rules: &'b ShellRules,
        settings: &RetailOptionsProfile,
    ) -> CommandBus<'b> {
        let message_env = MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            frontend.screen,
            frontend.scroll_text,
            self.match_presentation.sidebar_layout_spec(),
            self.match_diagnostics,
            self.sim_runtime,
            self.match_presentation.house_color_map(),
            frontend.rules_source,
            shell_rules,
            settings,
        );
        CommandBus {
            sim_runtime: self.sim_runtime,
            match_diagnostics: self.match_diagnostics,
            live_network: self.live_network,
            messages: self.messages,
            message_env,
        }
    }

    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub(crate) fn input_command_bus<'b>(
        &'b mut self,
        platform: &PlatformState,
        renderer: &'b RendererState,
        diag: &DiagnosticsState,
        frontend: PresentationFrontend<'_>,
        shell_rules: &'b ShellRules,
        settings: &RetailOptionsProfile,
    ) -> (&'b mut MatchInputState, &'b mut MatchAudioState, CommandBus<'b>) {
        let message_env = MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            frontend.screen,
            frontend.scroll_text,
            self.match_presentation.sidebar_layout_spec(),
            self.match_diagnostics,
            self.sim_runtime,
            self.match_presentation.house_color_map(),
            frontend.rules_source,
            shell_rules,
            settings,
        );
        let bus = CommandBus {
            sim_runtime: self.sim_runtime,
            match_diagnostics: self.match_diagnostics,
            live_network: self.live_network,
            messages: self.messages,
            message_env,
        };
        (self.input, self.match_audio, bus)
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
            self.match_presentation.effects_mut().scenario_pause_mut(),
            self.scenario_elapsed_clock,
            mode,
            audio.sfx_player.as_mut(),
            duration,
            outermost,
            wall_ms,
        );
    }

    pub(crate) fn resume_pause(
        &mut self,
        screen: &GameScreen,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        wall_ms: u64,
    ) {
        let elapsed_paused = self.elapsed_clock_paused(screen);
        let audio_paused = self.presentation_paused(screen);
        crate::app::match_runtime::scenario_pause::resume_with_owners(
            self.scenario_elapsed_clock,
            audio.sfx_player.as_mut(),
            elapsed_paused,
            audio_paused,
            wall_ms,
        );
    }

    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub(crate) fn selection_ctx<'b>(
        &'b mut self,
        platform: &PlatformState,
        renderer: &'b RendererState,
        diag: &DiagnosticsState,
        frontend: PresentationFrontend<'_>,
        shell_rules: &'b ShellRules,
        settings: &RetailOptionsProfile,
    ) -> SelectionCtx<'b> {
        let parts = self.match_presentation.selection_parts_mut();
        let message_env = MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            frontend.screen,
            frontend.scroll_text,
            parts.sidebar_layout_spec,
            self.match_diagnostics,
            self.sim_runtime,
            parts.house_color_map,
            frontend.rules_source,
            shell_rules,
            settings,
        );
        let bus = CommandBus {
            sim_runtime: self.sim_runtime,
            match_diagnostics: self.match_diagnostics,
            live_network: self.live_network,
            messages: self.messages,
            message_env,
        };
        SelectionCtx {
            input: self.input,
            bus,
            match_audio: self.match_audio,
            beacons: parts.beacons,
            show_flash_on_selecting: parts.show_flash_on_selecting,
        }
    }

    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub(crate) fn message_ctx<'b>(
        &'b mut self,
        platform: &PlatformState,
        renderer: &'b RendererState,
        diag: &DiagnosticsState,
        frontend: PresentationFrontend<'_>,
        shell_rules: &'b ShellRules,
        settings: &RetailOptionsProfile,
    ) -> MessageCtx<'b> {
        let rules = active_rules(frontend.rules_source, shell_rules, self.sim_runtime.rules());
        MessageCtx::from_parts(
            platform,
            renderer,
            diag,
            frontend.screen,
            frontend.scroll_text,
            self.match_presentation.sidebar_layout_spec(),
            self.match_diagnostics,
            self.sim_runtime,
            self.match_presentation.house_color_map(),
            rules,
            self.messages,
            settings,
        )
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub(crate) fn message_ctx_match_rules<'b>(
        &'b mut self,
        platform: &PlatformState,
        renderer: &'b RendererState,
        diag: &DiagnosticsState,
        frontend: PresentationFrontend<'_>,
        settings: &RetailOptionsProfile,
    ) -> MessageCtx<'b> {
        let rules = self.sim_runtime.rules();
        MessageCtx::from_parts(
            platform,
            renderer,
            diag,
            frontend.screen,
            frontend.scroll_text,
            self.match_presentation.sidebar_layout_spec(),
            self.match_diagnostics,
            self.sim_runtime,
            self.match_presentation.house_color_map(),
            rules,
            self.messages,
            settings,
        )
    }

    pub(crate) fn try_schedule_command(
        &mut self,
        owner: &str,
        payload: crate::sim::command::Command,
    ) -> Option<u64> {
        crate::app::input::commands::try_schedule_command(
            self.sim_runtime,
            self.match_diagnostics,
            self.live_network,
            owner,
            payload,
        )
    }

    #[allow(clippy::too_many_arguments, reason = "presentation coordinator forwards caller arguments")]
    pub fn apply_lock_effect(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: PresentationFrontend<'_>,
        rules_source: RulesSource,
        shell_rules: &ShellRules,
        process_assets: &crate::app::process_assets::ProcessAssets,
        strings: &crate::app::strings::Strings,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        settings: &RetailOptionsProfile,
        locked: bool,
        was_locked: bool,
    ) {
        if locked {
            crate::app::input::chrome_input::cancel(self.match_presentation);
        }
        crate::app::input::campaign_input::apply_input_lock_transition(
            self.input, locked, was_locked,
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

    /// Apply a scenario pause transition. Returns `true` when the transition
    /// acquired the campaign input lock (so higher-layer overlays cancel any
    /// active pointer gesture).
    #[allow(clippy::too_many_arguments, reason = "presentation coordinator forwards caller arguments")]
    pub fn apply_pause_service(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: PresentationFrontend<'_>,
        rules_source: RulesSource,
        shell_rules: &ShellRules,
        process_assets: &crate::app::process_assets::ProcessAssets,
        strings: &crate::app::strings::Strings,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        settings: &RetailOptionsProfile,
        input: crate::sim::replay::ScenarioPauseInput,
    ) -> bool {
        use crate::sim::scenario_session::ScenarioPauseChange;
        let change = crate::app::match_runtime::scenario_pause::apply_pause_transition(
            self.sim_runtime,
            self.match_diagnostics,
            input,
        );
        let mut lock_acquired = false;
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
                    lock_acquired = true;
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
                self.resume_pause(frontend.screen, audio, now);
            }
        }
        lock_acquired
    }

    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub fn centre_view_from_minimap_cursor(
        &mut self,
        platform: &PlatformState,
        renderer: &mut RendererState,
        screen: &GameScreen,
        rules_source: RulesSource,
        shell_rules: &ShellRules,
        settings: &RetailOptionsProfile,
    ) {
        let rules = active_rules(rules_source, shell_rules, self.sim_runtime.rules());
        let snapshot = self
            .as_view()
            .radar_cursor_snapshot(platform, renderer, screen, rules, settings);
        if !crate::app::input::radar::should_centre_view_on_pick(snapshot) {
            return;
        }
        crate::app::presentation::sidebar_render::update_camera_from_minimap_cursor(
            platform,
            renderer,
            screen,
            self,
            rules_source,
            shell_rules,
            settings,
        );
        // A complete redraw, and the Z seed back to DEFAULT_Z.
        renderer.native_z_seed.reset();
    }

    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub(crate) fn schedule_command(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: PresentationFrontend<'_>,
        shell_rules: &ShellRules,
        sounds: &mut crate::app::ui_sound::UiSounds,
        settings: &RetailOptionsProfile,
        owner: &str,
        payload: crate::sim::command::Command,
    ) {
        let mut bus = self.command_bus(platform, renderer, diag, frontend, shell_rules, settings);
        bus.schedule(sounds, owner, payload);
    }
}
