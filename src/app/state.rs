//! Application orchestration through explicit state owners.
//!
//! Platform, config, renderer, diagnostics, frontend, match, process assets,
//! strings, shell rules, audio, persistence, the process's random sources,
//! startup, exit and device loss each own their state and lifecycle. AppState
//! coordinates these owners; match-scoped input and presentation live inside
//! MatchState. The architecture guards keep unrelated flat fields from
//! returning.

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::shell_route::ShellRoute;

pub(crate) use vera20k_app_leaf::app::state::{PlatformState, PlatformWindow};

/// All initialized state. Created in `resumed()` when the window is available.
/// pub(crate) so the app presentation/render paths can access fields.
pub(crate) struct AppState {
    pub(crate) platform: PlatformState,
    /// VERA's `VERA.INI` as this launch read it: the game and settings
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
    /// The shell's own rules and the overlay types the last world loaded:
    /// they answer on the network pages and while no world does
    /// (`shell_rules::active_rules`).
    pub(crate) shell_rules: crate::app::shell_rules::ShellRules,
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
    /// The external launch (docs/en/spawn.md) and the local result of its or
    /// an online lobby match's match.
    pub(crate) external_launch: crate::app::external_launch::ExternalLaunch,
    /// The loading screen: the loading attempt between the loader's steps.
    pub(crate) loading: crate::app::loading::pump::LoadingScreen,
    /// The process's random sources outside the simulation.
    pub(crate) random: crate::app::process_random::ProcessRandom,
    /// The start-up splash and intro, and the status card.
    pub(crate) startup: crate::app::startup::Startup,
    /// Desktop's own modal window for startup recovery/errors: drawn outside
    /// the game window with the same GPU device; absent on mobile/browser.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) startup_popup: crate::app::startup_popup::StartupPopup,
    /// Native Viewer Gifts controls are separate from the game surface.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) streamer_window: Option<crate::app::streamer_window::Dashboard>,
    /// A paused local audience feed during exactly one skirmish reload.
    pub(crate) audience_rematch: Option<crate::app::cheat_panel::streamer::Rematch>,
    /// The process's exit while it waits on the network.
    pub(crate) exit: crate::app::process_exit::ProcessExit,
    /// What the process does about a lost graphics device.
    pub(crate) device_loss: crate::app::device_loss::DeviceLoss,
    /// The maps the menus offer: the scenario catalog, the game types, the
    /// online map library and the map pictures.
    pub(crate) maps: crate::app::maps::Maps,
    /// The full-screen movie that plays, and its caller's return.
    pub(crate) movie_player: crate::app::frontend::fullscreen_movie::MoviePlayer<
        crate::app::shell_driver::MovieReturn,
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
    /// The shell's GPU art: the chrome atlases, the pictures behind a
    /// match's menus and the selected map's preview.
    pub(crate) shell_art: crate::app::frontend::shell_art::ShellArt,
}

/// VERA improvement (`[General] ResetScenarioScreenShake=`, default true) and
/// NPatch (NPExt bug-fix changelog item 79, issue #2931): whether a scenario
/// transition clears the residual screen shake offset. Defaults to `true` when
/// no rules are loaded yet; setting `ResetScenarioScreenShake=no` runs gamemd's
/// path unchanged (unless `NPatch=yes`).
pub(crate) fn should_reset_scenario_screen_shake(
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> bool {
    rules.is_none_or(|rules| rules.npatch_fixes() || rules.general.reset_scenario_screen_shake)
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
    reset_screen_shake: bool,
) {
    match_state.scenario_outcome = None;
    match_state.scenario_exit = None;
    match_state
        .match_presentation
        .effects_mut()
        .reset_outcome_banner_presentation();
    match_state.network_failure = None;
    match_state.control.set_frame_stopped(false);
    // A new world or a restored save starts without the outgoing match's
    // client modules or their nodes (`ui_modules::install` builds the
    // incoming one's).
    crate::app::ui_modules::drop_modules(
        &mut match_state.ui_modules,
        &match_state.sim_runtime,
        &mut match_state.match_presentation,
    );
    match_state.cheat_panel_mut().reset_for_new_match();
    // A restart or restored save must not inherit a listener or queued calls.
    match_state.cheat_rpc = Default::default();
    if let Some(report) = crate::app::lan_service::return_transport(
        &match_state.sim_runtime,
        &mut match_state.live_network,
        &mut match_state.network_quality,
        &mut match_state.session,
        &mut match_state.lan_service,
    ) {
        crate::app::shell_wol::keep_network_report(frontend.wol.as_mut(), &report);
    }
    audio.restore_sound_master();
    // VERA improvement (`[General] ResetScenarioScreenShake=`, default true)
    // and NPatch (NPExt bug-fix changelog item 79, issue #2931): a mid-shake
    // exit carries the offset into the next scenario, as native's Map
    // `+4`/`+8` only decays while battle input runs (`0x004F4BB0`). Clear it
    // at every transition. The caller reads the active rules before its
    // mutable borrows.
    if reset_screen_shake {
        match_state
            .match_presentation
            .effects_mut().screen_shake_mut()
            .reset_for_scenario();
    }
}

pub(crate) use crate::app::session_types::focus_freeze_from_flags;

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
        platform.focus.application_active(),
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
    input.set_cursor_from_window_in_screen(platform, renderer, screen, x, y);
}

/// Move the stored cursor into the space the current screen reads it in,
/// before each window event: leaving a zoomed match or resizing one would
/// otherwise leave it in the old space until the pointer moves.
pub(crate) fn sync_cursor_space(
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input: &mut crate::app::input::state::MatchInputState,
) {
    input.sync_cursor_space_in_screen(renderer, screen);
}

/// The main menu at rest, where a box may ask or tell the player
/// something: its page takes input (not sliding, no movie, page or error
/// over it), past the splash, with no dialog.
pub(crate) fn main_menu_at_rest<R>(
    platform: &PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &crate::app::frontend::shell_art::ShellArt,
    frontend: &crate::app::frontend::state::FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &crate::app::match_runtime::state::MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    saved_games: &crate::app::saved_games_page::SavedGamesPage,
    startup: &crate::app::startup::Startup,
    exit: &crate::app::process_exit::ProcessExit,
) -> bool {
    use crate::app::input::precedence::{InputLayer, ScreenPage, input_layer};
    input_layer(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        match_state,
        rules,
        settings,
        saved_games,
        exit,
    ) == InputLayer::Screen(ScreenPage::MainMenu)
        && frontend.chrome.shell_route() == ShellRoute::MainMenu
        && !startup.shows_splash()
        && !frontend.main_menu_dialog_open()
}

/// VERA: the main menu is the page to show but has not started to slide
/// in: behind the startup logo and splash, or while the startup update
/// check holds it. A box asks over the empty backdrop at once, with no
/// slide in or out; its menu slides in once it closes.
pub(crate) fn main_menu_not_shown(frontend: &crate::app::frontend::state::FrontendState) -> bool {
    use crate::ui::game_screen::GameScreen;
    *frontend.chrome.screen() == GameScreen::MainMenu
        && frontend.chrome.shell_route() == ShellRoute::MainMenu
        && frontend.chrome.slide_active_shell().is_none()
        && frontend.main_menu.shell_error().is_none()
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
    shell_art: &crate::app::frontend::shell_art::ShellArt,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> bool {
    crate::app::frontend::skirmish_shell_render::software_cursor_active(
        platform,
        renderer,
        shell_art,
        frontend.chrome.screen(),
        frontend.main_menu.shell_error().is_some(),
        &match_state.sim_runtime,
        &match_state.match_presentation,
        &match_state.menus,
        match_state.paused(),
        rules,
        settings,
    )
}

pub(crate) use crate::app::process_random::process_main_draws;

#[cfg(all(test, tests_app))]
mod main_draw_tests {
    #[test]
    fn reset_scenario_screen_shake_switch_honors_default_no_and_npatch() {
        use super::should_reset_scenario_screen_shake;
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};

        assert!(
            should_reset_scenario_screen_shake(None),
            "no active rules defaults to clearing residual screen shake"
        );
        let default_rules = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
        assert!(should_reset_scenario_screen_shake(Some(&default_rules)));

        let mut stock_rules =
            RuleSet::from_ini(&IniFile::from_str("[General]\nResetScenarioScreenShake=no\n"))
                .unwrap();
        assert!(!should_reset_scenario_screen_shake(Some(&stock_rules)));

        stock_rules.set_npatch_fixes_for_test(true);
        assert!(should_reset_scenario_screen_shake(Some(&stock_rules)));
    }
}
