//! Application orchestration through explicit state owners.
//!
//! Platform, config, renderer, diagnostics, frontend, match, process assets,
//! strings, audio, persistence, the process's random sources, startup, exit
//! and device loss each own their state and lifecycle. AppState coordinates
//! these owners; match-scoped input and presentation live inside MatchState.
//! The architecture guards keep unrelated flat fields from returning.

use super::OverlayTypeRegistry;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::shell_route::ShellRoute;

mod platform;
mod platform_window;

pub(crate) use platform::{CapturePresentation, PlatformState};
pub(crate) use platform_window::PlatformWindow;

/// All initialized state. Created in `resumed()` when the window is available.
/// pub(crate) so the app presentation/render paths can access fields.
pub(crate) struct AppState {
    pub(crate) platform: PlatformState,
    /// VERA's `config.toml` as this launch read it: the game and settings
    /// folders, the INI roots and the graphics, gameplay and profile
    /// options. Read-only after start-up.
    pub(crate) config: crate::app::config::Config,
    /// Process-wide renderer owner (F12): GPU context, batch renderer,
    /// pools, passes, fonts, and rendering caches.
    pub(crate) renderer: crate::app::renderer_state::RendererState,
    /// Process diagnostics owner (F12): debug toggles, frame stepper,
    /// parity digest sink, dev-overlay bookkeeping.
    pub(crate) diag: crate::app::diagnostics::state::DiagnosticsState,
    /// Frontend owner (F12): shell/menu/score/dialog flow state.
    pub(crate) frontend: crate::app::frontend::state::FrontendState,
    /// Match owner (F12): everything scoped to the running (or last) match.
    pub(crate) match_state: crate::app::match_runtime::state::MatchState,
    /// Process-wide asset ownership (F11): the one retail MIX manager for
    /// the process, leased to the loading pipeline and always returned.
    pub(crate) process_assets: crate::app::process_assets::ProcessAssets,
    /// The game's string table in the language in use, and the language
    /// files' watch.
    pub(crate) strings: crate::app::strings::Strings,
    /// Process-wide audio owner (F12): players and registries.
    pub(crate) audio: crate::app::audio_runtime::AppAudioRuntime,
    /// Save repository, cached listing, and last save/load metadata.
    pub(crate) persistence: crate::app::persistence::PersistenceState,
    /// The player's saved options (`VERA.INI`'s Options/Video/Audio
    /// profile). UI, window, render and audio state are projections of this
    /// one retained value; it changes only through its own operations.
    pub(crate) settings: crate::app::persistence::options_profile::RetailOptionsProfile,
    /// Single Player's Load Saved Game page and the saved-game loading box.
    pub(crate) saved_games: crate::app::saved_games_page::SavedGamesPage,
    /// The external launch (docs/spawn.md) and the local result of its or
    /// an online lobby match's match.
    pub(crate) external_launch: crate::app::external_launch::ExternalLaunch,
    /// The process's random sources outside the simulation.
    pub(crate) random: crate::app::process_random::ProcessRandom,
    /// The start-up splash and intro, and the status card.
    pub(crate) startup: crate::app::startup::Startup,
    /// The process's exit while it waits on the network.
    pub(crate) exit: crate::app::process_exit::ProcessExit,
    /// What the process does about a lost graphics device.
    pub(crate) device_loss: crate::app::device_loss::DeviceLoss,
    /// The maps the menus offer: the scenario catalog, the game types, the
    /// online map library and the map pictures.
    pub(crate) maps: crate::app::maps::Maps,
    /// The full-screen movie that plays, and its caller's return.
    pub(crate) movie_player: crate::app::frontend::fullscreen_movie::MoviePlayer<
        crate::app::shell_movies_credits::MovieReturn,
    >,
    /// Movies & Credits' movie list and its retained row, and the credits
    /// roll.
    pub(crate) movies: crate::app::frontend::movies_page::MoviesPage,
    /// Shared descriptor-driven input authority for the front-end shell
    /// dialogs (0xE2 main menu, 0x100 single player): the dialog stack and
    /// the widget tree the pages edit their own widgets in. Owns hit-test +
    /// press-must-match; its press/hover state is mirrored back into the
    /// per-shell structs of `FrontendState` for the render path (substrate
    /// Slice 2).
    pub(crate) dialogs: crate::ui::shell::controller::DialogController,
    /// The shell's layout switches: the wide menus, latched once per frame,
    /// and a native capture's retail controls.
    pub(crate) shell_layout: crate::app::frontend::shell_layout::ShellLayout,
}

/// Drop app-owned scenario-exit runtime and failure modal after a successful world replacement.
/// Serialized HouseState owns SavourDelay and pending flags; ScenarioSession
/// retains admitted requests. A saved frame cursor resumes its House wait
/// with a fresh process clock, without replaying the result announcement.
/// ClearScene685213..68521F and ordinary load cleanup69BB40 reset the shared
/// 87E758 output scalar, not Theme's slots/fading. ThemeLoad721040 must see
/// that process state unchanged; fresh-start request cancellation stays there.
pub(crate) fn reset_scenario_exit_runtime(
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    npatch: bool,
) {
    match_state.scenario_outcome = None;
    match_state.scenario_exit = None;
    match_state.match_presentation.outcome_banner_presentation = Default::default();
    match_state.network_failure = None;
    match_state.frame_stopped = false;
    // A new world or a restored save starts without the outgoing match's
    // client modules or their nodes (`ui_modules::install` builds the
    // incoming one's).
    crate::app::ui_modules::drop_modules(match_state);
    crate::app::lan_service::return_transport(frontend, match_state);
    audio.restore_sound_master();
    // NPATCH (NPExt bug-fix changelog item 79, issue #2931): a mid-shake
    // exit carries the offset into the next scenario, as native's Map
    // `+4`/`+8` only decays while battle input runs (`0x004F4BB0`). Clear it
    // at every transition. The caller reads the active rules before its
    // mutable borrows.
    if npatch {
        match_state
            .match_presentation
            .screen_shake
            .reset_for_scenario();
    }
}

/// The shell and offline matches honor the focus-pause setting. Network matches
/// keep running when another window takes focus.
pub(crate) fn focus_freeze_from_flags(
    pause_on_focus_loss: bool,
    window_active: bool,
    session: Option<crate::app::match_runtime::session::SessionMode>,
) -> bool {
    pause_on_focus_loss && !window_active && session.is_none_or(|mode| mode.is_single_player())
}

/// Is the match frozen because the window is not the foreground? Only the
/// configured freeze, and only offline: `Main_Tick` (`0x0055D38D`) sleeps
/// until reactivated in GameMode 0 or 5, but a network game sleeps 10 ms
/// and runs on, so peers never stall on a deactivated player.
pub(crate) fn focus_freeze_active(
    platform: &PlatformState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> bool {
    focus_freeze_from_flags(
        platform.focus.pauses_on_focus_loss(),
        platform.focus.window_active(),
        Some(match_state.session_mode()),
    )
}

/// Store a pointer position given in window pixels, in the space this
/// screen reads it in.
pub(crate) fn set_cursor_from_window(
    platform: &PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input: &mut crate::app::input::state::MatchInputState,
    x: f32,
    y: f32,
) {
    input.set_cursor_from_window(
        (x, y),
        renderer.tactical_zoom(screen),
        platform.confines_pointer(),
    );
}

/// Move the stored cursor into the space the current screen reads it in,
/// before each window event: leaving a zoomed match or resizing one would
/// otherwise leave it in the old space until the pointer moves.
pub(crate) fn sync_cursor_space(
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input: &mut crate::app::input::state::MatchInputState,
) {
    input.sync_cursor_space(renderer.tactical_zoom(screen));
}

/// The main menu at rest, where a box may ask or tell the player
/// something: its page takes input (not sliding, no movie, page or error
/// over it), past the splash, with no dialog.
pub(crate) fn main_menu_at_rest<R>(
    platform: &PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    saved_games: &crate::app::saved_games_page::SavedGamesPage,
    startup: &crate::app::startup::Startup,
    exit: &crate::app::process_exit::ProcessExit,
) -> bool {
    use crate::app::input::precedence::{InputLayer, ScreenPage, input_layer};
    input_layer(
        platform,
        renderer,
        frontend,
        movie_player,
        movies,
        match_state,
        settings,
        saved_games,
        exit,
    ) == InputLayer::Screen(ScreenPage::MainMenu)
        && frontend.shell_route == ShellRoute::MainMenu
        && !startup.shows_splash()
        && !frontend.main_menu_dialog_open()
}

/// VERA: the main menu is the page to show but has not started to slide
/// in: behind the startup logo and splash, or while the startup update
/// check holds it. A box asks over the empty backdrop at once, with no
/// slide in or out; its menu slides in once it closes.
pub(crate) fn main_menu_not_shown(frontend: &crate::app::frontend::state::FrontendState) -> bool {
    use crate::ui::game_screen::GameScreen;
    frontend.screen == GameScreen::MainMenu
        && frontend.shell_route == ShellRoute::MainMenu
        && frontend.shell_slide_active_shell.is_none()
        && frontend.main_menu_shell_error.is_none()
        && frontend.quit_cascade.is_none()
        && !frontend.main_menu_dialog_open()
}

/// Whether the software cursor (mouse.shp) should be active this frame.
/// Asset-independent status cards and diagnostic modals use the OS cursor,
/// and so does the pointer once it leaves the client area: mouse.shp has no
/// art for the title bar or resize border, and the OS arrow is drawn there
/// whether VERA asks for it or not. The same holds over an inactive window. Main-menu dialogs (Options, Keyboard,
/// the exit confirm) are shell pages that draw mouse.shp themselves, so
/// they keep it; excluding them showed the OS arrow beside it.
pub(crate) fn use_software_cursor(
    platform: &PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> bool {
    platform.owns_pointer()
        && !(frontend.screen == crate::ui::game_screen::GameScreen::MainMenu
            && frontend.main_menu_shell_error.is_some())
        && match_state.match_presentation.software_cursor.is_some()
        && (!match_state.paused()
            || crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                platform,
                renderer,
                frontend,
                match_state,
                settings,
            )
            || match_state
                .match_presentation
                .in_game_menu
                .draws_over_battlefield())
}

/// The game folder map lookups start from: the configured one, else the
/// asset manager's.
pub(crate) fn ra2_dir<'a>(
    config: &'a crate::app::config::Config,
    process_assets: &'a crate::app::process_assets::ProcessAssets,
) -> Option<&'a std::path::Path> {
    config
        .game_config()
        .map(|config| config.paths.ra2_dir.as_path())
        .or_else(|| process_assets.manager().map(|assets| assets.ra2_dir()))
}

/// The sidebar's place and size in the match frame (`ui::sidebar::frame`),
/// drawn at the window's pixels when the match zooms. `spec` is the side's
/// layout (`MatchPresentationState::sidebar_layout_spec`).
pub(crate) fn sidebar_frame(
    platform: &PlatformState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
) -> crate::ui::sidebar::SidebarFrame {
    let zoom = renderer
        .match_zoom_pass(screen)
        .map_or(100, |pass| pass.geometry().percent);
    let capture = platform.capture.choices();
    let (width, height) = renderer.render_size(screen);
    let frame = sidebar_frame_for(platform, settings, spec, width, height).in_window(
        zoom,
        settings.draws_hd_radar(capture) || settings.draws_smooth_sidebar(capture),
    );
    // VERA's HD sidebar draws Normal at 2 and Large at 3 and halves them: its
    // pictures need a whole scale of 2 or more (`render::sidebar_smoothing`).
    if hd_art_on(settings).0 {
        frame.with_whole_draw_scale()
    } else {
        frame
    }
}

/// Whether HD art is on (`render::hd_switch`), and whether its debug tint is: the
/// `VERA20K_HD_ART` capture override, else `[VERA] HdArt=`, which the Options
/// list and the HD art key (Page Up) set. Either way only with an HD art pack
/// (`render::hd_art::pack_available`): without one the setting is kept but
/// draws nothing.
pub(crate) fn hd_art_on(
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> (bool, bool) {
    if !crate::render::hd_art::pack_available() {
        return (false, false);
    }
    crate::render::hd_switch::env_override().unwrap_or((settings.hd_art_on(), false))
}

/// [`sidebar_frame`] for a frame of `width` x `height`. Captures take their
/// own size (`CapturePresentation`), Normal unless the profile says.
pub(crate) fn sidebar_frame_for(
    platform: &PlatformState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
    width: u32,
    height: u32,
) -> crate::ui::sidebar::SidebarFrame {
    // The browser touch HUD sizes its radar to the page's overlay.
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    if let Some(percent) = crate::app::mobile_hud::sidebar_percent(platform, width) {
        return crate::ui::sidebar::SidebarFrame::for_layout(width, height, percent, spec);
    }
    let size = settings.sidebar_size(platform.capture.choices());
    // The side's layout decides how wide the column is and where it and
    // the bar sit.
    crate::ui::sidebar::SidebarFrame::for_layout(width, height, size.percent(width, height), spec)
}

/// The overlay registry: runtime-bound during a match, shell-retained
/// (last loaded) otherwise — exactly the old field's lifecycle.
pub(crate) fn active_overlay_registry<'a>(
    frontend: &'a crate::app::frontend::state::FrontendState,
    match_state: &'a crate::app::match_runtime::state::MatchState,
) -> Option<&'a OverlayTypeRegistry> {
    match_state
        .sim_runtime
        .runtime()
        .map(|rt| rt.resources.rules.overlay_registry())
        .or(frontend.shell_preview_overlay_registry.as_deref())
}

/// The active rules: runtime-bound during a match, startup-shell rules
/// otherwise.
pub(crate) fn active_rules<'a>(
    frontend: &'a crate::app::frontend::state::FrontendState,
    match_state: &'a crate::app::match_runtime::state::MatchState,
) -> Option<&'a crate::rules::ruleset::RuleSet> {
    let route = frontend.shell_route;
    if frontend.screen == crate::ui::game_screen::GameScreen::MainMenu
        && (matches!(route, ShellRoute::Wol | ShellRoute::WolLobby)
            || route == ShellRoute::LanLobby
            || route == ShellRoute::NetworkSetup)
    {
        // Network choices must agree before loading. Keep the old world's
        // Rules with its objects, but don't offer its map's colors or Types
        // in the next room. PrepareSession refreshed startup's Countries.
        return frontend.frontend_rules.as_ref();
    }
    match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.resources.rules)
        .or(frontend.frontend_rules.as_ref())
}

/// The colours a lobby lists under the loaded rules; YR's eight before
/// any rules load.
pub(crate) fn lobby_colors(
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> crate::rules::skirmish_colors::SkirmishColorMode {
    active_rules(frontend, match_state)
        .map(crate::rules::ruleset::RuleSet::skirmish_colors)
        .unwrap_or_default()
}

/// The app's Main886B88 draws: voices, the theme and the other interface
/// draws. The app keeps its own process cell; a fresh install moves the
/// bootstrap cursor into it and the scenario's simulation continues from
/// there in a cell of its own (`Simulation::install_fresh_process_main`), so
/// the two threads share no RNG (docs/sim-thread.md).
pub(crate) fn process_main_draws(
    frontend: &crate::sim::rng::MainRng,
) -> crate::sim::rng::MainRngDraws {
    frontend.draws()
}

#[cfg(all(test, tests_app))]
mod main_draw_tests {
    use super::process_main_draws;
    use crate::sim::{
        rng::{MainRng, SimRng},
        world::Simulation,
    };

    #[test]
    fn an_installed_scenario_draws_its_own_main_from_the_installed_cursor() {
        let frontend = MainRng::new(31);
        let retained = frontend.draws();
        let mut installed = Simulation::with_seed(42);
        let scenario = installed.rng_state().scenario;
        let mut reference = SimRng::new(42);
        for _ in 0..7 {
            assert_eq!(
                installed.main_rng_mut_for_test().next_u32(),
                reference.next_u32()
            );
        }
        installed.install_fresh_process_main(&frontend);
        // The app's cell takes the bootstrap cursor ...
        assert_eq!(frontend.logical_state(), reference.logical_state());
        // ... and so does the simulation's, but they draw apart.
        assert_eq!(installed.rng_state().main, reference.logical_state());
        let mut world = reference.clone();
        assert_eq!(
            process_main_draws(&frontend).ranged(0, 4),
            reference.next_range_i32_inclusive(0, 4)
        );
        assert_eq!(
            installed.main_rng_mut_for_test().next_u32(),
            world.next_u32()
        );
        assert_eq!(retained.next_u32(), reference.next_u32());
        assert_eq!(installed.rng_state().main, world.logical_state());
        assert_eq!(installed.rng_state().scenario, scenario);
    }
}
