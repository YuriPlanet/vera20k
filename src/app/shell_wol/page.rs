//! The page dialogs over the WOL shell: Page `0xCF`, opened from `0x113`,
//! C2 and C9, and Page Received `0x11E`, which the page sink opens over the
//! empty backdrop. Their rows and statics live on the visit and their
//! widgets in the shell stack ([`PAGE_DIALOG`], [`RECEIVED_DIALOG`]); this
//! module routes their input, sends what they ask and writes their
//! transcripts.

use crate::app::shell_route::ShellRoute;
use winit::keyboard::KeyCode;

use super::buddies::WolBuddies;
use super::leaf::{self, Pointer};
use super::lobby::WolLobbyGlobals;
use super::service::WolServiceRequest;
use crate::app::PlatformState;
use crate::app::frontend::online_owners::WolAccountOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::renderer_state::RendererState;
use crate::app::shell_lan::ChatTargets;
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::ui::lan_shell::{LanChatLine, append_wrapped};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::modal::{
    WolPageLayout, WolPageReceivedLayout, wol_page_layout, wol_page_received_layout,
};
use crate::ui::shell::page::PageEvent;
use crate::ui::wol_chat::{self, WolChatLine};
use crate::ui::wol_page::*;
use vera20k_gui::{NodeId, Prop, Value};

/// Result of routing a page or find line to the current WOL dialog or chat.
pub(super) enum PageLineOutcome {
    /// No open transcript took the line.
    Ignored,
    /// A shell page dialog or transcript took the line.
    Handled,
    /// In-match: the Entry driver should post this text into the HUD message list.
    PostInMatch(String),
}

/// `[0x7EEF2C]`: `0x11E`'s own echo.
const REPLY_COLOR: u32 = 0xF0F0;

pub fn page_layout(renderer: &RendererState) -> WolPageLayout {
    let config = renderer.gpu.config();
    wol_page_layout(config.width as i32, config.height as i32)
}

pub fn received_layout(renderer: &RendererState) -> WolPageReceivedLayout {
    let config = renderer.gpu.config();
    wol_page_received_layout(config.width as i32, config.height as i32)
}

pub fn page_dialog(wol: Option<&WolVisit>) -> Option<&WolPageDialog> {
    wol?.page_dialog.as_deref()
}

pub fn page_received(wol: Option<&WolVisit>) -> Option<&WolPageReceived> {
    wol?.page_received.as_deref()
}

/// `0xCF` or `0x11E` takes the input.
pub fn open(wol: Option<&WolVisit>) -> bool {
    top(wol).is_some()
}

/// Android: the dialog whose edits take keys, for `app::input::ime::gui_armed`.
#[cfg(target_os = "android")]
pub fn armed_dialog(wol: Option<&WolVisit>) -> Option<u16> {
    top(wol).map(|dialog| dialog.0)
}

/// The open dialog that takes the input, `0xCF` first.
fn top(wol: Option<&WolVisit>) -> Option<DialogResourceId> {
    if page_dialog(wol).is_some() {
        Some(PAGE_DIALOG)
    } else {
        page_received(wol).map(|_| RECEIVED_DIALOG)
    }
}

/// `dialog`'s widgets, where they sit and its transcript's id.
fn widgets(
    renderer: &RendererState,
    dialog: DialogResourceId,
) -> (fn() -> vera20k_gui::NodeSpec, Rects, u16) {
    if dialog == PAGE_DIALOG {
        let layout = page_layout(renderer);
        (
            page_spec,
            Box::new(move |id| layout.rect_of(id)),
            PAGE_TRANSCRIPT,
        )
    } else {
        let layout = received_layout(renderer);
        (
            received_spec,
            Box::new(move |id| layout.rect_of(id)),
            RECEIVED_TRANSCRIPT,
        )
    }
}

type Rects = Box<dyn Fn(u16) -> Option<RectPx>>;

/// `dialog`'s rows.
fn lines(visit: &mut super::WolVisit, dialog: DialogResourceId) -> Option<&mut Vec<LanChatLine>> {
    match dialog {
        PAGE_DIALOG => visit.page_dialog.as_deref_mut().map(|page| &mut page.lines),
        _ => visit
            .page_received
            .as_deref_mut()
            .map(|received| &mut received.lines),
    }
}

/// Builds and places `dialog`'s widgets at the popups' retail pixels and
/// gives its list the rows; the root.
fn sync(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    dialog: DialogResourceId,
) -> Option<NodeId> {
    let (spec, rect_of, list) = widgets(renderer, dialog);
    let root = leaf::place(
        dialogs,
        dialog,
        crate::ui::shell::geom::RETAIL_SCALE,
        spec,
        rect_of,
    )?;
    let rows = wol
        .and_then(|visit| lines(visit, dialog))
        .map_or(0, |l| l.len());
    let rows = Value::Int(rows as i32);
    dialogs.set_prop(dialog, list, Prop::RowCount, rows);
    Some(root)
}

/// A fresh `dialog` over the shell stack, as an overlay: the screens under
/// it may reset or box their own dialogs (a lobby wait box) and it stays on
/// top with its widgets until it closes.
fn push_fresh(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    dialog: DialogResourceId,
) {
    let controller = &mut *dialogs;
    controller.close(dialog);
    controller.push_overlay(dialog);
    sync(wol, dialogs, renderer, dialog);
}

/// Closes the overlays of dialogs the visit no longer has (a logout drops
/// `0x11E`, leaving WOL drops both).
pub fn close_stale(wol: Option<&WolVisit>, dialogs: &mut DialogController) {
    let (page, received) = (page_dialog(wol).is_none(), page_received(wol).is_none());
    let controller = dialogs;
    for (gone, dialog) in [(page, PAGE_DIALOG), (received, RECEIVED_DIALOG)] {
        if gone {
            controller.close(dialog);
        }
    }
}

/// Open the lobby or room pager (0x0078BA3E, 0x00790C8D and 0x0079235F).
/// The player card opens it already addressed to the selected player.
pub fn open_page_dialog(
    mut wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    lobby_globals: &mut WolLobbyGlobals,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    session: &MatchSession,
    sim_runtime: &SimHost,
    strings: &Strings,
    renderer: &RendererState,
    recipient: Option<&str>,
) {
    if wol.is_none() {
        return;
    }
    push_fresh(wol.as_deref_mut(), dialogs, renderer, PAGE_DIALOG);
    let mut page = WolPageDialog::default();
    let actions = recipient.map_or_else(Vec::new, |name| {
        page.address(dialogs, name, lobby_globals.page_last_control_mut())
    });
    if let Some(visit) = wol.as_deref_mut() {
        visit.page_dialog = Some(Box::new(page));
    }
    apply(
        wol,
        account,
        dialogs,
        window,
        session,
        sim_runtime,
        strings,
        renderer,
        actions,
    );
}

/// Close the shell pager before returning to the lobby or entering a match.
pub fn close_page_dialog(wol: Option<&mut WolVisit>, dialogs: &mut DialogController) {
    let wol_ref = match wol {
        Some(visit) => {
            visit.page_dialog = None;
            Some(&*visit)
        }
        None => None,
    };
    close_stale(wol_ref, dialogs);
}

pub(super) fn close_received(wol: Option<&mut WolVisit>, dialogs: &mut DialogController) {
    let wol_ref = match wol {
        Some(visit) => {
            visit.page_received = None;
            Some(&*visit)
        }
        None => None,
    };
    close_stale(wol_ref, dialogs);
}

/// The observer gate `0x0078D52A..0x0078D566`: once the local player is
/// out (Session+0x300, `[0xA8B538]`), a name `_stricmp`-equal to any
/// connection node's refuses the page. Outside a match there are no nodes.
fn observer_cannot_page(
    session: &MatchSession,
    sim_runtime: &SimHost,
    name: &str,
) -> bool {
    let out = sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.local_player_defeated());
    let nodes: Vec<String> = crate::app::match_runtime::network_match::nodes(session)
        .into_iter()
        .map(|node| crate::app::match_runtime::network_match::participant_name(session, node))
        .collect();
    observer_refuses(out, &nodes, name)
}

/// `0x005E2820` into `dialog`'s list, wrapped to its width; the view
/// follows the rows when it showed the last one. Returns whether the
/// dialog took the line.
fn append_line(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    dialog: DialogResourceId,
    line: LanChatLine,
) -> bool {
    let (_, rect_of, id) = widgets(renderer, dialog);
    let rect = rect_of(id).unwrap_or_default();
    let font = &renderer.bit_font;
    let Some(lines) = wol.and_then(|visit| lines(visit, dialog)) else {
        return false;
    };
    let dropped = append_wrapped(lines, line, rect.w, |units| {
        font.text_width(&String::from_utf16_lossy(units)) as i32
    });
    let c = dialogs;
    if let Some(list) = c.control(dialog, id) {
        // A list placed after its rows came starts at its first row.
        if c.prop(dialog, id, Prop::Top).is_none() {
            c.set_prop(dialog, id, Prop::Top, Value::Int(0));
        }
        let _ = c.gui_mut().log_rows(list, lines.len(), dropped);
    }
    true
}

/// `0x005E2790` with `0xCF` current: the line goes to its list `0x5B5`.
/// Returns whether `0xCF` took it.
pub fn append_page_line(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    line: LanChatLine,
) -> bool {
    append_line(wol, dialogs, renderer, PAGE_DIALOG, line)
}

/// `0x005E2700` into `0x11E`'s `0x53F`.
pub(super) fn append_received_line(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    line: LanChatLine,
) {
    append_line(wol, dialogs, renderer, RECEIVED_DIALOG, line);
}

/// The current window's `0x53F`, else its `0x5B5` (the find sink's tail
/// `0x007AA5D5`, the page-result sink's failure branch `0x007A9800`):
/// `0xCF`'s list, `0x11E`'s, or the lobby's or C2/C9's transcript; with
/// neither, in a match (Session+0x30D8, `0x0069BBE0`), returns
/// [`PageLineOutcome::PostInMatch`] for the Entry driver to post into the HUD.
pub(super) fn current_window_line(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    line: LanChatLine,
) -> PageLineOutcome {
    if page_dialog(targets.wol.as_ref()).is_some() {
        return if append_page_line(targets.wol.as_mut(), dialogs, renderer, line) {
            PageLineOutcome::Handled
        } else {
            PageLineOutcome::Ignored
        };
    }
    if page_received(targets.wol.as_ref()).is_some() {
        append_received_line(targets.wol.as_mut(), dialogs, renderer, line);
        return PageLineOutcome::Handled;
    }
    let Some(in_game) = targets.wol.as_ref().map(|visit| visit.in_game) else {
        return PageLineOutcome::Ignored;
    };
    if in_game {
        return PageLineOutcome::PostInMatch(String::from_utf16_lossy(&line.text));
    }
    if targets.route == ShellRoute::NetworkSetup
        || super::wol_page_is_lobby(targets.wol.as_ref())
    {
        crate::app::shell_lan::append_chat(
            renderer,
            targets,
            dialogs,
            shell_layout,
            session,
            session_mode,
            line,
        );
        return PageLineOutcome::Handled;
    }
    PageLineOutcome::Ignored
}

/// The page sinks' last resort (`0x007A945A..0x007A94E8`): no dialog in
/// the stack has a `0x53F`, so `0x11E` opens modeless over the empty
/// backdrop (`0x0052FEC0(1)`) unless it exists, takes the line and names
/// its pager in `0x718`.
/// RESIDUAL: native keeps the page below (`0x10E`) live under the modeless
/// dialog, its windows hit-testable and repainting on hover; here `0x11E`
/// takes every input until Back and the page repaints after it.
pub(super) fn page_received_line(
    mut wol: Option<&mut WolVisit>,
    buddies: &WolBuddies,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    line: LanChatLine,
) {
    if page_received(wol.as_deref()).is_none() {
        open_received(wol.as_deref_mut(), buddies, dialogs, renderer, false);
    }
    append_received_line(wol.as_deref_mut(), dialogs, renderer, line);
    name_pager(wol, dialogs, window);
}

/// `0x116`'s Page (`0x0079EA23..0x0079EA75`): `0x11E` created over the
/// Buddy List and run modally (`0x007759E0` with the pump `0x0077F900`).
/// Its list is empty, so its reply-to is the selected buddy.
pub fn open_received_modal(
    mut wol: Option<&mut WolVisit>,
    buddies: &WolBuddies,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
) {
    open_received(wol.as_deref_mut(), buddies, dialogs, renderer, true);
    name_pager(wol, dialogs, window);
}

/// `0x718` names the pager.
fn name_pager(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
) {
    with_received(wol, dialogs, |received, c| {
        received.reply_to = received.pager_from_list(c)
    });
    window.request_redraw();
}

/// `0x11E` over the stack, replying by default to `[0xB76E24]`.
fn open_received(
    mut wol: Option<&mut WolVisit>,
    buddies: &WolBuddies,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    modal: bool,
) {
    let fallback = buddies.selected().to_owned();
    let Some(visit) = wol.as_deref_mut() else {
        return;
    };
    visit.page_received = Some(Box::new(WolPageReceived::new(&fallback, modal)));
    push_fresh(wol, dialogs, renderer, RECEIVED_DIALOG);
}

/// The find sink with `0xCF` current (`0x007AA25D`): the status `0x5C8`
/// takes the room or a `TXT_FINDPAGE_*` text. Returns whether `0xCF` took
/// the result.
pub(super) fn located(
    mut wol: Option<&mut WolVisit>,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    result: &Result<crate::ui::wol_lobby::WolChannel, u32>,
) -> bool {
    if page_dialog(wol.as_deref()).is_none() {
        return false;
    }
    let key = match result {
        Ok(channel) => {
            let text = match channel.lobby_number().filter(|_| channel.kind == 0) {
                Some(number) => crate::ui::wol_lobby::WolLobbyRow::joined_name(
                    number,
                    &super::lobby::base_names(wol.as_deref(), strings),
                ),
                None => channel.name.clone(),
            };
            return set_status(wol.as_deref_mut(), window, text);
        }
        Err(0x0004_0131) => "TXT_FINDPAGE_NOT_IN_CHANNEL",
        Err(0x0004_0132) => "TXT_FINDPAGE_FIND_DISABLED",
        Err(_) => "TXT_FINDPAGE_NOT_ONLINE",
    };
    set_status(wol.as_deref_mut(), window, strings.label(key, key))
}

fn set_status(
    wol: Option<&mut WolVisit>,
    window: &crate::app::state::PlatformWindow,
    text: String,
) -> bool {
    if let Some(page) = wol.and_then(|visit| visit.page_dialog.as_mut()) {
        page.status = text;
    }
    window.request_redraw();
    true
}

/// VERA's chat box: a PM typed in a match to someone outside it goes out as
/// the service's page (API+0xF8), as the Page dialog sends it. With no
/// WOLAPI object there is no one to page through.
pub fn send_in_match_page(wol: Option<&mut WolVisit>, name: &str, text: &str) {
    let Some(visit) = wol.filter(|visit| visit.api) else {
        return;
    };
    request(
        Some(visit),
        WolChatLine::Page {
            name: name.encode_utf16().collect(),
            text: text.encode_utf16().collect(),
        },
    );
}

fn request(wol: Option<&mut WolVisit>, line: WolChatLine) {
    super::service::request(
        wol,
        WolServiceRequest::Chat {
            line,
            to: Vec::new(),
        },
    );
}

fn locate(mut wol: Option<&mut WolVisit>, name: String) {
    // API+0x60 without [0xB76E28]: the 0xCF status shows the answer.
    if wol.as_deref().is_some_and(|visit| visit.api) {
        request(
            wol.as_deref_mut(),
            WolChatLine::Locate {
                name: name.encode_utf16().collect(),
            },
        );
    }
}

/// API+0xF8 with the record and text, and `u"[%hs] %s"` (`0x0084B94C`)
/// with the login nickname `[0xB73E40]`, the echo, into `dialog`'s list.
fn send_page(
    mut wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    dialog: DialogResourceId,
    name: &str,
    text: Vec<u16>,
    color: u32,
) {
    let mut echo: Vec<u16> = format!("[{}] ", account.nickname())
        .encode_utf16()
        .collect();
    echo.extend_from_slice(&text);
    request(
        wol.as_deref_mut(),
        WolChatLine::Page {
            name: name.encode_utf16().collect(),
            text,
        },
    );
    append_line(wol, dialogs, renderer, dialog, LanChatLine { text: echo, color });
}

fn apply(
    mut wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    session: &MatchSession,
    sim_runtime: &SimHost,
    strings: &Strings,
    renderer: &RendererState,
    actions: Vec<WolPageAction>,
) {
    for action in actions {
        match action {
            WolPageAction::Locate(name) => locate(wol.as_deref_mut(), name),
            WolPageAction::Send { name, text } => {
                // 0x0078D48F: no WOLAPI object, nothing past the clear.
                if !wol.as_deref().is_some_and(|visit| visit.api) {
                    continue;
                }
                if observer_cannot_page(session, sim_runtime, &name) {
                    notice(
                        wol.as_deref_mut(),
                        dialogs,
                        renderer,
                        strings,
                        "TXT_OBSERVER_CANT_PAGE",
                    );
                    continue;
                }
                send_page(
                    wol.as_deref_mut(),
                    account,
                    dialogs,
                    renderer,
                    PAGE_DIALOG,
                    &name,
                    text,
                    wol_chat::SAY_COLOR,
                );
            }
            WolPageAction::Notice(key) => {
                notice(wol.as_deref_mut(), dialogs, renderer, strings, key)
            }
            WolPageAction::Close => close_page_dialog(wol.as_deref_mut(), dialogs),
        }
    }
    window.request_redraw();
}

/// A white (-1) CSF line through `0x005E2790`.
fn notice(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
    strings: &Strings,
    key: &str,
) {
    let text = strings.label(key, key).encode_utf16().collect();
    append_page_line(
        wol,
        dialogs,
        renderer,
        LanChatLine {
            text,
            color: u32::MAX,
        },
    );
}

fn apply_received(
    wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    action: Option<WolPageReceivedAction>,
) {
    match action {
        Some(WolPageReceivedAction::Send { name, text }) => send_page(
            wol,
            account,
            dialogs,
            renderer,
            RECEIVED_DIALOG,
            &name,
            text,
            REPLY_COLOR,
        ),
        Some(WolPageReceivedAction::Close) => close_received(wol, dialogs),
        None => {}
    }
    window.request_redraw();
}

/// `0xCF` on its widgets with `[0xB77E8C]`, process global.
fn with_last<R>(
    wol: Option<&mut WolVisit>,
    lobby_globals: &mut WolLobbyGlobals,
    dialogs: &mut DialogController,
    f: impl FnOnce(&mut WolPageDialog, &mut DialogController, &mut u16) -> R,
) -> Option<R> {
    let page = wol?.page_dialog.as_deref_mut()?;
    Some(f(page, dialogs, lobby_globals.page_last_control_mut()))
}

/// `0x11E` on its widgets.
fn with_received<R>(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    f: impl FnOnce(&mut WolPageReceived, &mut DialogController) -> R,
) -> Option<R> {
    let received = wol?.page_received.as_deref_mut()?;
    Some(f(received, dialogs))
}

pub fn cursor_moved(
    mut wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    cursor_px: (i32, i32),
    renderer: &RendererState,
    sounds: &mut UiSounds,
) {
    if let Some(dialog) = top(wol.as_deref())
        && sync(wol.as_deref_mut(), dialogs, renderer, dialog).is_some()
    {
        // The boxes' hit tests leave the status line under them alone.
        leaf::pointer_quiet(dialogs, window, cursor_px, sounds, Pointer::Move);
    }
}

/// A press on an edit takes the focus with its notifications; a press on
/// `0xCF`'s transcript row hands it back; a released button acts. A row of
/// `0x11E`'s selectable owner-draw list clicks like the lobby's.
pub fn mouse(
    mut wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    lobby_globals: &mut WolLobbyGlobals,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    cursor_px: (i32, i32),
    session: &MatchSession,
    sim_runtime: &SimHost,
    strings: &Strings,
    renderer: &RendererState,
    sounds: &mut UiSounds,
    pressed: bool,
) {
    let Some(dialog) = top(wol.as_deref()) else {
        return;
    };
    if sync(wol.as_deref_mut(), dialogs, renderer, dialog).is_none() {
        return;
    }
    let before = leaf::focused(dialogs);
    let events = leaf::pointer_quiet(
        dialogs,
        window,
        cursor_px,
        sounds,
        if pressed { Pointer::Down } else { Pointer::Up },
    );
    // Android: a press that lands on one of the page's edits arms the keyboard
    // for this dialog, the tree those edits live in.
    #[cfg(target_os = "android")]
    if pressed && dialogs.gui().pressed_edit() {
        crate::util::android_ime::arm(dialog.0);
        crate::util::android_ime::request_show();
    }
    if dialog == PAGE_DIALOG {
        let after = leaf::focused(dialogs);
        let actions = with_last(wol.as_deref_mut(), lobby_globals, dialogs, |page, c, last| {
            let mut actions = page.focus_moved(c, before, after, last);
            for event in events {
                match event {
                    PageEvent::Selected(PAGE_TRANSCRIPT, _) => {
                        actions.extend(page.press_transcript_row(c, last))
                    }
                    PageEvent::Activated(id) => actions.extend(page.activate(c, id, last)),
                    _ => {}
                }
            }
            actions
        });
        apply(
            wol,
            account,
            dialogs,
            window,
            session,
            sim_runtime,
            strings,
            renderer,
            actions.unwrap_or_default(),
        );
        return;
    }
    for event in events {
        let action = with_received(wol.as_deref_mut(), dialogs, |received, c| match event {
            PageEvent::Selected(RECEIVED_TRANSCRIPT, row) => {
                received.select(c, row as usize);
                None
            }
            PageEvent::Activated(id) => received.activate(c, id),
            _ => None,
        });
        if matches!(event, PageEvent::Selected(..)) {
            sounds.push(UiSound::GenericClick);
        }
        apply_received(
            wol.as_deref_mut(),
            account,
            dialogs,
            window,
            renderer,
            action.flatten(),
        );
    }
}

pub fn key_press(
    mut wol: Option<&mut WolVisit>,
    account: &WolAccountOwner,
    lobby_globals: &mut WolLobbyGlobals,
    dialogs: &mut DialogController,
    platform: &PlatformState,
    session: &MatchSession,
    sim_runtime: &SimHost,
    strings: &Strings,
    renderer: &RendererState,
    code: Option<KeyCode>,
    text: Option<&str>,
) {
    let shift = platform.modifiers.live().shift_key();
    let event = crate::ui::shell::controller::gui_input(code, shift, text);
    let (Some(dialog), Some(event)) = (top(wol.as_deref()), event) else {
        return;
    };
    if sync(wol.as_deref_mut(), dialogs, renderer, dialog).is_none() {
        return;
    }
    if dialog == RECEIVED_DIALOG {
        let action = with_received(wol.as_deref_mut(), dialogs, |received, c| {
            received.input(c, event)
        });
        return apply_received(
            wol,
            account,
            dialogs,
            &platform.window,
            renderer,
            action.flatten(),
        );
    }
    let actions = with_last(wol.as_deref_mut(), lobby_globals, dialogs, |page, c, last| {
        page.input(c, event, last)
    });
    apply(
        wol,
        account,
        dialogs,
        &platform.window,
        session,
        sim_runtime,
        strings,
        renderer,
        actions.unwrap_or_default(),
    );
    // 0xCF's focused NewEdit keeps its caret in view: 0x00623880 paints
    // from the first visible unit, at the popup's retail scale.
    if let Some(node) = leaf::root(dialogs, PAGE_DIALOG).and(dialogs.gui().focus()) {
        leaf::scroll_edit(dialogs, &renderer.bit_font, node);
    }
}

/// The transcripts' scrollbar repeats.
pub(super) fn poll_scroll_repeat(
    wol: Option<&WolVisit>,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
) -> Option<crate::util::time::Instant> {
    close_stale(wol, dialogs);
    leaf::poll(dialogs, window, open(wol))
}
