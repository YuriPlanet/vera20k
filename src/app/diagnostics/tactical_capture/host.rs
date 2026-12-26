//! Narrow host boundary between `tactical_capture` (`Layer::Capture`) and the
//! root client shell (`Layer::Entry`).
//!
//! Replaces `&mut AppState`, `&FrontendState`, `&MatchState`, and direct
//! `App::*` / `input_driver` / `loading::pump` / `persistence::commands` /
//! `sim_tick_driver` calls with narrow borrows of lower-layer owners plus a
//! plain value command/reply channel.

use anyhow::Result;

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::cheat_panel::CheatPanelState;
use crate::app::config::Config;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::frontend_owners::{MainMenuOwner, SkirmishAuxOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::camera::CameraWorld;
use crate::app::input::cursor::CursorTargets;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::messages::MatchMessagesState;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::frame_pacer::ScenarioElapsedClock;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::sim_tick::ExactStepReceipt;
use crate::app::match_runtime::startup::MatchStartup;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{
    PresentationFrontend, PresentationMatch, PresentationMatchFlags, PresentationMatchMut,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::process_random::ProcessRandom;
use crate::app::renderer_state::RendererState;
use crate::app::shell_random_map::AcceptedRandomMapLaunch;
use crate::app::shell_rules::ShellRules;
use crate::app::strings::Strings;
use crate::app::types::CursorFeedbackKind;
use crate::app::ui_modules::UiModules;
use crate::net::live_commands::LiveCommandSession;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::runtime::SimView;
use crate::ui::game_screen::GameScreen;
use crate::ui::skirmish_shell::SkirmishShellState;

/// Narrow read-only shell/frontend view for `tactical_capture`.
#[derive(Clone, Copy)]
pub struct TacticalFrontendView<'a> {
    pub chrome: &'a ShellChromeOwner,
    pub main_menu: &'a MainMenuOwner,
    pub multiplayer_shell_runtime: &'a MultiplayerShellRuntime,
    pub main_menu_dialog_open: bool,
    pub replays_playing: bool,
}

impl<'a> TacticalFrontendView<'a> {
    pub fn main_menu_dialog_open(&self) -> bool {
        self.main_menu_dialog_open
    }

    pub fn presentation_view(self, mode: SessionMode) -> PresentationFrontend<'a> {
        presentation_frontend_view(
            self.chrome,
            self.main_menu,
            self.multiplayer_shell_runtime,
            self.replays_playing,
            mode,
        )
    }
}

pub fn presentation_frontend_view<'a>(
    chrome: &'a ShellChromeOwner,
    main_menu: &'a MainMenuOwner,
    multiplayer_shell_runtime: &'a MultiplayerShellRuntime,
    replays_playing: bool,
    mode: SessionMode,
) -> PresentationFrontend<'a> {
    PresentationFrontend {
        screen: chrome.screen(),
        rules_source: chrome.rules_source(),
        scroll_text: multiplayer_shell_runtime.scroll_text(mode),
        replays_playing,
        keyboard_dialog_open: main_menu.keyboard_dialog().is_some(),
        online_buddies: false,
    }
}

/// Narrow read-only match view for `tactical_capture`.
pub struct TacticalMatchView<'a> {
    pub startup: &'a MatchStartup,
    pub session: &'a MatchSession,
    pub session_mode: SessionMode,
    pub sim_runtime: &'a SimHost,
    pub input: &'a MatchInputState,
    pub messages: &'a MatchMessagesState,
    pub match_presentation: &'a MatchPresentationState,
    pub match_audio: &'a MatchAudioState,
    pub match_diagnostics: &'a MatchDiagnosticsState,
    pub menus: &'a MatchMenusState,
    pub live_network: Option<&'a LiveCommandSession>,
    pub ui_modules: Option<&'a UiModules>,
    pub cheat_panel: &'a CheatPanelState,
    pub map_source: Option<&'a crate::map::source::LoadedMapSource>,
    pub paused: bool,
    pub configured_input_delay_ticks: u64,
    pub presentation_flags: PresentationMatchFlags,
}

impl TacticalMatchView<'_> {
    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn session_mode(&self) -> SessionMode {
        self.session_mode
    }

    pub fn local_player_owner(&self) -> Option<&str> {
        self.sim_runtime.local_player_owner()
    }

    pub fn sim_view(&self) -> Option<SimView<'_>> {
        self.sim_runtime.runtime().map(|rt| rt.view())
    }

    pub fn terrain_template(&self) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim_runtime
            .runtime()
            .and_then(|rt| rt.resources.terrain_template.as_ref())
    }

    pub fn presentation_view(&self) -> PresentationMatch<'_> {
        PresentationMatch {
            session: self.session,
            sim_runtime: self.sim_runtime,
            input: self.input,
            messages: self.messages,
            match_presentation: self.match_presentation,
            match_diagnostics: self.match_diagnostics,
            live_network: self.live_network,
            ui_modules: self.ui_modules,
            flags: self.presentation_flags,
        }
    }

    pub fn presentation_view_for_cursor(
        &self,
        renderer: &RendererState,
        screen: &GameScreen,
    ) -> PresentationMatch<'_> {
        let mut view = self.presentation_view();
        view.flags.pointer_over_panel = crate::app::cheat_panel_runtime::pointer_over_panel(
            renderer,
            screen,
            self.input,
            self.cheat_panel,
            false,
        );
        view
    }

    pub fn cursor_targets(&self, config: &Config, rules: Option<&RuleSet>) -> CursorTargets {
        self.presentation_view().cursor_targets(config, rules)
    }

    pub fn current_cursor_feedback_kind(
        &self,
        platform: &PlatformState,
        config: &Config,
        renderer: &RendererState,
        frontend: &TacticalFrontendView<'_>,
        rules: Option<&RuleSet>,
        overlay_registry: Option<&OverlayTypeRegistry>,
        settings: &RetailOptionsProfile,
        targets: &CursorTargets,
    ) -> Option<CursorFeedbackKind> {
        self.presentation_view_for_cursor(renderer, frontend.chrome.screen())
            .current_cursor_feedback_kind(
                platform,
                config,
                renderer,
                frontend.chrome.screen(),
                rules,
                overlay_registry,
                settings,
                targets,
            )
    }

    pub fn software_cursor_active(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &TacticalFrontendView<'_>,
        rules: Option<&RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> bool {
        crate::app::frontend::skirmish_shell_render::software_cursor_active(
            platform,
            renderer,
            shell_art,
            frontend.chrome.screen(),
            frontend.main_menu.shell_error().is_some(),
            self.sim_runtime,
            self.match_presentation,
            self.menus,
            self.paused,
            rules,
            settings,
        )
    }
}

/// Narrow mutable match sub-owners for `tactical_capture`.
pub struct TacticalMatchMut<'a> {
    pub startup: &'a MatchStartup,
    pub session: &'a mut MatchSession,
    pub session_mode: SessionMode,
    pub sim_runtime: &'a mut SimHost,
    pub input: &'a mut MatchInputState,
    pub messages: &'a mut MatchMessagesState,
    pub match_presentation: &'a mut MatchPresentationState,
    pub match_audio: &'a mut MatchAudioState,
    pub match_diagnostics: &'a mut MatchDiagnosticsState,
    pub menus: &'a MatchMenusState,
    pub live_network: Option<&'a LiveCommandSession>,
    pub ui_modules: &'a mut Option<UiModules>,
    pub scenario_elapsed_clock: &'a mut ScenarioElapsedClock,
    pub cheat_panel: &'a CheatPanelState,
    pub map_source: Option<&'a crate::map::source::LoadedMapSource>,
    pub paused: bool,
    pub configured_input_delay_ticks: u64,
    pub presentation_flags: PresentationMatchFlags,
}

impl TacticalMatchMut<'_> {
    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn session_mode(&self) -> SessionMode {
        self.session_mode
    }

    pub fn local_player_owner(&self) -> Option<&str> {
        self.sim_runtime.local_player_owner()
    }

    pub fn as_view(&self) -> TacticalMatchView<'_> {
        TacticalMatchView {
            startup: self.startup,
            session: self.session,
            session_mode: self.session_mode,
            sim_runtime: self.sim_runtime,
            input: self.input,
            messages: self.messages,
            match_presentation: self.match_presentation,
            match_audio: self.match_audio,
            match_diagnostics: self.match_diagnostics,
            menus: self.menus,
            live_network: self.live_network,
            ui_modules: self.ui_modules.as_ref(),
            cheat_panel: self.cheat_panel,
            map_source: self.map_source,
            paused: self.paused,
            configured_input_delay_ticks: self.configured_input_delay_ticks,
            presentation_flags: self.presentation_flags,
        }
    }

    pub fn camera_mut(&mut self) -> (&mut MatchInputState, CameraWorld<'_>) {
        let world = CameraWorld {
            sim_runtime: self.sim_runtime,
            sidebar_layout_spec: self.match_presentation.sidebar_layout_spec(),
            terrain_rect: self.match_presentation.map_view().terrain_rect(),
            scroll_rate: self.match_presentation.in_game_options().scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
            panel_dragged: self.cheat_panel.is_dragging(),
        };
        (self.input, world)
    }

    pub fn presentation_mut(&mut self) -> PresentationMatchMut<'_> {
        PresentationMatchMut {
            startup: self.startup,
            session: self.session,
            sim_runtime: self.sim_runtime,
            input: self.input,
            messages: self.messages,
            match_presentation: self.match_presentation,
            match_audio: self.match_audio,
            match_diagnostics: self.match_diagnostics,
            live_network: self.live_network,
            ui_modules: self.ui_modules,
            scenario_elapsed_clock: self.scenario_elapsed_clock,
            flags: self.presentation_flags,
        }
    }

    pub fn presentation_mut_for_cursor(
        &mut self,
        renderer: &RendererState,
        screen: &GameScreen,
    ) -> PresentationMatchMut<'_> {
        let pointer_over_panel = crate::app::cheat_panel_runtime::pointer_over_panel(
            renderer,
            screen,
            self.input,
            self.cheat_panel,
            false,
        );
        let mut view = self.presentation_mut();
        view.flags.pointer_over_panel = pointer_over_panel;
        view
    }

    pub fn try_schedule_command(&mut self, owner: &str, payload: Command) -> Option<u64> {
        crate::app::input::commands::try_schedule_command(
            self.sim_runtime,
            self.match_diagnostics,
            self.live_network,
            owner,
            payload,
        )
    }
}

/// Read-only bundle of lower-layer owners lent to `tactical_capture`.
pub struct TacticalCaptureOwners<'a> {
    pub platform: &'a PlatformState,
    pub renderer: &'a RendererState,
    pub frontend: TacticalFrontendView<'a>,
    pub skirmish_shell_state: &'a SkirmishShellState,
    pub skirmish_aux: &'a SkirmishAuxOwner,
    pub shell_rules: &'a ShellRules,
    pub process_assets: &'a ProcessAssets,
    pub settings: &'a RetailOptionsProfile,
    pub audio: &'a AppAudioRuntime,
    pub match_state: TacticalMatchView<'a>,
}

/// Mutable bundle of lower-layer owners lent to `tactical_capture`.
pub struct TacticalCaptureOwnersMut<'a> {
    pub platform: &'a mut PlatformState,
    pub config: &'a Config,
    pub renderer: &'a mut RendererState,
    pub diag: &'a mut DiagnosticsState,
    pub shell_art: &'a mut ShellArt,
    pub chrome: &'a mut ShellChromeOwner,
    pub main_menu: &'a MainMenuOwner,
    pub skirmish_shell_state: &'a mut SkirmishShellState,
    pub skirmish_aux: &'a mut SkirmishAuxOwner,
    pub multiplayer_shell_runtime: &'a mut MultiplayerShellRuntime,
    pub main_menu_dialog_open: bool,
    pub replays_playing: bool,
    pub maps: &'a Maps,
    pub shell_rules: &'a ShellRules,
    pub process_assets: &'a mut ProcessAssets,
    pub strings: &'a Strings,
    pub settings: &'a RetailOptionsProfile,
    pub audio: &'a mut AppAudioRuntime,
    pub random: &'a ProcessRandom,
    pub match_state: TacticalMatchMut<'a>,
}

impl TacticalCaptureOwnersMut<'_> {
    pub fn frontend_view(&self) -> TacticalFrontendView<'_> {
        TacticalFrontendView {
            chrome: self.chrome,
            main_menu: self.main_menu,
            multiplayer_shell_runtime: self.multiplayer_shell_runtime,
            main_menu_dialog_open: self.main_menu_dialog_open,
            replays_playing: self.replays_playing,
        }
    }
}

/// Plain Entry commands issued by `tactical_capture` to the root shell.
pub enum TacticalCaptureCommand {
    BeginAcceptedSkirmishLoading {
        startup: Box<crate::app::match_bootstrap::PreparedMatchStartup>,
        accepted_random_map: Option<Box<AcceptedRandomMapLaunch>>,
    },
    PollRandomMapGeneration,
    AcceptRandomMapSetup,
    AdvanceExactStep,
    CursorMovedInGame,
    MouseInput {
        button: winit::event::MouseButton,
        state: winit::event::ElementState,
    },
    InGameKeyEdge {
        physical: winit::keyboard::KeyCode,
        logical: winit::keyboard::Key,
        location: winit::keyboard::KeyLocation,
        state: winit::event::ElementState,
        repeat: bool,
    },
    PumpSavedGameLoad,
}

/// Plain Entry replies returned by [`TacticalCaptureHost::dispatch`].
pub enum TacticalCaptureReply {
    Done,
    ExactStep(ExactStepReceipt),
    SavedGameLoad(Option<bool>),
}

/// One pointer message sent to the dropship loadout screen during a map
/// observation capture, in capture pixels.
#[derive(Clone, Debug)]
pub struct DropshipPointerStep {
    pub at: [i32; 2],
    /// `move`, `down`, `up` or `right`.
    pub button: String,
}

/// What the Entry shell captured from the open dropship loadout screen.
pub struct DropshipLoadoutCapture {
    /// Pixels of the loadout screen as opened.
    pub open: Vec<u8>,
    /// Pixels after the profile's picks and pointer messages.
    pub picked: Vec<u8>,
    /// Candidate ids, money and accepted/refused picks.
    pub receipt: serde_json::Value,
}

/// Narrow Entry host seam implemented once by the root client shell.
pub trait TacticalCaptureHost {
    fn owners(&self) -> TacticalCaptureOwners<'_>;
    fn owners_mut(&mut self) -> TacticalCaptureOwnersMut<'_>;
    fn dispatch(&mut self, command: TacticalCaptureCommand) -> Result<TacticalCaptureReply>;

    /// Renders the open dropship loadout screen, applies the profile's picks
    /// and pointer messages, commits them, closes the modal and returns the
    /// before/after pixels with the receipt. The Entry shell owns the screen's
    /// renderer and modal transition, so the capture layer asks for it here.
    fn capture_dropship_loadout(
        &mut self,
        picks: &[String],
        pointer: &[DropshipPointerStep],
        width: u32,
        height: u32,
    ) -> Result<DropshipLoadoutCapture>;
}
