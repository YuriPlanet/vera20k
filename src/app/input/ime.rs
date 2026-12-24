//! OS input-method (IME) text entry for chat and chooser edits.
//!
//! gamemd removes its main window's input context when it creates the window
//! (CreateMainWindow `0x00777D80`: ImmGetContext, then
//! `ImmAssociateContext(hWnd, 0)`), restores it when the in-game chat edit
//! opens (MessageListClass::AddEdit `0x005D4210` calls `0x00778180`) and
//! removes it again on every edit end (`0x007781A0`, from Input `0x005D4510`'s
//! end paths and Start_Scenario `0x00683E6B`). The shell's NewEdits are child
//! windows, which that call leaves alone. A finished character arrives as
//! WM_IME_CHAR: the main window queues it at `0x00B730EC`
//! (Game__MainWindowProc `0x007775C0`) and the chat pre-hook `0x0055E420`
//! feeds each queued unit to Input first; NewEdit `0x00614B30` widens it
//! (`0x007781B0`) and inserts it through its WM_CHAR path. The focused NewEdit
//! paints the open composition (`0x00777EA0`) at its caret (`0x00623880`).
//!
//! VERA20k takes the composition and the finished text from winit's `Ime`
//! events, and asks for an input method only while an edit takes keys:
//! the in-game line, the WOL lobby (`0x10F`), the WOL game room and LAN setup
//! (C2/C9, BC/BD), the LAN lobby (BB), Choose Map's search line, and VERA's
//! converted-save name edit. On Android they are the in-game line and the
//! focused `Edit` of a GUI page (the LAN lobby's chat and name box, the setup
//! room's chat, the WOL pages and lobby, the skirmish player name, Choose
//! Map's search line, and the Mods page's name dialog). Finished text goes
//! through each screen's own text path, as WM_IME_CHAR does.
//!
//! Player-name edits take no input method: NewEdit `0x00614B30` drops units at
//! or above 0x100 from them (`0x00615226..0x0061527A`, the byte-only filter),
//! so gamemd lets in typed keys as code-page bytes but no widened
//! input-method character such as Chinese.
//!
//! RESIDUAL: native's other NewEdits (login, page, buddy, saved-game
//! descriptions) also take IME input; on the desktop they keep plain key text.
//! In battle, native leaves the composition to the system's default IME window
//! (OwnerDraw__ServiceIMEMessage `0x00778030` passes the composition messages
//! to DefWindowProc). winit hides that window, so VERA20k draws the
//! composition after the typed text in the NewEdit composition colour.
//!
//! winit's web backend has no input-method support; in the browser `web::ime`
//! supplies these same events. RESIDUAL: there the candidate window opens at
//! the edit's left end plus the composition, not after the typed text.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::AppState;
#[cfg(not(target_os = "android"))]
use crate::app::frontend::fullscreen_movie::MoviePlayer;
#[cfg(not(target_os = "android"))]
use crate::app::frontend::movies_page::MoviesPage;
#[cfg(not(target_os = "android"))]
use crate::app::frontend::shell_art::ShellArt;
#[cfg(not(target_os = "android"))]
use crate::app::maps::Maps;
use crate::app::shell_saved_games::SavedGameInput;
use crate::ui::shell::geom::RectPx;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::Ime;

use crate::app::types::ImeTarget;

/// Current character count of a WOL login edit, including password fields,
/// so replacing a pre-filled or mistyped password clears the full field even
/// though the password text itself is never seeded into the system keyboard.
#[cfg(target_os = "horizon")]
fn wol_edit_char_len(
    dialogs: &crate::ui::shell::controller::DialogController,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
    control: u16,
) -> usize {
    use vera20k_gui::{Prop, Value};
    dialogs
        .control(dialog, control)
        .and_then(|node| dialogs.gui().get(node, Prop::Text).ok().flatten())
        .and_then(|value| match value {
            Value::Text(text) => Some(text.chars().count()),
            _ => None,
        })
        .unwrap_or(0)
}

/// What the focused edit already holds: the system keyboard opens on it.
#[cfg(target_os = "horizon")]
fn seed_text(
    frontend: &crate::app::frontend::state::FrontendState,
    saved_games: &crate::app::saved_games_page::SavedGamesPage,
    in_game_browser: Option<&crate::ui::skirmish_shell::SavedSeedBrowserState<std::path::PathBuf>>,
    dialogs: &crate::ui::shell::controller::DialogController,
    target: Option<ImeTarget>,
) -> String {
    let browser_edit = |browser: Option<
        &crate::ui::skirmish_shell::SavedSeedBrowserState<std::path::PathBuf>,
    >| browser.map(|browser| String::from_utf16_lossy(&browser.edit().units));
    match target {
        Some(ImeTarget::SkirmishPlayerName) => frontend.skirmish_shell_state.player_name().to_owned(),
        Some(ImeTarget::MainMenuConversionName) => {
            browser_edit(saved_games.browser()).unwrap_or_default()
        }
        Some(ImeTarget::InGameConversionName) => browser_edit(in_game_browser).unwrap_or_default(),
        Some(ImeTarget::ChooseMapSearch) => frontend
            .skirmish_shell_state
            .choose_map_modal()
            .map(|modal| modal.search.clone())
            .unwrap_or_default(),
        // A password never goes back into the system keyboard's buffer.
        Some(ImeTarget::WolLoginEdit {
            dialog,
            control,
            secret: false,
        }) => {
            use vera20k_gui::{Prop, Value};
            dialogs
                .control(dialog, control)
                .and_then(|node| dialogs.gui().get(node, Prop::Text).ok().flatten())
                .and_then(|value| match value {
                    Value::Text(text) => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// The edit that takes keys now, with its rectangle in window pixels.
/// The dialogs the key dispatch serves first leave none.
fn target(state: &AppState) -> Option<(ImeTarget, RectPx)> {
    if state.frontend.main_menu_dialog_open()
        || crate::app::input::coop_score::active(&state.frontend.chrome, &state.frontend.scores)
        || crate::app::frontend::preview_zoom::is_open(state.frontend.skirmish_aux.preview_zoom())
    {
        return None;
    }
    #[cfg(target_os = "horizon")]
    if let Some(target) = wol_login_edit(&state.platform, &state.frontend, &state.dialogs) {
        return Some(target);
    }
    #[cfg(not(target_os = "android"))]
    {
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        edit_target(
            &state.platform,
            &state.renderer,
            &state.shell_art,
            &state.frontend,
            &state.dialogs,
            &state.shell_layout,
            &state.maps,
            &state.movie_player,
            &state.movies,
            &state.match_state,
            rules,
            &state.process_assets,
            &state.strings,
            &state.settings,
            &state.saved_games,
            &state.exit,
        )
    }
    #[cfg(target_os = "android")]
    {
        edit_target(state)
    }
}

/// The desktop's and the browser's edits that take an input method.
#[cfg(not(target_os = "android"))]
fn edit_target<R>(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &ShellArt,
    frontend: &crate::app::frontend::state::FrontendState,
    dialogs: &crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    maps: &Maps,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &crate::app::match_runtime::state::MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    saved_games: &crate::app::saved_games_page::SavedGamesPage,
    exit: &crate::app::process_exit::ProcessExit,
) -> Option<(ImeTarget, RectPx)> {
    use crate::app::input::precedence::{InputLayer, ScreenPage};
    use crate::app::{App, GameScreen};
    use crate::render::shell_text::{ScissorRect, TextRect};
    use crate::ui::pause_menu::InGameMenuState;
    // The conversion edit owns the keys when a battlefield chat edit is
    // underneath it; a prompt over the name keeps the IME closed.
    let saved_browser = match frontend.chrome.screen() {
        GameScreen::MainMenu => saved_games.browser(),
        GameScreen::InGame => match_state.menus.saved_game_browser(),
        _ => None,
    };
    if let Some(browser) = saved_browser.filter(|browser| browser.is_naming_conversion()) {
        if !browser.edit().focused {
            return None;
        }
        let (target, layout) = match crate::app::input::precedence::input_layer(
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
        ) {
            InputLayer::Screen(ScreenPage::LoadSavedGame) => (
                ImeTarget::MainMenuConversionName,
                crate::app::frontend::shell_layout::load_saved_game_layout(
                    &renderer.gpu,
                    saved_games,
                    shell_layout,
                )
                .browser,
            ),
            InputLayer::Screen(ScreenPage::InGameShell(InGameMenuState::SavedGame(_))) => (
                ImeTarget::InGameConversionName,
                App::saved_game_layout(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    rules,
                    settings,
                    browser.mode,
                )?,
            ),
            _ => return None,
        };
        let rect = layout.name_edit?;
        // The launcher is in window pixels. An active-game shell's edit
        // shares the text's sidebar and match zoom before it reaches them.
        let rect = match crate::app::presentation::window_ui::shell_raster(
            platform,
            renderer,
            frontend.chrome.screen(),
            &match_state.match_presentation,
            settings,
            true,
        ) {
            Some(raster) => {
                let at = ScissorRect::of(TextRect::of(rect), raster);
                RectPx::new(at.x as i32, at.y as i32, at.w as i32, at.h as i32)
            }
            None => rect,
        };
        return Some((target, rect));
    }
    #[cfg(target_os = "horizon")]
    if platform.focus.window_active()
        && matches!(
            crate::app::input::precedence::input_layer(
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
            ),
            InputLayer::Screen(ScreenPage::Skirmish)
        )
        && crate::ui::skirmish_shell::page::player_name_focused(dialogs)
    {
        // Horizon uses a system keyboard that ignores the candidate position.
        return Some((
            ImeTarget::SkirmishPlayerName,
            RectPx {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
        ));
    }
    [
        (
            ImeTarget::CheatPanel,
            crate::app::cheat_panel_runtime::ime_edit_rect(
                frontend.chrome.screen(),
                match_state.cheat_panel(),
                match_state.menus.is_open(),
                match_state.paused(),
                match_state.is_input_locked(),
            ),
        ),
        (
            ImeTarget::InGameChat,
            crate::app::input::messages::ime_edit_rect(
                renderer,
                frontend.chrome.screen(),
                &match_state.messages,
            ),
        ),
        (
            ImeTarget::LanLobbyChat,
            crate::app::shell_lan::ime_chat_rect(
                &renderer.gpu,
                frontend.chrome.screen(),
                frontend.chrome.shell_route(),
                frontend.lan.as_ref(),
                dialogs,
                shell_layout,
                crate::app::frontend::shell_transition::blocks_shell_input(
                    &frontend.slide_context(),
                    exit,
                ),
            ),
        ),
        (
            ImeTarget::SetupChat,
            {
                let ctx = frontend
                    .setup_view_ctx(&match_state.session, match_state.session_mode());
                crate::app::input::multiplayer_setup::ime_chat_rect(
                    renderer,
                    frontend.chrome.screen(),
                    frontend.chrome.shell_route(),
                    frontend.skirmish_shell_state.choose_map_modal().is_some(),
                    crate::app::frontend::shell_transition::blocks_shell_input(
                        &frontend.slide_context(),
                        exit,
                    ),
                    &ctx,
                    dialogs,
                    shell_layout,
                    maps,
                    rules,
                    process_assets,
                    strings,
                )
            },
        ),
        (
            ImeTarget::WolLobbyEdit,
            {
                let wol_page_takes_input =
                    crate::app::input::precedence::route_page(frontend, saved_games, movies)
                        == crate::app::input::precedence::ScreenPage::Wol
                        && !crate::app::frontend::shell_transition::blocks_shell_input(
                            &frontend.slide_context(),
                            exit,
                        );
                crate::app::shell_wol::lobby::ime_edit_rect(
                    frontend.wol.as_ref(),
                    frontend.network_setup_protocol.as_ref(),
                    wol_page_takes_input,
                    &renderer.gpu,
                )
            },
        ),
        (
            ImeTarget::ChooseMapSearch,
            {
                let on_choose_map_screen = matches!(
                    crate::app::input::precedence::input_layer(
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
                    ),
                    crate::app::input::precedence::InputLayer::Screen(
                        crate::app::input::precedence::ScreenPage::NetworkSetup
                            | crate::app::input::precedence::ScreenPage::Skirmish
                    )
                );
                crate::app::shell_skirmish::choose_map_search_ime_rect(
                    platform,
                    renderer,
                    &frontend.chrome,
                    &frontend.skirmish_shell_state,
                    on_choose_map_screen,
                )
            },
        ),
        (
            ImeTarget::PlayProfiles,
            crate::app::shell_play_profiles::ime_edit_rect(
                &renderer.gpu,
                frontend.chrome.screen(),
                frontend.chrome.shell_route(),
                &frontend.play_profiles,
                dialogs,
                shell_layout,
                crate::app::frontend::shell_transition::blocks_shell_input(
                    &frontend.slide_context(),
                    exit,
                ),
            ),
        ),
    ]
    .into_iter()
    .find_map(|(target, rect)| rect.map(|rect| (target, rect)))
}

/// Android: the in-game line, else the focused `Edit` of a GUI page. The
/// keyboard shows for a tapped edit only: the pages focus their edits when
/// they open, and a tap arms the dialog the player means
/// (`ui::shell::controller`, `util::android_ime`).
#[cfg(target_os = "android")]
fn edit_target(state: &AppState) -> Option<(ImeTarget, RectPx)> {
    if let Some(rect) = crate::app::cheat_panel_runtime::ime_edit_rect(
        state.frontend.chrome.screen(),
        state.match_state.cheat_panel(),
        state.match_state.menus.is_open(),
        state.match_state.paused(),
        state.match_state.is_input_locked(),
    ) {
        return Some((ImeTarget::CheatPanel, rect));
    }
    if let Some(rect) = crate::app::input::messages::ime_edit_rect(
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.match_state.messages,
    ) {
        return Some((ImeTarget::InGameChat, rect));
    }
    if let Some((screen, edit)) = gui_edit(state)
        && (!screen.needs_tap() || gui_armed(state))
    {
        return Some((ImeTarget::Gui, edit.rect));
    }
    None
}

/// The Online login page and its account dialog use the shell's focused edit.
#[cfg(target_os = "horizon")]
fn wol_login_edit(
    platform: &crate::app::PlatformState,
    frontend: &crate::app::frontend::state::FrontendState,
    dialogs: &crate::ui::shell::controller::DialogController,
) -> Option<(ImeTarget, RectPx)> {
    use crate::ui::{wol_account, wol_login};
    use vera20k_gui::{NodeKind, Prop, Value};

    let visit = frontend.wol.as_ref()?;
    // Only the login page (and its account dialog) takes this edit.
    visit.login()?;
    if !platform.focus.window_active()
        || frontend.chrome.shell_route() != crate::app::shell_route::ShellRoute::Wol
    {
        return None;
    }
    let dialog = dialogs.top_id()?;
    if dialog != wol_login::DIALOG && dialog != wol_account::POPUP {
        return None;
    }
    let control = dialogs.focused_control(dialog)?;
    let node = dialogs.control(dialog, control)?;
    let gui = dialogs.gui();
    if gui.tree().kind(node).ok()? != NodeKind::Edit {
        return None;
    }
    let rect = gui.tree().screen_rect(node).ok()?;
    let secret = control == wol_login::PASSWORD
        || matches!(
            gui.get(node, Prop::Password).ok().flatten(),
            Some(Value::Bool(true))
        );
    Some((
        ImeTarget::WolLoginEdit {
            dialog,
            control,
            secret,
        },
        RectPx::new(rect.x, rect.y, rect.w, rect.h),
    ))
}

#[cfg(target_os = "horizon")]
fn edit_under_pointer(
    found: Option<(ImeTarget, RectPx)>,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    dialogs: &crate::ui::shell::controller::DialogController,
    input: &crate::app::input::state::MatchInputState,
) -> Option<ImeTarget> {
    let (target, rect) = found?;
    let (x, y) = input.cursor_px();
    if target == ImeTarget::SkirmishPlayerName {
        return crate::ui::skirmish_shell::page::over_name(dialogs, x, y).then_some(target);
    }
    let rect = if target == ImeTarget::ChooseMapSearch {
        crate::app::frontend::shell_layout::choose_map_layout(
            renderer,
            frontend.chrome.screen(),
            frontend.chrome.shell_route(),
            &frontend.skirmish_shell_state,
        )
        .map_search
    } else {
        rect
    };
    let (x, y) = if *frontend.chrome.screen() == crate::app::GameScreen::MainMenu {
        (x, y)
    } else {
        let (x, y) = input.window_cursor_position(renderer.tactical_zoom(frontend.chrome.screen()));
        (x.floor() as i32, y.floor() as i32)
    };
    rect.contains(x, y).then_some(target)
}

/// A complete click on the same edit opens the keyboard, even if it was
/// already focused. A programmatic focus change alone only enables IME.
#[cfg(target_os = "horizon")]
pub(crate) fn pointer_button_opens_keyboard<R>(
    platform: &mut crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &ShellArt,
    frontend: &crate::app::frontend::state::FrontendState,
    dialogs: &crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    maps: &Maps,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &crate::app::match_runtime::state::MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    saved_games: &crate::app::saved_games_page::SavedGamesPage,
    strings: &crate::app::strings::Strings,
    exit: &crate::app::process_exit::ProcessExit,
    pressed: bool,
) -> bool {
    let found = if frontend.main_menu_dialog_open()
        || crate::app::input::coop_score::active(&frontend.chrome, &frontend.scores)
        || crate::app::frontend::preview_zoom::is_open(frontend.skirmish_aux.preview_zoom())
    {
        None
    } else if let Some(found) = wol_login_edit(platform, frontend, dialogs) {
        Some(found)
    } else {
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                frontend.chrome.shell_route(),
                frontend.chrome.screen(),
            ),
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        edit_target(
            platform,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            maps,
            movie_player,
            movies,
            match_state,
            rules,
            process_assets,
            strings,
            settings,
            saved_games,
            exit,
        )
    };
    let edit = edit_under_pointer(found, renderer, frontend, dialogs, &match_state.input);
    if pressed {
        platform.ime.set_horizon_pointer_edit(edit);
        return false;
    }
    if platform
        .ime
        .take_horizon_pointer_edit()
        .is_some_and(|down| Some(down) == edit)
    {
        log::info!("Switch keyboard requested for {edit:?}");
        return true;
    }
    false
}

#[cfg(target_os = "horizon")]
pub(crate) fn cancel_pointer(ime: &mut crate::app::types::ImeState) {
    ime.set_horizon_pointer_edit(None);
}

/// Ask for an input method exactly while a supported edit takes keys
/// (`0x00778180` / `0x007781A0`), and keep the system's candidate window at
/// that edit.
pub(crate) fn sync(state: &mut AppState) {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    for ime in crate::web::ime::take_events() {
        event(state, ime);
    }
    let found = target(state);
    let target = found.map(|(target, _)| target);
    let focus_changed = state.platform.ime.target() != target;
    // The keyboard opens on what the edit holds, so confirming returns the
    // whole value and the caller replaces the edit rather than appending.
    // Refresh while an edit remains targeted so re-opening the keyboard on the
    // same edit starts from its updated text (passwords stay empty).
    #[cfg(target_os = "horizon")]
    let seed = target
        .map(|_| {
            seed_text(
                &state.frontend,
                &state.saved_games,
                state.match_state.menus.saved_game_browser(),
                &state.dialogs,
                target,
            )
        })
        .unwrap_or_default();
    let platform = &mut state.platform;
    let ime = &mut platform.ime;
    if focus_changed {
        if target.is_none() {
            crate::util::android_ime::clear_armed();
        }
        log::info!("IME target {target:?}");
        ime.cancel();
        ime.set_target(target);
    }
    if ime.allowed() != target.is_some() || (cfg!(target_os = "horizon") && focus_changed) {
        ime.set_allowed(target.is_some());
        #[cfg(target_os = "horizon")]
        {
            platform.window.set_ime_initial_text(&seed);
            ime.set_horizon_seed(seed.clone());
        }
        #[cfg(target_os = "horizon")]
        platform.window.set_ime_purpose(
            if matches!(target, Some(ImeTarget::WolLoginEdit { secret: true, .. })) {
                winit::window::ImePurpose::Password
            } else {
                winit::window::ImePurpose::Normal
            },
        );
        platform.window.set_ime_allowed(ime.allowed());
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        crate::web::ime::set_allowed(ime.allowed());
    }
    #[cfg(target_os = "horizon")]
    if target.is_some() && ime.horizon_seed() != seed {
        platform.window.set_ime_initial_text(&seed);
        ime.set_horizon_seed(seed);
    }
    if let Some((_, rect)) = found
        && ime.area() != Some(rect)
    {
        ime.set_area(rect);
        platform.window.set_ime_cursor_area(
            PhysicalPosition::new(rect.x, rect.y),
            PhysicalSize::new(rect.w.max(1) as u32, rect.h.max(1) as u32),
        );
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        crate::web::ime::set_area(rect.x, rect.y, rect.w.max(1) as u32, rect.h.max(1) as u32);
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    if ime.allowed() {
        crate::web::ime::keep_focus();
    }
    #[cfg(target_os = "android")]
    android::sync(state, target);
}

/// Android: whether the soft keyboard is up, which keeps the frame loop polling
/// (the input method's commits do not wake winit, winit#4673).
#[cfg(target_os = "android")]
pub(crate) fn keyboard_active(state: &AppState) -> bool {
    state.platform.ime.allowed()
}

/// Android: a GUI page's focused `Edit`, as the platform's buffer needs it.
#[cfg(target_os = "android")]
struct GuiEdit {
    text: String,
    /// The caret, in characters, as `Prop::Caret` holds it.
    caret: usize,
    /// The edit's rectangle in window pixels.
    rect: RectPx,
    /// The edit hides its text (a password box).
    secret: bool,
    /// The edit admits single-byte ASCII only (never CJK composition).
    byte_only: bool,
}

/// Android: the GUI page whose focused edit takes text now, and how its text
/// reaches that page.
#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GuiScreen {
    LanLobby,
    SetupRoom,
    /// The WOL pages on the shell's stack: welcome, login, the room, the buddy
    /// list and Options.
    WolPages,
    /// The WOL lobby's own dialog (`0x113`), which keeps its own GUI tree.
    WolLobby,
    Skirmish,
    /// VERA's Setups page and the saved-seed browser, which keep their own
    /// widget trees (`SavedSeedBrowserState::ime_ui`).
    Setups,
    ChooseMap,
    /// The main menu's saved-game browser, while a conversion asks for a name.
    LoadSavedGame,
    /// The in-game saved-game browser, likewise.
    InGameSavedGame,
    /// The Mods page's name dialog (New Mod, Rename Mod), which focuses its
    /// edit when it opens.
    ModName,
    /// The Play Profiles page's inline search / rename edit bar.
    PlayProfiles,
}

#[cfg(target_os = "android")]
impl GuiScreen {
    /// Android shows the keyboard for a tapped edit only, on the pages that
    /// give their edit the focus when they open. The WOL lobby and the
    /// saved-game browsers are reached by the tap or the prompt that opened
    /// them, so their edits ask for the keyboard themselves.
    fn needs_tap(self) -> bool {
        matches!(
            self,
            Self::LanLobby
                | Self::SetupRoom
                | Self::WolPages
                | Self::WolLobby
                | Self::Skirmish
                | Self::ChooseMap
                | Self::PlayProfiles
        )
    }
}

/// Android: the page whose GUI owns the focused edit, with that page's tree.
#[cfg(target_os = "android")]
fn gui_screen(state: &AppState) -> Option<(GuiScreen, &vera20k_gui::Gui)> {
    use crate::app::input::precedence::{InputLayer, ScreenPage, input_layer};
    use crate::ui::pause_menu::InGameMenuState;
    let shell = &state.dialogs;
    // A Choose Map modal takes the keys over the page that opened it.
    let chooser = state
        .frontend
        .skirmish_shell_state
        .choose_map_modal()
        .is_some_and(|modal| modal.message_box.is_none() && !modal.is_hidden());
    match input_layer(
        &state.platform,
        &state.renderer,
        &state.shell_art,
        &state.frontend,
        &state.movie_player,
        &state.movies,
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        &state.settings,
        &state.saved_games,
        &state.exit,
    ) {
        InputLayer::Screen(ScreenPage::LanLobby) => Some((GuiScreen::LanLobby, shell.gui())),
        InputLayer::Screen(ScreenPage::NetworkSetup | ScreenPage::Skirmish) if chooser => {
            Some((GuiScreen::ChooseMap, shell.gui()))
        }
        InputLayer::Screen(ScreenPage::NetworkSetup) => Some((GuiScreen::SetupRoom, shell.gui())),
        // VERA's Setups page (and the saved-seed browser) draw in their own
        // trees: the platform's text goes to the page's own key path.
        InputLayer::Screen(ScreenPage::Skirmish)
            if state.frontend.skirmish_shell_state.setups_browser().is_some() =>
        {
            let browser = state
                .frontend
                .skirmish_shell_state
                .setups_browser()?;
            Some((GuiScreen::Setups, browser.ime_ui().gui()))
        }
        InputLayer::Screen(ScreenPage::Skirmish)
            if state
                .frontend
                .skirmish_shell_state
                .saved_seed_browser()
                .is_some() =>
        {
            let browser = state
                .frontend
                .skirmish_shell_state
                .saved_seed_browser()?;
            Some((GuiScreen::Setups, browser.ime_ui().gui()))
        }
        InputLayer::Screen(ScreenPage::Skirmish) => Some((GuiScreen::Skirmish, shell.gui())),
        InputLayer::Screen(ScreenPage::Wol) if lobby_shows(state) => Some((
            GuiScreen::WolLobby,
            crate::app::shell_wol::lobby::ime_gui(state.frontend.wol.as_ref())?,
        )),
        InputLayer::Screen(ScreenPage::Wol) => Some((GuiScreen::WolPages, shell.gui())),
        InputLayer::Screen(ScreenPage::Mods) if state.frontend.mods.name_dialog().is_some() => {
            Some((GuiScreen::ModName, shell.gui()))
        }
        // The page's one edit box (search, or the rename draft) is always
        // there while it is open.
        InputLayer::Screen(ScreenPage::PlayProfiles) if state.frontend.play_profiles.is_open() => {
            Some((GuiScreen::PlayProfiles, shell.gui()))
        }
        InputLayer::Screen(ScreenPage::LoadSavedGame) => Some((
            GuiScreen::LoadSavedGame,
            state.saved_games.browser()?.ui.gui(),
        )),
        InputLayer::Screen(ScreenPage::InGameShell(InGameMenuState::SavedGame(_))) => Some((
            GuiScreen::InGameSavedGame,
            state
                .match_state.menus.saved_game_browser()?
                .ui
                .gui(),
        )),
        _ => None,
    }
}

/// Android: a GUI tree's focused edit, or none when it holds the focus
/// somewhere else or nowhere.
#[cfg(target_os = "android")]
fn focused_edit(gui: &vera20k_gui::Gui) -> Option<GuiEdit> {
    use vera20k_gui::{NodeKind, Prop, Value};
    let node = gui.focus()?;
    if gui.tree().kind(node).ok()? != NodeKind::Edit {
        return None;
    }
    let text = match gui.get(node, Prop::Text).ok().flatten() {
        Some(Value::Text(text)) => text.clone(),
        _ => String::new(),
    };
    let caret = match gui.get(node, Prop::Caret).ok().flatten() {
        Some(Value::Int(caret)) => usize::try_from(*caret).unwrap_or(0),
        _ => text.chars().count(),
    };
    let rect = gui.tree().screen_rect(node).ok()?;
    let secret = matches!(
        gui.get(node, Prop::Password).ok().flatten(),
        Some(Value::Bool(true))
    );
    let byte_only = matches!(
        gui.get(node, Prop::ByteOnly).ok().flatten(),
        Some(Value::Bool(true))
    );
    Some(GuiEdit {
        text,
        caret,
        rect: RectPx::new(rect.x, rect.y, rect.w, rect.h),
        secret,
        byte_only,
    })
}

/// Android: the focused edit of the page that takes text now.
#[cfg(target_os = "android")]
fn gui_edit(state: &AppState) -> Option<(GuiScreen, GuiEdit)> {
    let (screen, gui) = gui_screen(state)?;
    Some((screen, focused_edit(gui)?))
}

/// Android: the shell dialog whose edit the player tapped; a page's own edits
/// then take the keyboard (`util::android_ime::arm`).
#[cfg(target_os = "android")]
fn gui_armed(state: &AppState) -> bool {
    let shell = &state.frontend.skirmish_shell_state;
    let controller = gui_screen(state).and_then(|(screen, _)| match screen {
        GuiScreen::Setups => shell
            .setups_browser()
            .map(|browser| browser.ime_ui())
            .or_else(|| {
                shell
                    .saved_seed_browser()
                    .map(|browser| browser.ime_ui())
            }),
        _ => None,
    });
    let armed = |id: u16| crate::util::android_ime::armed(id);
    let by_screen = gui_screen(state).map(|(screen, _)| match screen {
        GuiScreen::Setups => controller
            .and_then(|controller| controller.top_id())
            .map(|dialog| armed(dialog.0)),
        // The WOL lobby keeps its own tree (`0x113`); the WOL pages keep
        // theirs on the shell's stack.
        GuiScreen::WolLobby => Some(armed(crate::ui::wol_lobby::DIALOG.0)),
        GuiScreen::WolPages => {
            crate::app::shell_wol::page::armed_dialog(state.frontend.wol.as_ref()).map(armed)
        }
        _ => None,
    });
    by_screen
        .flatten()
        .unwrap_or_else(|| state.dialogs.top_id().is_some_and(|dialog| armed(dialog.0)))
}

/// Android: the WOL lobby's own dialog (`0x113`) takes the keys, with no page
/// dialog over it: its edits live in the lobby's own GUI tree, beside the
/// shell's stack.
#[cfg(target_os = "android")]
fn lobby_shows(state: &AppState) -> bool {
    crate::app::shell_wol::wol_page_is_lobby(state.frontend.wol.as_ref())
        && !crate::app::shell_wol::page::open(state.frontend.wol.as_ref())
        && !crate::app::frontend::shell_transition::blocks_shell_input(
            &state.frontend.slide_context(),
            &state.exit,
        )
}

/// Android: one typed character, or Backspace, into the focused GUI page's
/// edit, through that page's own key path.
#[cfg(target_os = "android")]
fn gui_key(state: &mut AppState, code: Option<winit::keyboard::KeyCode>, text: Option<&str>) {
    let Some((screen, _)) = gui_screen(state) else {
        return;
    };
    match screen {
        GuiScreen::LanLobby => {
            crate::app::online_driver::lan::route(
                state,
                crate::app::shell_lan::LanInput::Press(code, text),
            );
        }
        GuiScreen::SetupRoom => {
            crate::app::online_driver::setup::route(
                state,
                crate::app::input::multiplayer_setup::SetupInput::Press(code, text),
            );
        }
        // The WOL pages route the key to the top page's own input path.
        GuiScreen::WolPages | GuiScreen::WolLobby => {
            let key = crate::app::online_driver::wol::WolCall::Key {
                code,
                pressed: true,
                text,
            };
            crate::app::online_driver::wol::route(state, key);
        }
        GuiScreen::Skirmish => {
            // The page's own key path takes a physical code; a soft keyboard's
            // text goes through its text argument with Enter as the code.
            let code = code.unwrap_or(winit::keyboard::KeyCode::Enter);
            crate::app::shell_skirmish::handle_skirmish_shell_key_input(
                &state.platform,
                &state.renderer.bit_font,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                code,
                text,
            );
        }
        GuiScreen::Setups => {
            if state.frontend.skirmish_shell_state.setups_browser().is_some() {
                let mut sounds = crate::app::ui_sound::UiSounds::default();
                crate::app::shell_skirmish_setups::handle_skirmish_setups_key(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.skirmish_aux,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &state.maps,
                    &state.match_state.input,
                    &state.strings,
                    &mut sounds,
                    code,
                    text,
                );
                crate::app::ui_sound::play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            } else {
                let mut sounds = crate::app::ui_sound::UiSounds::default();
                crate::app::shell_saved_seeds::handle_saved_seed_browser_key(
                    state.config.game_config(),
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.skirmish_aux,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &state.maps,
                    &state.match_state.session,
                    &mut state.match_state.sim_runtime,
                    &mut state.process_assets,
                    &state.strings,
                    &mut state.random,
                    &mut sounds,
                    code,
                    text,
                );
                crate::app::ui_sound::play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
        }
        GuiScreen::ChooseMap => match code {
            Some(winit::keyboard::KeyCode::Backspace) => {
                crate::app::App::choose_map(
                    state,
                    crate::app::shell_driver::ChooseMapInput::Backspace,
                );
            }
            _ => {
                if let Some(text) = text {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    let on_choose_map_screen = matches!(
                        crate::app::input::precedence::input_layer(
                            &state.platform,
                            &state.renderer,
                            &state.shell_art,
                            &state.frontend,
                            &state.movie_player,
                            &state.movies,
                            &state.match_state,
                            rules,
                            &state.settings,
                            &state.saved_games,
                            &state.exit,
                        ),
                        crate::app::input::precedence::InputLayer::Screen(
                            crate::app::input::precedence::ScreenPage::NetworkSetup
                                | crate::app::input::precedence::ScreenPage::Skirmish
                        )
                    );
                    crate::app::shell_skirmish::choose_map_search_text(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                        &state.maps,
                        on_choose_map_screen,
                        text,
                    );
                }
            }
        },
        // The saved-game loop takes the key on the menu's page and in the
        // in-game dialog alike.
        GuiScreen::LoadSavedGame | GuiScreen::InGameSavedGame => {
            crate::app::App::saved_game_input(state, SavedGameInput::Key { code, text })
        }
        GuiScreen::ModName => {
            let on_mods_page = crate::app::input::precedence::route_page(
                &state.frontend,
                &state.saved_games,
                &state.movies,
            ) == crate::app::input::precedence::ScreenPage::Mods;
            crate::app::shell_mods::name_dialog_input(
                &state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.frontend.mods,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                on_mods_page,
                code,
                text,
            );
        }
        GuiScreen::PlayProfiles => {
            if let Some(action) = crate::app::shell_play_profiles::handle_play_profiles_key(
                &mut state.platform,
                &state.config,
                &mut state.renderer,
                &mut state.shell_art,
                &mut state.shell_layout,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.match_state.match_presentation,
                &mut state.frontend.play_profiles,
                &mut state.dialogs,
                &mut state.process_assets,
                &state.strings,
                &mut state.settings,
                code,
                text,
            ) {
                crate::app::shell_play_profiles::finish_play_profiles_action(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.play_profiles,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.audio,
                    &state.settings,
                    action,
                );
            }
        }
    }
}

/// Android: the input method edits its own buffer (`util::android_ime`), so
/// seed it from the focused edit and turn each change into committed text.
#[cfg(target_os = "android")]
mod android {
    use super::*;

    /// The focused edit's text and caret, whichever screen owns it, whether it
    /// hides what it holds (a password box), and whether it is ASCII-only.
    fn seed(state: &AppState, focused: ImeTarget) -> Option<(String, usize, bool, bool)> {
        match focused {
            ImeTarget::CheatPanel => state
                .match_state
                .cheat_panel()
                .focused_field_ime_state()
                .map(|(text, caret, byte_only)| (text.to_owned(), caret, false, byte_only)),
            ImeTarget::InGameChat => {
                crate::app::input::messages::ime_edit_state(&state.match_state.messages)
                    .map(|(text, caret)| (text, caret, false, false))
            }
            ImeTarget::Gui => {
                let (_, edit) = gui_edit(state)?;
                Some((edit.text, edit.caret, edit.secret, edit.byte_only))
            }
        }
    }

    pub(super) fn sync(state: &mut AppState, target: Option<ImeTarget>) {
        let Some(focused) = target else {
            // Hide once, on the way out: re-issuing it every idle frame fights
            // the next edit's show request.
            if state.platform.ime.clear_android() {
                crate::util::android_ime::hide();
            }
            return;
        };
        let Some((text, cursor, secret, byte_only)) = seed(state, focused) else {
            return;
        };
        // A password box tells the input method to stop learning and suggesting
        // it (`ES_PASSWORD`, `0x00614FDC`); the flag follows the focus, so the
        // username next door keeps its suggestions.
        if state.platform.ime.update_android_secret(secret) {
            crate::util::android_ime::set_secret(secret);
        }
        // A tap on an edit asks for the keyboard again, with the edit's text:
        // the player may have collapsed the keyboard with its own hide button,
        // which the engine never sees.
        if crate::util::android_ime::take_show_request()
            || state.platform.ime.android_target() != Some(focused)
        {
            crate::util::android_ime::set_state(&text, cursor);
            state.platform.ime.start_android_seed(focused, text);
            crate::util::android_ime::show();
            return;
        }
        // The platform keeps the previous edit's text for a while after the
        // seed, and its soft keyboard may ignore the first show request after
        // the previous edit closed. Re-assert both until it echoes the seed;
        // text it still reports afterwards is stale, adopted as the baseline so
        // an old message is never typed into the new edit.
        if !state.platform.ime.android_synced() {
            let current = crate::util::android_ime::state();
            if current.text == state.platform.ime.android_text() {
                state.platform.ime.set_android_synced(true);
                return;
            }
            if state.platform.ime.take_android_reseed() {
                crate::util::android_ime::set_state(state.platform.ime.android_text(), cursor);
                crate::util::android_ime::show();
                return;
            }
            state.platform.ime.set_android_text(current.text);
            state.platform.ime.set_android_synced(true);
            return;
        }
        let current = crate::util::android_ime::state();
        // The composing range is the input method's, not the game's: hold it
        // back from the commits and hand it to the drawing paths instead.
        // Byte-only ASCII fields keep the full text committed so Android's
        // spellcheck `setComposingRegion` on focus never deletes existing text.
        let (committed, preedit) = crate::util::android_ime::committed_and_preedit(
            &current.text,
            current.compose,
            current.cursor,
            byte_only,
        );
        state.platform.ime.set_preedit(
            preedit
                .as_ref()
                .map(|(text, _)| text.clone())
                .unwrap_or_default(),
            preedit.as_ref().map_or(0, |(_, caret)| *caret),
        );
        if committed == state.platform.ime.android_text() && (preedit.is_some() || committed == text)
        {
            return;
        }
        if committed != state.platform.ime.android_text() {
            let (removed, inserted) =
                crate::util::android_ime::edit_of(state.platform.ime.android_text(), &committed);
            state.platform.ime.set_android_text(committed);
            // The shell edit deletes whole characters. In-game chat pops one
            // UTF-16 unit at a time and its caret is always at the end.
            let backspaces = match focused {
                ImeTarget::Gui | ImeTarget::CheatPanel => removed,
                ImeTarget::InGameChat => {
                    text.chars().rev().take(removed).map(char::len_utf16).sum()
                }
            };
            for _ in 0..backspaces {
                backspace(state, focused);
            }
            if !inserted.is_empty() {
                commit(state, &inserted);
            }
        }
        // The edit is the authority on what it holds. When it refused a
        // character the platform sent (the LAN name box's byte-only filter, a
        // length cap), the baseline advances but the edit does not, and the
        // next Backspace would remove the character before the one the player
        // meant. Re-seed the platform from the edit instead. Skip while a
        // composition is open: re-seeding would fight the input method's own
        // buffer.
        if preedit.is_none()
            && let Some((text, cursor, _, _)) = seed(state, focused)
            && let Some(resync) =
                crate::util::android_ime::resync_to(&text, state.platform.ime.android_text())
        {
            crate::util::android_ime::set_state(&text, cursor);
            state.platform.ime.set_android_text(resync);
        }
    }

    /// One Backspace, through the screen's own key path.
    fn backspace(state: &mut AppState, focused: ImeTarget) {
        match focused {
            ImeTarget::CheatPanel => state.match_state.cheat_panel_mut().backspace_focused(),
            ImeTarget::InGameChat => crate::app::input_driver::chat_backspace(state),
            ImeTarget::Gui => gui_key(state, Some(winit::keyboard::KeyCode::Backspace), None),
        }
    }
}

/// One winit `Ime` event.
pub(crate) fn event(state: &mut AppState, event: Ime) {
    match event {
        Ime::Preedit(text, cursor) => {
            let composition: Vec<u16> = text.encode_utf16().collect();
            // winit reports the cursor as byte offsets, or none when hidden.
            let cursor = cursor
                .and_then(|(start, _)| text.get(..start))
                .map_or(composition.len(), |prefix| prefix.encode_utf16().count());
            state.platform.ime.set_preedit(composition, cursor);
            if target(state).is_some_and(|(target, _)| target == ImeTarget::InGameChat) {
                crate::app::input_driver::chat_composition_changed(
                    &state.platform.ime,
                    &mut state.match_state,
                );
            }
        }
        Ime::Commit(text) => {
            state.platform.ime.cancel();
            commit(state, &text);
        }
        Ime::Disabled => state.platform.ime.cancel(),
        Ime::Enabled => {}
    }
    state.platform.window.request_redraw();
}

/// WM_IME_CHAR's consumers: each screen's own text path.
fn commit(state: &mut AppState, text: &str) {
    match target(state).map(|(target, _)| target) {
        Some(ImeTarget::CheatPanel) => {
            state.match_state.cheat_panel_mut().insert_text(text);
        }
        Some(ImeTarget::InGameChat) => crate::app::input_driver::chat_commit_text(state, text),
        #[cfg(not(target_os = "android"))]
        Some(ImeTarget::LanLobbyChat) => {
            crate::app::online_driver::lan::route(
                state,
                crate::app::shell_lan::LanInput::Press(None, Some(text)),
            );
        }
        #[cfg(not(target_os = "android"))]
        Some(ImeTarget::SetupChat) => {
            crate::app::online_driver::setup::route(
                state,
                crate::app::input::multiplayer_setup::SetupInput::Press(None, Some(text)),
            );
        }
        #[cfg(not(target_os = "android"))]
        Some(ImeTarget::WolLobbyEdit) => {
            crate::app::online_driver::wol::route(
                state,
                crate::app::online_driver::wol::WolCall::LobbyKey(None, Some(text)),
            );
        }
        #[cfg(not(target_os = "android"))]
        Some(ImeTarget::ChooseMapSearch) => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            let on_choose_map_screen = matches!(
                crate::app::input::precedence::input_layer(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    &state.frontend,
                    &state.movie_player,
                    &state.movies,
                    &state.match_state,
                    rules,
                    &state.settings,
                    &state.saved_games,
                    &state.exit,
                ),
                crate::app::input::precedence::InputLayer::Screen(
                    crate::app::input::precedence::ScreenPage::NetworkSetup
                        | crate::app::input::precedence::ScreenPage::Skirmish
                )
            );
            #[cfg(target_os = "horizon")]
            {
                let seed = state.platform.ime.take_horizon_seed();
                if text == seed {
                    return;
                }
                crate::app::shell_skirmish::choose_map_search_input(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.dialogs,
                    &state.maps,
                    on_choose_map_screen,
                    vera20k_gui::InputEvent::Key(vera20k_gui::Key::End),
                );
                let clear_len = state
                    .frontend
                    .skirmish_shell_state
                    .choose_map_modal()
                    .map_or(0, |modal| modal.search.chars().count());
                for _ in 0..clear_len {
                    crate::app::App::choose_map(
                        state,
                        crate::app::shell_driver::ChooseMapInput::Backspace,
                    );
                }
            }
            crate::app::shell_skirmish::choose_map_search_text(
                &state.platform,
                &state.renderer,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                &state.maps,
                on_choose_map_screen,
                text,
            );
        }
        #[cfg(target_os = "horizon")]
        Some(ImeTarget::WolLoginEdit {
            dialog,
            control,
            secret,
        }) => {
            let seed = state.platform.ime.take_horizon_seed();
            if !secret && text == seed {
                return;
            }
            // Move the caret to the end before clearing by the edit's current
            // text length so a USB-moved caret never leaves trailing text, and
            // password fields (whose `seed` stays empty) clear completely.
            let clear_len = wol_edit_char_len(&state.dialogs, dialog, control);
            let key = |code, text| crate::app::online_driver::wol::WolCall::Key {
                code,
                pressed: true,
                text,
            };
            crate::app::online_driver::wol::route(
                state,
                key(Some(winit::keyboard::KeyCode::End), None),
            );
            for _ in 0..clear_len {
                crate::app::online_driver::wol::route(
                    state,
                    key(Some(winit::keyboard::KeyCode::Backspace), None),
                );
            }
            crate::app::online_driver::wol::route(state, key(None, Some(text)));
        }
        #[cfg(target_os = "horizon")]
        Some(ImeTarget::SkirmishPlayerName) => {
            let frontend = &mut state.frontend;
            crate::ui::skirmish_shell::page::replace_player_name(
                &mut state.dialogs,
                &mut frontend.skirmish_shell_state,
                text,
                |text| state.renderer.bit_font.text_width(text),
            );
            state
                .platform
                .window
                .set_ime_initial_text(frontend.skirmish_shell_state.player_name());
        }
        #[cfg(not(target_os = "android"))]
        Some(target @ (ImeTarget::MainMenuConversionName | ImeTarget::InGameConversionName)) => {
            #[cfg(target_os = "horizon")]
            {
                let seed = state.platform.ime.take_horizon_seed();
                if text == seed {
                    return;
                }
                let clear_len = match target {
                    ImeTarget::MainMenuConversionName => state
                        .saved_games
                        .browser()
                        .map_or(0, |browser| browser.edit().units.len()),
                    ImeTarget::InGameConversionName => state
                        .match_state
                        .menus
                        .saved_game_browser()
                        .map_or(0, |browser| browser.edit().units.len()),
                    _ => 0,
                };
                let key = |code: winit::keyboard::KeyCode| SavedGameInput::Key {
                    code: Some(code),
                    text: None,
                };
                crate::app::App::saved_game_input(state, key(winit::keyboard::KeyCode::End));
                for _ in 0..clear_len {
                    crate::app::App::saved_game_input(
                        state,
                        key(winit::keyboard::KeyCode::Backspace),
                    );
                }
            }
            #[cfg(not(target_os = "horizon"))]
            let _ = target;
            crate::app::App::saved_game_input(
                state,
                SavedGameInput::Key {
                    code: None,
                    text: Some(text),
                },
            );
        }
        #[cfg(not(target_os = "android"))]
        Some(ImeTarget::PlayProfiles) => {
            let _ = crate::app::shell_play_profiles::handle_play_profiles_key(
                &mut state.platform,
                &state.config,
                &mut state.renderer,
                &mut state.shell_art,
                &mut state.shell_layout,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.match_state.match_presentation,
                &mut state.frontend.play_profiles,
                &mut state.dialogs,
                &mut state.process_assets,
                &state.strings,
                &mut state.settings,
                None,
                Some(text),
            );
        }
        #[cfg(target_os = "android")]
        Some(ImeTarget::Gui) => gui_key(state, None, Some(text)),
        None => {}
    }
}
