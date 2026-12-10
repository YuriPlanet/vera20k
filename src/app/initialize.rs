//! Process, window, GPU, frontend, and initial app-state construction.

use std::path::Path;

use anyhow::Context;

use crate::app::frontend::startup_options::{RetailStartupOptions, ScreenSize};
use crate::app::persistence::options_profile::{RetailOptionsLoad, RetailOptionsProfile};
use crate::render::cursor_atlas::{build_ra2_shell_cursor, build_software_cursor};

use super::{
    ActiveEventLoop, App, AppState, Arc, AssetManager, BTreeMap, BasicSection, BitFont, GameConfig,
    GameScreen, GpuContext, HashMap, HouseRoster, Instant, PhysicalSize, PlatformState,
    RandomMapGenerationRetention, Result, SidebarChromeLayoutSpec, SidebarTab,
    StartupAudioDisposition, Window, WindowAttributes, frontend::startup_splash,
};
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use super::{MusicPlayer, SfxPlayer};
use crate::map::scenario_sources;

/// Where startup gets its window: winit's event loop for the game, or no
/// window at all for a hidden run in an Android service.
pub(super) enum WindowHost<'a> {
    Loop(&'a ActiveEventLoop),
    Headless { size: (u32, u32) },
}

impl WindowHost<'_> {
    fn event_loop(&self) -> Option<&ActiveEventLoop> {
        match self {
            Self::Loop(event_loop) => Some(event_loop),
            Self::Headless { .. } => None,
        }
    }

    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        expect(dead_code, reason = "the browser has no headless run")
    )]
    fn headless_size(&self) -> Option<(u32, u32)> {
        match self {
            Self::Loop(_) => None,
            Self::Headless { size } => Some(*size),
        }
    }
}

/// Main-thread startup slices own the not-yet-installed app resources. No
/// window/GPU or process authority is lent to a worker or duplicated.
pub(super) enum InitializationStep {
    Pending(InitializationJob),
    Ready(Box<AppState>, Vec<winit::event::WindowEvent>),
}

pub(super) struct InitializationJob {
    window: super::state::PlatformWindow,
    resume: Box<dyn FnOnce() -> Result<InitializationStep>>,
    deferred_window_events: Vec<winit::event::WindowEvent>,
    resume_admitted: bool,
    /// Set by the browser's GPU request future, which shares it by `Rc`.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    gpu_ready: Option<std::rc::Rc<std::cell::Cell<bool>>>,
}

impl InitializationStep {
    /// Hidden captures keep their sealed, synchronous startup. Interactive
    /// windows return to winit between these same completed operations.
    pub(super) fn finish_synchronously(mut self) -> Result<Self> {
        loop {
            match self {
                Self::Pending(job) => self = job.advance()?,
                ready => return Ok(ready),
            }
        }
    }

    fn pending(
        window: super::state::PlatformWindow,
        resume: impl FnOnce() -> Result<Self> + 'static,
    ) -> Result<Self> {
        Ok(Self::Pending(InitializationJob {
            window,
            resume: Box::new(resume),
            deferred_window_events: Vec::new(),
            resume_admitted: false,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            gpu_ready: None,
        }))
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
impl InitializationStep {
    fn pending_gpu(
        window: Arc<Window>,
        gpu: impl std::future::Future<Output = Result<GpuContext>> + 'static,
        resume: impl FnOnce(GpuContext) -> Result<Self> + 'static,
    ) -> Result<Self> {
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };
        let result = Rc::new(RefCell::new(None));
        let ready = Rc::new(Cell::new(false));
        let (output, complete, wake) = (result.clone(), ready.clone(), window.clone());
        wasm_bindgen_futures::spawn_local(async move {
            *output.borrow_mut() = Some(gpu.await);
            complete.set(true);
            wake.request_redraw();
        });
        Ok(Self::Pending(InitializationJob {
            window: super::state::PlatformWindow::from_winit(window),
            resume: Box::new(move || {
                resume(
                    result
                        .borrow_mut()
                        .take()
                        .expect("GPU completion admitted")?,
                )
            }),
            deferred_window_events: Vec::new(),
            resume_admitted: false,
            gpu_ready: Some(ready),
        }))
    }
}

impl InitializationJob {
    pub(super) fn admit_event_loop_turn(&mut self) {
        self.resume_admitted = true;
    }

    pub(super) fn may_resume(&self) -> bool {
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if self.gpu_ready.as_ref().is_some_and(|ready| !ready.get()) {
            return false;
        }
        self.resume_admitted
    }

    pub(super) fn defer_window_event(&mut self, event: winit::event::WindowEvent) {
        self.deferred_window_events.push(event);
    }

    pub(super) fn window_id(&self) -> winit::window::WindowId {
        self.window.id()
    }
    pub(super) fn advance(self) -> Result<InitializationStep> {
        let step = (self.resume)()?;
        Ok(match step {
            InitializationStep::Pending(mut next) => {
                next.deferred_window_events = self.deferred_window_events;
                InitializationStep::Pending(next)
            }
            InitializationStep::Ready(state, mut events) => {
                let mut deferred = self.deferred_window_events;
                deferred.append(&mut events);
                InitializationStep::Ready(state, deferred)
            }
        })
    }
}

fn startup_window_projection(
    profile_screen: ScreenSize,
    capture_dimensions: Option<(u32, u32)>,
) -> (u32, u32, bool) {
    capture_dimensions.map_or(
        (profile_screen.width, profile_screen.height, true),
        |(width, height)| (width, height, false),
    )
}

/// Gives the window's class a black background brush, or takes it away again.
///
/// Windows paints a window with its class brush when it shows or resizes it.
/// winit registers its class with none and shows a window before it sizes and
/// places it, so until the first swapchain present, seconds into startup, the
/// window would show black and white patches of whatever its surface held.
/// Startup sets the brush before it shows the window and takes it away where
/// it presents its first frame. The window keeps its black until a frame
/// replaces it; a brush left on would blank it between frames on every resize.
#[cfg(windows)]
fn black_window_background(window: &Window, black: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GCLP_HBRBACKGROUND, SetClassLongPtrW};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = handle.hwnd.get() as *mut std::ffi::c_void;
    // SAFETY: `hwnd` is winit's live window, and a stock brush is never freed.
    unsafe {
        let brush = if black {
            GetStockObject(BLACK_BRUSH) as isize
        } else {
            0
        };
        SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush);
    }
}

/// What the startup error card says about the player's own files.
#[derive(Debug, Default)]
pub(crate) struct StartupFiles {
    /// The config.toml this launch read, or where a new one belongs.
    pub(crate) config_file: Option<std::path::PathBuf>,
    /// Why the launch has no game configuration, when it has none.
    pub(crate) problem: Option<StartupProblem>,
    /// The own game folder of a launch from the app bundle or the AppImage
    /// (`app_bundle::own_game_folder`), when the game folder it uses lacks
    /// the game or is in the own game folder.
    pub(crate) own_game_folder: Option<std::path::PathBuf>,
}

impl StartupFiles {
    /// Where the error card asks the player to copy the game, offering to
    /// open the folder and start again: the own game folder, unless the
    /// player's own files stopped the launch first.
    pub(crate) fn copy_game_to(&self) -> Option<&std::path::Path> {
        match self.problem {
            None => self.own_game_folder.as_deref(),
            Some(_) => None,
        }
    }
}

/// Which of the player's own files stopped startup, so the error card does
/// not send them looking for game files that are fine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartupProblem {
    /// config.toml could not be read or parsed.
    ConfigFile,
    /// The settings folder or VERA.INI could not be prepared;
    /// the folder, when it is known.
    Settings(Option<std::path::PathBuf>),
}

impl StartupProblem {
    /// Where a failed [`GameConfig::load`] stopped: the file itself, or the
    /// settings folder it names or defaults to.
    pub(crate) fn of_config_load(error: &anyhow::Error) -> Self {
        if error
            .downcast_ref::<crate::util::config::ConfigFileError>()
            .is_some()
        {
            Self::ConfigFile
        } else {
            Self::Settings(None)
        }
    }
}

/// Keep the first actionable failure while still constructing the error-screen state.
fn startup_asset_or_error<T>(result: Result<T>, error: &mut Option<String>) -> Option<T> {
    match result {
        Ok(asset) => Some(asset),
        Err(err) => {
            // The log keeps the raw chain, with the host's own OS text; the
            // card describes the failure in the language in use, which need
            // not be the host's.
            log::warn!("{err:#}");
            error.get_or_insert_with(|| describe_startup_error(&err));
            None
        }
    }
}

/// A startup failure in the language in use, for the error card.
///
/// `std::io::Error`'s own message is in the host's language, which need not
/// be the player's. This walks the `anyhow` chain and states each I/O link
/// from the language files, as our own context strings already are.
pub(super) fn describe_startup_error(err: &anyhow::Error) -> String {
    use crate::assets::error::AssetError;

    let mut parts: Vec<String> = Vec::new();
    for cause in err.chain() {
        let part = if let Some(asset) = cause.downcast_ref::<AssetError>() {
            match asset {
                AssetError::Io(io) => describe_io_error(io),
                other => other.to_string(),
            }
        } else if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            describe_io_error(io)
        } else {
            cause.to_string()
        };
        // The same I/O failure arrives through several context layers; say it
        // once.
        if parts.last() != Some(&part) {
            parts.push(part);
        }
    }
    parts.join(": ")
}

/// One I/O failure in the language in use, with the numeric code kept for
/// the log search.
fn describe_io_error(err: &std::io::Error) -> String {
    use std::io::ErrorKind;

    let text = crate::i18n::tr(match err.kind() {
        ErrorKind::NotFound => "VERA:IoNotFound",
        ErrorKind::PermissionDenied => "VERA:IoPermissionDenied",
        ErrorKind::AlreadyExists => "VERA:IoAlreadyExists",
        ErrorKind::InvalidData => "VERA:IoInvalidData",
        ErrorKind::InvalidInput => "VERA:IoInvalidInput",
        ErrorKind::UnexpectedEof => "VERA:IoTruncated",
        ErrorKind::WouldBlock => "VERA:IoInUse",
        _ => "VERA:IoUnreadable",
    });
    match err.raw_os_error() {
        Some(code) => crate::i18n::tr_fill("VERA:IoOsError", &[("text", &text), ("code", &code)]),
        None => text,
    }
}

fn select_startup_options_load<LoadProfile>(
    capture_dimensions: Option<(u32, u32)>,
    startup_options: &RetailStartupOptions,
    ra2_dir: Option<&Path>,
    load_profile: LoadProfile,
) -> RetailOptionsLoad
where
    LoadProfile: FnOnce(&Path, &RetailStartupOptions) -> RetailOptionsLoad,
{
    if capture_dimensions.is_some() {
        RetailOptionsLoad::without_settings(&RetailStartupOptions::default())
    } else if let Some(ra2_dir) = ra2_dir {
        load_profile(ra2_dir, startup_options)
    } else {
        RetailOptionsLoad::without_settings(startup_options)
    }
}

trait StartupAudioProfileOperations {
    fn set_sound_volume(&mut self, volume: f64);
    fn set_voice_volume(&mut self, volume: f64);
    fn set_score_volume(&mut self, volume: f32);
    fn set_score_repeat_shuffle(&mut self, repeat: bool, shuffle: bool);
}

impl StartupAudioProfileOperations for crate::app::audio_runtime::AppAudioRuntime {
    fn set_sound_volume(&mut self, volume: f64) {
        crate::app::audio_runtime::AppAudioRuntime::set_sound_volume(self, volume);
    }

    fn set_voice_volume(&mut self, volume: f64) {
        crate::app::audio_runtime::AppAudioRuntime::set_voice_volume(self, volume);
    }

    fn set_score_volume(&mut self, volume: f32) {
        crate::app::audio_runtime::AppAudioRuntime::set_score_volume(self, volume);
    }

    fn set_score_repeat_shuffle(&mut self, repeat: bool, shuffle: bool) {
        self.theme.set_score_options(repeat, shuffle);
    }
}

fn apply_startup_audio_profile(
    profile: &RetailOptionsProfile,
    operations: &mut impl StartupAudioProfileOperations,
) {
    // gamemd-derived: the Audio tail of `OptionsClass__ReadFromINI @ 0x005FA620`
    // applies SoundVolume, VoiceVolume, then ScoreVolume through distinct owners,
    // then writes IsScoreRepeat / IsScoreShuffle straight into `g_Theme+0x10` /
    // `+0x12` (`0x005FAB1C` / `0x005FAB5B`).
    operations.set_sound_volume(f64::from(profile.sound_volume()));
    operations.set_voice_volume(f64::from(profile.voice_volume()));
    operations.set_score_volume(profile.score_volume());
    operations.set_score_repeat_shuffle(profile.is_score_repeat(), profile.is_score_shuffle());
}

impl App {
    /// Create the window and GPU presentation owners. Does NOT load a map —
    /// starts in MainMenu state. Map loading is deferred to when the user
    /// clicks "Quick Play".
    pub(super) fn initialize(
        host: WindowHost<'_>,
        capture_dimensions: Option<(u32, u32)>,
        startup_options: RetailStartupOptions,
        external_launch: bool,
        replay_retail_directory: Option<&Path>,
        // A `-SPAWN` test run's opt-in invisible window (tools/spawn/README.md).
        hidden_spawn_window: bool,
        mod_switch: Option<&crate::app::mods::ModSwitch>,
        // A `-SPAWN` launch file's `[Settings] Ares=`, which this launch plays
        // instead of VERA.INI's.
        spawn_ares: Option<crate::util::ares_launch::AresSetting>,
        // An online room's pinned edition (`[Relay] Room`), which this launch
        // plays instead of `-ra2` or VERA.INI's `[VERA] RA2Mode=`.
        spawn_ra2: Option<bool>,
        // The own game folder of a launch from the app bundle or the
        // AppImage, which set up its game folder (`app_bundle`).
        own_game_folder: Option<std::path::PathBuf>,
    ) -> Result<InitializationStep> {
        // One parsed retail profile snapshot yields two ordered products: the
        // independent frontend size selected after the early Video read, and the later
        // full-read profile `AppState::settings` keeps. Capture is a sealed
        // automation lane, so it uses exact defaults and its explicit
        // dimensions instead of ingesting operator argv/profile screen state.
        let mut main_menu_shell_error = None;
        let mut personal_rules = crate::rules::personal_rules::PersonalRules::default();
        let mut startup_problem = None;
        let game_config = GameConfig::load()
            .and_then(|config| match replay_retail_directory {
                Some(directory) => config.with_retail_directory(directory.to_owned()),
                None => Ok(config),
            })
            .inspect_err(|error| startup_problem = Some(StartupProblem::of_config_load(error)))
            .and_then(|config| {
                // VERA.INI waits for the game: written before it, an empty one
                // would stand for an import of the game folder's RA2MD.INI that
                // never happened.
                if capture_dimensions.is_none()
                    && crate::assets::asset_manager::holds_master_archives(&config.paths.ra2_dir)
                {
                    let imported =
                        crate::app::persistence::profile_file::import_legacy(&config.paths);
                    if let Err(error) = imported {
                        startup_problem = Some(StartupProblem::Settings(Some(
                            config.paths.settings_dir().to_owned(),
                        )));
                        return Err(anyhow::Error::new(error).context(crate::i18n::tr_fill(
                            "VERA:CannotPrepareFile",
                            &[("file", &"VERA.INI")],
                        )));
                    }
                }
                Ok(config)
            });
        let mut game_config = startup_asset_or_error(game_config, &mut main_menu_shell_error);
        if let Some(config) = &game_config {
            let maps_dir = config.paths.downloaded_maps_dir();
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            if let Err(error) = crate::map::installed::install_desktop_map(&maps_dir) {
                log::warn!(
                    "Could not install {} in {}: {error}",
                    crate::map::installed::ARCTIC_MAP,
                    maps_dir.display()
                );
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if crate::app::app_bundle::package_path().is_some()
                && let Err(error) =
                    crate::assets::ice_pack::install_editor_files(config.paths.settings_dir())
            {
                log::warn!(
                    "Could not copy the installed terrain files for the map editor: {error}"
                );
            }
            crate::map::source::set_downloaded_maps_dir(maps_dir);
            // Bot modules (RFC 0001 6j); the folder need not exist.
            crate::bot_files::set_bots_dir(Some(config.paths.bots_dir()));
        }
        let startup_files = StartupFiles {
            config_file: GameConfig::path(),
            problem: startup_problem,
            // Also a copy there that does not load, as one still being made.
            own_game_folder: own_game_folder.filter(|own| {
                game_config.as_ref().is_some_and(|config| {
                    let ra2_dir = &config.paths.ra2_dir;
                    ra2_dir.starts_with(own)
                        || !crate::assets::asset_manager::holds_master_archives(ra2_dir)
                })
            }),
        };
        let mut options_load = select_startup_options_load(
            capture_dimensions,
            &startup_options,
            game_config
                .as_ref()
                .map(|config| config.paths.settings_dir()),
            RetailOptionsLoad::from_settings,
        );
        if capture_dimensions.is_none()
            && options_load.apply_lock_cursor_override()
            && let Some(config) = game_config.as_ref()
            && let Err(error) = options_load
                .retained_profile
                .commit_settings(config.paths.settings_dir())
        {
            log::warn!("Failed to persist LockCursorInMatch override to VERA.INI: {error}");
        }
        let profile_screen = crate::app::persistence::options_profile::player_launch_window_size(
            options_load.startup_shell_screen,
        );
        let options_profile = options_load.retained_profile;
        // RA2 mode holds for the whole launch, as the mod does: an online room's
        // pinned edition overrides `-ra2` and VERA.INI's saved edition; outside
        // a room, the `-ra2` switch or saved edition applies before any archive
        // or CSF opens.
        if let Some(config) = game_config.as_mut() {
            if let Some(ra2) = spawn_ra2 {
                config.force_ra2_mode(
                    ra2 && !cfg!(all(target_arch = "wasm32", target_os = "unknown")),
                );
            } else {
                config.use_ra2_mode(
                    options_profile.ra2_mode()
                        && !cfg!(all(target_arch = "wasm32", target_os = "unknown")),
                );
            }
        }
        if crate::util::ra2_launch::enabled() {
            log::info!("RA2 mode for this start");
        }
        // The launcher's sign-in ticket, if any, is exchanged now in
        // the background (it lives a minute), for this start's edition.
        // Captures, `-SPAWN`, and `-REPLAY` runs never consume a launcher ticket.
        let launcher_sign_in = if capture_dimensions.is_none()
            && !external_launch
            && replay_retail_directory.is_none()
        {
            crate::app::shell_wol::LauncherSignIn::start()
        } else {
            crate::app::shell_wol::LauncherSignIn::default()
        };
        personal_rules.set_terrain_deformation(options_profile.terrain_deformation());
        personal_rules.set_superweapon_limit(i32::from(options_profile.superweapon_limit()));
        for (name, limit) in options_profile.superweapon_limits() {
            personal_rules.set_superweapon_limit_for(name, i32::from(*limit));
        }
        personal_rules.set_fix_original_bugs(options_profile.fix_original_bugs());
        personal_rules.set_building_production_queue(options_profile.building_production_queue());
        personal_rules.set_original_ai(options_profile.original_ai());
        personal_rules.set_per_factory_queues(options_profile.effective_per_factory_queues());
        personal_rules.set_wasm_budget(options_profile.wasm_budget());
        // The Ares setting holds for the whole launch, as the mod does.
        let ares_setting = spawn_ares.unwrap_or(options_profile.ares());
        if ares_setting != crate::util::ares_launch::AresSetting::Auto {
            log::info!("Ares setting for this start: {}", ares_setting.ini_value());
        }
        // The Kratos setting holds for the whole launch too; the rules the
        // manager selects carry it into every game (`RuleSet::kratos`).
        let kratos_setting = options_profile.kratos();
        if kratos_setting != crate::util::kratos_launch::KratosSetting::Auto {
            log::info!(
                "Kratos setting for this start: {}",
                kratos_setting.ini_value()
            );
        }
        // The NPatch setting holds for the whole launch too; the rules the
        // manager selects carry it into every game (`RuleSet::npatch`).
        let npatch_setting = options_profile.npatch();
        if npatch_setting != crate::util::npatch_launch::NpatchSetting::Auto {
            log::info!(
                "NPatch setting for this start: {}",
                npatch_setting.ini_value()
            );
        }
        // The Phobos setting holds for the whole launch too; the rules the
        // manager selects carry it into every game (`RuleSet::phobos`).
        let phobos_setting = options_profile.phobos();
        if phobos_setting != crate::util::phobos_launch::PhobosSetting::Auto {
            log::info!(
                "Phobos setting for this start: {}",
                phobos_setting.ini_value()
            );
        }
        // Before the first CSF load below, which layers this language over it.
        crate::i18n::init(
            game_config
                .as_ref()
                .map(|config| config.paths.settings_dir()),
            options_profile.language(),
        );
        // The Developer page's String Keys box arms Ctrl+Alt+K; a saved choice
        // still opens on the texts until the hotkey asks for keys.
        crate::i18n::set_show_string_keys(options_profile.show_string_keys());
        // After the language is known: a mod that cannot be used is refused
        // in it. A sealed capture takes no mod from config.toml, as it takes
        // no VERA.INI.
        let mut mods = game_config
            .as_ref()
            .map(|config| {
                crate::app::mods::begin(&config.paths, mod_switch, capture_dimensions.is_some())
            })
            .unwrap_or_default();
        let base_ini = game_config
            .as_ref()
            .map(|config| config.ini.clone())
            .unwrap_or_default();
        let (resources, ares_setting, kratos_setting) = mods.select_resources(
            &base_ini,
            startup_options.media_archive_mode,
            ares_setting,
            kratos_setting,
        );
        // VERARULES.INI is no longer read: a file that still holds settings
        // is named once the main menu is up, in the language just chosen.
        if capture_dimensions.is_none()
            && let Some(config) = &game_config
            && let Some(text) =
                crate::app::persistence::rules_profile::retire(config.paths.settings_dir())
        {
            mods.add_rules_file_notice(text);
        }
        crate::map::source::set_mod_dir(mods.dir().map(std::path::Path::to_owned));
        // HD art can be on only when the mod brings an HD art pack.
        crate::render::hd_art::refresh_pack_available();
        let (window_width, window_height, window_visible) =
            startup_window_projection(profile_screen, capture_dimensions);
        let window_visible = window_visible && !hidden_spawn_window;
        let startup_audio =
            StartupAudioDisposition::for_audio_enabled(startup_options.audio_enabled);
        // The player's window has a title bar and any size they drag it to; it
        // opens at the frontend size in logical units, so a high-DPI display
        // shows it as large as a standard one. The menus fit whatever it gets
        // and the match zoom follows it. A sealed capture keeps its exact,
        // fixed, hidden physical surface.
        let capture = capture_dimensions.is_some();
        // A player window opens at that size on every launch, however large it
        // was left, as gamemd's shell does (`WinMain` 006BD9B5,
        // `RetailOptionsLoad`); VERA opens it at 1024x768 where gamemd's shell
        // is 800x600 (`player_launch_window_size`).
        let inner_size: winit::dpi::Size = if capture {
            PhysicalSize::new(window_width, window_height).into()
        } else {
            winit::dpi::LogicalSize::new(window_width, window_height).into()
        };
        // The saved Full Screen choice goes in at creation: macOS retries it
        // only then, when the first attempt fails (a launch from an app that
        // is itself full screen). The resize that ends the animation re-fits
        // the surface. The saved screen is resolved here too, so full screen
        // covers it and a windowed launch opens on it; a screen that is no
        // longer attached leaves both to the system.
        let displays = match (capture, host.event_loop()) {
            (false, Some(event_loop)) => {
                crate::app::display_target::current_displays_for(event_loop)
            }
            _ => Vec::new(),
        };
        let fullscreen = (!capture && !hidden_spawn_window && options_profile.full_screen())
            .then(|| super::display_target::fullscreen_for(&displays, options_profile.display()));
        // A hidden run's window has a title of its own, so a second launch's
        // single-instance search (`util::single_instance`) finds the player's.
        let title = if capture {
            concat!("VERA20K hidden run ", env!("CARGO_PKG_VERSION"))
        } else {
            super::WINDOW_TITLE
        };
        // On Windows the window opens hidden and is shown, painted black, once
        // winit has sized and placed it (`black_window_background`).
        let show_when_placed = cfg!(windows) && window_visible;
        let mut window_attrs: WindowAttributes = WindowAttributes::default()
            .with_title(title)
            .with_inner_size(inner_size)
            .with_resizable(!capture)
            .with_fullscreen(fullscreen)
            .with_visible(window_visible && !show_when_placed)
            .with_active(window_visible);
        // A player window shrinks no further than gamemd's smallest mode,
        // 640x480, the view every zoom step keeps.
        if !capture {
            window_attrs = window_attrs.with_min_inner_size(winit::dpi::LogicalSize::new(640, 480));
        }
        // The Wayland app ID and X11 class, which the AppImage's desktop entry
        // names (StartupWMClass), so docks show its icon for the window.
        // Unset, Wayland has none and X11 takes the name the program was
        // started by: an AppImage's own file name, version included.
        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland as _;
            window_attrs = window_attrs.with_name("vera20k", "vera20k");
        }
        // macOS full screen hides the menu bar and Dock instead of revealing
        // them at the edges the player scrolls against, where the system would
        // draw its own cursor over the game's. winit applies this to its own
        // set_fullscreen only, not to full screen from the title-bar button.
        // The title bar draws no material of its own, so it shows the window's
        // background, which `mac_title_bar::style` sets near black; the dark
        // appearance keeps the window buttons and title text light on it.
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::WindowAttributesExtMacOS;
            window_attrs = window_attrs
                .with_borderless_game(true)
                .with_titlebar_transparent(true)
                .with_theme(Some(winit::window::Theme::Dark));
        }
        // Capture windows stay hidden, so only a visible session shows the icon.
        let window_icon = window_visible
            .then(|| {
                super::window_icon::WindowIcon::chosen(
                    options_profile.vera_icon(),
                    game_config
                        .as_ref()
                        .map(|config| config.paths.ra2_dir.as_path()),
                )
            })
            .flatten();
        if let Some(icon) = &window_icon {
            window_attrs = icon.apply(window_attrs);
        }
        // Android's launcher icon is a compiled resource, so the same choice is
        // applied through the two activity aliases instead.
        #[cfg(target_os = "android")]
        crate::util::app_icon::apply(options_profile.vera_icon());
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            use winit::platform::web::WindowAttributesExtWebSys;
            window_attrs = window_attrs.with_canvas(Some(crate::web::canvas()));
        }
        let window: Option<Arc<Window>> = match host.event_loop() {
            Some(event_loop) => Some(Arc::new(event_loop.create_window(window_attrs)?)),
            None => None,
        };
        // A windowed launch opens in the middle of the chosen screen, or of the
        // one the system picked when none is chosen. Full screen already covers
        // it from the attributes above.
        if let Some(window) = &window
            && !capture
            && !options_profile.full_screen()
        {
            super::display_target::center_at_launch(window, &displays, options_profile.display());
        }
        // gamemd's WinMain builds WWMouse (`0x006BDF1C`), whose constructor hides
        // the cursor, before the startup splash; from the first frame after it,
        // `show_os_cursor_only_without_game_cursor` owns the cursor.
        if let Some(window) = &window {
            window.set_cursor_visible(false);
            #[cfg(windows)]
            if show_when_placed {
                black_window_background(window, true);
                window.set_visible(true);
            }
            #[cfg(target_os = "macos")]
            {
                super::mac_title_bar::style(window);
                if let Some(icon) = &window_icon {
                    icon.set_dock_icon();
                }
            }
        }
        // An invisible spawn test window renders into the same offscreen
        // target as a hidden capture: it has no presentable swapchain.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let named_api = options_profile.graphics_api().backend();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let first_backends = crate::app::persistence::startup_backend::backends(
            game_config
                .as_ref()
                .map(|config| config.paths.settings_dir()),
            named_api,
        );
        // An API that has no adapter here or cannot start (the one VERA.INI
        // names, or the start record's DirectX 12 on a Windows without it)
        // gives way to the next the start record allows, the default set last.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (gpu, backends) = {
            let mut backends = first_backends;
            loop {
                let created = match &window {
                    Some(window) => GpuContext::new(
                        window.clone(),
                        host.event_loop()
                            .expect("a created window came from an event loop")
                            .owned_display_handle(),
                        capture || hidden_spawn_window,
                        backends,
                        crate::app::persistence::startup_backend::starting,
                    ),
                    #[cfg(not(all(
                        feature = "wasm",
                        target_arch = "wasm32",
                        target_os = "unknown"
                    )))]
                    None => GpuContext::new_offscreen(
                        host.headless_size()
                            .unwrap_or((window_width, window_height)),
                        backends,
                    ),
                    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                    None => unreachable!("the browser always has a window"),
                };
                let error = match created {
                    Ok(gpu) => break (gpu, backends),
                    Err(error) => error,
                };
                let Some(next) = crate::app::persistence::startup_backend::after_failure(backends)
                else {
                    return Err(error);
                };
                log::warn!(
                    "No graphics adapter through {backends:?} ({error:#}); starting on {next:?}"
                );
                backends = next;
            }
        };
        // The API VERA.INI names gave way to another: the player is told,
        // with the line to remove, while the start goes on.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if let Some(named) = named_api
            && backends != first_backends
            && !capture
            && !hidden_spawn_window
        {
            crate::app::system_dialog::report_graphics_api_refused(named, gpu.graphics_api());
        }
        // On the processor, building the renderers and reaching the first
        // picture can take minutes, and the window stays blank until then: a
        // player is told why while the start goes on.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if let Some(adapter) = gpu.software_renderer() {
            log::warn!(
                "{adapter} is a software renderer: no graphics card and driver qualified, so the processor draws and the game will be very slow"
            );
            if !capture && !hidden_spawn_window {
                crate::app::system_dialog::report_software_renderer(adapter);
            }
        }
        let quickplay_allowed = replay_retail_directory.is_none();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let pending = (
            window.clone().expect("the browser always has a window"),
            GpuContext::new_browser(
                window.clone().expect("the browser always has a window"),
                host.event_loop()
                    .expect("the browser always has an event loop")
                    .owned_display_handle(),
            ),
        );
        let platform_window = match window {
            Some(window) => super::state::PlatformWindow::from_winit(window),
            None => super::state::PlatformWindow::headless(PhysicalSize::new(
                window_width,
                window_height,
            )),
        };
        let resume = move |gpu| {
            Self::initialize_with_gpu(
                gpu,
                platform_window,
                game_config,
                main_menu_shell_error,
                startup_files,
                personal_rules,
                mods,
                options_profile,
                launcher_sign_in,
                startup_options,
                startup_audio,
                capture_dimensions,
                profile_screen,
                external_launch,
                quickplay_allowed,
                resources,
                ares_setting,
                kratos_setting,
                npatch_setting,
                phobos_setting,
            )
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            InitializationStep::pending_gpu(pending.0, pending.1, resume)
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            resume(gpu)
        }
    }

    fn initialize_with_gpu(
        gpu: GpuContext,
        window: super::state::PlatformWindow,
        game_config: Option<GameConfig>,
        mut main_menu_shell_error: Option<String>,
        startup_files: StartupFiles,
        personal_rules: crate::rules::personal_rules::PersonalRules,
        mods: crate::app::mods::Mods,
        options_profile: RetailOptionsProfile,
        launcher_sign_in: crate::app::shell_wol::LauncherSignIn,
        startup_options: RetailStartupOptions,
        startup_audio: StartupAudioDisposition,
        capture_dimensions: Option<(u32, u32)>,
        launch_window_size: ScreenSize,
        external_launch: bool,
        quickplay_allowed: bool,
        resources: crate::assets::mod_definition::ResourceConfig,
        ares_setting: crate::util::ares_launch::AresSetting,
        kratos_setting: crate::util::kratos_launch::KratosSetting,
        npatch_setting: crate::util::npatch_launch::NpatchSetting,
        phobos_setting: crate::util::phobos_launch::PhobosSetting,
    ) -> Result<InitializationStep> {
        let crate::app::renderer_state::RendererParts {
            batch_renderer,
            status_screen_fill,
            status_card_glow,
            terrain_draw_renderer,
            combat_light_renderer,
            performance_overlay,
            window_ui,
            depth_view,
            shell_surface_presenter,
        } = crate::app::renderer_state::RendererParts::new(&gpu)?;
        let input_delay_ticks: u64 = game_config
            .as_ref()
            .map(|cfg| u64::from(cfg.gameplay.input_delay_ticks))
            .unwrap_or_else(|| u64::from(crate::util::config::default_input_delay_ticks()));
        let sidebar_layout_spec = SidebarChromeLayoutSpec::stock();
        let mut startup_asset_manager = game_config.as_ref().and_then(|config| {
            startup_asset_or_error(
                AssetManager::with_mod_and_ares(
                    &config.paths.ra2_dir,
                    mods.dir(),
                    startup_options.media_archive_mode,
                    ares_setting,
                    &resources.archives,
                )
                .and_then(|assets| assets.with_resource_config(&resources))
                .with_context(|| crate::i18n::tr("VERA:CannotLoadArchives")),
                &mut main_menu_shell_error,
            )
        });
        // This is the game the launch plays (`util::ares_launch`).
        if let Some(assets) = &mut startup_asset_manager {
            assets.set_kratos_setting(kratos_setting);
            assets.set_npatch_setting(npatch_setting);
            assets.set_phobos_setting(phobos_setting);
            assets.open_for_play();
        }
        // Native process startup seeds Scenario before the MPModes loader. The
        // Cooperative factory reached by that loader then advances this cursor
        // before the first shell is shown.
        let mut frontend_seed_clock = crate::app::match_bootstrap::OrdinaryMatchSeedClock;
        let frontend_seed = crate::app::match_bootstrap::read_match_seed(&mut frontend_seed_clock);
        // The splash goes up as soon as the archives are mounted and the two
        // things it draws with are available: native presents it immediately
        // after the mix mount and lets the rules/type initialization run under
        // the artwork, padding out the remaining hold only if that work
        // finished early. The string-table load has to stay ahead of the
        // present. A missing or corrupt required CSF belongs to the startup
        // error screen, so it must not abort AppState construction or show the splash.
        //
        // What makes the move safe is that the archive stack is identical at
        // both positions: the only registration that changes it sits after the
        // splash in the old ordering as well, so first-winner resolution for
        // the splash palette and SHP cannot differ. (The steps that moved below
        // do share the asset manager mutably in effect — its mix cache is
        // interior-mutable behind a lock — but caching a lookup does not change
        // which archive wins it.)
        let startup_csf = startup_asset_manager.as_ref().and_then(|assets| {
            startup_asset_or_error(
                crate::app::loading::init::load_csf(assets),
                &mut main_menu_shell_error,
            )
        });
        let startup_fnt = startup_asset_manager
            .as_ref()
            .and_then(crate::render::shell_ui_style_assets::load_game_font);
        let mut bit_font = match startup_fnt.as_ref() {
            Some(fnt) => BitFont::from_fnt(gpu.device(), gpu.queue(), &batch_renderer, fnt),
            None => BitFont::without_fnt(gpu.device(), gpu.queue(), &batch_renderer),
        };
        let outcome_banner_art = startup_asset_manager.as_ref().and_then(|assets| {
            crate::app::presentation::outcome_banner::OutcomeBannerArt::build(
                &gpu,
                &batch_renderer,
                assets,
            )
        });
        // Native `Init_Game` plays its logo only when the bulk MIX mount
        // returned success (`0x0052C5A1..A3`), and VERA plays nothing for a
        // sealed capture or a client-selected launch. A client-selected game
        // enters scenario loading directly, with no splash either.
        // `RA2_QUICKPLAY` starts its match as the load ends, so it plays no
        // movie either: an unfinished logo would stay behind and take every
        // click or touch on the score page as its skip.
        let quickplay = quickplay_allowed && std::env::var_os("RA2_QUICKPLAY").is_some();
        let process_movies = !external_launch
            && !quickplay
            && capture_dimensions.is_none()
            && main_menu_shell_error.is_none();
        // `[VERA] SkipIntro=` starts straight at the main menu: no logo, no
        // splash and no first-run intro, which stays due for a later start.
        // The load then runs behind the black frame presented below.
        bit_font.set_noto(options_profile.font().uses_noto());
        let play_startup = process_movies && !options_profile.skip_intro();
        let mut startup_splash = if play_startup {
            startup_asset_manager.as_ref().and_then(|assets| {
                startup_splash::StartupSplashPresentation::build(
                    &gpu,
                    &batch_renderer,
                    assets,
                    startup_csf.as_ref(),
                    &bit_font,
                    gpu.config().width,
                    gpu.config().height,
                    options_profile.plays_yr_original_style(),
                )
                .map_err(|err| log::warn!("Could not build retail startup splash: {err:#}"))
                .ok()
            })
        } else {
            None
        };
        if process_movies {
            // `Init_Game` plays `EA_WWLOGO` (`0x0052C5E2`) before it presents
            // the splash (`0x0052C5F3`), and the logo needs the frame loop, so
            // with the logo the load below runs on black and the frame loop
            // presents the splash and arms its hold once the logo has ended.
            // Without it the splash goes up now and the load is spent inside
            // its hold. A present that did not reach the screen stays unarmed
            // for the frame loop to retry.
            // No AppState exists yet, so publish the persisted mode here:
            // the first splash must present through the same filter as the
            // frame loop that follows.
            gpu.set_color_vision_matrix(options_profile.color_vision_matrix());
            let splash = startup_splash.as_mut().filter(|_| !play_startup);
            match startup_splash::render_and_present(
                &gpu,
                &batch_renderer,
                &shell_surface_presenter,
                &depth_view,
                &performance_overlay,
                &bit_font,
                splash.as_deref(),
                // No simulation host, and so no simulation thread, yet.
                crate::util::time::Duration::ZERO,
            ) {
                Ok(true) => {
                    if let Some(splash) = splash {
                        splash.mark_presented(Instant::now());
                    }
                }
                Ok(false) => log::warn!("Initial startup present deferred: no surface frame"),
                Err(err) => log::warn!("Initial startup present deferred: {err:#}"),
            }
        }
        #[cfg(windows)]
        if let Some(window) = window.as_winit() {
            black_window_background(window, false);
        }
        if external_launch {
            log::info!("External launch: process-start splash skipped");
        }
        InitializationStep::pending(window.clone(), move || {
            // Ordinary interactive startup runs with the frame above on
            // screen: the presented swapchain frame stays composited while this
            // thread blocks.
            let mut process_assets = crate::app::process_assets::ProcessAssets::new(
                startup_options.media_archive_mode,
                startup_audio.load_audio_indices,
            )
            .with_resources(resources)
            .with_mod_name(mods.active.as_ref().map(|active| active.folder.clone()))
            .with_personal_rules(personal_rules)
            .with_ares_setting(ares_setting)
            .with_kratos_setting(kratos_setting)
            .with_npatch_setting(npatch_setting)
            .with_phobos_setting(phobos_setting);
            let strings = crate::app::strings::Strings::new(startup_csf);
            let (startup_rules, startup_rules_projection) = startup_asset_manager
                .as_ref()
                .and_then(|assets| {
                    process_assets
                        .initialize_sources_if_needed(assets)
                        .map_err(|error| log::warn!("Startup sources unavailable: {error}"))
                        .ok()
                })
                .unwrap_or((None, None));
            // Return to the host only after the process Rules registry is complete.
            InitializationStep::pending(window.clone(), move || {
                if let Some(assets) = startup_asset_manager.as_mut() {
                    match assets.register_neutral_archives() {
                        Ok(true) => {
                            log::info!("Registered retail neutral shell archives");
                        }
                        Ok(false) => {
                            log::warn!(
                                "Retail neutral shell archives are unavailable; shell presentation may fall back"
                            );
                        }
                        Err(err) => {
                            log::warn!("Could not register retail neutral shell archives: {err:#}");
                        }
                    }
                }
                let main_menu_shell_chrome = startup_asset_manager.as_ref().and_then(|assets| {
                    startup_asset_or_error(
                        crate::render::main_menu_shell_chrome::build_main_menu_shell_chrome_atlas(
                            &gpu,
                            &batch_renderer,
                            assets,
                        ),
                        &mut main_menu_shell_error,
                    )
                });
                let skirmish_scenario_records =
                    match (startup_asset_manager.as_mut(), game_config.as_ref()) {
                        (Some(assets), Some(config)) => {
                            scenario_sources::list_skirmish_scenario_records_with_assets(
                                &config.paths.ra2_dir,
                                assets,
                                strings.table(),
                            )
                        }
                        _ => Ok(Vec::new()),
                    }
                    .unwrap_or_else(|err| {
                        log::warn!("Could not list Skirmish scenario records: {err:#}");
                        Vec::new()
                    });
                let skirmish_scenario_records = if skirmish_scenario_records.is_empty()
                    && startup_asset_manager
                        .as_ref()
                        .is_none_or(|assets| assets.client_install().is_none())
                {
                    scenario_sources::list_available_maps(startup_asset_manager.as_ref())
                        .unwrap_or_else(|err| {
                            log::warn!("Could not list fallback maps: {err:#}");
                            Vec::new()
                        })
                        .iter()
                        .enumerate()
                        .map(|(idx, map)| {
                            crate::map::skirmish_scenarios::SkirmishScenarioRecord::from_map_menu_entry(
                                idx, map,
                            )
                        })
                        .collect()
                } else {
                    skirmish_scenario_records
                };
                // F11: the catalog owns the records and derives the shell-map
                // projection internally; nothing re-projects by hand anymore.
                let scenario_catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(
                    skirmish_scenario_records,
                );
                let skirmish_modes = startup_asset_manager
                    .as_ref()
                    .and_then(|assets| {
                        match crate::skirmish_modes::skirmish_modes_from_assets(assets) {
                            Ok(modes) => Some(modes),
                            Err(err) => {
                                log::warn!("Could not load Skirmish mode roster: {err}");
                                None
                            }
                        }
                    })
                    .unwrap_or_default();
                if let Some(assets) = startup_asset_manager.as_ref() {
                    process_assets.install_native_ini_hashes(assets, &skirmish_modes);
                }
                let mut skirmish_shell_state =
                    crate::ui::skirmish_shell::SkirmishShellState::default();
                // Seed the Credits/Unit Count slider ranges from rulesmd's
                // [MultiplayerDialogSettings] so a mod that changes the money/unit bounds
                // shifts the slider extents like gamemd does (it reads them from Rules at
                // dialog-build time); without assets we keep the stock-default ranges.
                if let Some(rules_projection) = startup_rules_projection.as_ref() {
                    skirmish_shell_state.trackbar_bounds =
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::from_multiplayer_dialog_settings(
                    rules_projection,
                );
                    // Seed the per-match option values (Money/UnitCount/TechLevel/
                    // GameSpeed and the checkbox toggles) from the merged rules
                    // [MultiplayerDialogSettings], so a mod that changes a default opens
                    // the dialog on — and launches the match with — its value. Without
                    // assets we keep the stock-default values.
                    let dialog_options =
                        crate::sim::game_options::GameOptions::from_multiplayer_dialog_settings(
                            rules_projection,
                        );
                    skirmish_shell_state.apply_multiplayer_dialog_values(&dialog_options);
                }
                let skirmish_defaults =
                    crate::app::frontend::skirmish_session::skirmish_global_defaults(
                        &skirmish_shell_state,
                    );
                let multiplayer_shell_runtime =
                    crate::app::frontend::skirmish_session::MultiplayerShellRuntime::initialize(
                        frontend_seed.value,
                        &mut process_assets,
                        game_config
                            .as_ref()
                            .map(|config| config.paths.settings_dir()),
                        startup_asset_manager.as_ref(),
                        startup_rules.as_ref(),
                        skirmish_defaults,
                    );
                multiplayer_shell_runtime.hydrate_shell(
                    &mut skirmish_shell_state,
                    scenario_catalog.shell_maps(),
                    &skirmish_modes,
                );
                // Pre-fill the player-name field from the persistent profile name when
                // configured, mirroring the original seeding the field from a profile
                // source rather than always showing a fixed default.
                if let Some(profile_name) = game_config
                    .as_ref()
                    .and_then(|config| config.profile.player_name())
                {
                    skirmish_shell_state.player_name =
                        crate::ui::skirmish_shell::player_name_from_profile(profile_name);
                }
                crate::ui::skirmish_shell::repair_teams_for_selected_mode(
                    &mut skirmish_shell_state,
                    &skirmish_modes,
                );
                crate::ui::skirmish_shell::initialize_rows_for_selected_map(
                    &mut skirmish_shell_state,
                    scenario_catalog.shell_maps(),
                );

                // Build the software cursor at startup so the main menu draws the SHP
                // arrow and hides the OS cursor, matching the original which hides the
                // OS cursor for the whole process and blits the cursor SHP every frame.
                let sizes = process_assets.shell_cursor_picture_sizes();
                let (software_cursor, ra2_shell_cursor) = match startup_asset_manager.as_ref() {
                    Some(assets) if crate::util::ra2_launch::enabled() => (
                        None,
                        build_ra2_shell_cursor(&gpu, &batch_renderer, assets, sizes),
                    ),
                    Some(assets) => (
                        build_software_cursor(&gpu, &batch_renderer, assets, sizes),
                        None,
                    ),
                    None => (None, None),
                };
                let hotkey_bindings = game_config.as_ref().map_or_else(
                    || crate::app::input::hotkeys::HotkeyBindings::from_ini_bytes(None),
                    |config| {
                        crate::app::persistence::keyboard::startup(
                            config.paths.settings_dir(),
                            startup_asset_manager
                                .as_ref()
                                .and_then(|assets| assets.get_archive_ref("KEYBOARDMD.INI")),
                        )
                    },
                );
                let startup_in_game_options =
                    crate::app::persistence::options::in_game_options_from_profile(
                        &options_profile,
                    );
                let mut startup_tooltips = crate::ui::tooltips::TooltipService::new();
                let mut startup_target_lines =
                    crate::app::presentation::target_lines::TargetLineState::default();
                crate::app::persistence::options::apply_presentation_option_gates(
                    &mut startup_target_lines,
                    &mut startup_tooltips,
                    &startup_in_game_options,
                );

                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                let (music_player, sfx_player) = (
                    crate::web::take_music_output(),
                    crate::web::take_sfx_output(),
                );
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                let music_player = startup_audio
                    .initialize_music_output
                    .then(|| MusicPlayer::on_output(options_profile.audio_output()))
                    .flatten();
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                let sfx_player = startup_audio
                    .initialize_sfx_output
                    .then(|| SfxPlayer::on_output(options_profile.audio_output()))
                    .flatten();
                // Player-supplied in-match music: read once at startup from
                // <settings>/musics/music.ini. Any absence or error keeps the
                // retail playlist; this is a VERA-only, data-gated extension.
                let custom_music = game_config.as_ref().and_then(|config| {
                    crate::audio::custom_music::load(&config.paths.musics_dir())
                });
                let mut startup_theme = crate::audio::theme::ThemeRuntime::default();
                startup_theme.set_custom_music(custom_music);
                let mut startup_audio_runtime = crate::app::audio_runtime::AppAudioRuntime::new(
                    startup_theme,
                    music_player,
                    sfx_player,
                    startup_options.audio_enabled,
                    startup_options.theme_and_eva_quiet,
                );
                if let Some(assets) = startup_asset_manager.as_ref() {
                    startup_audio_runtime.initialize_theme(assets);
                }

                if let Some(assets) = startup_asset_manager {
                    process_assets.return_from_loading(assets);
                }
                // Phobos `[Phobos]` client switches (RA2MD.INI, imported into
                // VERA.INI). Every build compiles the capability; the profile
                // keys are the user's switches. Sealed capture keeps the source
                // defaults, like the retail options snapshot, so operator
                // profile state cannot change captured output.
                let phobos_client = match game_config.as_ref() {
                    Some(config) if capture_dimensions.is_none() => {
                        crate::app::persistence::phobos_settings::read(config.paths.settings_dir())
                    }
                    _ => crate::app::persistence::phobos_settings::PhobosClientSettings::default(),
                };
                // WinMain reads the one-shot `[Intro] Play=` (`ReadBool`
                // 0x005295F0: section `Intro` 0x8241C0, key `Play` 0x840BE8,
                // default 1, `0x006BDF64..0x006BDF89`) and, while the bit it
                // sets is on, stores `Play=no` and saves the INI
                // (`0x006BDFED..0x006BE018`) before the game run function
                // `0x48CCC0` starts; `Init_Game` then plays the intro from
                // `0x0052CA65`. Sealed captures and client-selected launches
                // keep the profile untouched, like the retail options snapshot,
                // and play nothing.
                let play_intro = play_startup
                    && game_config.as_ref().is_some_and(|config| {
                        crate::app::persistence::intro_play::consume(config.paths.settings_dir())
                    });
                let config = crate::app::config::Config::new(game_config);
                let high_terrain_lift = config.high_terrain_building_lift();
                let mut state = AppState {
                    platform: PlatformState::new(
                        window,
                        config.pauses_on_focus_loss(),
                        capture_dimensions.map(|(w, h)| PhysicalSize::new(w, h)),
                        launch_window_size,
                    ),
                    config,
                    match_state: crate::app::match_runtime::state::MatchState {
                        campaign_names: Default::default(),
                        session: Default::default(),
                        network_wait: Default::default(),
                        network_failure: None,
                        frame_stopped: false,
                        live_network: None,
                        lan_service: None,
                        startup: Default::default(),
                        sim_runtime: crate::app::match_runtime::sim_host::SimHost::new(
                            high_terrain_lift,
                        ),
                        input: crate::app::input::state::MatchInputState::new(hotkey_bindings),
                        match_presentation:
                            crate::app::presentation::state::MatchPresentationState {
                                sinking_waterlines: Default::default(),
                                voxel_images: Default::default(),
                                zshape_skips: Default::default(),
                                building_zshape: None,
                                power_bar_anim: crate::ui::sidebar::PowerBarAnimState::new(),
                                sidebar_gadget_state:
                                    crate::ui::sidebar::gadget_flash::SidebarGadgetState::new(),
                                in_game_chrome: Default::default(),
                                sidebar_projection: Default::default(),
                                active_sidebar_tab: SidebarTab::default_active_tab(),
                                sidebar_layout_spec,
                                match_layouts: crate::ui::match_layout::MatchLayoutFile::none(),
                                mod_layout_ini: None,
                                player_layout_text: Vec::new(),
                                layout_edit: None,
                                added_parts: Default::default(),
                                stock_parts: Default::default(),
                                added_part_huds: Default::default(),
                                chrome_paint: Default::default(),
                                sidebar_huds: Default::default(),
                                minimap_hud: Default::default(),
                                added_grid_scroll: Vec::new(),
                                tooltips: startup_tooltips,
                                tooltip_epoch: Instant::now(),
                                // The Constructor `0x005D39D0` (from Session's static
                                // constructor `0x00697256`) leaves an empty list that
                                // nothing posts to before Read_Scenario's Init.
                                message_list: crate::ui::messages::MessageList::scenario(),
                                chat: Default::default(),
                                beacons: Default::default(),
                                in_game_menu: crate::ui::pause_menu::InGameMenuState::default(),
                                modal_latch: true,
                                pause_menu_has_saves: false,
                                dialog_ui: Default::default(),
                                connection_ui: Default::default(),
                                pause_menu_template: Default::default(),
                                internet_pause: Default::default(),
                                options_page: None,
                                options_page_category: None,
                                abort_secondary: Default::default(),
                                sound_dialog: None,
                                diplomacy_page: Default::default(),
                                restate_text: String::new(),
                                saved_game_browser: None,
                                in_game_options: startup_in_game_options,
                                combat_lights: Default::default(),
                                screen_shake: Default::default(),
                                line_trails: Default::default(),
                                lasers: Default::default(),
                                flying_credits: Default::default(),
                                talk_bubble: Default::default(),
                                electric_bolts: Default::default(),
                                radiation_beams: Default::default(),
                                tactical_composite: Default::default(),
                                unit_motion: Default::default(),
                                airstrike_shades: Default::default(),
                                placement_range_pulse: Default::default(),
                                superweapon_range_pulse: Default::default(),
                                detail: Default::default(),
                                ares_fps_counter: false,
                                pixel_fx: Default::default(),
                                hidden_super_anims: Default::default(),
                                super_timer_blinks: Default::default(),
                                super_timer_next_flip_ms: None,
                                super_timer_dock: Default::default(),
                                touch_hud_rects: Default::default(),
                                super_timer_frame: Default::default(),
                                super_timer_hud: crate::app::presentation::text_hud::TextHud::named(
                                    "Timers",
                                ),
                                message_hud: crate::app::presentation::text_hud::TextHud::named(
                                    "Messages",
                                ),
                                tooltip_hud: Default::default(),
                                layout_edit_hud: Default::default(),
                                outcome_banner_huds: Default::default(),
                                minimap: None,
                                radar_anim: None,
                                radar_movies: Default::default(),
                                commander_feedback: Default::default(),
                                chrono_screen: Default::default(),
                                scenario_pause: Default::default(),
                                narrative_sync: Default::default(),
                                radar_animation_source: None,
                                radar_content_insets: None,
                                has_radar: false,
                                loaded_radar_housing: None,
                                selection_overlay: None,
                                digital_display_enabled: phobos_client.digital_display_enabled,
                                show_placement_preview: phobos_client.show_placement_preview,
                                #[cfg(feature = "phobos")]
                                show_flash_on_selecting: phobos_client.show_flash_on_selecting,
                                center_pause_menu_background: false,
                                show_power_plant_enhancer_range: phobos_client
                                    .show_power_plant_enhancer_range,
                                placement_preview_art: Default::default(),
                                sw_sidebar: crate::app::presentation::sw_sidebar::SwSidebarState {
                                    required_significance: phobos_client
                                        .superweapon_sidebar_required_significance,
                                    ..Default::default()
                                },
                                sw_sidebar_art: None,
                                per_factory_bar: Default::default(),
                                left_sw_bar: Default::default(),
                                beacon_art: None,
                                shroud_buffer: None,
                                theater_name: "TEMPERATE".to_string(),
                                theater_ext: "tem".to_string(),
                                target_lines: startup_target_lines,
                                cached_cell_body_instances: Vec::new(),
                                cached_terrain_instances: Vec::new(),
                                terrain_grid: None,
                                overlays: Default::default(),
                                terrain_objects: Vec::new(),
                                overlay_names: BTreeMap::new(),
                                overlay_radar_colors: HashMap::new(),
                                house_color_map: HashMap::new(),
                                house_roster: HouseRoster::default(),
                                relation_colors: false,
                                team_colors: false,
                                team_by_owner: None,
                                superweapon_building_timers: false,
                                convenience_help: false,
                                relation_color_map: None,
                                relation_color_generation: 0,
                                lighting: Default::default(),
                                tile_atlas: None,
                                unit_atlas: None,
                                palette_set: None,
                                surface_palette: Default::default(),
                                sprite_atlas: None,
                                atlas_growth: Default::default(),
                                atlas_check: Default::default(),
                                atlas_refresh_owed: false,
                                overlay_atlas: None,
                                bridge_atlas: None,
                                sidebar_cameo_atlas: None,
                                sidebar_chrome: None,
                                outcome_banner_side_art: None,
                                ares_status_texts: None,
                                status_texts: Default::default(),
                                end_game_banner: None,
                                outcome_banner_presentation: Default::default(),
                                software_cursor,
                                ra2_shell_cursor,
                            },
                        match_audio: Default::default(),
                        match_diagnostics: Default::default(),
                        network_quality: Default::default(),
                        #[cfg(feature = "telemetry-dashboard")]
                        telemetry_timing: Default::default(),
                        #[cfg(feature = "telemetry-dashboard")]
                        telemetry_history: Default::default(),
                        #[cfg(feature = "telemetry-dashboard")]
                        report_history: Default::default(),
                        #[cfg(feature = "telemetry-dashboard")]
                        telemetry_tick_rate: Default::default(),
                        map_basic: BasicSection::default(),
                        map_ranking: crate::map::ranking::RankingSection::default(),
                        loaded_map_source: None,
                        loaded_map_hash: None,
                        scenario_outcome: None,
                        scenario_exit: None,
                        scenario_restart_requested: false,
                        scenario_elapsed_clock:
                            crate::app::match_runtime::frame_pacer::ScenarioElapsedClock::new(),
                        configured_input_delay_ticks: input_delay_ticks,
                        sandbox_full_visibility: false,
                        debug_pause: false,
                        // A dashboard launch's hold is taken when a match
                        // installs (`app::match_hold::arm`): a save load and a
                        // netgame must never wait for it.
                        spectate_hold: false,
                        spectate_pause: false,
                        ui_modules: None,
                    },

                    frontend: crate::app::frontend::state::FrontendState {
                        screen: GameScreen::default(),
                        random_map_generation: None,
                        random_map_retention: RandomMapGenerationRetention::default(),
                        preview_zoom: None,
                        login_info: Default::default(),
                        mods,
                        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                        updater: Default::default(),
                        skirmish_shell_state,
                        choose_map_last_mode_row: None,
                        multiplayer_shell_runtime,
                        main_menu_shell_state:
                            crate::ui::main_menu_shell::MainMenuShellState::default(),
                        single_player_shell_state:
                            crate::ui::single_player_shell::SinglePlayerShellState::default(),

                        main_menu_movie: None,
                        main_menu_movie_identity: None,
                        main_menu_movie_clock: Default::default(),
                        main_menu_shell_error,

                        shell_first_paint_slide: None,
                        shell_slide_active_shell: None,
                        shell_monitor: Default::default(),
                        shell_page_title:
                            crate::ui::shell::static_reveal::PresentedKind1Static::new(
                                crate::ui::shell::static_reveal::HEADING_KIND1,
                            ),
                        shell_status_line:
                            crate::ui::shell::static_reveal::PresentedKind1Static::new(
                                crate::ui::shell::static_reveal::STATUS_LINE_KIND1,
                            ),
                        panel_statics: Default::default(),
                        shell_exit: None,
                        quit_cascade: None,
                        shell_message_box: None,
                        options_dialog: None,
                        options_reopen_at: None,
                        keyboard_dialog: None,
                        campaign: None,
                        campaign_art: None,
                        wol: None,
                        online_cleanup: Default::default(),
                        launcher_sign_in,
                        wol_account: Default::default(),
                        wol_test_credentials: Vec::new(),
                        wol_capture_provider: None,
                        lan: None,
                        multiplayer_setup: None,
                        room_limits: Default::default(),
                        wol_room_name: None,
                        wol_room_unranked: false,
                        wol_room_watching: Default::default(),
                        network_setup_protocol: None,
                        wol_art: Vec::new(),
                        wol_buddies: Default::default(),
                        wol_test_buddies: crate::app::shell_wol::test_service_buddies(),
                        wol_test_guest: Default::default(),
                        wol_lobby_globals: Default::default(),
                        wol_preferences: Default::default(),
                        score_page: None,
                        replays: Default::default(),
                        campaign_score_page: None,
                        coop_score_page: None,
                        score_art: None,
                        campaign_score_art: None,
                        shell_route: Default::default(),
                    },
                    renderer: crate::app::renderer_state::RendererState::assemble(
                        gpu,
                        crate::app::renderer_state::RendererParts {
                            batch_renderer,
                            status_screen_fill,
                            status_card_glow,
                            terrain_draw_renderer,
                            combat_light_renderer,
                            performance_overlay,
                            window_ui,
                            depth_view,
                            shell_surface_presenter,
                        },
                        bit_font,
                        outcome_banner_art,
                    ),
                    process_assets,
                    strings,
                    shell_rules: crate::app::shell_rules::ShellRules::new(startup_rules),
                    audio: startup_audio_runtime,
                    persistence: crate::app::persistence::PersistenceState::new(
                        options_profile.save_compression(),
                    ),
                    settings: options_profile,
                    saved_games: Default::default(),
                    external_launch: Default::default(),
                    loading: Default::default(),
                    diag: crate::app::diagnostics::state::DiagnosticsState::new(
                        match crate::sim::parity_digest::ParityDigestSink::from_env() {
                            Ok(sink) => {
                                if let Some(sink) = sink.as_ref() {
                                    log::info!(
                                        "parity digest capture -> {}",
                                        sink.path().display()
                                    );
                                }
                                sink
                            }
                            Err(error) => {
                                log::error!("parity digest sink could not be opened: {error}");
                                None
                            }
                        },
                    ),
                    random: crate::app::process_random::ProcessRandom::new(frontend_seed.value),
                    startup: crate::app::startup::Startup::new(startup_files, startup_splash),
                    exit: Default::default(),
                    device_loss: Default::default(),
                    maps: crate::app::maps::Maps::new(scenario_catalog, skirmish_modes),
                    movie_player: Default::default(),
                    movies: Default::default(),
                    dialogs: crate::ui::shell::controller::DialogController::default(),
                    shell_layout: Default::default(),
                    shell_art: crate::app::frontend::shell_art::ShellArt::new(
                        main_menu_shell_chrome,
                    ),
                };

                // The saved cursor-lock choice; the first focus applies it.
                state
                    .platform
                    .pointer
                    .restore_lock(state.settings.lock_cursor());
                // Project all three retained profile gains before any player can start
                // an audible source. Score also initializes Theme's native +0xC gate,
                // even without a music device. The profile keeps native negative values
                // for round-trip; physical output owners provide the safe gain clamp.
                apply_startup_audio_profile(&state.settings, &mut state.audio);
                // `Init_Game` plays the logo through Play_Movie (`0x0052C5E2`),
                // then presents the splash (`0x0052C5F3`); the frame loop
                // starts the first-run intro once the splash hold ends.
                if process_movies && state.frontend.screen == GameScreen::MainMenu {
                    state.startup.queue_intro(play_intro);
                    if play_startup {
                        Self::start_fullscreen_movie(
                            &mut state,
                            crate::app::frontend::fullscreen_movie::STARTUP_LOGO_MOVIE,
                            crate::app::shell_movies_credits::MovieReturn::StartupLogo,
                        );
                    }
                }
                Self::sync_zoom_pass(&state.platform, &mut state.renderer, &state.settings);
                Self::sync_present_mode(&state.platform, &mut state.renderer.gpu, &state.settings);
                #[cfg(feature = "telemetry-dashboard")]
                attach_dashboard(&mut state.diag);

                // The developer shortcut carries an authored-map sandbox through
                // the unverified legacy Battle loader. It has no artificial AI
                // opponent or starting forces; this is not campaign admission.
                if quickplay_allowed
                    && let Ok(quickplay) = std::env::var("RA2_QUICKPLAY")
                    && let Some(session) = quickplay_launch_session(quickplay, state.maps.modes())
                {
                    crate::app::frontend::skirmish_session::prepare_external_skirmish_countries(
                        &mut state.process_assets,
                        &session,
                    );
                    let mut clock = crate::app::match_bootstrap::OrdinaryMatchSeedClock;
                    let seed = crate::app::match_bootstrap::read_match_seed(&mut clock);
                    let request =
                        crate::app::loading::pump::LoadingRequest::unverified_legacy_skirmish(
                            session, seed,
                        );
                    crate::app::loading::pump::begin_loading(&mut state, request);
                }

                crate::app::mods::finish_start(
                    &mut state.frontend,
                    &state.process_assets,
                    external_launch,
                );
                Ok(InitializationStep::Ready(Box::new(state), Vec::new()))
            })
        })
    }
}

/// `RA2_QUICKPLAY=<map>`: VERA-internal authored-map sandbox using the legacy
/// Battle loader, with one local house and no generated opponents or forces.
/// The mode is the roster's Battle row, as the skirmish shell would select it;
/// without one the shortcut does not launch. Map pictures load their map with
/// it too (`map_picture::session`).
///
/// `RA2_QUICKPLAY_AI_COUNT=N` turns the shortcut into an AI-only match: N
/// computer houses build and fight, while the single local slot is a
/// non-playing observer (no base, no starting forces). The fixture path
/// (count 0) keeps its no-bases, no-forces semantics unchanged.
pub(crate) fn quickplay_launch_session(
    selected_map: String,
    modes: &[crate::skirmish_modes::SkirmishGameMode],
) -> Option<crate::skirmish_launch::SkirmishLaunchSession> {
    use crate::skirmish_launch::{
        AiDifficulty, BATTLE_MODE_ID, LaunchCountry, LaunchStartPosition, LaunchTeam,
        SkirmishLaunchMode, SkirmishLaunchOptions, SkirmishLaunchSession, SkirmishLocalSlot,
    };
    let Some(battle) = crate::skirmish_modes::mode_by_id(modes, BATTLE_MODE_ID) else {
        log::warn!("RA2_QUICKPLAY needs the MPModesMD.ini Battle row; not launching");
        return None;
    };
    let ai_count = std::env::var("RA2_QUICKPLAY_AI_COUNT")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0)
        .min(crate::skirmish_launch::SKIRMISH_AI_SLOT_COUNT);
    if ai_count > 0 {
        // Retail's hardest row is `[Difficult]`; the dashboard calls it
        // "brutal"/"冷酷". `AiDifficulty::Hard` is its VERA representation.
        let difficulty = match std::env::var("RA2_QUICKPLAY_AI_DIFFICULTY").as_deref() {
            Ok("easy") => AiDifficulty::Easy,
            Ok("normal") => AiDifficulty::Normal,
            _ => AiDifficulty::Hard,
        };
        let countries = [
            LaunchCountry::Russia,
            LaunchCountry::Yuri,
            LaunchCountry::Iraq,
            LaunchCountry::Korea,
            LaunchCountry::France,
            LaunchCountry::Cuba,
            LaunchCountry::GreatBritain,
        ];
        let roster: Vec<(LaunchCountry, AiDifficulty)> = (0..ai_count)
            .map(|index| (countries[index % countries.len()], difficulty))
            .collect();
        // `battle_session` already fills the AI slots and the default options
        // (bases on, starting units), which the fixture path turns off.
        let mut session = crate::headless_scenario::battle_session(&selected_map, &roster);
        session.mode = SkirmishLaunchMode::from_game_mode(battle);
        // No human takes part: the one local slot is a non-playing observer.
        // The scenario bootstrap skips observers when handing out bases and
        // starting forces, so only the computer houses fight. The slot must
        // stay because `local_player()` is indexed by most of the app.
        session.humans[0].name = "Observer".to_string();
        session.humans[0].role = crate::skirmish_launch::LaunchHumanRole::from_observer(true);
        log::info!(
            "RA2_QUICKPLAY: {ai_count} {difficulty:?} AI opponents on {selected_map}, local slot is an observer"
        );
        // An observer owns no vision — its fog grid reveals nothing — and only
        // a dashboard draws the map without shroud. Say why the picture is
        // empty here instead of leaving it to be discovered on screen.
        #[cfg(feature = "telemetry-dashboard")]
        let dashboard = std::env::var_os(crate::app::telemetry_server::ENV_ADDR).is_some();
        #[cfg(not(feature = "telemetry-dashboard"))]
        let dashboard = false;
        if !dashboard {
            log::warn!(
                "RA2_QUICKPLAY: this launch has no dashboard, so the observer has no vision and the \
                 picture stays black (start a telemetry-dashboard build with VERA_TELEMETRY_ADDR)"
            );
        }
        return Some(session);
    }
    Some(SkirmishLaunchSession::from_rows(
        SkirmishLaunchMode::from_game_mode(battle),
        Some(selected_map),
        // The local House takes the player name, so naming it after the
        // country lets a fixture map's `Americans`-owned objects spawn.
        vec![crate::skirmish_launch::SkirmishHumanSlot {
            raw_slot_index: Some(0),
            name: "Americans".to_string(),
            slot: SkirmishLocalSlot {
                country: LaunchCountry::America,
                country_random: false,
                // Stock colour slot 2 (DarkBlue), the colour the fixture campaign
                // maps give their Allied objects, so retail captures compare cleanly.
                color_index: 2,
                color_random: false,
                start_position: LaunchStartPosition::Position(0),
                team: LaunchTeam::None,
            },
            role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
        }],
        0,
        // An empty AI house is still a contender: its automatic defeat would
        // award victory to the fixture owner and end the comparison session.
        Vec::new(),
        SkirmishLaunchOptions {
            // VERA developer shortcut: fixture maps carry their own objects.
            // Both native starting-force gates must be off: UnitCount=0 alone
            // still adds an MCV at each start and reveals an extra radar area.
            bases: false,
            unit_count: 0,
            ..SkirmishLaunchOptions::default()
        },
    ))
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn startup_errors_are_described_in_the_language_in_use_not_the_hosts() {
        // A missing install surfaces as io::ErrorKind::NotFound inside the
        // asset error. The host's sentence for it is in the host's language,
        // so the description states the cause from the language files (here
        // English) and keeps the code.
        let io = std::io::Error::from_raw_os_error(3);
        let asset = crate::assets::error::AssetError::Io(io);
        let err = anyhow::Error::new(asset).context(crate::i18n::tr("VERA:CannotLoadArchives"));
        let text = describe_startup_error(&err);
        assert!(text.is_ascii(), "{text}");
        assert!(text.contains("Could not load the game archives"), "{text}");
        assert!(
            text.contains("does not exist") || text.contains("could not be read"),
            "{text}"
        );
        assert!(text.contains("os error 3"), "{text}");
    }

    #[test]
    fn asset_errors_keep_their_own_context() {
        let asset = crate::assets::error::AssetError::AssetNotFound {
            name: "SDBTNANM.SHP".to_owned(),
        };
        let err = anyhow::Error::new(asset).context("Required game-menu artwork is unavailable");
        let text = describe_startup_error(&err);
        assert!(text.contains("SDBTNANM.SHP"), "{text}");
        assert!(
            text.contains("Required game-menu artwork is unavailable"),
            "{text}"
        );
    }

    #[test]
    fn required_string_table_failure_is_retained_for_the_startup_error_screen() {
        let root = std::env::temp_dir().join(format!("vera-startup-csf-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for malformed in [false, true] {
            if malformed {
                std::fs::write(root.join("ra2md.csf"), b"bad").unwrap();
            }
            let assets = AssetManager::from_loose_root_for_test(&root);
            let mut error = None;
            let csf =
                startup_asset_or_error(crate::app::loading::init::load_csf(&assets), &mut error);
            assert!(csf.is_none());
            let first = error
                .clone()
                .expect("error screen must receive the failure");
            assert!(first.contains("ra2md.csf"), "{first}");
            assert!(
                first.contains(if malformed { "3 bytes" } else { "missing" }),
                "{first}"
            );
            // Later resource failures must not replace the original diagnosis.
            startup_asset_or_error::<()>(Err(anyhow::anyhow!("later artwork failure")), &mut error);
            assert_eq!(error.as_deref(), Some(first.as_str()));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn quickplay_authored_fixture_does_not_add_starting_forces() {
        let session = quickplay_launch_session(
            "rendering-fixture.map".into(),
            &crate::skirmish_modes::stock_skirmish_modes(),
        )
        .unwrap();
        assert_eq!(
            session.selected_map_file.as_deref(),
            Some("rendering-fixture.map")
        );
        assert!(
            !session.options.bases,
            "an MCV would reveal an extra start area"
        );
        assert_eq!(session.options.unit_count, 0);
        assert!(session.opponents.is_empty());
        assert_eq!(session.required_start_count(), 1);
        assert!(
            session
                .pre_fill_house_roster()
                .ai_slots()
                .iter()
                .all(|slot| !slot.valid)
        );
    }

    #[test]
    #[ignore = "requires retail archives and VERA_SIDEBAR_FIXTURE_MAP"]
    fn quickplay_authored_capture_runs_300_production_frames_without_false_victory() {
        use crate::sim::house_state::HouseOutcomeKind;
        use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
        use crate::sim::world::{SimSoundEvent, TickLane};
        use crate::skirmish_launch::{
            AiDifficulty, LaunchCountry, LaunchStartPosition, LaunchTeam, PreFillHouseRoster,
            SkirmishAiSlot,
        };

        let path = std::env::var("VERA_SIDEBAR_FIXTURE_MAP").expect("exact neutral capture map");
        let root = crate::util::config::GameConfig::load()
            .unwrap()
            .paths
            .ra2_dir;
        let assets = crate::assets::asset_manager::AssetManager::new(
            &root,
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets).unwrap();
        for previous_empty_opponent in [false, true] {
            let mut session = quickplay_launch_session(path.clone(), &modes).unwrap();
            if previous_empty_opponent {
                // Reproduce the v3 launch defect without adding any MCVs.
                // Its empty second contender must still exercise ordinary
                // automatic defeat/victory, rather than globally disabling it.
                session.opponents.push(SkirmishAiSlot {
                    raw_slot_index: 1,
                    country: LaunchCountry::Russia,
                    country_random: false,
                    color_index: 1,
                    color_random: false,
                    start_position: LaunchStartPosition::Position(1),
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Easy,
                });
                session.set_recorded_house_roster_for_test(
                    PreFillHouseRoster::from_compact_skirmish(1),
                );
            }
            let descriptor = MatchLaunchDescriptor::from_resolved(session).unwrap();
            let mut loaded =
                crate::headless_scenario::load_with_launch(&root, &path, 12345, descriptor)
                    .unwrap();
            assert_eq!(loaded.map.entities.len(), 19);
            assert_eq!(loaded.sim().entities().len(), 19, "no generated forces");
            let owner = loaded.sim().interner().get("Americans").unwrap();
            let authored: Vec<_> = loaded
                .sim()
                .entities()
                .values()
                .map(|e| e.stable_id())
                .collect();
            assert!(loaded.sim().entities().values().all(|e| e.owner() == owner));
            assert_eq!(
                loaded
                    .sim()
                    .houses()
                    .values()
                    .filter(|house| !house.multiplay_passive())
                    .count(),
                if previous_empty_opponent { 2 } else { 1 }
            );
            assert!(
                loaded.sim().path_grid().is_some(),
                "full construction publishes navigation"
            );
            assert!(loaded.sim().ready_outcome_for_owner(owner).is_none());

            let mut victory_edges = 0;
            let mut terminal_frame = None;
            for frame in 1..=300 {
                // Use the app's cadence and bound production transaction, not
                // the tooling tick helper's different millisecond cadence.
                let output = loaded
                    .runtime
                    .advance_frame(
                        &[],
                        crate::app::types::SIM_TICK_MS,
                        TickLane::Ordinary,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .expect("fixture frame must complete");
                victory_edges += output.sound_events.iter().filter(|event| matches!(event,
                    SimSoundEvent::MatchOutcome { owner: event_owner, kind: HouseOutcomeKind::Victory }
                        if *event_owner == owner
                )).count();
                if previous_empty_opponent {
                    if loaded.sim().ready_outcome_for_owner(owner).is_some() {
                        assert!(!output.tick.frame_committed);
                        assert!(output.tick.terminal_score_finalized);
                        terminal_frame = Some(frame);
                        break;
                    }
                } else {
                    assert!(
                        output.tick.frame_committed,
                        "sandbox stopped on frame {frame}"
                    );
                    assert!(!output.tick.terminal_score_finalized);
                    assert!(loaded.sim().ready_outcome_for_owner(owner).is_none());
                    let house = &loaded.sim().houses()[&owner];
                    assert!(!house.has_won() && !house.has_lost() && !house.is_defeated());
                    assert!(
                        house.outcome().is_none(),
                        "no hidden false outcome on frame {frame}"
                    );
                }
            }
            assert_eq!(loaded.sim().entities().len(), 19);
            assert!(
                authored
                    .iter()
                    .all(|id| loaded.sim().entities().get(*id).is_some())
            );
            if previous_empty_opponent {
                let frame =
                    terminal_frame.expect("two-contender control must reach the ending loop");
                assert!(
                    frame <= 100,
                    "control must reproduce the observed early result"
                );
                assert_eq!(
                    victory_edges, 1,
                    "ordinary victory EVA remains a single edge"
                );
                eprintln!(
                    "Previous empty-opponent control: victory on production frame {frame}; 19 authored entities retained"
                );
            } else {
                assert_eq!(loaded.sim().session().tick(), 300);
                assert_eq!(victory_edges, 0, "no phantom victory EVA");
                let exit = crate::sim::command::CommandEnvelope::new(
                    owner,
                    1,
                    crate::sim::command::Command::ExitMatch,
                );
                let output = loaded
                    .runtime
                    .advance_frame(
                        &[exit],
                        crate::app::types::SIM_TICK_MS,
                        TickLane::Ordinary,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .expect("fixture frame must complete");
                assert_eq!(output.tick.executed_commands, 1);
                assert!(!output.tick.frame_committed);
                assert!(
                    loaded.sim().quit_requested(),
                    "the sandbox still accepts explicit exit"
                );
                assert!(loaded.sim().ready_outcome_for_owner(owner).is_none());
                eprintln!(
                    "Authored quickplay: 300 production frames; 19 entities retained; no generated MCVs, victory state, EVA or ready exit; explicit ExitMatch still exits"
                );
            }
        }
    }

    #[derive(Debug, PartialEq)]
    enum StartupAudioCall {
        Sound(f64),
        Voice(f64),
        Score(f32),
        RepeatShuffle(bool, bool),
    }

    #[derive(Default)]
    struct RecordingStartupAudioOperations {
        calls: Vec<StartupAudioCall>,
    }

    impl StartupAudioProfileOperations for RecordingStartupAudioOperations {
        fn set_sound_volume(&mut self, volume: f64) {
            self.calls.push(StartupAudioCall::Sound(volume));
        }

        fn set_voice_volume(&mut self, volume: f64) {
            self.calls.push(StartupAudioCall::Voice(volume));
        }

        fn set_score_volume(&mut self, volume: f32) {
            self.calls.push(StartupAudioCall::Score(volume));
        }

        fn set_score_repeat_shuffle(&mut self, repeat: bool, shuffle: bool) {
            self.calls
                .push(StartupAudioCall::RepeatShuffle(repeat, shuffle));
        }
    }

    #[test]
    fn startup_audio_profile_applies_exact_values_in_native_order() {
        let profile = RetailOptionsProfile::from_ini_text(
            "[Audio]\nSoundVolume=0.125\nVoiceVolume=0.5\nScoreVolume=0.875\n\
             IsScoreRepeat=yes\nIsScoreShuffle=no\n",
        );
        let mut operations = RecordingStartupAudioOperations::default();

        apply_startup_audio_profile(&profile, &mut operations);

        assert_eq!(
            operations.calls,
            vec![
                StartupAudioCall::Sound(0.125),
                StartupAudioCall::Voice(0.5),
                StartupAudioCall::Score(0.875),
                StartupAudioCall::RepeatShuffle(true, false),
            ]
        );
    }

    #[test]
    fn capture_dimensions_override_profile_and_remain_hidden() {
        let capture_dimensions = Some((1024, 768));
        let startup_options = RetailStartupOptions {
            audio_enabled: false,
            screen_width: 320,
            screen_height: 200,
            ..RetailStartupOptions::default()
        };
        let conflicting_ra2md_load = RetailOptionsLoad {
            retained_profile:
                crate::app::persistence::options_profile::RetailOptionsProfile::from_ini_text(
                    "[Options]\nDetailLevel=0\nUnitActionLines=no\nToolTips=no\n\
                     [Video]\nScreenWidth=640\nScreenHeight=480\n\
                     [Audio]\nSoundVolume=0.1\nVoiceVolume=0.2\nScoreVolume=0.3\n",
                ),
            startup_shell_screen: ScreenSize {
                width: 640,
                height: 480,
            },
        };
        let profile_loader_called = std::cell::Cell::new(false);
        let options_load = select_startup_options_load(
            capture_dimensions,
            &startup_options,
            Some(Path::new("C:/operator-profile")),
            |_, _| {
                profile_loader_called.set(true);
                conflicting_ra2md_load
            },
        );

        assert!(!profile_loader_called.get());
        assert_eq!(
            options_load,
            RetailOptionsLoad::without_settings(&RetailStartupOptions::default())
        );
        assert_eq!(
            startup_window_projection(options_load.startup_shell_screen, capture_dimensions),
            (1024, 768, false)
        );
        assert_eq!(
            options_load.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );

        let profile = &options_load.retained_profile;
        assert_eq!(profile.screen_size(), (800, 600));
        assert_eq!(profile.detail_level(), 2);
        assert!(profile.unit_action_lines());
        assert!(profile.tooltips());
        assert_eq!(
            (
                profile.sound_volume(),
                profile.voice_volume(),
                profile.score_volume(),
            ),
            (0.7, 0.7, 0.4)
        );

        let options_projection =
            crate::app::persistence::options::in_game_options_from_profile(profile);
        assert_eq!(options_projection.detail_level, 2);
        assert!(options_projection.unit_action_lines);
        assert!(options_projection.tooltips);
    }
}

/// Leave this run's dashboard URL where the machine's user can find it again.
/// Loopback-only, and the credential is regenerated on every launch.
#[cfg(feature = "telemetry-dashboard")]
fn write_dashboard_url(url: &str) -> std::io::Result<()> {
    let directory = std::path::Path::new("logs");
    std::fs::create_dir_all(directory)?;
    std::fs::write(directory.join("dashboard-url.txt"), format!("{url}\n"))
}

/// The credential is printed only to the local terminal, outside captured logs.
#[cfg(feature = "telemetry-dashboard")]
fn attach_dashboard(diag: &mut crate::app::diagnostics::state::DiagnosticsState) {
    let server = match crate::app::telemetry_server::start_from_env() {
        Some(Ok(server)) => {
            crate::util::logging::enable_telemetry_capture();
            #[cfg(feature = "debug-tools")]
            let description = "Telemetry dashboard (offline debug tools enabled)";
            #[cfg(not(feature = "debug-tools"))]
            let description = "Read-only telemetry dashboard";
            let url = server.bootstrap_url();
            eprintln!("{description}: {url}");
            // A double-clicked launch, or a console that scrolled away, leaves
            // no terminal to read the credential from. Keep the same URL in the
            // log directory; it is loopback-only and regenerated every run.
            if let Err(error) = write_dashboard_url(&url) {
                log::warn!("Dashboard URL file unavailable: {error}");
            }
            Some(server)
        }
        Some(Err(error)) => {
            log::error!("Telemetry dashboard could not start: {error}");
            None
        }
        None => None,
    };
    if let Some(server) = server.as_ref() {
        diag.audio_pump = Some(crate::app::telemetry_audio::AudioPump::spawn(
            server.audio_sink(),
        ));
    }
    diag.telemetry_server = server;
}
