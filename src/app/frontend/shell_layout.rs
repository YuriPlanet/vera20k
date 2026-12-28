//! The one place the shell family picks its layout: gamemd's centered,
//! unscaled 800x600 dialog, or the same dialog scaled to fit the live window
//! at its own shape ([`fills_window`]).
//!
//! Every shell route that both paints and hit-tests must take its rects from
//! here; a render path computing one layout and an input handler the other
//! misaligns clicks by the scale factor.

use crate::app::maps::Maps;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_route::ShellRoute;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;
use crate::ui::main_menu_shell::{MainMenuShellLayout, compute_layout, compute_wide_layout};
use crate::ui::mods_shell::ModsLayout;
use crate::ui::movies_credits_shell;
use crate::ui::shell::geom::{ScaledRects, ShellScale, fit_window};
use crate::ui::shell::menu_page::{self, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::saved_games;
use crate::ui::skirmish_shell::{
    self as skirmish, ChooseMapModalLayout, RandomMapSetupLayout, SavedSeedLayout, SavedSeedMode,
    SavedSeedPrompt, SavedSeedPromptPurpose, SkirmishShellLayout, SkirmishShellState,
};
use vera20k_gui::shell::list::{ListMetrics, ShellListGeometry};

/// The shell's layout switches as this frame and the input up to the next
/// one have them: `[VERA] WideMainMenu=`, which the frame loop latches once
/// per frame ([`Self::latch`]), and the retail controls a native capture
/// asks for.
#[derive(Debug, Default)]
pub struct ShellLayout {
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
    pub fn latch(&mut self, settings: &RetailOptionsProfile) {
        self.wide = settings.wide_main_menu();
    }

    /// Whether the pages that take no profile lay out wide.
    pub fn wide(&self) -> bool {
        self.wide
    }

    /// Whether the shell keeps the retail controls where VERA has its own
    /// (native diagnostics only).
    pub fn native_controls(&self) -> bool {
        self.native_controls
    }

    /// A shell capture's choice of the retail controls, made as it prepares
    /// the client (`ShellCaptureSession::prepare_state`).
    pub fn use_native_controls(&mut self, native: bool) {
        self.native_controls = native;
    }
}

/// The window pixel space the shell paints and hit-tests in. The GPU surface
/// size, not the monitor's: a resized window repaints at the new size.
pub fn shell_screen_size(gpu: &GpuContext) -> (u32, u32) {
    let config = gpu.config();
    (config.width, config.height)
}

/// Whether the shell family fits the live window instead of painting gamemd's
/// centered, unscaled dialog.
pub fn fills_window(gpu: &GpuContext) -> bool {
    window_takes_fitted_shell(shell_screen_size(gpu))
}

/// Whether a window of `size` gets the fitted shell
/// ([`shell_scale_for_window`](crate::ui::shell::geom::shell_scale_for_window)).
/// The startup splash asks by surface size, before the app state exists.
pub fn window_takes_fitted_shell(size: (u32, u32)) -> bool {
    !shell_scale_for_screen(size).is_unscaled()
}

/// `retail` laid out at the window's size, or in a fitted window on the
/// authored 800x600 dialog and scaled to fit it ([`fit_window`]).
pub fn pick<L: ScaledRects>(gpu: &GpuContext, retail: impl FnOnce(u32, u32) -> L) -> L {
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
pub fn on<L>(gpu: &GpuContext, layout: impl FnOnce(i32, i32, ShellScale) -> L) -> L {
    let size = shell_screen_size(gpu);
    layout(size.0 as i32, size.1 as i32, shell_scale_for_screen(size))
}

/// [`on`], or where `wide` and the window is wider than 4:3, `layout` on the
/// docked shell ([`menu_page::wide_scale`]) made wide by `widened`.
pub fn on_wide<L>(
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
pub fn main_menu_layout(gpu: &GpuContext, wide: bool) -> MainMenuShellLayout {
    let (w, h) = shell_screen_size(gpu);
    if let Some(layout) = wide.then(|| compute_wide_layout(w, h)).flatten() {
        return layout;
    }
    let fitted =
        fills_window(gpu) || !crate::ui::main_menu_shell::retail_column_fits(w as i32, h as i32);
    pick_at(fitted, (w, h), compute_layout)
}

/// A front-end box's rects on the window's mapping.
pub fn shell_box_parts(
    gpu: &GpuContext,
    shell_box: &crate::ui::shell::modal::ShellBox,
) -> crate::ui::shell::modal::BoxParts {
    shell_box_parts_at(shell_screen_size(gpu), shell_box)
}

/// The same mapping for a shell that already has its window dimensions.
pub fn shell_box_parts_at(
    size: (u32, u32),
    shell_box: &crate::ui::shell::modal::ShellBox,
) -> crate::ui::shell::modal::BoxParts {
    shell_box.parts(size.0 as i32, size.1 as i32, shell_scale_for_screen(size))
}

/// The settings in VERA's Esc menu, on its message box's mapping.
pub fn shell_menu_settings_layout(
    size: (u32, u32),
    font: &crate::render::bit_font::BitFont,
    plan: crate::util::play_profiles::MenuPlan,
) -> crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout {
    crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout::esc_menu_with_plan(
        size.0 as i32,
        size.1 as i32,
        shell_scale_for_screen(size),
        plan,
        |caption| font.text_width(caption),
    )
}

pub fn shell_scale_for_screen(size: (u32, u32)) -> ShellScale {
    crate::ui::shell::geom::shell_scale_for_window(size.0 as i32, size.1 as i32)
}

/// The menu pages with the movie (Single Player `0x100`, Movies & Credits
/// `0x101`), for painting and for the pointer alike. `wide` is
/// `[VERA] WideMainMenu=`, as for [`main_menu_layout`].
pub fn movie_page_layout(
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
pub fn skirmish_layout(
    renderer: &RendererState,
    screen: &GameScreen,
    state: &SkirmishShellState,
    maps: &Maps,
) -> SkirmishShellLayout {
    use skirmish::{SKIRMISH_ROW_COUNT, compute_layout_for_rows, selected_player_rows};
    let (width, height) = (
        renderer.window_chrome_width(screen),
        renderer.window_chrome_height(screen),
    );
    // Every page that covers `0x102` is wide with it.
    if state.is_wide() {
        // Choose Map and the pages over it have their own large preview,
        // so the panel keeps the monitor on either layout.
        let layout = if state.panel_map() && state.choose_map_modal().is_none() {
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
pub fn sync_skirmish_wide(
    renderer: &RendererState,
    screen: &GameScreen,
    route: ShellRoute,
    state: &mut SkirmishShellState,
    maps: &Maps,
    options_profile: &RetailOptionsProfile,
) {
    state.set_panel_map(options_profile.skirmish_panel_map());
    let wide = options_profile.wide_main_menu()
        && shows_skirmish_pages(route)
        && skirmish::compute_wide_layout(
            renderer.window_chrome_width(screen),
            renderer.window_chrome_height(screen),
        )
        .is_some();
    let entries = maps.catalog().shell_maps();
    let rows = skirmish::selected_player_rows(state, entries);
    state.set_wide(wide, rows);
}

/// Whether `route` shows the Skirmish page or the pages over it: Skirmish
/// itself, or a game room, whose Choose Map they are.
pub fn shows_skirmish_pages(route: ShellRoute) -> bool {
    matches!(route, ShellRoute::Skirmish | ShellRoute::NetworkSetup)
}

/// Choose Map `0x6B`, which replaces `0x102` or a game room while it is
/// open, for painting and for the pointer alike: wide as
/// [`sync_skirmish_wide`] has it.
pub fn choose_map_layout(
    renderer: &RendererState,
    screen: &GameScreen,
    route: ShellRoute,
    state: &SkirmishShellState,
) -> ChooseMapModalLayout {
    let mut layout = skirmish_page(
        renderer,
        screen,
        route,
        state,
        skirmish::compute_wide_choose_map_layout,
        skirmish::compute_choose_map_modal_layout,
    );
    if state
        .choose_map_modal()
        .is_some_and(|modal| modal.campaigns_selected())
    {
        let last = layout.map_filters[1];
        layout.map_search.w = last.x + last.w - layout.map_search.x;
        layout.map_filters = Default::default();
    }
    layout
}

/// A page that covers the skirmish dialog or a game room: `wide` as
/// [`sync_skirmish_wide`] has it, or else `retail` as [`pick_render`] has
/// it.
fn skirmish_page<L: ScaledRects>(
    renderer: &RendererState,
    screen: &GameScreen,
    route: ShellRoute,
    state: &SkirmishShellState,
    wide: impl FnOnce(u32, u32) -> Option<L>,
    retail: impl FnOnce(u32, u32) -> L,
) -> L {
    let (width, height) = (
        renderer.window_chrome_width(screen),
        renderer.window_chrome_height(screen),
    );
    let goes_wide = state.is_wide() && shows_skirmish_pages(route);
    match goes_wide.then(|| wide(width, height)).flatten() {
        Some(layout) => layout,
        None => pick_render(renderer, screen, retail),
    }
}

/// Random-map setup `0x105`, which replaces `0x6B` while it is open.
pub fn random_map_setup_layout(
    renderer: &RendererState,
    screen: &GameScreen,
    route: ShellRoute,
    state: &SkirmishShellState,
) -> RandomMapSetupLayout {
    skirmish_page(
        renderer,
        screen,
        route,
        state,
        skirmish::compute_wide_random_map_setup_layout,
        skirmish::compute_random_map_setup_layout,
    )
}

/// The saved-seed browser (Load / Save / Delete), which covers `0x105`.
pub fn saved_seed_layout(
    renderer: &RendererState,
    screen: &GameScreen,
    route: ShellRoute,
    state: &SkirmishShellState,
    mode: SavedSeedMode,
) -> SavedSeedLayout {
    skirmish_page(
        renderer,
        screen,
        route,
        state,
        |w, h| skirmish::compute_wide_saved_seed_layout(mode, w, h),
        |w, h| skirmish::compute_saved_seed_layout(mode, w, h),
    )
}

/// VERA's Skirmish Setups page, on the Save browser's rects.
pub fn setups_layout(
    renderer: &RendererState,
    screen: &GameScreen,
    route: ShellRoute,
    state: &SkirmishShellState,
) -> SavedSeedLayout {
    let panel_map = state.panel_map();
    skirmish_page(
        renderer,
        screen,
        route,
        state,
        |w, h| skirmish::compute_wide_setups_layout(w, h, panel_map),
        skirmish::compute_setups_layout,
    )
}

/// Campaign selection `0x94`, the page behind Single Player's New Campaign,
/// for painting and for the pointer alike. `wide` is
/// [`ShellLayout::wide`].
pub fn campaign_layout(
    gpu: &GpuContext,
    wide: bool,
) -> crate::ui::campaign_shell::CampaignLayout {
    use crate::ui::campaign_shell::{compute_layout, compute_wide_layout};
    pick_wide(gpu, wide, compute_wide_layout, compute_layout)
}

/// The same page's mission list from an installed client.
pub fn campaign_catalog_layout(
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
pub fn load_saved_game_layout(
    gpu: &GpuContext,
    saved_games: &SavedGamesPage,
    shell_layout: &ShellLayout,
) -> saved_games::MainMenuSavedGameLayout {
    let mode = saved_games
        .browser()
        .map_or(SavedSeedMode::Load, |browser| browser.mode);
    load_saved_game_layout_for_mode(gpu, shell_layout, mode)
}

pub fn load_saved_game_layout_for_mode(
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

/// Country flag PCX asset name for a retail country/side combo item value
/// (`-3` observer, `-2` random, `0..=9` playable countries).
pub fn flag_pcx_for_side_item_data(item_data: i32) -> Option<&'static str> {
    match item_data {
        -3 => Some("obsi.pcx"),
        -2 => Some("rani.pcx"),
        0 => Some("usai.pcx"),
        1 => Some("japi.pcx"),
        2 => Some("frai.pcx"),
        3 => Some("geri.pcx"),
        4 => Some("gbri.pcx"),
        5 => Some("djbi.pcx"),
        6 => Some("arbi.pcx"),
        7 => Some("lati.pcx"),
        8 => Some("rusi.pcx"),
        9 => Some("yrii.pcx"),
        _ => None,
    }
}

/// Number of visible rows in a saved-file browser list for `layout`.
pub fn saved_browser_rows(layout: &SavedSeedLayout) -> usize {
    ShellListGeometry::new(layout.list, 0, 0, ListMetrics::scaled(layout.scale)).visible_rows
}

/// Build a saved-file browser message box prompt: Yes/No for confirmation, else OK.
pub fn saved_browser_prompt<I>(
    strings: &Strings,
    purpose: SavedSeedPromptPurpose<I>,
    body: String,
    confirm: bool,
) -> SavedSeedPrompt<I> {
    let affirmative = if confirm {
        strings.label("TXT_YES", "Yes")
    } else {
        strings.label("TXT_OK", "OK")
    };
    let negative = confirm.then(|| strings.label("TXT_NO", "No"));
    SavedSeedPrompt {
        purpose,
        body,
        affirmative,
        negative,
    }
}

/// Movie list `0x129`, the page behind Movies & Credits' Play Movies, for
/// painting and for the pointer alike; `wide` as for [`movie_page_layout`].
pub fn movie_list_layout(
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

pub fn replays_layout(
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
pub fn mods_layout(gpu: &GpuContext, wide: bool) -> ModsLayout {
    mods_layout_for(gpu, wide, false)
}

pub fn mods_layout_for(gpu: &GpuContext, wide: bool, multi_mod: bool) -> ModsLayout {
    use crate::ui::mods_shell::{compute_layout_for, compute_wide_layout_for};
    mods_page_layout(
        gpu,
        wide,
        multi_mod,
        |w, h| compute_wide_layout_for(w, h, multi_mod),
        |w, h| compute_layout_for(w, h, multi_mod),
    )
}

/// VERA's Get Mods page, which stands where the Mods page stood.
pub fn get_mods_layout(gpu: &GpuContext, wide: bool) -> ModsLayout {
    use crate::ui::get_mods_shell::{compute_layout, compute_wide_layout};
    mods_page_layout(gpu, wide, false, compute_wide_layout, compute_layout)
}

fn mods_page_layout(
    gpu: &GpuContext,
    wide: bool,
    multi_mod: bool,
    wide_layout: impl FnOnce(u32, u32) -> Option<ModsLayout>,
    retail: impl FnOnce(u32, u32) -> ModsLayout,
) -> ModsLayout {
    let (w, h) = shell_screen_size(gpu);
    if wide
        && options_go_wide((w, h))
        && let Some(layout) = wide_layout(w, h)
    {
        return layout;
    }
    let fits = crate::ui::mods_shell::retail_column_fits_for(w as i32, h as i32, multi_mod);
    pick_at(fills_window(gpu) || !fits, (w, h), retail)
}

/// VERA's Play Profiles page, opened from Options → Profiles.
pub fn play_profiles_layout(
    gpu: &GpuContext,
    wide: bool,
) -> crate::ui::play_profiles_shell::PlayProfilesLayout {
    use crate::ui::play_profiles_shell::{compute_layout, compute_wide_layout};
    let (w, h) = shell_screen_size(gpu);
    if wide
        && options_go_wide((w, h))
        && let Some(layout) = compute_wide_layout(w, h)
    {
        return layout;
    }
    let fitted = fills_window(gpu) || h < 600;
    pick_at(fitted, (w, h), compute_layout)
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
pub fn score_layout(gpu: &GpuContext, wide: bool) -> crate::ui::score_shell::ScoreLayout {
    use crate::ui::score_shell::{compute_layout, compute_wide_layout};
    pick_wide(gpu, wide, compute_wide_layout, compute_layout)
}

/// Launcher Options `0xD5`, showing `category`'s page under `plan` and `has_mods`.
pub fn launcher_options_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    options_profile: &RetailOptionsProfile,
    category: crate::ui::main_menu_dialogs::options::Category,
    plan: crate::util::play_profiles::MenuPlan,
    has_mods: bool,
) -> crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout {
    use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
    let (width, height) = (
        renderer.window_chrome_width(screen) as i32,
        renderer.window_chrome_height(screen) as i32,
    );
    let wide = options_profile
        .wide_main_menu()
        .then(|| LauncherOptionsLayout::wide_with_plan(width, height, category, plan, has_mods))
        .flatten();
    let layout = if let Some(wide) = wide {
        wide
    } else if fills_window(&renderer.gpu) {
        LauncherOptionsLayout::responsive_with_plan(width, height, category, plan, has_mods)
    } else {
        LauncherOptionsLayout::new_with_plan(width, height, category, plan, has_mods)
    };
    let battle =
        crate::app::renderer_state::match_zoom_geometry(platform, &renderer.gpu, options_profile);
    layout
        .with_battle_frame((battle.src_width, battle.src_height))
        .with_screen_density(platform.window.scale_factor())
}

/// The width a page's art set is keyed on. A fitted page maps from the
/// authored 800x600, so it takes the art it would show there: the large score
/// SHP (gamemd swaps to the small one only at exactly 640) and the Westwood
/// Online background (loaded only at 800 wide by `0x0072C7E0`).
pub fn art_key_screen_width(gpu: &GpuContext) -> u32 {
    if fills_window(gpu) {
        crate::ui::shell::geom::SHELL_BASE_W as u32
    } else {
        gpu.config().width
    }
}

/// The online backdrop's shell: the welcome's, which is every online page's,
/// or where `wide` ([`crate::app::shell_wol::wide_pages`]) the wide one.
pub fn wol_backdrop_page(gpu: &GpuContext, wide: bool) -> MenuPageLayout {
    let spec = &crate::ui::wol_shell::WOL_WELCOME_PAGE;
    let wide_layout = |w, h| menu_page::compute_wide_layout(spec, w, h);
    let retail = |w, h| crate::ui::wol_shell::compute_layout(w, h).page;
    pick_wide(gpu, wide, wide_layout, retail)
}

/// Westwood Online welcome `0x10E`.
pub fn wol_welcome_layout(gpu: &GpuContext) -> crate::ui::wol_shell::WolWelcomeLayout {
    pick(gpu, crate::ui::wol_shell::compute_layout)
}

/// Keyboard `0xA3`. Only the front-end family page stretches: the same dialog
/// opened from the in-game menu sits inside the tactical shell's own frame, so it
/// keeps the centered layout and the pixel space its frame was measured in.
/// `wide` is [`ShellLayout::wide`]; the front-end page goes wide
/// with Options.
pub fn keyboard_layout(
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

#[cfg(all(test, tests_app_leaf))]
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
        let parts = |size| super::shell_box_parts_at(size, &quit);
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
    fn choosing_a_smaller_map_scales_the_prompt_and_its_button_hits_together() {
        use crate::ui::skirmish_shell::{ChooseMapPrompt, ChooseMapPromptKind, ChooseMapSelection};
        let prompt = ChooseMapPrompt {
            kind: ChooseMapPromptKind::EjectAi,
            selection: ChooseMapSelection {
                mode: 0.into(),
                record_index: Some(0),
            },
        };
        let question = prompt.shell_box("Remove players?".into(), "OK".into(), "Cancel".into());
        let widgets = prompt.shell_box(String::new(), String::new(), String::new());
        for size in [(640, 480), (800, 600), (1920, 1080), (2560, 1600)] {
            let paint = super::shell_box_parts_at(size, &question);
            let input = super::shell_box_parts_at(size, &widgets);
            assert_eq!(paint.dialog, input.dialog);
            for index in 0..2 {
                let button = paint.button(index);
                let (x, y) = (button.x + button.w / 2, button.y + button.h / 2);
                assert!(input.button(index).contains(x, y));
                assert!(!input.button(1 - index).contains(x, y));
            }
            if size == (1920, 1080) {
                assert!((810..=813).contains(&paint.dialog.w));
                assert!((585..=588).contains(&paint.dialog.h));
            }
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
