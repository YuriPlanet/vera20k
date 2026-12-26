//! Narrow host boundary between `shell_capture` (`Layer::Capture`) and the
//! root client shell (`Layer::Entry`).
//!
//! Replaces `&mut AppState`, `&FrontendState`, `&MatchState`, `&LoadingScreen`,
//! `&MoviePlayer<MovieReturn>`, and direct `App::*` / `online_driver` /
//! `input_driver` / `menus_driver` / `in_game_dispatch` / `persistence::commands`
//! / `sim_tick_driver` / `shell_driver` / `shell_wol_driver` calls with narrow
//! borrows of lower-layer owners plus a plain value command/reply channel.

use std::path::PathBuf;

use anyhow::Result;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key, KeyCode, KeyLocation};

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::cheat_panel::CheatPanelState;
use crate::app::config::Config;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::credits_roll::CreditsReturn;
use crate::app::frontend::frontend_owners::{
    CampaignShellOwner, MainMenuOwner, ScorePagesOwner, SkirmishAuxOwner,
};
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::online_owners::{
    MultiplayerSetupOwner, OnlineRoomPrefsOwner, WolAccountOwner, WolPreferencesOwner,
};
use crate::app::frontend::quit_cascade::QuitCascade;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_transition::{ShellFrameWave, ShellSlideContext, ShellSlideKind};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::frontend::spawn_ini::SpawnRequest;
use crate::app::input::camera::CameraWorld;
use crate::app::input::chrome_input::ChromeRoute;
use crate::app::input::commands::CommandBus;
use crate::app::input::cursor::CursorTargets;
use crate::app::input::entity_pick::PresentedWorld;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::messages::{MatchMessagesState, MessageEnv};
use crate::app::input::state::MatchInputState;
use crate::app::lan_service::LanService;
use crate::app::maps::Maps;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_bootstrap::PreparedCampaignStartup;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_protocol::network_setup::NetworkSetupEvent;
use crate::app::match_runtime::frame_pacer::ScenarioElapsedClock;
use crate::app::match_runtime::network_failure::NetworkFailureModal;
use crate::app::match_runtime::network_match::NetworkMatchWait;
use crate::app::match_runtime::scenario_exit::{ScenarioExitCascade, ScenarioOutcomeVoiceWait};
use crate::app::match_runtime::session::CooperativeRoundEvent;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::sim_tick::ExactStepReceipt;
use crate::app::match_runtime::startup::MatchStartup;
use crate::app::mods::Mods;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{
    PresentationFrontend, PresentationMatch, PresentationMatchFlags, PresentationMatchMut,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::process_exit::ProcessExit;
use crate::app::process_random::ProcessRandom;
use crate::app::recent_replays::ReplayPage;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::services_protocol::WolServiceEvent;
use crate::app::shell_lan::{ChatTargets, LanLobbyStep, LanShellRuntime};
use crate::app::shell_network_setup::{HostOptions, NetworkSetupProtocol, SetupViewContext};
use crate::app::shell_random_map::RandomMapLeave;
use crate::app::shell_rules::{RulesSource, ShellRules};
use crate::app::shell_skirmish::{ChooseMapLeave, SkirmishLeave};
use crate::app::shell_wol::buddies::WolBuddies;
use crate::app::shell_wol::lobby::WolLobbyGlobals;
use crate::app::shell_wol::login_info::LoginInfo;
use crate::app::shell_wol::{OnlineCleanup, WolProvider, WolVisit};
use crate::app::strings::Strings;
use crate::app::ui_modules::UiModules;
use crate::app::ui_sound::UiSounds;
use crate::map::basic::BasicSection;
use crate::map::source::LoadedMapSource;
use crate::net::live_commands::LiveCommandSession;
use crate::render::loading_screen_chrome::LoadingArtVariant;
use crate::rules::campaign_loading::CampaignScenarioNames;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::world::Simulation;
use crate::ui::main_menu_shell::MainMenuShellAction;
use crate::ui::multiplayer_setup::SetupAction;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::abort::AbortButton;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::saved_file_input::BrowserInputResult;
use crate::ui::sidebar::SidebarAction;
use crate::ui::single_player_shell::SinglePlayerShellAction;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::ui::wol_login::WolCredential;

/// Read-only projection of `FrontendState::shell_exit`.
#[derive(Clone, Copy, Default)]
pub struct ShellExitView<'a> {
    pub kind_wave: Option<(ShellSlideKind, &'a ShellFrameWave)>,
}

impl<'a> ShellExitView<'a> {
    pub fn is_some(self) -> bool {
        self.kind_wave.is_some()
    }

    pub fn is_none(self) -> bool {
        self.kind_wave.is_none()
    }

    pub fn wave(self, kind: ShellSlideKind) -> Option<&'a ShellFrameWave> {
        self.kind_wave
            .and_then(|(active, wave)| (active == kind).then_some(wave))
    }
}

/// Read-only projection of `AppState::movie_player` without naming `MovieReturn`.
#[derive(Clone, Copy)]
pub struct ShellMoviePlayerView {
    pub playing: bool,
    pub displayed_frame: Option<usize>,
}

impl ShellMoviePlayerView {
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn displayed_frame(&self) -> Option<usize> {
        self.displayed_frame
    }
}

/// Plain projection of `loading::pump::NextLoadingFrame`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureLoadingFrame {
    Blank,
    First,
    Later,
}

/// Plain projection of `loading::pump::NetworkLoadingParticipantPresentation`.
#[derive(Clone, Copy, Debug)]
pub struct CaptureNetworkLoadingParticipant<'a> {
    pub label: &'a str,
    pub art: Option<LoadingArtVariant>,
}

/// Plain projection of `loading::pump::NetworkLoadingPresentation`.
#[derive(Clone, Debug)]
pub struct CaptureNetworkLoadingPresentation<'a> {
    pub local_player_index: usize,
    pub art: Option<LoadingArtVariant>,
    pub participants: Vec<CaptureNetworkLoadingParticipant<'a>>,
    pub atlas_ready: bool,
}

/// Read-only projection of `LoadingScreen` facts inspected by `shell_capture`.
#[derive(Clone)]
pub struct ShellLoadingView<'a> {
    pub is_loading: bool,
    pub campaign_startup: Option<&'a PreparedCampaignStartup>,
    pub map_source: Option<&'a LoadedMapSource>,
    pub next_native_frame: Option<CaptureLoadingFrame>,
    pub network_presentation: Option<CaptureNetworkLoadingPresentation<'a>>,
}

impl<'a> ShellLoadingView<'a> {
    pub fn is_loading(&self) -> bool {
        self.is_loading
    }

    pub fn campaign_startup(&self) -> Option<&'a PreparedCampaignStartup> {
        self.campaign_startup
    }

    pub fn map_source(&self) -> Option<&'a LoadedMapSource> {
        self.map_source
    }

    pub fn next_native_frame(&self) -> Option<CaptureLoadingFrame> {
        self.next_native_frame
    }

    pub fn network_presentation(&self) -> Option<&CaptureNetworkLoadingPresentation<'a>> {
        self.network_presentation.as_ref()
    }
}

/// Read-only projection of `MatchState::map_meta`.
#[derive(Clone, Copy)]
pub struct ShellMapMetaView<'a> {
    pub basic: &'a BasicSection,
    pub source: Option<&'a LoadedMapSource>,
}

impl<'a> ShellMapMetaView<'a> {
    pub fn basic(&self) -> &'a BasicSection {
        self.basic
    }

    pub fn source(&self) -> Option<&'a LoadedMapSource> {
        self.source
    }
}

/// Read-only projection of `MatchState::control` flags inspected by `shell_capture`.
#[derive(Clone, Copy, Default)]
pub struct ShellControlView {
    pub sandbox_full_visibility: bool,
    pub scenario_restart_requested: bool,
    pub debug_pause: bool,
    pub spectate_hold: bool,
    pub spectate_pause: bool,
}

impl ShellControlView {
    pub fn sandbox_full_visibility(&self) -> bool {
        self.sandbox_full_visibility
    }

    pub fn scenario_restart_requested(&self) -> bool {
        self.scenario_restart_requested
    }
}

fn live_session_mode(session: &MatchSession, sim_runtime: &SimHost) -> SessionMode {
    crate::app::match_runtime::scenario_pause::held_session_mode(
        session,
        sim_runtime.runtime().map(|rt| rt.simulation.session()),
    )
}

fn live_paused(
    control: ShellControlView,
    menus: &MatchMenusState,
    match_presentation: &MatchPresentationState,
    live_network: Option<&LiveCommandSession>,
    sim_runtime: &SimHost,
) -> bool {
    if control.debug_pause {
        return true;
    }
    let local = crate::app::match_runtime::scenario_pause::local_pause_excluding_debug_pause(
        menus.is_open(),
        match_presentation.effects().narrative_sync().pending(),
        control.spectate_hold,
        control.spectate_pause,
        match_presentation
            .radar()
            .radar_anim()
            .is_some_and(|radar| radar.movie_pause()),
    );
    let multiplayer = live_network
        .and_then(|live| live.multiplayer_pause())
        .zip(sim_runtime.runtime())
        .is_some_and(|(pause, runtime)| {
            crate::app::match_runtime::scenario_pause::multiplayer_pause_reached(
                pause,
                runtime.simulation.session().binary_frame(),
                runtime.simulation.pending_network_wait(),
            )
        });
    local || multiplayer
}

fn live_presentation_flags(
    control: ShellControlView,
    menus: &MatchMenusState,
    scenario_exit: Option<&ScenarioExitCascade>,
    cheat_panel: &CheatPanelState,
) -> PresentationMatchFlags {
    PresentationMatchFlags {
        sandbox_full_visibility: control.sandbox_full_visibility,
        debug_pause: control.debug_pause,
        spectate_hold: control.spectate_hold,
        spectate_pause: control.spectate_pause,
        menu_open: menus.is_open(),
        surrender_menu_open: menus.in_game_menu() == InGameMenuState::Surrender,
        has_scenario_exit: scenario_exit.is_some(),
        scenario_exit_verdict: scenario_exit.and_then(|exit| exit.verdict()),
        pointer_over_panel: false,
        panel_dragged: cheat_panel.is_dragging(),
    }
}

/// Narrow read-only view of lower-layer frontend owners for `shell_capture`.
#[derive(Clone, Copy)]
pub struct ShellFrontendView<'a> {
    pub chrome: &'a ShellChromeOwner,
    pub main_menu: &'a MainMenuOwner,
    pub campaign_shell: &'a CampaignShellOwner,
    pub scores: &'a ScorePagesOwner,
    pub skirmish_aux: &'a SkirmishAuxOwner,
    pub skirmish_shell_state: &'a SkirmishShellState,
    pub multiplayer_shell_runtime: &'a MultiplayerShellRuntime,
    pub shell_exit: ShellExitView<'a>,
    pub quit_cascade: Option<&'a QuitCascade>,
    pub wol: Option<&'a WolVisit>,
    pub online_cleanup: &'a OnlineCleanup,
    pub wol_account: &'a WolAccountOwner,
    pub wol_test_buddies: &'a [String],
    pub lan: Option<&'a LanShellRuntime>,
    pub network_setup_protocol: Option<&'a NetworkSetupProtocol>,
    pub multiplayer_setup: &'a MultiplayerSetupOwner,
    pub room_prefs: &'a OnlineRoomPrefsOwner,
    pub wol_buddies: &'a WolBuddies,
    pub wol_lobby_globals: &'a WolLobbyGlobals,
    pub wol_preferences: &'a WolPreferencesOwner,
    pub replays: &'a ReplayPage,
    pub login_info: &'a LoginInfo,
    pub mods: &'a Mods,
    pub updater_holds_main_menu: bool,
}

impl<'a> ShellFrontendView<'a> {
    pub fn main_menu_dialog_open(&self) -> bool {
        self.main_menu.dialog_open()
    }

    pub fn slide_context(&self) -> ShellSlideContext<'_> {
        ShellSlideContext {
            chrome: self.chrome,
            main_menu: self.main_menu,
            skirmish_shell_state: self.skirmish_shell_state,
            scores: self.scores,
            campaign_shell: self.campaign_shell,
            replays: self.replays,
            updater_holds_main_menu: self.updater_holds_main_menu,
            quit_cascade: self.quit_cascade,
            wol: self.wol,
            network_setup_protocol: self.network_setup_protocol,
            shell_exit_active: self.shell_exit.is_some(),
        }
    }

    pub fn presentation_view(&self, mode: SessionMode) -> PresentationFrontend<'_> {
        PresentationFrontend {
            screen: self.chrome.screen(),
            rules_source: self.chrome.rules_source(),
            scroll_text: self.multiplayer_shell_runtime.scroll_text(mode),
            replays_playing: self.replays.playing(),
            keyboard_dialog_open: self.main_menu.keyboard_dialog().is_some(),
            online_buddies: false,
        }
    }

    pub fn setup_view_ctx<'b>(
        &'b self,
        session: &'b MatchSession,
        session_mode: SessionMode,
    ) -> SetupViewContext<'b> {
        SetupViewContext {
            wol: self.wol,
            wol_lobby_globals: self.wol_lobby_globals,
            protocol: self.network_setup_protocol,
            multiplayer_setup: self.multiplayer_setup.as_ref(),
            multiplayer_shell_runtime: self.multiplayer_shell_runtime,
            skirmish_shell_state: self.skirmish_shell_state,
            session,
            session_mode,
        }
    }
}

/// Narrow mutable view of lower-layer frontend owners for `shell_capture`.
pub struct ShellFrontendMut<'a> {
    pub chrome: &'a mut ShellChromeOwner,
    pub main_menu: &'a mut MainMenuOwner,
    pub campaign_shell: &'a mut CampaignShellOwner,
    pub scores: &'a mut ScorePagesOwner,
    pub skirmish_aux: &'a mut SkirmishAuxOwner,
    pub skirmish_shell_state: &'a mut SkirmishShellState,
    pub multiplayer_shell_runtime: &'a mut MultiplayerShellRuntime,
    pub shell_exit: ShellExitView<'a>,
    pub quit_cascade: Option<&'a QuitCascade>,
    pub wol: &'a mut Option<WolVisit>,
    pub online_cleanup: &'a OnlineCleanup,
    pub wol_account: &'a mut WolAccountOwner,
    pub wol_test_buddies: &'a [String],
    pub lan: &'a mut Option<LanShellRuntime>,
    pub network_setup_protocol: &'a mut Option<NetworkSetupProtocol>,
    pub multiplayer_setup: &'a mut MultiplayerSetupOwner,
    pub room_prefs: &'a mut OnlineRoomPrefsOwner,
    pub wol_buddies: &'a WolBuddies,
    pub wol_lobby_globals: &'a WolLobbyGlobals,
    pub wol_preferences: &'a mut WolPreferencesOwner,
    pub replays: &'a mut ReplayPage,
    pub login_info: &'a mut LoginInfo,
    pub mods: &'a mut Mods,
    pub updater_holds_main_menu: bool,
}

impl ShellFrontendMut<'_> {
    pub fn as_view(&self) -> ShellFrontendView<'_> {
        ShellFrontendView {
            chrome: self.chrome,
            main_menu: self.main_menu,
            campaign_shell: self.campaign_shell,
            scores: self.scores,
            skirmish_aux: self.skirmish_aux,
            skirmish_shell_state: self.skirmish_shell_state,
            multiplayer_shell_runtime: self.multiplayer_shell_runtime,
            shell_exit: self.shell_exit,
            quit_cascade: self.quit_cascade,
            wol: self.wol.as_ref(),
            online_cleanup: self.online_cleanup,
            wol_account: self.wol_account,
            wol_test_buddies: self.wol_test_buddies,
            lan: self.lan.as_ref(),
            network_setup_protocol: self.network_setup_protocol.as_ref(),
            multiplayer_setup: self.multiplayer_setup,
            room_prefs: self.room_prefs,
            wol_buddies: self.wol_buddies,
            wol_lobby_globals: self.wol_lobby_globals,
            wol_preferences: self.wol_preferences,
            replays: self.replays,
            login_info: self.login_info,
            mods: self.mods,
            updater_holds_main_menu: self.updater_holds_main_menu,
        }
    }

    pub fn main_menu_dialog_open(&self) -> bool {
        self.main_menu.dialog_open()
    }

    pub fn slide_context(&self) -> ShellSlideContext<'_> {
        ShellSlideContext {
            chrome: self.chrome,
            main_menu: self.main_menu,
            skirmish_shell_state: self.skirmish_shell_state,
            scores: self.scores,
            campaign_shell: self.campaign_shell,
            replays: self.replays,
            updater_holds_main_menu: self.updater_holds_main_menu,
            quit_cascade: self.quit_cascade,
            wol: self.wol.as_ref(),
            network_setup_protocol: self.network_setup_protocol.as_ref(),
            shell_exit_active: self.shell_exit.is_some(),
        }
    }

    pub fn presentation_view(&self, mode: SessionMode) -> PresentationFrontend<'_> {
        PresentationFrontend {
            screen: self.chrome.screen(),
            rules_source: self.chrome.rules_source(),
            scroll_text: self.multiplayer_shell_runtime.scroll_text(mode),
            replays_playing: self.replays.playing(),
            keyboard_dialog_open: self.main_menu.keyboard_dialog().is_some(),
            online_buddies: false,
        }
    }

    pub fn setup_view_ctx<'b>(
        &'b self,
        session: &'b MatchSession,
        session_mode: SessionMode,
    ) -> SetupViewContext<'b> {
        SetupViewContext {
            wol: self.wol.as_ref(),
            wol_lobby_globals: self.wol_lobby_globals,
            protocol: self.network_setup_protocol.as_ref(),
            multiplayer_setup: self.multiplayer_setup.as_ref(),
            multiplayer_shell_runtime: self.multiplayer_shell_runtime,
            skirmish_shell_state: self.skirmish_shell_state,
            session,
            session_mode,
        }
    }

    pub fn chat_targets(&mut self) -> ChatTargets<'_> {
        ChatTargets {
            route: self.chrome.shell_route(),
            lan: Some(self.lan),
            multiplayer_setup: self.multiplayer_setup,
            wol: self.wol,
        }
    }
}

/// Narrow read-only view of lower-layer match owners for `shell_capture`.
#[derive(Clone, Copy)]
pub struct ShellMatchView<'a> {
    pub startup: &'a MatchStartup,
    pub session: &'a MatchSession,
    pub network_wait: &'a NetworkMatchWait,
    pub network_failure: Option<&'a NetworkFailureModal>,
    pub live_network: Option<&'a LiveCommandSession>,
    pub lan_service: Option<&'a LanService>,
    pub sim_runtime: &'a SimHost,
    pub input: &'a MatchInputState,
    pub messages: &'a MatchMessagesState,
    pub match_presentation: &'a MatchPresentationState,
    pub menus: &'a MatchMenusState,
    pub match_audio: &'a MatchAudioState,
    pub match_diagnostics: &'a MatchDiagnosticsState,
    pub map_meta: ShellMapMetaView<'a>,
    pub control: ShellControlView,
    pub scenario_outcome: Option<&'a ScenarioOutcomeVoiceWait>,
    pub scenario_exit: Option<&'a ScenarioExitCascade>,
    pub campaign_names: &'a CampaignScenarioNames,
    pub ui_modules: Option<&'a UiModules>,
    pub cheat_panel: &'a CheatPanelState,
}

impl ShellMatchView<'_> {
    pub fn session_mode(&self) -> SessionMode {
        live_session_mode(self.session, self.sim_runtime)
    }

    pub fn paused(&self) -> bool {
        live_paused(
            self.control,
            self.menus,
            self.match_presentation,
            self.live_network,
            self.sim_runtime,
        )
    }

    pub fn is_input_locked(&self) -> bool {
        crate::app::input::campaign_input::is_locked(self.sim_runtime, self.session_mode())
    }

    pub fn is_watching(&self) -> bool {
        crate::app::match_runtime::watching::active_parts(self.session, self.live_network.is_some())
    }

    pub fn watcher_catching_up(&self, now_ms: u32) -> bool {
        crate::app::match_runtime::watching::catching_up_parts(
            self.session,
            self.live_network,
            self.sim_runtime,
            now_ms,
        )
    }

    pub fn camera_world(&self) -> CameraWorld<'_> {
        CameraWorld {
            sim_runtime: self.sim_runtime,
            sidebar_layout_spec: self.match_presentation.sidebar_layout_spec(),
            terrain_rect: self.match_presentation.map_view().terrain_rect(),
            scroll_rate: self.match_presentation.in_game_options().scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
            panel_dragged: self.cheat_panel.is_dragging(),
        }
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
            flags: live_presentation_flags(
                self.control,
                self.menus,
                self.scenario_exit,
                self.cheat_panel,
            ),
        }
    }

    pub fn cursor_targets(&self, config: &Config, rules: Option<&RuleSet>) -> CursorTargets {
        self.presentation_view().cursor_targets(config, rules)
    }

    pub fn presented_world<'b>(
        &'b self,
        config: &'b Config,
        rules: Option<&'b RuleSet>,
        sim: &'b Simulation,
    ) -> PresentedWorld<'b> {
        crate::app::input::entity_pick::presented_for(
            config,
            self.sim_runtime,
            self.control.sandbox_full_visibility(),
            Some(
                self.match_presentation
                    .effects()
                    .unit_motion()
                    .painted_anchors(),
            ),
            rules,
            sim,
        )
    }

    pub fn software_cursor_active(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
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
            self.paused(),
            rules,
            settings,
        )
    }
}

/// Narrow mutable view of lower-layer match owners for `shell_capture`.
pub struct ShellMatchMut<'a> {
    pub startup: &'a MatchStartup,
    pub session: &'a mut MatchSession,
    pub network_wait: &'a NetworkMatchWait,
    pub network_failure: &'a mut Option<NetworkFailureModal>,
    pub live_network: Option<&'a LiveCommandSession>,
    pub lan_service: &'a mut Option<LanService>,
    pub sim_runtime: &'a mut SimHost,
    pub input: &'a mut MatchInputState,
    pub messages: &'a mut MatchMessagesState,
    pub match_presentation: &'a mut MatchPresentationState,
    pub menus: &'a mut MatchMenusState,
    pub match_audio: &'a mut MatchAudioState,
    pub match_diagnostics: &'a mut MatchDiagnosticsState,
    pub map_meta: ShellMapMetaView<'a>,
    pub control: ShellControlView,
    pub scenario_outcome: Option<&'a ScenarioOutcomeVoiceWait>,
    pub scenario_exit: Option<&'a ScenarioExitCascade>,
    pub scenario_elapsed_clock: &'a mut ScenarioElapsedClock,
    pub campaign_names: &'a CampaignScenarioNames,
    pub ui_modules: &'a mut Option<UiModules>,
    pub cheat_panel: &'a CheatPanelState,
}

impl ShellMatchMut<'_> {
    pub fn as_view(&self) -> ShellMatchView<'_> {
        ShellMatchView {
            startup: self.startup,
            session: self.session,
            network_wait: self.network_wait,
            network_failure: self.network_failure.as_ref(),
            live_network: self.live_network,
            lan_service: self.lan_service.as_ref(),
            sim_runtime: self.sim_runtime,
            input: self.input,
            messages: self.messages,
            match_presentation: self.match_presentation,
            menus: self.menus,
            match_audio: self.match_audio,
            match_diagnostics: self.match_diagnostics,
            map_meta: self.map_meta,
            control: self.control,
            scenario_outcome: self.scenario_outcome,
            scenario_exit: self.scenario_exit,
            campaign_names: self.campaign_names,
            ui_modules: self.ui_modules.as_ref(),
            cheat_panel: self.cheat_panel,
        }
    }

    pub fn session_mode(&self) -> SessionMode {
        live_session_mode(self.session, self.sim_runtime)
    }

    pub fn paused(&self) -> bool {
        live_paused(
            self.control,
            self.menus,
            self.match_presentation,
            self.live_network,
            self.sim_runtime,
        )
    }

    pub fn is_input_locked(&self) -> bool {
        crate::app::input::campaign_input::is_locked(self.sim_runtime, self.session_mode())
    }

    pub fn is_watching(&self) -> bool {
        crate::app::match_runtime::watching::active_parts(self.session, self.live_network.is_some())
    }

    pub fn watcher_catching_up(&self, now_ms: u32) -> bool {
        crate::app::match_runtime::watching::catching_up_parts(
            self.session,
            self.live_network,
            self.sim_runtime,
            now_ms,
        )
    }

    pub fn camera_world(&self) -> CameraWorld<'_> {
        CameraWorld {
            sim_runtime: self.sim_runtime,
            sidebar_layout_spec: self.match_presentation.sidebar_layout_spec(),
            terrain_rect: self.match_presentation.map_view().terrain_rect(),
            scroll_rate: self.match_presentation.in_game_options().scroll_rate,
            is_replay: self.match_diagnostics.is_replay_playback(),
            panel_dragged: self.cheat_panel.is_dragging(),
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

    pub fn presentation_view(&self) -> PresentationMatch<'_> {
        PresentationMatch {
            session: self.session,
            sim_runtime: self.sim_runtime,
            input: self.input,
            messages: self.messages,
            match_presentation: self.match_presentation,
            match_diagnostics: self.match_diagnostics,
            live_network: self.live_network,
            ui_modules: self.ui_modules.as_ref(),
            flags: live_presentation_flags(
                self.control,
                self.menus,
                self.scenario_exit,
                self.cheat_panel,
            ),
        }
    }

    pub fn presentation_mut(&mut self) -> PresentationMatchMut<'_> {
        let flags = live_presentation_flags(
            self.control,
            self.menus,
            self.scenario_exit,
            self.cheat_panel,
        );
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
            flags,
        }
    }

    pub fn cursor_targets(&self, config: &Config, rules: Option<&RuleSet>) -> CursorTargets {
        self.presentation_view().cursor_targets(config, rules)
    }

    pub fn presented_world<'b>(
        &'b self,
        config: &'b Config,
        rules: Option<&'b RuleSet>,
        sim: &'b Simulation,
    ) -> PresentedWorld<'b> {
        crate::app::input::entity_pick::presented_for(
            config,
            self.sim_runtime,
            self.control.sandbox_full_visibility(),
            Some(
                self.match_presentation
                    .effects()
                    .unit_motion()
                    .painted_anchors(),
            ),
            rules,
            sim,
        )
    }

    pub fn input_command_bus<'b>(
        &'b mut self,
        platform: &PlatformState,
        renderer: &'b RendererState,
        diag: &DiagnosticsState,
        frontend: &ShellFrontendMut<'_>,
        rules_source: RulesSource,
        shell_rules: &'b ShellRules,
        settings: &RetailOptionsProfile,
    ) -> (
        &'b mut MatchInputState,
        &'b mut MatchAudioState,
        CommandBus<'b>,
    ) {
        let mode = self.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(mode);
        let message_env = MessageEnv::from_parts(
            platform,
            renderer,
            diag,
            frontend.chrome.screen(),
            scroll_text,
            self.match_presentation.sidebar_layout_spec(),
            self.match_diagnostics,
            self.sim_runtime,
            self.match_presentation.house_color_map(),
            rules_source,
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

    pub fn schedule_command(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &ShellFrontendMut<'_>,
        rules_source: RulesSource,
        shell_rules: &ShellRules,
        sounds: &mut UiSounds,
        settings: &RetailOptionsProfile,
        owner: &str,
        payload: Command,
    ) {
        let (_, _, mut bus) = self.input_command_bus(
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
}

/// Read-only bundle of lower-layer owners lent to `shell_capture`.
pub struct ShellCaptureOwners<'a> {
    pub platform: &'a PlatformState,
    pub config: &'a Config,
    pub renderer: &'a RendererState,
    pub diag: &'a DiagnosticsState,
    pub shell_art: &'a ShellArt,
    pub frontend: ShellFrontendView<'a>,
    pub dialogs: &'a DialogController,
    pub shell_layout: &'a ShellLayout,
    pub loading: ShellLoadingView<'a>,
    pub maps: &'a Maps,
    pub movie_player: ShellMoviePlayerView,
    pub movies: &'a MoviesPage,
    pub saved_games: &'a SavedGamesPage,
    pub shell_rules: &'a ShellRules,
    pub process_assets: &'a ProcessAssets,
    pub strings: &'a Strings,
    pub persistence: &'a PersistenceState,
    pub settings: &'a RetailOptionsProfile,
    pub audio: &'a AppAudioRuntime,
    pub exit: &'a ProcessExit,
    pub random: &'a ProcessRandom,
    pub match_state: ShellMatchView<'a>,
}

/// Mutable bundle of lower-layer owners lent to `shell_capture`.
pub struct ShellCaptureOwnersMut<'a> {
    pub platform: &'a mut PlatformState,
    pub config: &'a Config,
    pub renderer: &'a RendererState,
    pub diag: &'a DiagnosticsState,
    pub shell_art: &'a mut ShellArt,
    pub frontend: ShellFrontendMut<'a>,
    pub dialogs: &'a mut DialogController,
    pub shell_layout: &'a mut ShellLayout,
    pub loading: ShellLoadingView<'a>,
    pub maps: &'a mut Maps,
    pub movie_player: ShellMoviePlayerView,
    pub movies: &'a mut MoviesPage,
    pub saved_games: &'a mut SavedGamesPage,
    pub shell_rules: &'a ShellRules,
    pub process_assets: &'a mut ProcessAssets,
    pub strings: &'a Strings,
    pub persistence: &'a mut PersistenceState,
    pub settings: &'a mut RetailOptionsProfile,
    pub audio: &'a mut AppAudioRuntime,
    pub exit: &'a ProcessExit,
    pub random: &'a mut ProcessRandom,
    pub match_state: ShellMatchMut<'a>,
}

/// Pure equivalent of `shell_wol_driver::online_cleanup_pending` over lower-layer owners.
pub(super) fn online_cleanup_pending(
    frontend: &ShellFrontendView<'_>,
    match_state: &ShellMatchView<'_>,
) -> bool {
    let spawned_exiting = frontend
        .wol
        .and_then(|visit| visit.spawned())
        .is_some_and(|spawned| spawned.exiting());
    spawned_exiting
        || frontend.online_cleanup.pending()
        || crate::app::lan_service::online_retirement_pending(match_state.lan_service)
}

/// Plain continuation data for `ShellCaptureCommand::LeaveShellDialog`.
pub enum LeaveShellThen {
    MainMenuAction(MainMenuShellAction),
    SinglePlayerAction(SinglePlayerShellAction),
    OpenMoviesCreditsPage,
}

/// Plain Entry commands issued by `shell_capture` to the root client shell.
///
/// Large payloads are boxed so the command enum stays small on the stack.
pub enum ShellCaptureCommand {
    // Capture setup / test-service hooks
    SetWolCaptureProvider(Option<WolProvider>),
    SetWolTestCredentials(Vec<WolCredential>),
    TestServiceMatchbotOptions {
        host: String,
        guest: String,
    },
    UseLanguage(String),
    HoldShellExitForCapture,
    HoldFullscreenMovieAtFrame(usize),
    FullscreenMovieKey {
        code: KeyCode,
        pressed: bool,
    },
    AcceptLoadingProgress {
        peer: usize,
        percent: i32,
    },

    // Shell / menu Entry drivers
    ApplyChooseMapLeave(ChooseMapLeave),
    ApplyRandomMapLeave(RandomMapLeave),
    ApplySavedGameInput(Vec<BrowserInputResult<PathBuf>>),
    ApplySkirmishLeave(Box<SkirmishLeave>),
    CloseReplays,
    EnterInGameMenuState(InGameMenuState),
    HandleCampaignMouseUp,
    HandleCampaignScoreMouse(Option<bool>),
    HandleChooseMapPromptMouseDown,
    HandleChooseMapPromptMouseUp,
    HandleLauncherOptionsMouse(Option<bool>),
    HandleMainMenuDialogKey {
        code: KeyCode,
        pressed: bool,
        repeat: bool,
    },
    HandleMainMenuShellAction(MainMenuShellAction),
    HandleMainMenuShellMouse(Option<bool>),
    HandleModsMouse(Option<bool>),
    HandleMovieListMouse(Option<bool>),
    HandleReplaysMouse(Option<bool>),
    HandleScoreShellMouse(Option<bool>),
    HandleShellMessageBoxMouse(bool),
    HandleSinglePlayerShellAction(SinglePlayerShellAction),
    HandleSkirmishBack,
    HandleSkirmishShellMouseDown,
    HandleSkirmishShellMouseMove,
    HandleSkirmishShellMouseUp,
    HandleWolKey {
        code: Option<KeyCode>,
        pressed: bool,
        text: Option<String>,
    },
    HandleWolMouseDown,
    HandleWolMouseMove,
    HandleWolMouseUp,
    LeaveShellDialog {
        kind: ShellSlideKind,
        then: LeaveShellThen,
    },
    ReturnToMainMenu,
    ReturnToReplays,
    StartCreditsRoll(CreditsReturn),
    StartFullscreenMovie {
        name: String,
    },
    StartSpawnSession(Box<SpawnRequest>),

    // In-game / menu / persistence / tick Entry drivers
    ApplySidebarAction(SidebarAction),
    ChromeMouseButton {
        button: MouseButton,
        pressed: bool,
    },
    ChatReceivePacket {
        name: String,
        color: i32,
        text: String,
    },
    CursorMovedInGame,
    HandleMouseInput {
        button: MouseButton,
        state: ElementState,
    },
    InGameKeyEdge {
        physical: KeyCode,
        logical: Key,
        unmodified: Key,
        location: KeyLocation,
        state: ElementState,
        repeat: bool,
        text: Option<String>,
        paused_at_event: bool,
    },
    WatchingKey {
        code: KeyCode,
        pressed: bool,
        repeat: bool,
    },
    WatchingMouse {
        button: MouseButton,
        pressed: bool,
    },
    AdvanceExactStep,
    FinishThreadedFrame,
    ActivateAbort(AbortButton),
    KeyboardCursorMoved,
    KeyboardMouse {
        button: MouseButton,
        pressed: bool,
    },
    SaveGame {
        description: String,
        overwrite: Option<PathBuf>,
    },
    TryLoadSaveFile(PathBuf),

    // Online Entry drivers (LAN / setup / WOL / cooperative)
    CoopScoreMouse {
        button: MouseButton,
        pressed: bool,
    },
    CoopServiceEvent(Box<CooperativeRoundEvent>),
    LanApplyStep(Box<LanLobbyStep>),
    LanCursorMoved,
    LanKeyPress {
        code: Option<KeyCode>,
        text: Option<String>,
    },
    LanMouse {
        button: MouseButton,
        pressed: bool,
    },
    SetupApplyAction(Box<SetupAction>),
    SetupCursorMoved,
    SetupKeyPress {
        code: Option<KeyCode>,
        text: Option<String>,
    },
    SetupMouse {
        button: MouseButton,
        pressed: bool,
    },
    SetupPrepareLanGuestHandoff,
    SetupServiceEvent(Box<NetworkSetupEvent>),
    SetupWheel(f32),
    SetupWolMapStatus {
        name: String,
        status: u8,
    },
    SetupWolPlayerReady {
        name: String,
        value: i32,
    },
    SetupWolUserJoined(String),
    SetupWolUserLeft {
        name: String,
        operator: bool,
    },
    WolServiceEvent(Box<WolServiceEvent>),
}

/// Plain Entry replies returned by [`ShellCaptureHost::dispatch`].
pub enum ShellCaptureReply {
    Done,
    Bool(bool),
    Path(PathBuf),
    ExactStep(Box<ExactStepReceipt>),
    ChromeRoute(ChromeRoute),
    HostOptions(Box<HostOptions>),
}

/// Narrow Entry host seam implemented once by the root client shell.
pub trait ShellCaptureHost {
    fn owners(&self) -> ShellCaptureOwners<'_>;
    fn owners_mut(&mut self) -> ShellCaptureOwnersMut<'_>;
    fn dispatch(&mut self, command: ShellCaptureCommand) -> Result<ShellCaptureReply>;

    /// Whether the root shell's match state still holds an open dropship
    /// loadout screen (capture waits out the loadout phase).
    fn dropship_screen_open(&self) -> bool;
}

/// Internal typed dispatch wrappers used across `shell_capture` modules.
#[allow(
    dead_code,
    reason = "dispatch wrappers cover all Entry commands used across shell_capture submodules"
)]
pub(super) mod entry {
    use std::path::{Path, PathBuf};

    use anyhow::{Result, bail};
    use winit::event::{ElementState, MouseButton};
    use winit::keyboard::{Key, KeyCode, KeyLocation};

    use super::{
        LeaveShellThen, ShellCaptureCommand as Cmd, ShellCaptureHost, ShellCaptureReply as Reply,
    };
    use crate::app::frontend::credits_roll::CreditsReturn;
    use crate::app::frontend::shell_transition::ShellSlideKind;
    use crate::app::frontend::spawn_ini::SpawnRequest;
    use crate::app::input::chrome_input::ChromeRoute;
    use crate::app::match_protocol::network_setup::NetworkSetupEvent;
    use crate::app::match_runtime::session::CooperativeRoundEvent;
    use crate::app::match_runtime::sim_tick::ExactStepReceipt;
    use crate::app::services_protocol::WolServiceEvent;
    use crate::app::shell_lan::LanLobbyStep;
    use crate::app::shell_network_setup::HostOptions;
    use crate::app::shell_random_map::RandomMapLeave;
    use crate::app::shell_skirmish::{ChooseMapLeave, SkirmishLeave};
    use crate::app::shell_wol::WolProvider;
    use crate::ui::main_menu_shell::MainMenuShellAction;
    use crate::ui::multiplayer_setup::SetupAction;
    use crate::ui::pause_menu::InGameMenuState;
    use crate::ui::shell::abort::AbortButton;
    use crate::ui::shell::saved_file_input::BrowserInputResult;
    use crate::ui::sidebar::SidebarAction;
    use crate::ui::single_player_shell::SinglePlayerShellAction;
    use crate::ui::wol_login::WolCredential;

    fn run_done(host: &mut dyn ShellCaptureHost, cmd: Cmd) {
        let reply = host
            .dispatch(cmd)
            .expect("infallible shell-capture Entry command failed");
        debug_assert!(matches!(reply, Reply::Done));
    }

    fn run_bool(host: &mut dyn ShellCaptureHost, cmd: Cmd) -> bool {
        match host
            .dispatch(cmd)
            .expect("infallible bool shell-capture Entry command failed")
        {
            Reply::Bool(value) => value,
            _ => unreachable!("expected Bool reply"),
        }
    }

    pub(in crate::app::diagnostics::shell_capture) fn set_wol_capture_provider(
        host: &mut dyn ShellCaptureHost,
        provider: Option<WolProvider>,
    ) {
        run_done(host, Cmd::SetWolCaptureProvider(provider));
    }

    pub(in crate::app::diagnostics::shell_capture) fn set_wol_test_credentials(
        host: &mut dyn ShellCaptureHost,
        credentials: Vec<WolCredential>,
    ) {
        run_done(host, Cmd::SetWolTestCredentials(credentials));
    }

    pub(in crate::app::diagnostics::shell_capture) fn test_service_matchbot_options(
        host: &mut dyn ShellCaptureHost,
        host_name: &str,
        guest_name: &str,
    ) -> Result<HostOptions> {
        match host.dispatch(Cmd::TestServiceMatchbotOptions {
            host: host_name.to_owned(),
            guest: guest_name.to_owned(),
        })? {
            Reply::HostOptions(options) => Ok(*options),
            _ => bail!("unexpected reply for TestServiceMatchbotOptions"),
        }
    }

    pub(in crate::app::diagnostics::shell_capture) fn use_language(
        host: &mut dyn ShellCaptureHost,
        tag: &str,
    ) -> bool {
        run_bool(host, Cmd::UseLanguage(tag.to_owned()))
    }

    pub(in crate::app::diagnostics::shell_capture) fn hold_shell_exit_for_capture(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HoldShellExitForCapture);
    }

    pub(in crate::app::diagnostics::shell_capture) fn hold_fullscreen_movie_at_frame(
        host: &mut dyn ShellCaptureHost,
        frame: usize,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::HoldFullscreenMovieAtFrame(frame))?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn fullscreen_movie_key(
        host: &mut dyn ShellCaptureHost,
        code: KeyCode,
        pressed: bool,
    ) {
        run_done(host, Cmd::FullscreenMovieKey { code, pressed });
    }

    pub(in crate::app::diagnostics::shell_capture) fn accept_loading_progress(
        host: &mut dyn ShellCaptureHost,
        peer: usize,
        percent: i32,
    ) -> bool {
        run_bool(host, Cmd::AcceptLoadingProgress { peer, percent })
    }

    pub(in crate::app::diagnostics::shell_capture) fn apply_choose_map_leave(
        host: &mut dyn ShellCaptureHost,
        leave: ChooseMapLeave,
    ) {
        run_done(host, Cmd::ApplyChooseMapLeave(leave));
    }

    pub(in crate::app::diagnostics::shell_capture) fn apply_random_map_leave(
        host: &mut dyn ShellCaptureHost,
        leave: RandomMapLeave,
    ) {
        run_done(host, Cmd::ApplyRandomMapLeave(leave));
    }

    pub(in crate::app::diagnostics::shell_capture) fn apply_saved_game_input(
        host: &mut dyn ShellCaptureHost,
        results: Vec<BrowserInputResult<PathBuf>>,
    ) {
        run_done(host, Cmd::ApplySavedGameInput(results));
    }

    pub(in crate::app::diagnostics::shell_capture) fn apply_skirmish_leave(
        host: &mut dyn ShellCaptureHost,
        leave: SkirmishLeave,
    ) {
        run_done(host, Cmd::ApplySkirmishLeave(Box::new(leave)));
    }

    pub(in crate::app::diagnostics::shell_capture) fn close_replays(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::CloseReplays);
    }

    pub(in crate::app::diagnostics::shell_capture) fn enter_in_game_menu_state(
        host: &mut dyn ShellCaptureHost,
        next: InGameMenuState,
    ) {
        run_done(host, Cmd::EnterInGameMenuState(next));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_campaign_mouse_up(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HandleCampaignMouseUp);
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_campaign_score_mouse(
        host: &mut dyn ShellCaptureHost,
        down: Option<bool>,
    ) {
        run_done(host, Cmd::HandleCampaignScoreMouse(down));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_choose_map_prompt_mouse_down(
        host: &mut dyn ShellCaptureHost,
    ) -> bool {
        run_bool(host, Cmd::HandleChooseMapPromptMouseDown)
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_choose_map_prompt_mouse_up(
        host: &mut dyn ShellCaptureHost,
    ) -> bool {
        run_bool(host, Cmd::HandleChooseMapPromptMouseUp)
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_launcher_options_mouse(
        host: &mut dyn ShellCaptureHost,
        down: Option<bool>,
    ) {
        run_done(host, Cmd::HandleLauncherOptionsMouse(down));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_main_menu_dialog_key(
        host: &mut dyn ShellCaptureHost,
        code: KeyCode,
        pressed: bool,
        repeat: bool,
    ) -> bool {
        run_bool(
            host,
            Cmd::HandleMainMenuDialogKey {
                code,
                pressed,
                repeat,
            },
        )
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_main_menu_shell_action(
        host: &mut dyn ShellCaptureHost,
        action: MainMenuShellAction,
    ) {
        run_done(host, Cmd::HandleMainMenuShellAction(action));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_main_menu_shell_mouse(
        host: &mut dyn ShellCaptureHost,
        down: Option<bool>,
    ) {
        run_done(host, Cmd::HandleMainMenuShellMouse(down));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_mods_mouse(
        host: &mut dyn ShellCaptureHost,
        down: Option<bool>,
    ) {
        run_done(host, Cmd::HandleModsMouse(down));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_movie_list_mouse(
        host: &mut dyn ShellCaptureHost,
        down: Option<bool>,
    ) {
        run_done(host, Cmd::HandleMovieListMouse(down));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_replays_mouse(
        host: &mut dyn ShellCaptureHost,
        down: Option<bool>,
    ) {
        run_done(host, Cmd::HandleReplaysMouse(down));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_score_shell_mouse(
        host: &mut dyn ShellCaptureHost,
        down: Option<bool>,
    ) {
        run_done(host, Cmd::HandleScoreShellMouse(down));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_shell_message_box_mouse(
        host: &mut dyn ShellCaptureHost,
        down: bool,
    ) {
        run_done(host, Cmd::HandleShellMessageBoxMouse(down));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_single_player_shell_action(
        host: &mut dyn ShellCaptureHost,
        action: SinglePlayerShellAction,
    ) {
        run_done(host, Cmd::HandleSinglePlayerShellAction(action));
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_skirmish_back(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HandleSkirmishBack);
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_skirmish_shell_mouse_down(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HandleSkirmishShellMouseDown);
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_skirmish_shell_mouse_move(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HandleSkirmishShellMouseMove);
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_skirmish_shell_mouse_up(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HandleSkirmishShellMouseUp);
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_wol_key(
        host: &mut dyn ShellCaptureHost,
        code: Option<KeyCode>,
        pressed: bool,
        text: Option<&str>,
    ) {
        run_done(
            host,
            Cmd::HandleWolKey {
                code,
                pressed,
                text: text.map(str::to_owned),
            },
        );
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_wol_mouse_down(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HandleWolMouseDown);
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_wol_mouse_move(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HandleWolMouseMove);
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_wol_mouse_up(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::HandleWolMouseUp);
    }

    pub(in crate::app::diagnostics::shell_capture) fn leave_shell_dialog(
        host: &mut dyn ShellCaptureHost,
        kind: ShellSlideKind,
        then: LeaveShellThen,
    ) {
        run_done(host, Cmd::LeaveShellDialog { kind, then });
    }

    pub(in crate::app::diagnostics::shell_capture) fn return_to_main_menu(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::ReturnToMainMenu);
    }

    pub(in crate::app::diagnostics::shell_capture) fn return_to_replays(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::ReturnToReplays);
    }

    pub(in crate::app::diagnostics::shell_capture) fn start_credits_roll(
        host: &mut dyn ShellCaptureHost,
        return_to: CreditsReturn,
    ) {
        run_done(host, Cmd::StartCreditsRoll(return_to));
    }

    pub(in crate::app::diagnostics::shell_capture) fn start_fullscreen_movie(
        host: &mut dyn ShellCaptureHost,
        name: &str,
    ) {
        run_done(
            host,
            Cmd::StartFullscreenMovie {
                name: name.to_owned(),
            },
        );
    }

    pub(in crate::app::diagnostics::shell_capture) fn start_spawn_session(
        host: &mut dyn ShellCaptureHost,
        request: SpawnRequest,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::StartSpawnSession(Box::new(request)))?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn apply_sidebar_action(
        host: &mut dyn ShellCaptureHost,
        action: SidebarAction,
    ) {
        run_done(host, Cmd::ApplySidebarAction(action));
    }

    pub(in crate::app::diagnostics::shell_capture) fn chrome_mouse_button(
        host: &mut dyn ShellCaptureHost,
        button: MouseButton,
        pressed: bool,
    ) -> ChromeRoute {
        match host
            .dispatch(Cmd::ChromeMouseButton { button, pressed })
            .expect("infallible ChromeMouseButton failed")
        {
            Reply::ChromeRoute(route) => route,
            _ => unreachable!("expected ChromeRoute reply"),
        }
    }

    pub(in crate::app::diagnostics::shell_capture) fn chat_receive_packet(
        host: &mut dyn ShellCaptureHost,
        name: &str,
        color: i32,
        text: &str,
    ) {
        run_done(
            host,
            Cmd::ChatReceivePacket {
                name: name.to_owned(),
                color,
                text: text.to_owned(),
            },
        );
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_cursor_moved_in_game(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::CursorMovedInGame);
    }

    pub(in crate::app::diagnostics::shell_capture) fn handle_mouse_input(
        host: &mut dyn ShellCaptureHost,
        button: MouseButton,
        state: ElementState,
    ) {
        run_done(host, Cmd::HandleMouseInput { button, state });
    }

    pub(in crate::app::diagnostics::shell_capture) fn in_game_key_edge(
        host: &mut dyn ShellCaptureHost,
        physical: KeyCode,
        logical: &Key,
        unmodified: &Key,
        location: KeyLocation,
        state: ElementState,
        repeat: bool,
        text: Option<&str>,
        paused_at_event: bool,
    ) {
        run_done(
            host,
            Cmd::InGameKeyEdge {
                physical,
                logical: logical.clone(),
                unmodified: unmodified.clone(),
                location,
                state,
                repeat,
                text: text.map(str::to_owned),
                paused_at_event,
            },
        );
    }

    pub(in crate::app::diagnostics::shell_capture) fn watching_key(
        host: &mut dyn ShellCaptureHost,
        code: KeyCode,
        pressed: bool,
        repeat: bool,
    ) -> bool {
        run_bool(
            host,
            Cmd::WatchingKey {
                code,
                pressed,
                repeat,
            },
        )
    }

    pub(in crate::app::diagnostics::shell_capture) fn watching_mouse(
        host: &mut dyn ShellCaptureHost,
        button: MouseButton,
        pressed: bool,
    ) {
        run_done(host, Cmd::WatchingMouse { button, pressed });
    }

    pub(in crate::app::diagnostics::shell_capture) fn advance_in_game_runtime_exact_step(
        host: &mut dyn ShellCaptureHost,
    ) -> Result<ExactStepReceipt> {
        match host.dispatch(Cmd::AdvanceExactStep)? {
            Reply::ExactStep(receipt) => Ok(*receipt),
            _ => bail!("unexpected reply for AdvanceExactStep"),
        }
    }

    pub(in crate::app::diagnostics::shell_capture) fn finish_threaded_frame(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::FinishThreadedFrame);
    }

    pub(in crate::app::diagnostics::shell_capture) fn activate_abort(
        host: &mut dyn ShellCaptureHost,
        button: AbortButton,
    ) {
        run_done(host, Cmd::ActivateAbort(button));
    }

    pub(in crate::app::diagnostics::shell_capture) fn keyboard_cursor_moved(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::KeyboardCursorMoved);
    }

    pub(in crate::app::diagnostics::shell_capture) fn keyboard_mouse(
        host: &mut dyn ShellCaptureHost,
        button: MouseButton,
        pressed: bool,
    ) {
        run_done(host, Cmd::KeyboardMouse { button, pressed });
    }

    pub(in crate::app::diagnostics::shell_capture) fn save_game(
        host: &mut dyn ShellCaptureHost,
        description: &str,
        overwrite: Option<&Path>,
    ) -> Result<PathBuf> {
        match host.dispatch(Cmd::SaveGame {
            description: description.to_owned(),
            overwrite: overwrite.map(Path::to_path_buf),
        })? {
            Reply::Path(path) => Ok(path),
            _ => bail!("unexpected reply for SaveGame"),
        }
    }

    pub(in crate::app::diagnostics::shell_capture) fn try_load_save_file(
        host: &mut dyn ShellCaptureHost,
        path: &Path,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::TryLoadSaveFile(path.to_path_buf()))?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn coop_score_mouse(
        host: &mut dyn ShellCaptureHost,
        button: MouseButton,
        pressed: bool,
    ) {
        run_done(host, Cmd::CoopScoreMouse { button, pressed });
    }

    pub(in crate::app::diagnostics::shell_capture) fn coop_service_event(
        host: &mut dyn ShellCaptureHost,
        event: CooperativeRoundEvent,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::CoopServiceEvent(Box::new(event)))?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn lan_apply_step(
        host: &mut dyn ShellCaptureHost,
        step: LanLobbyStep,
    ) {
        run_done(host, Cmd::LanApplyStep(Box::new(step)));
    }

    pub(in crate::app::diagnostics::shell_capture) fn lan_cursor_moved(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::LanCursorMoved);
    }

    pub(in crate::app::diagnostics::shell_capture) fn lan_key_press(
        host: &mut dyn ShellCaptureHost,
        code: Option<KeyCode>,
        text: Option<&str>,
    ) {
        run_done(
            host,
            Cmd::LanKeyPress {
                code,
                text: text.map(str::to_owned),
            },
        );
    }

    pub(in crate::app::diagnostics::shell_capture) fn lan_mouse(
        host: &mut dyn ShellCaptureHost,
        button: MouseButton,
        pressed: bool,
    ) {
        run_done(host, Cmd::LanMouse { button, pressed });
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_apply_action(
        host: &mut dyn ShellCaptureHost,
        action: SetupAction,
    ) {
        run_done(host, Cmd::SetupApplyAction(Box::new(action)));
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_cursor_moved(
        host: &mut dyn ShellCaptureHost,
    ) {
        run_done(host, Cmd::SetupCursorMoved);
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_key_press(
        host: &mut dyn ShellCaptureHost,
        code: Option<KeyCode>,
        text: Option<&str>,
    ) {
        run_done(
            host,
            Cmd::SetupKeyPress {
                code,
                text: text.map(str::to_owned),
            },
        );
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_mouse(
        host: &mut dyn ShellCaptureHost,
        button: MouseButton,
        pressed: bool,
    ) {
        run_done(host, Cmd::SetupMouse { button, pressed });
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_prepare_lan_guest_handoff(
        host: &mut dyn ShellCaptureHost,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::SetupPrepareLanGuestHandoff)?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_service_event(
        host: &mut dyn ShellCaptureHost,
        event: NetworkSetupEvent,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::SetupServiceEvent(Box::new(event)))?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_wheel(
        host: &mut dyn ShellCaptureHost,
        lines: f32,
    ) -> bool {
        run_bool(host, Cmd::SetupWheel(lines))
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_wol_map_status(
        host: &mut dyn ShellCaptureHost,
        name: &str,
        status: u8,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::SetupWolMapStatus {
            name: name.to_owned(),
            status,
        })?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_wol_player_ready(
        host: &mut dyn ShellCaptureHost,
        name: &str,
        value: i32,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::SetupWolPlayerReady {
            name: name.to_owned(),
            value,
        })?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_wol_user_joined(
        host: &mut dyn ShellCaptureHost,
        name: String,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::SetupWolUserJoined(name))?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn setup_wol_user_left(
        host: &mut dyn ShellCaptureHost,
        name: &str,
        operator: bool,
    ) -> Result<()> {
        let reply = host.dispatch(Cmd::SetupWolUserLeft {
            name: name.to_owned(),
            operator,
        })?;
        debug_assert!(matches!(reply, Reply::Done));
        Ok(())
    }

    pub(in crate::app::diagnostics::shell_capture) fn wol_service_event(
        host: &mut dyn ShellCaptureHost,
        event: WolServiceEvent,
    ) {
        run_done(host, Cmd::WolServiceEvent(Box::new(event)));
    }
}
