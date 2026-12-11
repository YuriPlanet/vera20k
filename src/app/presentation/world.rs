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
use crate::map::basic::BasicSection;
use crate::net::live_commands::LiveCommandSession;
use crate::ui::game_screen::GameScreen;

/// Narrow read-only shell/frontend facts consumed by `Layer::Presentation`.
#[derive(Clone, Copy)]
pub(crate) struct PresentationFrontend<'a> {
    pub(crate) screen: &'a GameScreen,
    pub(crate) rules_source: RulesSource,
    pub(crate) scroll_text: bool,
    pub(crate) replays_playing: bool,
    pub(crate) keyboard_dialog_open: bool,
}

/// Plain scalar match flags projected from `Layer::Entry` (`MatchState` + `MatchMenusState`)
/// for `Layer::Presentation` without naming `MatchState` or `Layer::Menus`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PresentationMatchFlags {
    pub(crate) sandbox_full_visibility: bool,
    pub(crate) debug_pause: bool,
    pub(crate) spectate_hold: bool,
    pub(crate) spectate_pause: bool,
    pub(crate) menu_open: bool,
    pub(crate) surrender_menu_open: bool,
    pub(crate) has_scenario_exit: bool,
    pub(crate) frame_stopped: bool,
}

/// Shared read-only view of disjoint lower-layer match owners for `Layer::Presentation`.
#[derive(Clone, Copy)]
pub(crate) struct PresentationMatch<'a> {
    pub(crate) startup: &'a MatchStartup,
    pub(crate) session: &'a MatchSession,
    pub(crate) sim_runtime: &'a SimHost,
    pub(crate) input: &'a MatchInputState,
    pub(crate) messages: &'a MatchMessagesState,
    pub(crate) match_presentation: &'a MatchPresentationState,
    pub(crate) match_audio: &'a MatchAudioState,
    pub(crate) match_diagnostics: &'a MatchDiagnosticsState,
    pub(crate) live_network: Option<&'a LiveCommandSession>,
    pub(crate) ui_modules: Option<&'a UiModules>,
    pub(crate) scenario_elapsed_clock: &'a ScenarioElapsedClock,
    pub(crate) map_basic: &'a BasicSection,
    pub(crate) flags: PresentationMatchFlags,
}

/// Disjoint mutable borrow bundle of lower-layer match owners for `Layer::Presentation`.
pub(crate) struct PresentationMatchMut<'a> {
    pub(crate) startup: &'a MatchStartup,
    pub(crate) session: &'a MatchSession,
    pub(crate) sim_runtime: &'a mut SimHost,
    pub(crate) input: &'a mut MatchInputState,
    pub(crate) messages: &'a mut MatchMessagesState,
    pub(crate) match_presentation: &'a mut MatchPresentationState,
    pub(crate) match_audio: &'a mut MatchAudioState,
    pub(crate) match_diagnostics: &'a mut MatchDiagnosticsState,
    pub(crate) live_network: Option<&'a LiveCommandSession>,
    pub(crate) ui_modules: &'a mut Option<UiModules>,
    pub(crate) scenario_elapsed_clock: &'a mut ScenarioElapsedClock,
    pub(crate) map_basic: &'a BasicSection,
    pub(crate) flags: PresentationMatchFlags,
}

impl<'a> PresentationMatch<'a> {
    pub(crate) fn sandbox_full_visibility(&self) -> bool {
        self.flags.sandbox_full_visibility
    }

    pub(crate) fn menu_open(&self) -> bool {
        self.flags.menu_open
    }

    pub(crate) fn surrender_menu_open(&self) -> bool {
        self.flags.surrender_menu_open
    }

    pub(crate) fn has_scenario_exit(&self) -> bool {
        self.flags.has_scenario_exit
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
                self.match_presentation.narrative_sync.pending(),
                self.flags.spectate_hold,
                self.flags.spectate_pause,
                self.match_presentation
                    .radar_anim
                    .as_ref()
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
        self.match_presentation.narrative_sync.pending()
            || elapsed_clock_pause_for_screen(
                screen,
                self.session_mode(),
                self.flags.menu_open,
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

    pub(crate) fn camera_world(&self) -> CameraWorld<'_> {
        CameraWorld {
            sim_runtime: self.sim_runtime,
            sidebar_layout_spec: &self.match_presentation.sidebar_layout_spec,
            terrain_rect: self
                .match_presentation
                .terrain_grid
                .as_ref()
                .map(|grid| (grid.origin_x, grid.origin_y, grid.world_width, grid.world_height)),
            scroll_rate: self.match_presentation.in_game_options.scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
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
            Some(self.match_presentation.unit_motion.painted_anchors()),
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

    pub(crate) fn radar_cursor_snapshot(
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

    pub(crate) fn cursor_targets(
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
            startup: self.startup,
            session: self.session,
            sim_runtime: self.sim_runtime,
            input: self.input,
            messages: self.messages,
            match_presentation: self.match_presentation,
            match_audio: self.match_audio,
            match_diagnostics: self.match_diagnostics,
            live_network: self.live_network,
            ui_modules: self.ui_modules.as_ref(),
            scenario_elapsed_clock: self.scenario_elapsed_clock,
            map_basic: self.map_basic,
            flags: self.flags,
        }
    }

    pub(crate) fn session_mode(&self) -> SessionMode {
        self.as_view().session_mode()
    }

    pub(crate) fn is_watching(&self) -> bool {
        self.as_view().is_watching()
    }

    pub(crate) fn watching_whole_map(&self) -> bool {
        self.as_view().watching_whole_map()
    }

    pub(crate) fn watcher_catching_up(&self, now_ms: u32) -> bool {
        self.as_view().watcher_catching_up(now_ms)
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
            sidebar_layout_spec: &self.match_presentation.sidebar_layout_spec,
            terrain_rect: self
                .match_presentation
                .terrain_grid
                .as_ref()
                .map(|grid| (grid.origin_x, grid.origin_y, grid.world_width, grid.world_height)),
            scroll_rate: self.match_presentation.in_game_options.scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
        }
    }

    pub(crate) fn camera_mut(&mut self) -> (&mut MatchInputState, CameraWorld<'_>) {
        let world = CameraWorld {
            sim_runtime: self.sim_runtime,
            sidebar_layout_spec: &self.match_presentation.sidebar_layout_spec,
            terrain_rect: self
                .match_presentation
                .terrain_grid
                .as_ref()
                .map(|grid| (grid.origin_x, grid.origin_y, grid.world_width, grid.world_height)),
            scroll_rate: self.match_presentation.in_game_options.scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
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
            &self.match_presentation.sidebar_layout_spec,
            self.match_diagnostics,
            self.sim_runtime,
            &self.match_presentation.house_color_map,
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
    ) -> (&'b mut MatchInputState, CommandBus<'b>) {
        let message_env = MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            frontend.screen,
            frontend.scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            self.match_diagnostics,
            self.sim_runtime,
            &self.match_presentation.house_color_map,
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
        (self.input, bus)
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
        let show_flash = self.match_presentation.show_flash_on_selecting();
        let message_env = MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            frontend.screen,
            frontend.scroll_text,
            &self.match_presentation.sidebar_layout_spec,
            self.match_diagnostics,
            self.sim_runtime,
            &self.match_presentation.house_color_map,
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
            beacons: &mut self.match_presentation.beacons,
            show_flash_on_selecting: show_flash,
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
            &self.match_presentation.sidebar_layout_spec,
            self.match_diagnostics,
            self.sim_runtime,
            &self.match_presentation.house_color_map,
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

    #[allow(clippy::too_many_arguments, reason = "presentation helper forwards caller arguments")]
    pub(crate) fn centre_view_from_minimap_cursor(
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
