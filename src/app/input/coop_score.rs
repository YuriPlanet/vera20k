//! BC6 (`0xBC6`) window input adapter. The dialog produces intents;
//! `app::cooperative_round` and `MatchSession` decide their effects.

use crate::app::frontend::frontend_owners::ScorePagesOwner;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::render::gpu::GpuContext;
use crate::ui::coop_score_shell::*;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::page::PageEvent;
use crate::util::time::Instant;
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

/// Co-op score layout, for painting and for the pointer alike; `wide` is
/// [`ShellLayout::wide`].
pub(crate) fn layout(gpu: &GpuContext, wide: bool) -> CoopScoreLayout {
    let (w, h) = shell_layout::shell_screen_size(gpu);
    let (w, h) = (w as i32, h as i32);
    wide.then(|| CoopScoreLayout::wide(w, h))
        .flatten()
        .unwrap_or_else(|| CoopScoreLayout::new(w, h, shell_layout::fills_window(gpu)))
}

/// The cooperative score dialog owns the result screen while its page is open.
pub(crate) fn active(chrome: &ShellChromeOwner, scores: &ScorePagesOwner) -> bool {
    matches!(chrome.screen(), GameScreen::MissionResult { .. })
        && scores.coop_score_page().is_some()
}

fn sync(
    renderer: &RendererState,
    scores: &ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    session: &MatchSession,
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    layout: &CoopScoreLayout,
) {
    let view = crate::app::cooperative_round::view(
        multiplayer_shell_runtime,
        session,
        sim_runtime,
        rules,
        strings,
    );
    let page = scores.coop_score_page();
    let can_continue = page.is_some_and(|page| page.model.can_continue);
    let enabled = [CONTINUE, QUIT].map(|id| (id, enabled_in(view.as_ref(), page, id)));
    let rows = page.map_or(0, |page| page.ui.chat.lines.len());
    let slots = view.as_ref().map_or([false; 2], |view| {
        view.slots.each_ref().map(Option::is_some)
    });
    let font = &renderer.bit_font;
    let controller = dialogs;
    controller.ensure_active(COOP_SCORE_DIALOG);
    controller.set_scale_in(COOP_SCORE_DIALOG, layout.page.scale);
    let rect_of = |id| match id {
        TITLE => Some(layout.page.title),
        STATUS => Some(layout.page.status_help),
        id => layout
            .control_rect(id)
            .filter(|_| shown(id, can_continue, slots)),
    };
    crate::ui::shell::menu_page::sync_nodes(
        controller,
        COOP_SCORE_DIALOG,
        nodes,
        rect_of,
        &enabled,
    );
    if let (Some(view), Some(root)) = (&view, controller.root_in(COOP_SCORE_DIALOG)) {
        sync_values(controller.gui_mut(), root, view);
    }
    if controller.focused_control(COOP_SCORE_DIALOG).is_none() {
        controller.focus_control(COOP_SCORE_DIALOG, Some(CHAT));
    }
    if let Some(log) = controller.control(COOP_SCORE_DIALOG, CHAT_LOG) {
        let _ = controller.gui_mut().log_rows(log, rows, 0);
    }
    if let (Some(chat), Some(_)) = (
        controller.control(COOP_SCORE_DIALOG, CHAT),
        layout.control_rect(CHAT),
    ) {
        let _ = controller
            .gui_mut()
            .keep_caret_in_view(chat, &|text| font.text_width(text));
    }
}

/// The round's picks on BC6's nodes, in one pass over them, each written
/// only on a change: Difficulty's position, the flags' PCX and the lists'
/// swatches (a colour's pick shows its swatch alone).
fn sync_values(
    gui: &mut vera20k_gui::Gui,
    root: vera20k_gui::NodeId,
    view: &crate::app::cooperative_round::CoopScoreView,
) {
    use crate::ui::shell::page::{set_if_changed, set_node_text};
    use vera20k_gui::{Prop, Value};
    let count = gui.tree().children(root).map_or(0, <[_]>::len);
    for index in 0..count {
        let Some(node) = gui
            .tree()
            .children(root)
            .ok()
            .and_then(|children| children.get(index).copied())
        else {
            break;
        };
        let Some(id) = gui.id_of(node).and_then(|id| u16::try_from(id).ok()) else {
            continue;
        };
        if id == DIFFICULTY {
            set_if_changed(gui, node, Prop::Pos, Value::Int(view.difficulty));
            continue;
        }
        let slot = |ids: [u16; 2]| {
            let row = ids.iter().position(|each| *each == id)?;
            view.slots[row].as_ref()
        };
        if FLAGS.contains(&id) {
            let flag = slot(FLAGS).and_then(|slot| slot.flag.as_deref());
            set_node_text(gui, node, Prop::Art, flag.unwrap_or_default());
            continue;
        }
        let choice = match (slot(COUNTRIES), slot(COLORS), slot(STARTS)) {
            (Some(slot), _, _) => &slot.country,
            (_, Some(slot), _) => &slot.color,
            (_, _, Some(slot)) => &slot.start,
            _ => continue,
        };
        let same = match (gui.get(node, Prop::Swatches).ok().flatten(), choice.swatch) {
            (Some(Value::Items(items)), Some(swatch)) => {
                items.len() == 1 && items[0].parse::<usize>() == Ok(swatch)
            }
            (Some(Value::Items(items)), None) => items.is_empty(),
            (None, None) => true,
            _ => false,
        };
        if !same {
            let items = choice.swatch.map(|swatch| vec![swatch.to_string()]);
            let _ = gui.set(
                node,
                Prop::Swatches,
                Value::Items(items.unwrap_or_default()),
            );
        }
    }
}

pub(crate) fn update_geometry(
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    scores: &ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
) {
    if active(chrome, scores) {
        let layout = layout(&renderer.gpu, shell_layout.wide());
        sync(
            renderer,
            scores,
            multiplayer_shell_runtime,
            dialogs,
            session,
            sim_runtime,
            rules,
            strings,
            &layout,
        );
    }
}

fn enabled(
    scores: &ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    session: &MatchSession,
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    id: u16,
) -> bool {
    let view = crate::app::cooperative_round::view(
        multiplayer_shell_runtime,
        session,
        sim_runtime,
        rules,
        strings,
    );
    enabled_in(view.as_ref(), scores.coop_score_page(), id)
}

fn enabled_in(
    view: Option<&crate::app::cooperative_round::CoopScoreView>,
    page: Option<&CoopScorePage>,
    id: u16,
) -> bool {
    let (Some(view), Some(page)) = (view, page) else {
        return false;
    };
    if !page.model.can_continue && hidden_on_final_mission(id) {
        return false;
    }
    match id {
        CONTINUE => view.continue_enabled,
        QUIT => view.quit_enabled,
        CHAT | CHAT_LOG => true,
        _ => false,
    }
}

pub(crate) fn key_action(
    renderer: &RendererState,
    scores: &ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    event: &KeyEvent,
) -> Option<CoopScoreAction> {
    if !event.state.is_pressed() {
        return None;
    }
    let code = if let PhysicalKey::Code(code) = event.physical_key {
        Some(code)
    } else {
        None
    };
    key_press_action(
        renderer,
        scores,
        multiplayer_shell_runtime,
        dialogs,
        shell_layout,
        session,
        sim_runtime,
        rules,
        strings,
        code,
        event.text.as_deref(),
    )
}

pub(crate) fn key_press_action(
    renderer: &RendererState,
    scores: &ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    code: Option<KeyCode>,
    text: Option<&str>,
) -> Option<CoopScoreAction> {
    if scores.coop_score_page().is_none() {
        return None;
    }
    let layout = layout(&renderer.gpu, shell_layout.wide());
    sync(
        renderer,
        scores,
        multiplayer_shell_runtime,
        dialogs,
        session,
        sim_runtime,
        rules,
        strings,
        &layout,
    );
    crate::ui::lan_shell::chat_key(dialogs, COOP_SCORE_DIALOG, code, text).map(CoopScoreAction::Chat)
}

fn pointer(
    renderer: &RendererState,
    scores: &ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    session: &MatchSession,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    sounds: &mut UiSounds,
    layout: &CoopScoreLayout,
    down: Option<bool>,
) -> Option<u16> {
    sync(
        renderer,
        scores,
        multiplayer_shell_runtime,
        dialogs,
        session,
        sim_runtime,
        rules,
        strings,
        layout,
    );
    let (x, y) = input.cursor_px();
    let event = crate::app::input::dialog_page::event_at(x, y, down);
    dialogs.on_input(event);
    let events = crate::app::shell_main_menu::shell_page_events(dialogs, sounds, false);
    events.into_iter().rev().find_map(|event| match event {
        PageEvent::Activated(id) => Some(id),
        _ => None,
    })
}

pub(crate) fn cursor_moved(
    renderer: &RendererState,
    scores: &ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    let layout = layout(&renderer.gpu, shell_layout.wide());
    pointer(
        renderer,
        scores,
        multiplayer_shell_runtime,
        dialogs,
        session,
        sim_runtime,
        input,
        rules,
        strings,
        sounds,
        &layout,
        None,
    );
}

pub(crate) fn mouse_action(
    renderer: &RendererState,
    scores: &ScorePagesOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    sounds: &mut UiSounds,
    button: MouseButton,
    pressed: bool,
) -> Option<CoopScoreAction> {
    if button != MouseButton::Left {
        return None;
    }
    if crate::app::cooperative_round::view(
        multiplayer_shell_runtime,
        session,
        sim_runtime,
        rules,
        strings,
    )
    .is_none()
        || scores.coop_score_page().is_none()
    {
        return None;
    }
    let layout = layout(&renderer.gpu, shell_layout.wide());
    let over = crate::ui::shell::menu_page::hovered_id(dialogs, COOP_SCORE_DIALOG).filter(|id| {
        enabled(
            scores,
            multiplayer_shell_runtime,
            session,
            sim_runtime,
            rules,
            strings,
            *id,
        )
    });
    let activated = pointer(
        renderer,
        scores,
        multiplayer_shell_runtime,
        dialogs,
        session,
        sim_runtime,
        input,
        rules,
        strings,
        sounds,
        &layout,
        Some(pressed),
    );
    let action = match activated {
        Some(CONTINUE) => Some(CoopScoreAction::Continue),
        Some(QUIT) => Some(CoopScoreAction::Quit),
        _ => None,
    };
    if over.is_none() {
        dialogs.gui_mut().cancel_pointer();
    }
    action
}

/// The chat list's scrollbar repeat timer.
pub(crate) fn poll(
    window: &crate::app::state::PlatformWindow,
    controller: &mut DialogController,
) -> Option<Instant> {
    controller.poll_then(|| window.request_redraw())
}
