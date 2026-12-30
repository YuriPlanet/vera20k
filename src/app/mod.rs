//! Application facade and shared imports for the focused orchestrator modules
//! under `app/`. GPU initialization remains deferred to `resumed()`.

use crate::util::time::Instant;
use std::sync::Arc;

use anyhow::Result;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{KeyCode, PhysicalKey};
#[cfg(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android"
))]
pub(crate) use vera20k_app_leaf::app::keyboard_shim;
#[cfg(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android"
))]
use keyboard_shim::KeyEventExtModifierSupplement;
#[cfg(not(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android"
)))]
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{Window, WindowAttributes, WindowId};

use crate::app::match_runtime::sim_tick;
use crate::app::presentation::render;
use crate::assets::asset_manager::AssetManager;
use crate::audio::music::MusicPlayer;
use crate::audio::sfx::SfxPlayer;
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarChromeLayoutSpec;
use crate::util::config::GameConfig;

pub use vera20k_app_leaf::app::app_bundle;
pub(crate) use vera20k_app_leaf::app::audio_runtime;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
mod browser_lifecycle;
#[cfg(any(
    all(test, tests_app),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) mod browser_local_house;
pub(crate) mod campaign_defeat;
pub mod content_decoder;
pub(crate) mod campaign_victory;
pub(crate) use vera20k_app_frontend::app::campaign_victory_plan;
pub(crate) use vera20k_app_leaf::app::cheat_panel;
pub(crate) use vera20k_app_leaf::app::cheat_rpc;
pub(crate) use vera20k_app_input::app::cheat_panel_runtime;
pub(crate) use vera20k_app_presentation::app::chrono_screen;
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) use vera20k_app_presentation::app::mobile_hud;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use external_launch::SpawnAction;
pub(crate) use vera20k_app_presentation::app::commander_feedback;
pub(crate) use vera20k_app_leaf::app::config;
pub(crate) use vera20k_app_online::app::cooperative_round;
#[cfg(feature = "debug-tools")]
pub(crate) use vera20k_app_input::app::debug_tools;
mod device_loss;
pub(crate) mod diagnostics;
/// Which screen the game opens on: the Display list's own translation between
/// VERA's profile value and the window system's monitors.
pub(crate) use vera20k_app_leaf::app::display_target;
pub(crate) mod dropship_driver;
pub(crate) mod dropship_overlay;
pub(crate) mod dropship_screen;
pub(crate) use vera20k_app_leaf::app::external_launch;
mod frame;
pub mod frontend;
use vera20k_app_leaf::app::game_data_check;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
mod graphics_lost;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
mod graphics_recovery;
mod handler;
mod headless;
pub(crate) use headless::RunHost;
#[cfg(target_os = "android")]
pub use headless::run_map_picture_helper;
mod hidden_run;
mod in_game;
mod initialize;
pub(crate) mod in_game_dispatch;
pub(crate) mod input;
pub(crate) mod input_driver;

/// Android's hardware pointing-device bridge (the JNI entry point in the
/// `vera20k-android` cdylib).
#[cfg(target_os = "android")]
pub use input::android_back;
#[cfg(target_os = "android")]
pub use input::android_mouse;
#[cfg(target_os = "android")]
pub use input::android_stylus;
pub(crate) use vera20k_app_services::app::lan_service;
pub(crate) mod lan_service_driver;
pub(crate) mod loading;
#[cfg(target_os = "macos")]
use vera20k_app_leaf::app::mac_title_bar;
pub(crate) mod map_picture_session;
pub mod map_picture {
    pub(crate) use super::map_picture_session as session;
    pub use vera20k_app_leaf::app::map_picture::*;
}
pub(crate) use vera20k_app_leaf::app::maps;
pub(crate) use vera20k_app_match::app::match_audio;
pub(crate) mod match_hold;
pub use vera20k_app_match::app::match_bootstrap;
pub(crate) use vera20k_app_match::app::match_diagnostics;
pub(crate) use vera20k_app_match::app::match_protocol;
pub(crate) mod match_runtime;
pub(crate) mod menus_driver;
pub(crate) use vera20k_app_leaf::app::mod_additions;
pub(crate) use vera20k_app_leaf::app::mods;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) use vera20k_app_leaf::app::mod_import_picker;
pub(crate) use vera20k_app_leaf::app::movie_playback;
pub(crate) use vera20k_app_leaf::app::movie_subtitles;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
mod network_goodbye;
pub(crate) mod online_driver;
pub(crate) use vera20k_app_leaf::app::outcome_banner_art;
pub(crate) mod persistence;
pub(crate) use vera20k_app_presentation::app::presentation;
mod redraw_policy;
pub(crate) use vera20k_app_leaf::app::session_types;
pub(crate) use vera20k_app_leaf::app::process_assets;
#[cfg(all(test, tests_app_leaf_host))]
mod process_assets_session_tests;
pub(crate) use vera20k_app_leaf::app::process_exit;
use vera20k_app_leaf::app::process_random;
#[cfg(feature = "telemetry-dashboard")]
pub(crate) use vera20k_app_leaf::app::process_stats;
pub(crate) use vera20k_app_presentation::app::radar_movie;
pub(crate) mod random_map_file;
#[cfg(all(test, tests_app))]
mod random_map_lifecycle_tests;
#[cfg(all(test, tests_app))]
mod random_map_ramp_end_tests;
use vera20k_app_leaf::app::recent_replays;
pub(crate) use vera20k_app_leaf::app::play_profiles;
pub(crate) use vera20k_app_leaf::app::renderer_state;
#[cfg(feature = "video")]
pub(crate) use vera20k_app_leaf::app::replay_audio;
pub(crate) use vera20k_app_leaf::app::restart;
pub(crate) use vera20k_app_leaf::app::rules_parts;
use vera20k_app_leaf::app::saved_games_page;
pub(crate) use vera20k_app_leaf::app::scenario_catalog;
pub(crate) use vera20k_app_services::app::services_protocol;
pub(crate) use vera20k_app_frontend::app::shell_campaign;
pub(crate) mod shell_capture_driver;
pub(crate) mod shell_cursor_context;
pub(crate) mod shell_driver;
pub(crate) use vera20k_app_online::app::shell_lan;
pub(crate) use vera20k_app_frontend::app::shell_get_mods;
pub(crate) use vera20k_app_frontend::app::shell_load_saved_game;
pub(crate) use vera20k_app_frontend::app::shell_main_menu;
pub(crate) use vera20k_app_frontend::app::shell_maps;
pub(crate) use vera20k_app_frontend::app::shell_menu;
#[cfg(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
))]
pub(crate) use vera20k_app_frontend::app::shell_mod_import;
pub(crate) use vera20k_app_frontend::app::shell_mods;
pub(crate) use vera20k_app_frontend::app::shell_movies_credits;
pub(crate) use vera20k_app_frontend::app::shell_play_profiles;
pub(crate) use vera20k_app_online::app::shell_network_setup;
pub(crate) use vera20k_app_frontend::app::shell_random_map;
pub(crate) use vera20k_app_leaf::app::shell_route;
pub(crate) use vera20k_app_leaf::app::shell_rules;
pub(crate) use vera20k_app_menus::app::shell_saved_games;
pub(crate) use vera20k_app_frontend::app::shell_saved_seeds;
pub(crate) use vera20k_app_frontend::app::shell_skirmish;
pub(crate) use vera20k_app_frontend::app::shell_skirmish_setups;
pub(crate) use vera20k_app_online::app::shell_wol;
pub(crate) mod shell_wol_driver;
pub(crate) use vera20k_app_presentation::app::sidebar_projection;
pub(crate) use vera20k_app_leaf::app::spawn_frame_cost;
mod spawn_launch;
pub(crate) mod spawn_probe;
pub(crate) mod start_probe;
pub(crate) use vera20k_app_services::app::spawn_room;
use vera20k_app_leaf::app::startup;
pub(crate) use vera20k_app_leaf::app::startup_timing;
mod state;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) mod startup_popup;
pub(crate) use vera20k_app_leaf::app::strings;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use vera20k_app_leaf::app::system_dialog;
#[cfg(feature = "telemetry-dashboard")]
pub use vera20k_app_leaf::app::telemetry;
#[cfg(feature = "telemetry-dashboard")]
pub(crate) use vera20k_app_leaf::app::telemetry_audio;
#[cfg(feature = "telemetry-dashboard")]
pub(crate) mod telemetry_capture;
#[cfg(feature = "telemetry-dashboard")]
pub(crate) mod telemetry_map_view;
#[cfg(feature = "telemetry-dashboard")]
pub(crate) use vera20k_app_leaf::app::telemetry_server;
pub(crate) use vera20k_app_leaf::app::types;
pub(crate) use vera20k_app_presentation::app::ui_modules;
pub(crate) use vera20k_app_leaf::app::ui_sound;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) use vera20k_app_frontend::app::updater;
#[cfg(any(target_os = "linux", all(test, tests_app)))]
mod wayland_decorations;
use vera20k_app_leaf::app::window_icon;

/// Main window title. The single-instance gate finds a running copy's window by
/// this exact title, so `main` hands the same constant to
/// `util::single_instance::acquire`.
pub const WINDOW_TITLE: &str = if crate::rules::PHOBOS_ENABLED {
    "VERA20K [Phobos]"
} else {
    "VERA20K"
};

/// Identity stamp shared by the status screen and the telemetry capture. Not a
/// retail build string.
pub(crate) const BUILD_STAMP: &str = concat!("VERA20K ", env!("CARGO_PKG_VERSION"));

/// The build two games must share to play together: the package version and
/// build.rs's hash of the sources and enabled Cargo features
/// (docs/en/Networking.md, "Build check").
pub(crate) fn network_build_version() -> String {
    concat!(
        env!("CARGO_PKG_VERSION"),
        ":",
        env!("VERA20K_NETWORK_BUILD")
    )
    .to_owned()
}

pub(crate) use state::{
    AppState, PlatformState, reset_scenario_exit_runtime, should_reset_scenario_screen_shake,
};

/// Top-level application. Implements winit's ApplicationHandler.
pub struct App {
    state: Option<AppState>,
    /// Armed once `AppState` is installed on the client thread so unattached
    /// canonical writes to the process fallback cell cannot silently diverge
    /// multiplayer state.
    canonical_dummy_guard: Option<crate::map::resolved_terrain::CanonicalWriteGuard>,
    pending_initialization: Option<initialize::InitializationJob>,
    /// Shell startup work waiting until the splash hold is on screen.
    startup_preparation: Option<initialize::DeferredStartup>,
    shell_capture:
        hidden_run::DesktopRun<crate::app::diagnostics::shell_capture::ShellCaptureSession>,
    /// A tactical capture or a map picture, which the app drives itself.
    hidden_run: hidden_run::DesktopRun<hidden_run::HiddenRun>,
    /// Render admission for hidden captures; service events may wake earlier.
    capture_render_not_before: Option<Instant>,
    /// Retained until `resumed()` so the profile's pre-window Video read can
    /// use the command-line screen fields as its current-value defaults.
    startup_options: crate::app::frontend::startup_options::RetailStartupOptions,
    spawn_request: Option<crate::app::frontend::spawn_ini::SpawnRequest>,
    /// `-SPAWN`: where the launch result is written (docs/en/spawn.md).
    spawn_result_path: Option<std::path::PathBuf>,
    /// `-SPAWN` refused for its `ExpectedRulesDigest`: this game's rules
    /// parts, which the launch result names.
    spawn_rules_mismatch: Option<crate::app::rules_parts::RulesParts>,
    replay_request: Option<crate::app::frontend::launch::ReplayLaunchRequest>,
    startup_failure: Option<String>,
    /// Open on the Replays page, at this recording
    /// (`restart::take_open_replays`).
    open_replays: Option<restart::OpenReplays>,
    /// `--mod <folder>` or `--no-mod`, in place of VERA.INI's choice.
    mod_switch: Option<mods::ModSwitch>,
    /// Make sure VERA.INI names a game folder before the window opens
    /// ([`app_bundle`]).
    ask_for_game_folder: bool,
    /// Set while `window_event` re-dispatches the mouse events a touch meant
    /// (`input::touch`). A synthetic `CursorMoved` must not pass for the OS
    /// pointer, which is what clears the touch-parked cursor.
    dispatching_touch: bool,
    /// Set in the browser while `window_event` processes a `CursorMoved`
    /// already synthesized from locked `DeviceEvent::MouseMotion` or replayed
    /// from `held_window_events`, so `browser_cursor_position` does not
    /// overwrite its recorded position with a later `locked_position`.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    replaying_cursor_moved: bool,
    #[cfg(target_os = "android")]
    android_pointer: input::android_mouse::PointerTracker,
    /// docs/en/sim-thread.md: window events that came while a tick was on the
    /// simulation thread, in order, for the pass that finds it back
    /// ([`Self::release_held_events`]).
    held_window_events: Vec<(winit::window::WindowId, winit::event::WindowEvent)>,
    /// Wakes the event loop when a tick on the simulation thread ends
    /// ([`Self::set_sim_wake`]).
    #[cfg(not(target_arch = "wasm32"))]
    sim_wake: Option<winit::event_loop::EventLoopProxy<()>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StartupAudioDisposition {
    initialize_music_output: bool,
    initialize_sfx_output: bool,
    load_audio_indices: bool,
}

impl StartupAudioDisposition {
    /// gamemd-derived: `FUN_0052F620 @ 0x0052F620` clears the audio global for
    /// `-NOAUDIO`; active `Init_Game @ 0x0052BA60` passes that value to
    /// `AudioSystem::Init @ 0x00406B10`, whose false branch skips output and
    /// audio MIX/index construction while the later bookkeeping remains live.
    const fn for_audio_enabled(audio_enabled: bool) -> Self {
        Self {
            initialize_music_output: audio_enabled,
            initialize_sfx_output: audio_enabled,
            load_audio_indices: audio_enabled,
        }
    }
}

impl Default for StartupAudioDisposition {
    fn default() -> Self {
        Self::for_audio_enabled(true)
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new(crate::app::frontend::startup_options::RetailStartupOptions::default())
    }
}

impl App {
    pub fn new(
        startup_options: crate::app::frontend::startup_options::RetailStartupOptions,
    ) -> Self {
        Self {
            state: None,
            canonical_dummy_guard: None,
            pending_initialization: None,
            startup_preparation: None,
            shell_capture: hidden_run::DesktopRun::NONE,
            hidden_run: hidden_run::DesktopRun::NONE,
            capture_render_not_before: None,
            startup_options,
            spawn_request: None,
            spawn_result_path: None,
            spawn_rules_mismatch: None,
            replay_request: None,
            startup_failure: None,
            open_replays: None,
            mod_switch: None,
            ask_for_game_folder: false,
            dispatching_touch: false,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            replaying_cursor_moved: false,
            #[cfg(target_os = "android")]
            android_pointer: Default::default(),
            held_window_events: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            sim_wake: None,
        }
    }

    pub fn new_shell_capture(
        request: crate::app::diagnostics::shell_capture::ShellCaptureRequest,
    ) -> Self {
        Self {
            state: None,
            canonical_dummy_guard: None,
            pending_initialization: None,
            startup_preparation: None,
            shell_capture: hidden_run::DesktopRun::new(
                crate::app::diagnostics::shell_capture::ShellCaptureSession::new(request),
            ),
            hidden_run: hidden_run::DesktopRun::NONE,
            capture_render_not_before: None,
            startup_options: crate::app::frontend::startup_options::RetailStartupOptions::default(),
            spawn_request: None,
            spawn_result_path: None,
            spawn_rules_mismatch: None,
            replay_request: None,
            startup_failure: None,
            open_replays: None,
            mod_switch: None,
            ask_for_game_folder: false,
            dispatching_touch: false,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            replaying_cursor_moved: false,
            #[cfg(target_os = "android")]
            android_pointer: Default::default(),
            held_window_events: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            sim_wake: None,
        }
    }

    pub fn new_tactical_capture(
        request: crate::app::frontend::launch::TacticalCaptureRequest,
    ) -> Self {
        Self {
            state: None,
            canonical_dummy_guard: None,
            pending_initialization: None,
            startup_preparation: None,
            shell_capture: hidden_run::DesktopRun::NONE,
            hidden_run: hidden_run::DesktopRun::new(hidden_run::HiddenRun::Capture(Box::new(
                crate::app::diagnostics::tactical_capture::session::TacticalCaptureSession::new(
                    request,
                ),
            ))),
            capture_render_not_before: None,
            startup_options: crate::app::frontend::startup_options::RetailStartupOptions::default(),
            spawn_request: None,
            spawn_result_path: None,
            spawn_rules_mismatch: None,
            replay_request: None,
            startup_failure: None,
            open_replays: None,
            mod_switch: None,
            ask_for_game_folder: false,
            dispatching_touch: false,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            replaying_cursor_moved: false,
            #[cfg(target_os = "android")]
            android_pointer: Default::default(),
            held_window_events: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            sim_wake: None,
        }
    }

    /// A hidden map-picture run (`map_picture`), silent: it never opens audio.
    pub fn new_map_picture(request: crate::app::map_picture::MapPictureRequest) -> Self {
        Self {
            state: None,
            canonical_dummy_guard: None,
            pending_initialization: None,
            startup_preparation: None,
            shell_capture: hidden_run::DesktopRun::NONE,
            hidden_run: hidden_run::DesktopRun::new(hidden_run::HiddenRun::Picture(Box::new(
                crate::app::map_picture::session::MapPictureSession::new(request),
            ))),
            capture_render_not_before: None,
            startup_options: crate::app::frontend::startup_options::RetailStartupOptions {
                audio_enabled: false,
                ..Default::default()
            },
            spawn_request: None,
            spawn_result_path: None,
            spawn_rules_mismatch: None,
            replay_request: None,
            startup_failure: None,
            open_replays: None,
            mod_switch: None,
            ask_for_game_folder: false,
            dispatching_touch: false,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            replaying_cursor_moved: false,
            #[cfg(target_os = "android")]
            android_pointer: Default::default(),
            held_window_events: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            sim_wake: None,
        }
    }

    /// Before the window opens, ask for the Yuri's Revenge folder until
    /// VERA.INI names one: a launch from the macOS app bundle or the Linux
    /// AppImage.
    pub fn ask_for_game_folder_first(&mut self) {
        self.ask_for_game_folder = true;
    }

    /// The launch's own mod choice (`mods::take_switch`), before the window
    /// opens, and the Replays page to start on, if one is given.
    pub(crate) fn set_launch_choices(
        &mut self,
        switch: Option<mods::ModSwitch>,
        page: Option<restart::OpenReplays>,
    ) {
        self.mod_switch = switch;
        self.startup_options.replays_first = page.is_some();
        self.open_replays = page;
    }

    /// The event loop's proxy, which a tick on the simulation thread wakes
    /// when it ends (docs/en/sim-thread.md).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_sim_wake(&mut self, proxy: winit::event_loop::EventLoopProxy<()>) {
        self.sim_wake = Some(proxy);
    }

    /// Hand the simulation host the wake once the match state exists. The
    /// browser has none: its frame loop runs every animation frame.
    fn install_sim_wake(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(state), Some(proxy)) = (self.state.as_mut(), self.sim_wake.as_ref())
            && !state.match_state.sim_runtime.has_wake()
        {
            let proxy = std::sync::Mutex::new(proxy.clone());
            state
                .match_state
                .sim_runtime
                .set_wake(std::sync::Arc::new(move || {
                    if let Ok(proxy) = proxy.lock() {
                        let _ = proxy.send_event(());
                    }
                }));
        }
    }

    pub fn new_replay(request: crate::app::frontend::launch::ReplayLaunchRequest) -> Self {
        let mut app = Self::default();
        app.replay_request = Some(request);
        app
    }

    /// A hidden replay-to-video run still needs the recorded retail folder at
    /// startup; the hidden session owns the loading, playback and encoder.
    #[cfg(feature = "video")]
    pub fn new_replay_video(request: crate::app::frontend::launch::ReplayVideoRequest) -> Self {
        use crate::app::frontend::launch::{ReplayLaunchRequest, WatchedFile};

        let mut app = Self::default();
        app.replay_request = Some(ReplayLaunchRequest {
            watched: WatchedFile::Replay {
                replay: std::sync::Arc::clone(request.replay()),
                capture_output: None,
                replay_sha256: request.replay_sha256().to_owned(),
                map_beside: request.map_beside().map(str::to_owned),
            },
            retail_dir: request.retail_dir().to_path_buf(),
            video: Some(request.clone()),
        });
        app.hidden_run = hidden_run::DesktopRun::new(hidden_run::HiddenRun::ReplayVideo(Box::new(
            crate::app::diagnostics::replay_video::session::ReplayVideoSession::new(request),
        )));
        app
    }

    /// The run's end, once the event loop has ended: the error of a launch
    /// or capture that failed, else the fresh start the run asked for
    /// (`app::restart`), which `entry::finish` starts once this copy is gone.
    pub fn finish_run(&mut self) -> Result<Option<crate::app::restart::Restart>> {
        // The copy that was to play a recording did not start.
        if let Some(failure) = &self.startup_failure
            && (self.replay_request.as_ref()).is_some_and(|request| request.from_list())
        {
            log::error!("The recording did not start: {failure}");
            let problem = Some(failure.clone());
            return Ok(Some(restart::Restart::ReplayList { problem }));
        }
        if let Some(error) = self.startup_failure.as_deref().or_else(|| {
            self.state
                .as_ref()
                .and_then(|state| state.external_launch.error())
        }) {
            anyhow::bail!("{error}");
        }
        match (self.shell_capture.as_mut(), self.hidden_run.as_mut()) {
            (Some(session), None) => session.take_outcome()?,
            (None, Some(session)) => session.take_outcome()?,
            (None, None) => {}
            (Some(_), Some(_)) => anyhow::bail!("multiple capture modes were active"),
        }
        Ok(self
            .state
            .as_mut()
            .and_then(|state| state.exit.take_restart()))
    }

    /// Save the running match's diagnostic replay once a panic has ended the
    /// event loop. Every other way out saves it in `exiting`, which a panic
    /// skips. The panic hook has already written the log and `except.txt`.
    pub fn save_replay_after_panic(&mut self) {
        if let Some(state) = self.state.as_mut() {
            crate::app::match_runtime::sim_tick_driver::preserve_replay_after_panic(
                &mut state.match_state,
            );
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn gsi_01_01_noaudio_suppresses_music_and_sfx_output() {
        let disposition = StartupAudioDisposition::for_audio_enabled(false);

        assert!(!disposition.initialize_music_output);
        assert!(!disposition.initialize_sfx_output);
        assert!(!disposition.load_audio_indices);
    }

    #[test]
    fn gsi_01_01_default_startup_enables_music_and_sfx_output() {
        let disposition = StartupAudioDisposition::default();

        assert!(disposition.initialize_music_output);
        assert!(disposition.initialize_sfx_output);
        assert!(disposition.load_audio_indices);
    }

    #[test]
    fn options_profile_startup_fields_survive_until_resumed() {
        let startup = crate::app::frontend::startup_options::RetailStartupOptions {
            screen_width: 640,
            screen_height: 480,
            audio_enabled: false,
            ..Default::default()
        };
        let app = App::new(startup);

        assert_eq!(app.startup_options, startup);
    }

    /// Only the Replays page's own copy goes back there when it cannot start.
    #[test]
    fn a_recording_whose_copy_cannot_start_leads_back_to_the_list() {
        use crate::app::frontend::launch::{ReplayLaunchRequest, WatchedFile};
        use crate::sim::headless_scenario::recording::{RecordedMatch, test_support};

        for from_list in [true, false] {
            let recorded = RecordedMatch::for_test(test_support::recording());
            let mut app = App {
                startup_failure: Some("no graphics".into()),
                replay_request: Some(ReplayLaunchRequest {
                    watched: WatchedFile::Recording {
                        recorded: std::sync::Arc::new(recorded),
                        from_list,
                    },
                    retail_dir: "game".into(),
                    #[cfg(feature = "video")]
                    video: None,
                }),
                ..App::default()
            };
            let end = app.finish_run();
            assert_eq!(end.is_ok(), from_list);
            if let Ok(end) = end {
                assert!(matches!(
                    end,
                    Some(restart::Restart::ReplayList { problem: Some(problem) })
                        if problem == "no graphics"
                ));
            }
        }
    }
}
