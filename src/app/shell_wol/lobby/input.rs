//! Dialog `0x113`'s geometry and input: its children and the popups on
//! their layouts, key presses and the pointer, all through the lobby's
//! widget tree, with the effects they ask of the app.

use crate::app::frontend::shell_art::ShellArt;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::shell_wol::{WolEffects, WolRuntime, WolShellOwners, WolVisit};
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSound;
use crate::render::gpu::GpuContext;
use crate::ui::shell::geom::ShellScale;
use crate::ui::wol_lobby::*;
use winit::keyboard::KeyCode;

use super::{WolLobby, dispatch, layout, lobby, lobby_mut, modern_lobby};

/// Puts `0x113`'s children and the open popup's on their layouts, the
/// lists in range and the edits' carets in view (text widths in the box's
/// authored pixels).
pub fn sync(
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
    let create_popup = ui.popup.as_ref().is_some_and(|popup| popup.create);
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
/// takes the keys: `wol_key` reaches [`key_press`] with no page dialog
/// over it, so its edits are the ones the input method edits
/// (`app::input::ime`).
#[cfg(any(target_os = "android", target_os = "horizon"))]
pub fn ime_gui(wol: Option<&WolVisit>) -> Option<&vera20k_gui::Gui> {
    lobby(wol)
        .filter(|lobby| lobby.interactive())
        .map(|lobby| lobby.ui.gui())
}

/// The NewEdit that takes keys, for the input method (`app::input::ime`):
/// `wol_key` reaches [`key_press`] with the lobby page up, no page
/// dialog and no popup. It is the chat edit while the chat shows, else VERA's
/// room search. Android routes every GUI edit through `ImeTarget::Gui`.
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
pub fn ime_edit_rect(
    wol: Option<&WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
    wol_page_takes_input: bool,
    gpu: &GpuContext,
) -> Option<crate::ui::shell::geom::RectPx> {
    lobby(wol)
        .filter(|_| takes_input(wol, protocol, wol_page_takes_input))
        .map(|lobby| {
            let edit = if lobby.ui.shows_chat() { CHAT } else { SEARCH };
            layout(wol, gpu).control_rect(edit).unwrap_or_default()
        })
}

/// The lobby page itself takes the player's input: no slide, Quick Match's
/// `0x130`, page dialog, popup, player card, box or wait is over it. VERA's
/// join of a room the player waits for ([`super::join_next_room`]) runs only
/// then, as Join would.
pub(super) fn takes_input(
    wol: Option<&WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
    wol_page_takes_input: bool,
) -> bool {
    wol_page_takes_input
        && !crate::app::shell_wol::wol_quick_match_verify(protocol)
        && !super::page::open(wol)
        && crate::app::shell_wol::wol_page_is_lobby(wol)
        && lobby(wol).is_some_and(|lobby| {
            lobby.interactive() && lobby.ui.popup.is_none() && lobby.ui.card.is_none()
        })
}

/// What the lobby's widgets did: their cues, a player card opened and the
/// dialog's actions, in order.
fn apply(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    lobby_effects: Vec<WolLobbyEffect>,
) {
    for effect in lobby_effects {
        match effect {
            WolLobbyEffect::Cue(cue) => effects.sounds.push(UiSound::from(cue)),
            WolLobbyEffect::Card(name) => {
                super::player_card::opened(owners.wol.as_mut(), &rt.platform.window, &name);
            }
            WolLobbyEffect::CardButton(id) => super::player_card::button(
                owners.wol.as_mut(),
                owners.wol_account,
                owners.wol_buddies,
                owners.wol_lobby_globals,
                owners.chrome.status_line_mut(),
                rt.dialogs,
                &rt.platform.window,
                rt.session,
                rt.sim_runtime,
                rt.strings,
                rt.renderer,
                id,
            ),
            WolLobbyEffect::CardCountry(row) => super::player_card::country_picked(
                owners.wol.as_mut(),
                owners.wol_account,
                rt.config.game_config(),
                rt.settings,
                row,
            ),
            WolLobbyEffect::CardDismissed => super::player_card::dismissed(
                owners.wol.as_mut(),
                owners.chrome.status_line_mut(),
                &rt.platform.window,
            ),
            WolLobbyEffect::Action(action) => dispatch(owners, rt, effects, action),
        }
    }
    owners.chrome.status_line_mut().repaint();
}

pub fn key_press(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    code: Option<KeyCode>,
    text: Option<&str>,
) {
    use vera20k_gui::{InputEvent, Key};
    if !lobby(owners.wol.as_ref()).is_some_and(WolLobby::interactive)
        || super::player_card::key_press(owners.wol.as_ref(), code)
    {
        return;
    }
    // The edits take no vertical keys.
    let shift = rt.platform.modifiers.live().shift_key();
    let (key, text) = match crate::ui::shell::controller::gui_input(code, shift, text) {
        Some(InputEvent::Key(Key::Up | Key::Down | Key::PageUp | Key::PageDown)) | None => {
            (None, None)
        }
        Some(InputEvent::Key(key)) => (Some(key), None),
        Some(InputEvent::Text(text)) => (None, Some(text)),
        Some(_) => (None, None),
    };
    sync(
        rt.shell_art,
        owners.wol.as_mut(),
        owners.wol_account,
        owners.wol_buddies,
        owners.wol_lobby_globals,
        owners.wol_art,
        rt.strings,
        rt.renderer,
    );
    let lobby_effects = lobby_mut(owners.wol.as_mut())
        .expect("checked")
        .ui
        .key(key, text.as_deref());
    sync(
        rt.shell_art,
        owners.wol.as_mut(),
        owners.wol_account,
        owners.wol_buddies,
        owners.wol_lobby_globals,
        owners.wol_art,
        rt.strings,
        rt.renderer,
    );
    apply(owners, rt, effects, lobby_effects);
}

/// The popups follow the lobby page's shell mapping, so they grow with it,
/// but stay centred where the page is wide.
pub fn popup_scale(wol: Option<&WolVisit>, gpu: &GpuContext) -> ShellScale {
    layout(wol, gpu).page.scale.centred()
}

fn popup_screen(gpu: &GpuContext) -> (i32, i32) {
    (gpu.config().width as i32, gpu.config().height as i32)
}

pub fn create_layout(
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

pub fn password_layout(
    wol: Option<&WolVisit>,
    gpu: &GpuContext,
) -> crate::ui::shell::modal::WolPageLayout {
    let (width, height) = popup_screen(gpu);
    crate::ui::shell::modal::wol_channel_password_layout_on(width, height, popup_scale(wol, gpu))
}

/// The pointer moved, pressed or released over the popup, else the open
/// player card, else `0x113`'s children.
fn pointer(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    press: Option<bool>,
) {
    sync(
        rt.shell_art,
        owners.wol.as_mut(),
        owners.wol_account,
        owners.wol_buddies,
        owners.wol_lobby_globals,
        owners.wol_art,
        rt.strings,
        rt.renderer,
    );
    let (x, y) = rt.cursor_px;
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    let lobby_effects = lobby.ui.pointer(x, y, press);
    // Android/Horizon: a press that lands on one of the lobby's edits arms the keyboard
    // for its own dialog (`0x113`).
    #[cfg(any(target_os = "android", target_os = "horizon"))]
    if press == Some(true) && lobby.ui.gui().pressed_edit() {
        crate::util::android_ime::arm(crate::ui::wol_lobby::DIALOG.0);
        crate::util::android_ime::request_show();
    }
    apply(owners, rt, effects, lobby_effects);
}

pub(in crate::app::shell_wol) fn cursor_moved(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    pointer(owners, rt, effects, None);
}

pub(in crate::app::shell_wol) fn mouse(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    pressed: bool,
) {
    if !lobby(owners.wol.as_ref()).is_some_and(WolLobby::interactive) {
        return;
    }
    pointer(owners, rt, effects, Some(pressed));
}
