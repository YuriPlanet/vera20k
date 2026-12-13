//! BC/BD/C2/C9 window input adapter. The dialog produces intents;
//! MatchSession and the setup lifecycle adapter decide admission and effects.

use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::frontend::online_owners::MultiplayerSetupOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::{NetworkSetupProtocol, SetupViewContext};
use crate::app::shell_wol::WolVisit;
use crate::app::shell_wol::lobby::WolLobbyGlobals;
use crate::app::strings::Strings;
use crate::render::gpu::GpuContext;
use crate::ui::multiplayer_setup::*;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::page::PageEvent;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::util::time::Instant;

/// Plain-data event produced by [`handle_page_event`] for `online_driver::setup`
/// (`Layer::Entry`) to dispatch onto session/setup actions and sounds.
pub enum SetupUiEvent {
    AcknowledgeNotice,
    DropRow { row: u8, group: SetupGroup },
    Action(SetupAction),
}

/// Plain-data outcome of routing a left mouse press/release to the room itself
/// (`online_driver::setup` handles modal overlays and post-event dispatch).
pub enum SetupMouseOutcome {
    None,
    SubmitChat,
    DispatchEvents,
}

/// The room's page in the window, before VERA's roster is placed in it.
pub fn page_layout(
    gpu: &GpuContext,
    dialog: SetupDialog,
    chat_log_expanded: bool,
) -> MultiplayerSetupLayout {
    let (w, h) = shell_layout::shell_screen_size(gpu);
    MultiplayerSetupLayout::new_with_chat_log(
        dialog,
        w as i32,
        h as i32,
        shell_layout::fills_window(gpu),
        chat_log_expanded,
    )
}

/// Where VERA's roster's entries fit in this window: over the team bar,
/// which holds the Teams count in a room with teams and the host's Room
/// size, and two groups abreast on a wide one.
pub fn roster_frame(
    gpu: &GpuContext,
    dialog: SetupDialog,
    teams: bool,
    room_size: bool,
    chat_log_expanded: bool,
) -> crate::ui::multiplayer_setup::RosterFrame {
    let mut layout = page_layout(gpu, dialog, chat_log_expanded);
    layout.fit_team_bar(dialog, teams, room_size);
    layout.roster_frame()
}

pub fn layout(
    renderer: &RendererState,
    ctx: &SetupViewContext<'_>,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) -> MultiplayerSetupLayout {
    let now = Instant::now();
    let expanded = ctx.multiplayer_setup.is_some_and(|ui| ui.chat_log_expanded);
    let progress = ctx
        .multiplayer_setup
        .map(|ui| ui.chat_log_expansion_progress(now))
        .unwrap_or(if expanded { 1.0 } else { 0.0 });
    match crate::app::shell_network_setup::view(
        renderer,
        ctx,
        dialogs,
        shell_layout,
        maps,
        rules,
        process_assets,
        strings,
    ) {
        Some(view) => layout_of_with_chat_progress(&renderer.gpu, &view, expanded, progress),
        None => page_layout(&renderer.gpu, ctx.dialog(shell_layout), expanded),
    }
}

/// The room's layout for `view`: VERA's roster placed with its team bar,
/// or the rows of a native roster of several pages moved up for Previous
/// and Next.
pub fn layout_of(
    gpu: &GpuContext,
    view: &SetupView,
    chat_log_expanded: bool,
) -> MultiplayerSetupLayout {
    let mut layout = page_layout(gpu, view.dialog, chat_log_expanded);
    if view.dialog.modern {
        layout.arrange_roster(&view.places, &view.headers);
        let shown = |id| view.trackbars.iter().any(|bar| bar.id == id && bar.visible);
        layout.fit_team_bar(view.dialog, shown(TEAM_COUNT), shown(ROOM_SIZE));
    } else if view.pages.len() > 1 {
        layout.arrange_extended_rows();
    }
    layout
}

/// The room layout with its chat drawer positioned at the current animation frame.
pub fn layout_of_with_chat_progress(
    gpu: &GpuContext,
    view: &SetupView,
    chat_log_expanded: bool,
    progress: f32,
) -> MultiplayerSetupLayout {
    let mut layout = layout_of(gpu, view, chat_log_expanded);
    // A settled drawer is exactly the layout's own rectangle; only a drawer
    // on its way (including the first frame of an opening) is interpolated.
    let settled = if chat_log_expanded {
        progress >= 1.0
    } else {
        progress <= 0.0
    };
    if !view.dialog.modern || settled {
        return layout;
    }
    let resting = layout_of(gpu, view, false).chat_log;
    let expanded = layout_of(gpu, view, true).chat_log;
    layout.chat_log =
        crate::ui::multiplayer_setup::interpolate_chat_log(resting, expanded, progress);
    layout
}

pub fn update_geometry(
    renderer: &RendererState,
    shell_art: &ShellArt,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: Option<&NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) {
    let dialog = crate::app::shell_network_setup::dialog(wol, shell_layout, session, session_mode);
    let expanded = multiplayer_setup
        .as_ref()
        .is_some_and(|ui| ui.chat_log_expanded);
    let layout = page_layout(&renderer.gpu, dialog, expanded);
    let page = dialog.page().dialog;
    let Some(ui) = multiplayer_setup.as_mut() else {
        return;
    };
    // VERA's room's chat column changes width with the window: its rows
    // wrap again to fit it; the log's list keeps its view.
    let font = &renderer.bit_font;
    let width = crate::ui::lan_shell::chat_wrap_width(
        layout.chat_log,
        layout.page.scale,
        layout.chat_text_scale(),
    );
    let measure = |units: &[u16]| font.text_width(&String::from_utf16_lossy(units)) as i32;
    let controller = &mut *dialogs;
    if ui.chat.rewrap(width, measure) {
        let rows = ui.chat.lines.len();
        match (controller.control(page, CHAT_LOG), &mut ui.parked_chat) {
            (Some(log), _) => {
                let _ = controller.gui_mut().log_rows(log, rows, 0);
            }
            (None, Some(parked)) => parked.log(rows, 0, layout.chat_visible_rows()),
            (None, None) => {}
        }
    }
    // NewEdit keeps the chat's caret in view.
    if let Some(chat) = controller.control(page, CHAT) {
        let _ = controller
            .gui_mut()
            .keep_caret_in_view(chat, &|text| font.text_width(text));
    }
    // The widgets on screen follow the session between inputs too: a list
    // whose row moved away closes before it paints, a box opens.
    let ctx = SetupViewContext {
        wol,
        wol_lobby_globals,
        protocol,
        multiplayer_setup: multiplayer_setup.as_ref(),
        multiplayer_shell_runtime,
        skirmish_shell_state,
        session,
        session_mode,
    };
    synced(
        renderer,
        shell_art,
        &ctx,
        dialogs,
        shell_layout,
        maps,
        rules,
        process_assets,
        strings,
        false,
    );
}

/// The room hides behind the lobby and its dialog goes: its chat draft and
/// log view park on the room's state ([`unpark_chat`]).
pub fn park_chat(
    dialog: SetupDialog,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &DialogController,
) {
    let page = dialog.page().dialog;
    let controller = dialogs;
    let (Some(edit), Some(log)) = (
        controller.control(page, CHAT),
        controller.control(page, CHAT_LOG),
    ) else {
        return;
    };
    let gui = controller.gui();
    let view = gui.list_view(log);
    let parked = crate::ui::lan_shell::ParkedChat {
        edit: gui.edit_state(edit).unwrap_or_default(),
        top: view.map_or(0, |view| view.top),
        rows: view.map_or(0, |view| view.rows),
    };
    // VERA's roster's place, which its scrollbar node keeps.
    let roster_top = controller
        .control(page, ROSTER_SCROLL)
        .and_then(|scroll| gui.list_view(scroll))
        .map(|view| view.top);
    if let Some(ui) = multiplayer_setup.as_mut() {
        ui.parked_chat = Some(parked);
        ui.parked_roster_top = roster_top;
    }
}

/// The room shows again: its rebuilt chat edit and log take the parked
/// draft and view back, as the room left them, and VERA's roster its place.
pub fn unpark_chat(
    renderer: &RendererState,
    shell_art: &ShellArt,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: Option<&NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) {
    let Some((parked, roster_top)) = multiplayer_setup
        .as_mut()
        .and_then(|ui| Some((ui.parked_chat.take()?, ui.parked_roster_top.take())))
    else {
        return;
    };
    let ctx = SetupViewContext {
        wol,
        wol_lobby_globals,
        protocol,
        multiplayer_setup: multiplayer_setup.as_ref(),
        multiplayer_shell_runtime,
        skirmish_shell_state,
        session,
        session_mode,
    };
    let Some((view, _)) = synced(
        renderer,
        shell_art,
        &ctx,
        dialogs,
        shell_layout,
        maps,
        rules,
        process_assets,
        strings,
        true,
    ) else {
        return;
    };
    let page = view.page().dialog;
    if let Some(top) = roster_top {
        let top = vera20k_gui::Value::Int(top as i32);
        let controller = &mut *dialogs;
        controller.set_prop(page, ROSTER_SCROLL, vera20k_gui::Prop::Top, top);
        // Its rows' controls follow the place before they take input.
        synced(
            renderer,
            shell_art,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
            false,
        );
    }
    let controller = dialogs;
    if let Some(edit) = controller.control(page, CHAT) {
        let _ = controller.gui_mut().set_edit_state(edit, &parked.edit);
    }
    if let Some(log) = controller.control(page, CHAT_LOG) {
        let gui = controller.gui_mut();
        let _ = gui.set(
            log,
            vera20k_gui::Prop::RowCount,
            vera20k_gui::Value::Int(parked.rows as i32),
        );
        let _ = gui.set(
            log,
            vera20k_gui::Prop::Top,
            vera20k_gui::Value::Int(parked.top as i32),
        );
    }
}

/// The room's chat edit `0x540`'s text, as its widget holds it.
pub fn chat_text(dialog: SetupDialog, dialogs: &DialogController) -> String {
    dialogs.text(dialog.page().dialog, CHAT)
}

/// Whether the room's map thumbnail shows a picture with nothing over it: no
/// combo list, box (Game Options, the missing-map offer, a notice).
fn preview_box_shows(
    shell_art: &ShellArt,
    multiplayer_setup: Option<&MultiplayerSetupState>,
    dialogs: &DialogController,
    view: &SetupView,
) -> bool {
    dialogs.top_id() == Some(view.page().dialog)
        && shell_art.map_preview().is_some()
        && multiplayer_setup.is_some()
        && open_list(view.dialog, dialogs).is_none()
}

pub fn notice_active(multiplayer_setup: Option<&MultiplayerSetupState>) -> bool {
    multiplayer_setup.is_some_and(|ui| ui.notice.is_some())
}

/// Whether a modal message box, Game Options box, or missing-map offer takes
/// keys ahead of the room's chat edit.
pub fn boxed_active(multiplayer_setup: Option<&MultiplayerSetupState>) -> bool {
    multiplayer_setup
        .is_some_and(|ui| ui.notice.is_some() || ui.game_options || ui.map_offer.is_some())
}

/// [`key_press`] reaches the room: no verify box, page dialog or notice is
/// over it.
fn room_takes_keys(
    renderer: &RendererState,
    ctx: &SetupViewContext<'_>,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) -> bool {
    crate::app::shell_network_setup::verify(ctx.protocol).is_none()
        && !crate::app::shell_wol::page::open(ctx.wol)
        && !notice_active(ctx.multiplayer_setup)
        && crate::app::shell_network_setup::view(
            renderer,
            ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .is_some()
}

/// VERA's Esc menu (`app::shell_menu`): the boxes and popups over the room
/// keep Esc, and a locked room is about to launch.
pub fn leaves_escape(
    renderer: &RendererState,
    ctx: &SetupViewContext<'_>,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) -> bool {
    room_takes_keys(
        renderer,
        ctx,
        dialogs,
        shell_layout,
        maps,
        rules,
        process_assets,
        strings,
    ) && crate::app::shell_network_setup::view(
        renderer,
        ctx,
        dialogs,
        shell_layout,
        maps,
        rules,
        process_assets,
        strings,
    )
    .is_some_and(|view| !view.locked)
        && ctx
            .multiplayer_setup
            .is_some_and(|ui| !ui.game_options && ui.map_offer.is_none())
}

/// The chat NewEdit while it takes keys, for the input method
/// (`app::input::ime`): `key_press` reaches the focused chat with no
/// verify box, page dialog, notice or ChooseMap over the dialog. Android
/// routes every GUI edit through `ImeTarget::Gui`.
#[cfg(not(target_os = "android"))]
pub fn ime_chat_rect(
    renderer: &RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    route: crate::app::shell_route::ShellRoute,
    choose_map_open: bool,
    input_blocked: bool,
    ctx: &SetupViewContext<'_>,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) -> Option<crate::ui::shell::geom::RectPx> {
    let routed = *screen == crate::ui::game_screen::GameScreen::MainMenu
        && route == crate::app::shell_route::ShellRoute::NetworkSetup
        && !choose_map_open
        && !input_blocked
        && room_takes_keys(
            renderer,
            ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        );
    ctx.multiplayer_setup
        .filter(|ui| routed && !ui.game_options && ui.map_offer.is_none())
        .map(|_| {
            let dialog = ctx.dialog(shell_layout);
            let expanded = ctx.multiplayer_setup.is_some_and(|ui| ui.chat_log_expanded);
            page_layout(&renderer.gpu, dialog, expanded).chat_text(dialog)
        })
}

/// The room's view and layout, its widgets synced to them; with
/// `activate`, input routed to the room makes its page the active dialog.
pub fn synced(
    renderer: &RendererState,
    shell_art: &ShellArt,
    ctx: &SetupViewContext<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    activate: bool,
) -> Option<(SetupView, MultiplayerSetupLayout)> {
    let view = crate::app::shell_network_setup::view(
        renderer,
        ctx,
        dialogs,
        shell_layout,
        maps,
        rules,
        process_assets,
        strings,
    )?;
    let now = Instant::now();
    let expanded = ctx.multiplayer_setup.is_some_and(|ui| ui.chat_log_expanded);
    let progress = ctx
        .multiplayer_setup
        .map(|ui| ui.chat_log_expansion_progress(now))
        .unwrap_or(if expanded { 1.0 } else { 0.0 });
    let layout = layout_of_with_chat_progress(&renderer.gpu, &view, expanded, progress);
    let ui = ctx.multiplayer_setup?;
    sync(dialogs, ui, &view, &layout, activate)?;
    // The preview box `0x468` is there only while it shows a picture.
    let shows = preview_box_shows(shell_art, ctx.multiplayer_setup, dialogs, &view);
    let page = view.page().dialog;
    dialogs.set_prop(
        page,
        MAP_PREVIEW,
        vera20k_gui::Prop::Visible,
        vera20k_gui::Value::Bool(shows),
    );
    Some((view, layout))
}

/// The open list over the room: its combo and the list as it paints.
pub fn open_list(
    dialog: SetupDialog,
    dialogs: &DialogController,
) -> Option<(u16, vera20k_gui::ComboDropDown)> {
    let page = dialog.page().dialog;
    (dialogs.top_id() == Some(page))
        .then(|| crate::ui::multiplayer_setup::open_list(dialogs.gui()))
        .flatten()
}

/// Whether a trackbar of the room holds the pointer.
pub fn slider_held(controller: &DialogController) -> bool {
    crate::ui::skirmish_shell::page::slider_held(controller.gui())
}

/// What the room paints of its widgets at the pointer: VERA's roster
/// lights the control a press works, the original rooms the one under it.
pub fn room_look(
    multiplayer_setup: Option<&MultiplayerSetupState>,
    dialogs: &DialogController,
    input: &MatchInputState,
    view: &SetupView,
) -> RoomLook {
    if multiplayer_setup.is_none() {
        return RoomLook::default();
    }
    let controller = dialogs;
    let carrying = row_drag(controller, view).is_some_and(|drag| drag.carrying);
    let still = carrying || slider_held(dialogs) || notice_active(multiplayer_setup);
    let target = pointer_target(dialogs, input, view, !view.dialog.modern).filter(|_| !still);
    look(dialogs, view, target)
}

/// The control at the pointer that a press works (enabled) on the top
/// dialog; with `help`, the one whose status help shows (VERA's roster
/// keeps the press's).
fn pointer_target(
    controller: &DialogController,
    input: &MatchInputState,
    view: &SetupView,
    help: bool,
) -> Option<u16> {
    let (x, y) = input.cursor_px();
    let root = controller.root_in(controller.top_id()?)?;
    let at = |press| control_at(controller.gui(), root, x, y, press);
    match help {
        true => at(false),
        false => at(true).filter(|id| view.enabled(*id)),
    }
}

/// The room loses the pointer: a box over it, a page of its roster or the
/// missing-map offer takes it, or the window loses the focus. Its open list
/// closes too, but for the focus.
pub fn drop_pointer(dialog: SetupDialog, dialogs: &mut DialogController, close_list: bool) {
    let page = dialog.page().dialog;
    if close_list && dialogs.top_id() == Some(page) {
        dialogs.gui_mut().close_popup();
    }
    // A carried roster row goes with the pointer.
    for dialog in [page, GAME_OPTIONS_BOX, MAP_OFFER_BOX] {
        dialogs.drop_pointer_in(dialog);
    }
}

/// Handle one widget page event on the room's widgets, returning the session
/// action (if any) for `online_driver::setup` to dispatch.
pub fn handle_page_event(
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    view: &SetupView,
    event: PageEvent,
) -> Option<SetupUiEvent> {
    match event {
        PageEvent::Activated(crate::ui::shell::modal::control::OK) => {
            Some(SetupUiEvent::AcknowledgeNotice)
        }
        // VERA's roster scrolled (its node keeps the place): its rows'
        // controls move under the pointer, so an open list closes.
        PageEvent::Scrolled(ROSTER_SCROLL) => {
            dialogs.gui_mut().close_popup();
            None
        }
        // The host carried a roster row off its cell: its list closed.
        PageEvent::DragStarted(_) => {
            if let Some(ui) = multiplayer_setup.as_mut() {
                ui.popup_row = None;
            }
            None
        }
        // ... and dropped it on a box that takes it.
        PageEvent::Dropped(cell, Some(target)) => {
            let row = view.combo(cell).map(|combo| combo.row);
            let header = usize::try_from(i32::from(target) - i32::from(GROUP_BOX)).ok();
            let group = row
                .zip(header)
                .and_then(|(row, header)| Some((row, view.drop_group(row, header)?)));
            group.map(|(row, group)| SetupUiEvent::DropRow { row, group })
        }
        // A team bar list stays open on an item it cannot have now
        // (the caption, a grey item); the session ignores the pick.
        PageEvent::Picked(control @ (TEAM_MENU | SEAT_MENU), row)
            if view.combo(control).is_some_and(|combo| {
                usize::try_from(row)
                    .ok()
                    .and_then(|row| combo.choices.get(row))
                    .is_none_or(|choice| choice.greyed)
            }) =>
        {
            if let Some(list) = dialogs.control(view.page().dialog, control) {
                let _ = dialogs.gui_mut().open_popup(list, 0);
            }
            None
        }
        event => {
            let page = multiplayer_setup
                .as_ref()
                .map_or_else(RoomBox::default, |ui| ui.game_options_page);
            action(view, page, event).map(SetupUiEvent::Action)
        }
    }
}

/// The status help of the control under the pointer at `x`, `y`.
fn hovered_help(
    shell_art: &ShellArt,
    wol_lobby_globals: &WolLobbyGlobals,
    dialogs: &DialogController,
    session: &MatchSession,
    input: &MatchInputState,
    strings: &Strings,
    view: &SetupView,
) -> String {
    let (x, y) = input.cursor_px();
    let controller = dialogs;
    let gui = controller.gui();
    let hit = controller
        .top_id()
        .and_then(|top| controller.root_in(top))
        .and_then(|root| gui.hit_at(root, x, y, false))
        .and_then(|node| u16::try_from(gui.id_of(node)?).ok());
    // `0x468` is no control a press finds (it shows only while it holds a
    // picture); VERA's enlarged preview gives the box its thumbnail help
    // and the hint.
    let over_preview = hit == Some(MAP_PREVIEW);
    // VERA's online room names the badge, rank and OS of the player whose
    // name or badge is under the pointer.
    let badge = hit
        .and_then(|id| painted_row(id, BADGE))
        .map(|row| SetupColumn::Player.control(row));
    let over = hit.filter(|id| {
        !matches!(*id, MAP_PREVIEW | ROSTER_AREA) && painted_row(*id, BADGE).is_none()
    });
    // A list's own help shows while it is open, not the row line under it.
    let open = crate::ui::multiplayer_setup::open_list(gui).is_some();
    // VERA's roster: the pointer anywhere on a player's row (or its icons)
    // names them in the bottom bar, and a group's Join (or Watch) explains
    // itself.
    let player = badge
        .or(over)
        .filter(|_| !open)
        .and_then(|id| {
            crate::app::shell_network_setup::view::player_help(
                wol_lobby_globals,
                session,
                strings,
                view,
                id,
            )
        })
        .or_else(|| over.and_then(|id| crate::app::shell_network_setup::view::join_help(view, id)));
    let help = player
        .or_else(|| {
            over.or(over_preview.then_some(MAP_PREVIEW))
                .and_then(|id| tooltip_key(view.dialog, id))
                .and_then(|key| {
                    strings
                        .table()
                        .and_then(|csf| csf.get(&key))
                        .map(str::to_owned)
                })
        })
        .unwrap_or_default();
    if over_preview {
        crate::app::frontend::preview_zoom::box_help(shell_art, help)
    } else {
        help
    }
}

/// Update room pointer position and hovered status help; returns `false` if
/// no setup UI is active to receive post-pointer events.
pub fn cursor_moved_room(
    shell_art: &ShellArt,
    wol_lobby_globals: &WolLobbyGlobals,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    session: &MatchSession,
    input: &MatchInputState,
    strings: &Strings,
    touch_send: bool,
    view: &SetupView,
    layout: MultiplayerSetupLayout,
) -> bool {
    let (x, y) = input.cursor_px();
    // A held trackbar keeps the pointer from the status help too.
    let held = slider_held(dialogs) || notice_active(multiplayer_setup.as_ref());
    dialogs.on_pointer_move(x, y);
    if !held {
        // VERA's send key has no control id, so it answers its own hint here:
        // the emote button's, whose tile it borrows (`STT:EmoteButton`).
        let send_help = layout
            .with_touch_send(touch_send)
            .chat_send(view.dialog)
            .is_some_and(|key| key.contains(x, y))
            .then(|| strings.text("STT:EmoteButton"));
        let help = send_help.unwrap_or_else(|| {
            hovered_help(
                shell_art,
                wol_lobby_globals,
                dialogs,
                session,
                input,
                strings,
                view,
            )
        });
        let Some(ui) = multiplayer_setup.as_mut() else {
            return false;
        };
        ui.statics.hover(&help, Instant::now());
    }
    true
}

/// Deliver a left-button press or release to the synced room widgets.
pub fn mouse_room(
    shell_art: &ShellArt,
    skirmish_aux: &mut SkirmishAuxOwner,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    touch_send: bool,
    view: &SetupView,
    layout: MultiplayerSetupLayout,
    pressed: bool,
) -> SetupMouseOutcome {
    let (x, y) = input.cursor_px();
    // The LAN send button submits the chat edit through its Enter handler.
    let layout = layout.with_touch_send(touch_send);
    if pressed
        && layout
            .chat_send(view.dialog)
            .is_some_and(|key| key.contains(x, y))
    {
        return SetupMouseOutcome::SubmitChat;
    }
    if pressed {
        let over_preview =
            crate::app::frontend::preview_zoom::over_box(dialogs, input, view.page().dialog);
        if pointer_target(dialogs, input, view, false).is_none()
            && preview_box_shows(shell_art, multiplayer_setup.as_ref(), dialogs, view)
            && crate::app::frontend::preview_zoom::press_on_box(
                shell_art,
                skirmish_aux,
                dialogs,
                input,
                over_preview,
            )
        {
            return SetupMouseOutcome::None;
        }
        let Some(ui) = multiplayer_setup.as_mut() else {
            return SetupMouseOutcome::None;
        };
        // VERA's room: a press on the resting chat drawer opens it, and a
        // press anywhere else closes it again; the next layout reads the flag.
        if view.dialog.modern
            && dialogs.top_id() == Some(view.page().dialog)
            && crate::ui::multiplayer_setup::open_list(dialogs.gui()).is_none()
        {
            let inside = layout.chat_hover_area_contains(x, y);
            if inside != ui.chat_log_expanded {
                ui.set_chat_log_expanded(inside, Instant::now());
            }
        }
        press(dialogs, ui, view, &layout, x, y);
    } else {
        // A carried roster row drops (`PageEvent::Dropped`).
        dialogs.on_pointer_up(x, y);
    }
    SetupMouseOutcome::DispatchEvents
}

/// Poll scrollbar timers when the room or one of its boxes is on top.
pub fn poll_room(dialogs: &mut DialogController, view: &SetupView) -> Option<Option<Instant>> {
    // Another screen's dialog over the room polls its own widgets.
    if ![view.page().dialog, GAME_OPTIONS_BOX, MAP_OFFER_BOX]
        .map(Some)
        .contains(&dialogs.top_id())
    {
        return None;
    }
    Some(dialogs.poll())
}

/// Route wheel input to VERA's room when it owns the pointer.
pub fn wheel_room(
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    input: &MatchInputState,
    view: &SetupView,
    layout: &MultiplayerSetupLayout,
    lines: f32,
) -> Option<bool> {
    let (x, y) = input.cursor_px();
    let ui = multiplayer_setup.as_mut()?;
    let area = dialogs.control(view.page().dialog, ROSTER_AREA);
    let scroll = dialogs.control(view.page().dialog, ROSTER_SCROLL);
    let chat_log = dialogs.control(view.page().dialog, CHAT_LOG);
    let now = dialogs.now();
    Some(ui.wheel(
        dialogs.gui_mut(),
        area,
        scroll,
        chat_log,
        view,
        layout,
        x,
        y,
        lines,
        now,
    ))
}
