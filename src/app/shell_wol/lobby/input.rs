//! Dialog `0x113`'s geometry and input: its children and the popups on
//! their layouts, key presses and the pointer, all through the lobby's
//! widget tree, with the effects they ask of the app.

use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_transition;
use crate::app::{App, AppState};
use crate::ui::shell::geom::ShellScale;
use crate::ui::wol_lobby::*;
use winit::keyboard::KeyCode;

use super::{WolLobby, dispatch, layout, lobby, lobby_mut, modern_lobby};
use crate::app::frontend::state::FrontendState;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, play_ui_sounds};
use crate::render::gpu::GpuContext;

/// Puts `0x113`'s children and the open popup's on their layouts, the
/// lists in range and the edits' carets in view (text widths in the box's
/// authored pixels).
pub(crate) fn sync(
    shell_art: &ShellArt,
    mut wol: Option<&mut crate::app::shell_wol::WolVisit>,
    account: &crate::app::frontend::online_owners::WolAccountOwner,
    buddies: &crate::app::shell_wol::buddies::WolBuddies,
    lobby_globals: &super::WolLobbyGlobals,
    wol_art: &crate::app::frontend::online_owners::WolArtOwner,
    strings: &Strings,
    renderer: &RendererState,
) {
    let layout = layout(wol.as_deref(), &renderer.gpu);
    let create = create_layout(wol.as_deref(), &renderer.gpu);
    let password = password_layout(wol.as_deref(), &renderer.gpu);
    let filter = lobby_globals.room_filter;
    let font = &renderer.bit_font;
    let Some(lobby) = wol
        .as_deref_mut()
        .and_then(|visit| visit.lobby.as_deref_mut())
    else {
        return;
    };
    let ui = &mut lobby.ui;
    ui.sync(&layout);
    ui.set_filter(filter);
    let create_popup = ui
        .popup
        .as_ref()
        .is_some_and(|popup| popup.create.is_some());
    ui.sync_popup(|id| match create_popup {
        true => create_rect(&create, id),
        false => password.rect_of(id),
    });
    ui.scroll_edits(&|text| font.text_width(text));
    super::player_card::sync(
        shell_art,
        wol,
        account,
        buddies,
        lobby_globals,
        wol_art,
        strings,
        &renderer.gpu,
    );
}

/// The lobby's own dialog tree (`0x113` and its popups), while the lobby page
/// takes the keys: `handle_wol_key` reaches [`key_press`] with no page dialog
/// over it, so its edits are the ones the input method edits
/// (`app::input::ime`).
#[cfg(target_os = "android")]
pub(crate) fn ime_gui(state: &AppState) -> Option<&vera20k_gui::Gui> {
    lobby(state.frontend.wol.as_ref())
        .filter(|lobby| lobby.interactive())
        .map(|lobby| lobby.ui.gui())
}

/// The NewEdit that takes keys, for the input method (`app::input::ime`):
/// `handle_wol_key` reaches [`key_press`] with the lobby page up, no page
/// dialog and no popup. It is the chat edit while the chat shows, else VERA's
/// room search. Android routes every GUI edit through `ImeTarget::Gui`.
#[cfg(not(target_os = "android"))]
pub(crate) fn ime_edit_rect(
    frontend: &FrontendState,
    movies: &MoviesPage,
    exit: &crate::app::process_exit::ProcessExit,
    saved_games: &SavedGamesPage,
    gpu: &GpuContext,
) -> Option<crate::ui::shell::geom::RectPx> {
    lobby(frontend.wol.as_ref())
        .filter(|_| takes_input(frontend, movies, exit, saved_games))
        .map(|lobby| {
            let edit = if lobby.ui.shows_chat() { CHAT } else { SEARCH };
            layout(frontend.wol.as_ref(), gpu)
                .control_rect(edit)
                .unwrap_or_default()
        })
}

/// The lobby page itself takes the player's input: no slide, Quick Match's
/// `0x130`, page dialog, popup, player card, box or wait is over it. VERA's
/// join of a room the player waits for ([`super::join_next_room`]) runs only
/// then, as Join would.
pub(super) fn takes_input(
    frontend: &FrontendState,
    movies: &MoviesPage,
    exit: &crate::app::process_exit::ProcessExit,
    saved_games: &SavedGamesPage,
) -> bool {
    crate::app::input::precedence::route_page(frontend, saved_games, movies)
        == crate::app::input::precedence::ScreenPage::Wol
        && !shell_transition::blocks_shell_input(&frontend.slide_context(), exit)
        && !crate::app::shell_wol::wol_quick_match_verify(frontend.network_setup_protocol.as_ref())
        && !super::page::open(frontend.wol.as_ref())
        && crate::app::shell_wol::wol_page_is_lobby(frontend.wol.as_ref())
        && lobby(frontend.wol.as_ref()).is_some_and(|lobby| {
            lobby.interactive() && lobby.ui.popup.is_none() && lobby.ui.card.is_none()
        })
}

/// What the lobby's widgets did: their cues, a player card opened and the
/// dialog's actions, in order.
fn apply(state: &mut AppState, effects: Vec<WolLobbyEffect>) {
    for effect in effects {
        match effect {
            WolLobbyEffect::Cue(cue) => play_ui_sounds(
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
                UiSound::from(cue).into(),
            ),
            WolLobbyEffect::Card(name) => super::player_card::opened(
                state.frontend.wol.as_mut(),
                &state.platform.window,
                &name,
            ),
            WolLobbyEffect::CardButton(id) => super::player_card::button(
                state.frontend.wol.as_mut(),
                &state.frontend.wol_account,
                &mut state.frontend.wol_buddies,
                &mut state.frontend.wol_lobby_globals,
                state.frontend.chrome.status_line_mut(),
                &mut state.dialogs,
                &state.platform.window,
                &state.match_state.session,
                &state.match_state.sim_runtime,
                &state.strings,
                &state.renderer,
                id,
            ),
            WolLobbyEffect::CardCountry(row) => super::player_card::country_picked(
                state.frontend.wol.as_mut(),
                &state.frontend.wol_account,
                state.config.game_config(),
                &mut state.settings,
                row,
            ),
            WolLobbyEffect::CardDismissed => super::player_card::dismissed(
                state.frontend.wol.as_mut(),
                state.frontend.chrome.status_line_mut(),
                &state.platform.window,
            ),
            WolLobbyEffect::Action(action) => {
                if let Some(step) = dispatch(state, action) {
                    App::apply_step(state, step);
                }
            }
        }
    }
    state.frontend.chrome.status_line_mut().repaint();
}

pub(crate) fn key_press(state: &mut AppState, code: Option<KeyCode>, text: Option<&str>) {
    use vera20k_gui::{InputEvent, Key};
    if shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit)
        || !lobby(state.frontend.wol.as_ref()).is_some_and(WolLobby::interactive)
        || super::player_card::key_press(state.frontend.wol.as_ref(), code)
    {
        return;
    }
    // The edits take no vertical keys.
    let shift = state.platform.modifiers.live().shift_key();
    let (key, text) = match crate::ui::shell::controller::gui_input(code, shift, text) {
        Some(InputEvent::Key(Key::Up | Key::Down | Key::PageUp | Key::PageDown)) | None => {
            (None, None)
        }
        Some(InputEvent::Key(key)) => (Some(key), None),
        Some(InputEvent::Text(text)) => (None, Some(text)),
        Some(_) => (None, None),
    };
    sync(
        &state.shell_art,
        state.frontend.wol.as_mut(),
        &state.frontend.wol_account,
        &state.frontend.wol_buddies,
        &state.frontend.wol_lobby_globals,
        &state.frontend.wol_art,
        &state.strings,
        &state.renderer,
    );
    let effects = lobby_mut(state.frontend.wol.as_mut())
        .expect("checked")
        .ui
        .key(key, text.as_deref());
    sync(
        &state.shell_art,
        state.frontend.wol.as_mut(),
        &state.frontend.wol_account,
        &state.frontend.wol_buddies,
        &state.frontend.wol_lobby_globals,
        &state.frontend.wol_art,
        &state.strings,
        &state.renderer,
    );
    apply(state, effects);
}

/// The popups follow the lobby page's shell mapping, so they grow with it,
/// but stay centred where the page is wide.
pub(crate) fn popup_scale(wol: Option<&WolVisit>, gpu: &GpuContext) -> ShellScale {
    layout(wol, gpu).page.scale.centred()
}

fn popup_screen(gpu: &GpuContext) -> (i32, i32) {
    (gpu.config().width as i32, gpu.config().height as i32)
}

pub(crate) fn create_layout(
    wol: Option<&WolVisit>,
    gpu: &GpuContext,
) -> crate::ui::shell::modal::WolCreateGameLayout {
    let (width, height) = popup_screen(gpu);
    crate::ui::shell::modal::wol_create_game_layout_on(
        width,
        height,
        modern_lobby(wol),
        popup_scale(wol, gpu),
    )
}

pub(crate) fn password_layout(
    wol: Option<&WolVisit>,
    gpu: &GpuContext,
) -> crate::ui::shell::modal::WolPageLayout {
    let (width, height) = popup_screen(gpu);
    crate::ui::shell::modal::wol_channel_password_layout_on(width, height, popup_scale(wol, gpu))
}

/// The pointer moved, pressed or released over the popup, else the open
/// player card, else `0x113`'s children.
fn pointer(state: &mut AppState, press: Option<bool>) {
    sync(
        &state.shell_art,
        state.frontend.wol.as_mut(),
        &state.frontend.wol_account,
        &state.frontend.wol_buddies,
        &state.frontend.wol_lobby_globals,
        &state.frontend.wol_art,
        &state.strings,
        &state.renderer,
    );
    let (x, y) = state.match_state.input.cursor_px();
    let Some(lobby) = lobby_mut(state.frontend.wol.as_mut()) else {
        return;
    };
    let effects = lobby.ui.pointer(x, y, press);
    // Android: a press that lands on one of the lobby's edits arms the keyboard
    // for its own dialog (`0x113`).
    #[cfg(target_os = "android")]
    if press == Some(true) && lobby.ui.gui().pressed_edit() {
        crate::util::android_ime::arm(crate::ui::wol_lobby::DIALOG.0);
        crate::util::android_ime::request_show();
    }
    apply(state, effects);
}

pub(in crate::app::shell_wol) fn cursor_moved(state: &mut AppState) {
    pointer(state, None);
}

pub(in crate::app::shell_wol) fn mouse(state: &mut AppState, pressed: bool) {
    if shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit)
        || !lobby(state.frontend.wol.as_ref()).is_some_and(WolLobby::interactive)
    {
        return;
    }
    pointer(state, Some(pressed));
}
