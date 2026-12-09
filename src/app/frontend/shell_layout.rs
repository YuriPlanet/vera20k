//! The one place the shell family picks its layout: gamemd's centered,
//! unscaled 800x600 dialog, or the same dialog scaled to fit the live window
//! at its own shape ([`fills_window`]).
//!
//! Every shell route that both paints and hit-tests must take its rects from
//! here; a render path computing one layout and an input handler the other
//! misaligns clicks by the scale factor.

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolPage;
use crate::app::state::PlatformState;
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;
use crate::ui::main_menu_shell::{MainMenuShellLayout, compute_layout, compute_wide_layout};
use crate::ui::movies_credits_shell;
use crate::ui::shell::geom::{ScaledRects, ShellScale, fit_window};
use crate::ui::shell::menu_page::{self, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::saved_games;
use crate::ui::skirmish_shell::{
    self as skirmish, ChooseMapModalLayout, RandomMapSetupLayout, SavedSeedLayout, SavedSeedMode,
    SkirmishShellLayout,
};

/// The shell's layout switches as this frame and the input up to the next
/// one have them: `[VERA] WideMainMenu=`, which the frame loop latches once
/// per frame ([`Self::latch`]), and the retail controls a native capture
/// asks for.
#[derive(Debug, Default)]
pub(crate) struct ShellLayout {
    /// `[VERA] WideMainMenu=` as this frame and the input up to the next one
    /// have it, which the pages that take no profile paint and hit-test with
    /// (Campaign, Load Saved Game, Keyboard, Mods, the LAN lobby).
    wide: bool,
    /// Explicit native diagnostics only: WOL visits keep the retail welcome
    /// `0x10E` and full controls instead of opening at the online sign-in,
    /// and a LAN guest's BD keeps Accept (`SetupDialog::modern`).
    native_controls: bool,
}

impl ShellLayout {
    /// Take `[VERA] WideMainMenu=` for this frame and the input up to the
    /// next one. The frame loop latches it once per frame, after a finished
    /// teardown slide has run its result, so a slide-out ends at the width
    /// it started at.
    pub(crate) fn latch(&mut self, settings: &RetailOptionsProfile) {
        self.wide = settings.wide_main_menu();
    }

    /// Whether the pages that take no profile lay out wide.
    pub(crate) fn wide(&self) -> bool {
        self.wide
    }

    /// Whether the shell keeps the retail controls where VERA has its own
    /// (native diagnostics only).
    pub(crate) fn native_controls(&self) -> bool {
        self.native_controls
    }

    /// A shell capture's choice of the retail controls, made as it prepares
    /// the client (`ShellCaptureSession::prepare_state`).
    pub(crate) fn use_native_controls(&mut self, native: bool) {
        self.native_controls = native;
    }
}

/// The window pixel space the shell paints and hit-tests in. The GPU surface
/// size, not the monitor's: a resized window repaints at the new size.
pub(crate) fn shell_screen_size(gpu: &GpuContext) -> (u32, u32) {
    let config = gpu.config();
    (config.width, config.height)
}

/// Whether the shell family fits the live window instead of painting gamemd's
/// centered, unscaled dialog.
pub(crate) fn fills_window(gpu: &GpuContext) -> bool {
    window_takes_fitted_shell(shell_screen_size(gpu))
}

/// Whether a window of `size` gets the fitted shell
/// ([`shell_scale_for_window`](crate::ui::shell::geom::shell_scale_for_window)).
/// The startup splash asks by surface size, before the app state exists.
pub(crate) fn window_takes_fitted_shell(size: (u32, u32)) -> bool {
    !shell_scale_for_screen(size).is_unscaled()
}

/// The fitted shell sets the cursor scale. VERA's visible online lobby and
/// rooms use a compact cursor. In-game shell cursors follow the match zoom.
pub(crate) fn menu_cursor_scale<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
) -> f32 {
    if frontend.screen == crate::ui::game_screen::GameScreen::InGame {
        return 1.0;
    }
    let fitted = shell_scale_for_screen(shell_screen_size(&renderer.gpu)).factor();
    if crate::app::input::precedence::modal_page(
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
    )
    .is_some()
    {
        return fitted;
    }

    let route = frontend.shell_route;
    if route == ShellRoute::WolLobby
        && let Some(visit) = frontend.wol.as_ref()
    {
        // The visit keeps the lobby route while a separate page or dialog owns the screen.
        let visible = visit
            .lobby()
            .is_some_and(|lobby| lobby.ui.is_modern() && lobby.shown && !lobby.covered);
        let dialog = visit.message().is_some()
            || visit.wait_box().is_some_and(|wait| wait.shown)
            || crate::app::shell_wol::page::page_dialog(frontend.wol.as_ref()).is_some()
            || crate::app::shell_wol::page::page_received(frontend.wol.as_ref()).is_some();
        return wol_lobby_cursor_scale(fitted, &visit.page, visible, dialog);
    }
    if route == ShellRoute::NetworkSetup {
        let dialog = crate::app::shell_network_setup::dialog(frontend, shell_layout, match_state);
        if dialog.wol() && dialog.modern {
            return fitted * 0.5;
        }
    }
    fitted
}

fn wol_lobby_cursor_scale(fitted: f32, page: &WolPage, visible: bool, dialog: bool) -> f32 {
    if matches!(page, WolPage::Lobby) && visible && !dialog {
        fitted * 0.5
    } else {
        fitted
    }
}

/// `retail` laid out at the window's size, or in a fitted window on the
/// authored 800x600 dialog and scaled to fit it ([`fit_window`]).
pub(crate) fn pick<L: ScaledRects>(gpu: &GpuContext, retail: impl FnOnce(u32, u32) -> L) -> L {
    pick_at(fills_window(gpu), shell_screen_size(gpu), retail)
}

/// [`pick`] at `size` (the render size, for the skirmish family).
fn pick_at<L: ScaledRects>(
    fitted: bool,
    size: (u32, u32),
    retail: impl FnOnce(u32, u32) -> L,
) -> L {
    if fitted {
        fit_window(size.0, size.1, retail)
    } else {
        retail(size.0, size.1)
    }
}

/// The skirmish family's [`pick`], laid out at the render size.
fn pick_render<L: ScaledRects>(
    renderer: &RendererState,
    screen: &GameScreen,
    retail: impl FnOnce(u32, u32) -> L,
) -> L {
    let size = (
        renderer.window_chrome_width(screen),
        renderer.window_chrome_height(screen),
    );
    pick_at(fills_window(&renderer.gpu), size, retail)
}

/// A layout built on the window's size and its shell mapping
/// ([`shell_scale_for_screen`]).
pub(crate) fn on<L>(gpu: &GpuContext, layout: impl FnOnce(i32, i32, ShellScale) -> L) -> L {
    let size = shell_screen_size(gpu);
    layout(size.0 as i32, size.1 as i32, shell_scale_for_screen(size))
}

/// [`on`], or where `wide` and the window is wider than 4:3, `layout` on the
/// docked shell ([`menu_page::wide_scale`]) made wide by `widened`.
pub(crate) fn on_wide<L>(
    gpu: &GpuContext,
    wide: bool,
    layout: impl FnOnce(i32, i32, ShellScale) -> L,
    widened: impl FnOnce(L) -> L,
) -> L {
    let (w, h) = shell_screen_size(gpu);
    let (w, h) = (w as i32, h as i32);
    match wide.then(|| menu_page::wide_scale(w, h)).flatten() {
        Some(scale) => widened(layout(w, h, scale)),
        None => on(gpu, layout),
    }
}

/// Main menu dialog `0xE2`, for painting and for the pointer alike. `wide`
/// is `[VERA] WideMainMenu=`, which a window wider than 4:3 follows.
pub(crate) fn main_menu_layout(gpu: &GpuContext, wide: bool) -> MainMenuShellLayout {
    let (w, h) = shell_screen_size(gpu);
    if let Some(layout) = wide.then(|| compute_wide_layout(w, h)).flatten() {
        return layout;
    }
    let fitted =
        fills_window(gpu) || !crate::ui::main_menu_shell::retail_column_fits(w as i32, h as i32);
    pick_at(fitted, (w, h), compute_layout)
}

/// A front-end box's rects on the window's mapping.
pub(crate) fn shell_box_parts(
    gpu: &GpuContext,
    shell_box: &crate::ui::shell::modal::ShellBox,
) -> crate::ui::shell::modal::BoxParts {
    on(gpu, |w, h, scale| shell_box.parts(w, h, scale))
}

/// The settings in VERA's Esc menu, on its message box's mapping.
pub(crate) fn shell_menu_settings_layout(
    size: (u32, u32),
    font: &crate::render::bit_font::BitFont,
) -> crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout {
    crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout::esc_menu(
        size.0 as i32,
        size.1 as i32,
        shell_scale_for_screen(size),
        |caption| font.text_width(caption),
    )
}

pub(crate) fn shell_scale_for_screen(size: (u32, u32)) -> ShellScale {
    crate::ui::shell::geom::shell_scale_for_window(size.0 as i32, size.1 as i32)
}

/// The menu pages with the movie (Single Player `0x100`, Movies & Credits
/// `0x101`), for painting and for the pointer alike. `wide` is
/// `[VERA] WideMainMenu=`, as for [`main_menu_layout`].
pub(crate) fn movie_page_layout(
    gpu: &GpuContext,
    spec: &MenuPageSpec,
    wide: bool,
) -> MenuPageLayout {
    let wide_layout = |w, h| menu_page::compute_wide_layout(spec, w, h);
    let retail = |w, h| menu_page::compute_layout(spec, w, h);
    pick_wide(gpu, wide, wide_layout, retail)
}

/// The skirmish dialog `0x102`, the page behind its modals, for the selected
/// map's player rows: VERA's longer list past eight. The unscaled 640x480
/// page has no room for it under its options, so there a longer list takes
/// the scaled 800x600 page every other window size already gets.
pub(crate) fn skirmish_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
    maps: &Maps,
) -> SkirmishShellLayout {
    use skirmish::{SKIRMISH_ROW_COUNT, compute_layout_for_rows, selected_player_rows};
    let (width, height) = (
        renderer.window_chrome_width(&frontend.screen),
        renderer.window_chrome_height(&frontend.screen),
    );
    let state = &frontend.skirmish_shell_state;
    // Every page that covers `0x102` is wide with it.
    if state.is_wide() {
        // Choose Map and the pages over it have their own large preview,
        // so the panel keeps the monitor on either layout.
        let layout = if state.panel_map && state.choose_map_modal.is_none() {
            let rows = selected_player_rows(state, maps.catalog().shell_maps());
            skirmish::compute_wide_panel_map_layout(width, height, rows)
        } else {
            skirmish::compute_wide_layout(width, height)
        };
        if let Some(layout) = layout {
            return layout;
        }
    }
    let rows = selected_player_rows(state, maps.catalog().shell_maps());
    let rows = rows.min(state.shown_rows(rows));
    let layout = compute_layout_for_rows(width, height, rows);
    if fills_window(&renderer.gpu)
        || (layout.shown_rows > SKIRMISH_ROW_COUNT
            && layout.authored_width() < crate::ui::shell::geom::SHELL_BASE_W)
    {
        fit_window(width, height, |w, h| compute_layout_for_rows(w, h, rows))
    } else {
        layout
    }
}

/// Put the offline Skirmish page, or a game room's Choose Map, which borrows
/// it, on its wide layout, or back, for this frame and the input up to the
/// next one: `[VERA] WideMainMenu=` in a window that holds it, and
/// `SkirmishPanelMap=` for which of the offline page's two.
pub(crate) fn sync_skirmish_wide(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    maps: &Maps,
    options_profile: &RetailOptionsProfile,
) {
    frontend.skirmish_shell_state.panel_map = options_profile.skirmish_panel_map();
    let wide = options_profile.wide_main_menu()
        && shows_skirmish_pages(frontend.shell_route)
        && skirmish::compute_wide_layout(
            renderer.window_chrome_width(&frontend.screen),
            renderer.window_chrome_height(&frontend.screen),
        )
        .is_some();
    let entries = maps.catalog().shell_maps();
    let rows = skirmish::selected_player_rows(&frontend.skirmish_shell_state, entries);
    frontend.skirmish_shell_state.set_wide(wide, rows);
}

/// Whether `route` shows the Skirmish page or the pages over it: Skirmish
/// itself, or a game room, whose Choose Map they are.
pub(crate) fn shows_skirmish_pages(route: ShellRoute) -> bool {
    matches!(route, ShellRoute::Skirmish | ShellRoute::NetworkSetup)
}

/// Choose Map `0x6B`, which replaces `0x102` or a game room while it is
/// open, for painting and for the pointer alike: wide as
/// [`sync_skirmish_wide`] has it.
pub(crate) fn choose_map_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
) -> ChooseMapModalLayout {
    skirmish_page(
        renderer,
        frontend,
        skirmish::compute_wide_choose_map_layout,
        skirmish::compute_choose_map_modal_layout,
    )
}

/// A page that covers the skirmish dialog or a game room: `wide` as
/// [`sync_skirmish_wide`] has it, or else `retail` as [`pick_render`] has
/// it.
fn skirmish_page<L: ScaledRects>(
    renderer: &RendererState,
    frontend: &FrontendState,
    wide: impl FnOnce(u32, u32) -> Option<L>,
    retail: impl FnOnce(u32, u32) -> L,
) -> L {
    let (width, height) = (
        renderer.window_chrome_width(&frontend.screen),
        renderer.window_chrome_height(&frontend.screen),
    );
    let goes_wide = frontend.skirmish_shell_state.is_wide()
        && shows_skirmish_pages(frontend.shell_route);
    match goes_wide.then(|| wide(width, height)).flatten() {
        Some(layout) => layout,
        None => pick_render(renderer, &frontend.screen, retail),
    }
}

/// Random-map setup `0x105`, which replaces `0x6B` while it is open.
pub(crate) fn random_map_setup_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
) -> RandomMapSetupLayout {
    skirmish_page(
        renderer,
        frontend,
        skirmish::compute_wide_random_map_setup_layout,
        skirmish::compute_random_map_setup_layout,
    )
}

/// The saved-seed browser (Load / Save / Delete), which covers `0x105`.
pub(crate) fn saved_seed_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
    mode: SavedSeedMode,
) -> SavedSeedLayout {
    skirmish_page(
        renderer,
        frontend,
        |w, h| skirmish::compute_wide_saved_seed_layout(mode, w, h),
        |w, h| skirmish::compute_saved_seed_layout(mode, w, h),
    )
}

/// VERA's Skirmish Setups page, on the Save browser's rects.
pub(crate) fn setups_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
) -> SavedSeedLayout {
    let panel_map = frontend.skirmish_shell_state.panel_map;
    skirmish_page(
        renderer,
        frontend,
        |w, h| skirmish::compute_wide_setups_layout(w, h, panel_map),
        skirmish::compute_setups_layout,
    )
}

/// Campaign selection `0x94`, the page behind Single Player's New Campaign,
/// for painting and for the pointer alike. `wide` is
/// [`ShellLayout::wide`].
pub(crate) fn campaign_layout(
    gpu: &GpuContext,
    wide: bool,
) -> crate::ui::campaign_shell::CampaignLayout {
    use crate::ui::campaign_shell::{compute_layout, compute_wide_layout};
    pick_wide(gpu, wide, compute_wide_layout, compute_layout)
}

/// The same page's mission list from an installed client.
pub(crate) fn campaign_catalog_layout(
    gpu: &GpuContext,
    wide: bool,
) -> crate::ui::campaign_shell::catalog::Layout {
    use crate::ui::campaign_shell::catalog::{layout, wide_layout};
    pick_wide(gpu, wide, wide_layout, layout)
}

/// `wide_layout` where the page is `wide` and the window holds it, or else
/// `retail` as [`pick`] has it.
fn pick_wide<L: ScaledRects>(
    gpu: &GpuContext,
    wide: bool,
    wide_layout: impl FnOnce(u32, u32) -> Option<L>,
    retail: impl FnOnce(u32, u32) -> L,
) -> L {
    let (w, h) = shell_screen_size(gpu);
    wide.then(|| wide_layout(w, h))
        .flatten()
        .unwrap_or_else(|| pick(gpu, retail))
}

/// Single Player's Load Saved Game `0xB7`, for painting and for the pointer
/// alike; wide as [`ShellLayout::wide`] has it.
pub(crate) fn load_saved_game_layout(
    gpu: &GpuContext,
    saved_games: &SavedGamesPage,
    shell_layout: &ShellLayout,
) -> saved_games::MainMenuSavedGameLayout {
    let mode = saved_games
        .browser()
        .map_or(SavedSeedMode::Load, |browser| browser.mode);
    load_saved_game_layout_for_mode(gpu, shell_layout, mode)
}

pub(crate) fn load_saved_game_layout_for_mode(
    gpu: &GpuContext,
    shell_layout: &ShellLayout,
    mode: SavedSeedMode,
) -> saved_games::MainMenuSavedGameLayout {
    pick_wide(
        gpu,
        shell_layout.wide(),
        |w, h| saved_games::wide_main_menu_saved_game_layout(mode, w, h),
        |w, h| saved_games::main_menu_saved_game_layout(mode, w, h),
    )
}

/// Movie list `0x129`, the page behind Movies & Credits' Play Movies, for
/// painting and for the pointer alike; `wide` as for [`movie_page_layout`].
pub(crate) fn movie_list_layout(
    gpu: &GpuContext,
    wide: bool,
) -> movies_credits_shell::MovieListLayout {
    use movies_credits_shell::{compute_movie_list_layout, compute_wide_movie_list_layout};
    pick_wide(
        gpu,
        wide,
        compute_wide_movie_list_layout,
        compute_movie_list_layout,
    )
}

pub(crate) fn replays_layout(
    gpu: &GpuContext,
    wide: bool,
) -> movies_credits_shell::MovieListLayout {
    let page = &crate::ui::replays_shell::PAGE;
    pick_wide(
        gpu,
        wide,
        |w, h| movies_credits_shell::compute_wide_list_layout(page, w, h),
        |w, h| movies_credits_shell::compute_list_layout(page, w, h),
    )
}

/// VERA's Mods page, behind the Mods button of Options, for painting and for
/// the pointer alike. `wide` is [`ShellLayout::wide`]; the page goes
/// wide with Options.
pub(crate) fn mods_layout(gpu: &GpuContext, wide: bool) -> crate::ui::mods_shell::ModsLayout {
    use crate::ui::mods_shell::{compute_layout, compute_wide_layout};
    let wide = wide && options_go_wide(shell_screen_size(gpu));
    pick_wide(gpu, wide, compute_wide_layout, compute_layout)
}

/// Whether a window of `size` holds wide Options, which Keyboard and Mods go
/// wide with so that the panel stays put between them.
fn options_go_wide((width, height): (u32, u32)) -> bool {
    use crate::ui::main_menu_dialogs::options::Category;
    use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
    LauncherOptionsLayout::wide(width as i32, height as i32, Category::LauncherMain).is_some()
}

/// End-of-match score screen `0x108`, for painting and for the pointer
/// alike; `wide` is [`ShellLayout::wide`].
pub(crate) fn score_layout(gpu: &GpuContext, wide: bool) -> crate::ui::score_shell::ScoreLayout {
    use crate::ui::score_shell::{compute_layout, compute_wide_layout};
    pick_wide(gpu, wide, compute_wide_layout, compute_layout)
}

/// Launcher Options `0xD5`, showing `category`'s page.
pub(crate) fn launcher_options_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    options_profile: &RetailOptionsProfile,
    category: crate::ui::main_menu_dialogs::options::Category,
) -> crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout {
    use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
    let (width, height) = (
        renderer.window_chrome_width(screen) as i32,
        renderer.window_chrome_height(screen) as i32,
    );
    let wide = options_profile
        .wide_main_menu()
        .then(|| LauncherOptionsLayout::wide(width, height, category))
        .flatten();
    let layout = if let Some(wide) = wide {
        wide
    } else if fills_window(&renderer.gpu) {
        LauncherOptionsLayout::responsive(width, height, category)
    } else {
        LauncherOptionsLayout::new(width, height, category)
    };
    let battle = crate::app::App::match_zoom_geometry(platform, &renderer.gpu, options_profile);
    layout
        .with_battle_frame((battle.src_width, battle.src_height))
        .with_screen_density(platform.window.scale_factor())
}

/// The width a page's art set is keyed on. A fitted page maps from the
/// authored 800x600, so it takes the art it would show there: the large score
/// SHP (gamemd swaps to the small one only at exactly 640) and the Westwood
/// Online background (loaded only at 800 wide by `0x0072C7E0`).
pub(crate) fn art_key_screen_width(gpu: &GpuContext) -> u32 {
    if fills_window(gpu) {
        crate::ui::shell::geom::SHELL_BASE_W as u32
    } else {
        gpu.config().width
    }
}

/// The online backdrop's shell: the welcome's, which is every online page's,
/// or where `wide` ([`crate::app::shell_wol::wide_pages`]) the wide one.
pub(crate) fn wol_backdrop_page(gpu: &GpuContext, wide: bool) -> MenuPageLayout {
    let spec = &crate::ui::wol_shell::WOL_WELCOME_PAGE;
    let wide_layout = |w, h| menu_page::compute_wide_layout(spec, w, h);
    let retail = |w, h| crate::ui::wol_shell::compute_layout(w, h).page;
    pick_wide(gpu, wide, wide_layout, retail)
}

/// Westwood Online welcome `0x10E`.
pub(crate) fn wol_welcome_layout(gpu: &GpuContext) -> crate::ui::wol_shell::WolWelcomeLayout {
    pick(gpu, crate::ui::wol_shell::compute_layout)
}

/// Keyboard `0xA3`. Only the front-end family page stretches: the same dialog
/// opened from the in-game menu sits inside the tactical shell's own frame, so it
/// keeps the centered layout and the pixel space its frame was measured in.
/// `wide` is [`ShellLayout::wide`]; the front-end page goes wide
/// with Options.
pub(crate) fn keyboard_layout(
    gpu: &GpuContext,
    width: i32,
    height: i32,
    shell: Option<(crate::ui::shell::in_game_shell::InGameShellLayout, [i32; 2])>,
    wide: bool,
) -> crate::ui::shell::keyboard::KeyboardLayout {
    let size = (width.max(0) as u32, height.max(0) as u32);
    if wide
        && shell.is_none()
        && options_go_wide(size)
        && let Some(layout) = crate::ui::shell::keyboard::KeyboardLayout::wide(width, height)
    {
        return layout;
    }
    match (fills_window(gpu), shell) {
        (true, None) => crate::ui::shell::keyboard::KeyboardLayout::responsive(width, height),
        _ => crate::ui::shell::keyboard::KeyboardLayout::new(width, height, shell),
    }
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::window_takes_fitted_shell;

    #[test]
    fn exit_message_box_follows_fitted_menu_and_keeps_button_hits() {
        use crate::ui::shell::geom::RectPx;
        let quit = crate::ui::shell::modal::ShellBox::message(
            "Q".into(),
            "OK".into(),
            "Cancel".into(),
            String::new(),
        );
        let parts = |(w, h): (u32, u32)| {
            quit.parts(w as i32, h as i32, super::shell_scale_for_screen((w, h)))
        };
        let layout = parts((2560, 1600));
        assert_eq!(layout.dialog, RectPx::new(456, 323, 1202, 869));
        let (ok, cancel) = (layout.button(0), layout.button(1));
        assert_eq!(ok, RectPx::new(1285, 995, 336, 66));
        assert_eq!(cancel, RectPx::new(1285, 1080, 336, 67));
        assert!(ok.contains(1453, 1028) && cancel.contains(1453, 1113));
        assert!(!ok.contains(1453, 1113) && !cancel.contains(1453, 1028));
        for size in [(800, 600), (640, 480)] {
            let layout = parts(size);
            assert_eq!((layout.dialog.w, layout.dialog.h), (451, 326));
            assert!(layout.scale.is_unscaled());
        }
    }

    #[test]
    fn only_the_visible_online_lobby_uses_the_compact_cursor() {
        use super::{WolPage, shell_scale_for_screen, wol_lobby_cursor_scale};
        use crate::app::shell_wol::options::WolOptionsPage;

        let options = WolPage::Options(Box::new(WolOptionsPage {
            shown: Default::default(),
            sound: None,
        }));
        let sound = WolPage::Options(Box::new(WolOptionsPage {
            shown: Default::default(),
            sound: Some(([0; 3], true)),
        }));
        for (size, full, compact) in [((800, 600), 1.0, 0.5), ((1200, 900), 1.5, 0.75)] {
            let fitted = shell_scale_for_screen(size).factor();
            assert_eq!(
                wol_lobby_cursor_scale(fitted, &WolPage::Lobby, true, false),
                compact
            );
            assert_eq!(
                wol_lobby_cursor_scale(fitted, &WolPage::Lobby, true, true),
                full
            );
            assert_eq!(
                wol_lobby_cursor_scale(fitted, &WolPage::Lobby, false, false),
                full
            );
            assert_eq!(wol_lobby_cursor_scale(fitted, &options, true, false), full);
            assert_eq!(wol_lobby_cursor_scale(fitted, &sound, true, false), full);
        }
    }

    #[test]
    fn only_the_retail_shell_sizes_keep_the_retail_layout() {
        assert!(!window_takes_fitted_shell((800, 600)));
        assert!(!window_takes_fitted_shell((640, 480)));
        for size in [
            (1024, 768),
            (1600, 1200),
            (3440, 1440),
            (800, 601),
            (640, 600),
        ] {
            assert!(window_takes_fitted_shell(size), "{size:?}");
        }
    }
}
