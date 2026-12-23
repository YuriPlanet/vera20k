//! Tournament surrender confirmation box: layout, sync, and input (`Layer::Menus`).
//!
//! Only OK triggers surrender (self-destruct + leave); Cancel, Enter, and
//! Escape return to gameplay.

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::{InGameMenuState, ModalOutcome};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::modal::{BoxParts, message_box_parts};
use crate::ui::shell::page::PageEvent;

const DIALOG: DialogResourceId = DialogResourceId(0x120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurrenderButton {
    Ok = 0x5AE,
    Cancel = 2,
}

/// Resolve opening the tournament surrender dialog: an observer leaves
/// immediately without self-destructing; an already finished house returns to
/// gameplay; otherwise open the surrender confirmation box.
pub fn open_outcome(lan_observer: bool, sim_runtime: &SimHost) -> ModalOutcome {
    let observer_or_watcher = lan_observer
        || sim_runtime.runtime().is_some_and(|rt| {
            let session = rt.simulation.session();
            session.is_watching() || session.is_observer_view()
        });
    if observer_or_watcher {
        return ModalOutcome::LeaveMatch { destruct: false };
    }
    let finished = sim_runtime
        .runtime()
        .and_then(|runtime| {
            let sim = &runtime.simulation;
            let house = sim.houses().get(&sim.session().current_house()?)?;
            Some(house.is_defeated() || house.is_to_die() || house.has_won() || house.has_lost())
        })
        .unwrap_or(true);
    ModalOutcome::Enter(if finished {
        InGameMenuState::Closed
    } else {
        InGameMenuState::Surrender
    })
}

/// Center the surrender message box over the match render frame.
pub fn layout(renderer: &RendererState, screen: &GameScreen) -> BoxParts {
    let (w, h) = (
        renderer.render_width(screen) as i32,
        renderer.render_height(screen) as i32,
    );
    message_box_parts(2, RectPx::new(0, 0, w, h))
}

/// Body text static control ID (takes no pointer input).
pub const BODY: u16 = 0x5B0;

fn nodes() -> vera20k_gui::NodeSpec {
    use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};
    let button = |id: SurrenderButton| NodeSpec::new(NodeKind::Button).id(id as i32);
    NodeSpec::new(NodeKind::Dialog)
        .child(
            NodeSpec::new(NodeKind::Text)
                .id(BODY.into())
                .with(Prop::Align, Value::Int(0)),
        )
        .child(button(SurrenderButton::Ok))
        .child(button(SurrenderButton::Cancel))
}

fn rect_of(layout: &BoxParts, id: u16) -> Option<RectPx> {
    match id {
        BODY => Some(layout.body),
        0x5AE => Some(layout.button(0)),
        2 => Some(layout.button(1)),
        _ => None,
    }
}

/// Synchronize the surrender box's nodes before painting.
pub fn sync(
    renderer: &RendererState,
    screen: &GameScreen,
    menus: &MatchMenusState,
    dialog_ui: &mut DialogController,
) {
    if menus.in_game_menu() != InGameMenuState::Surrender {
        return;
    }
    let layout = layout(renderer, screen);
    let rect = |id| rect_of(&layout, id);
    super::dialog_page::sync_dialog(dialog_ui, DIALOG, nodes, rect, super::dialog_page::no_sync);
}

/// Root node of the active surrender dialog.
pub fn root(presentation: &MatchPresentationState) -> Option<vera20k_gui::NodeId> {
    presentation.dialog_ui().root_in(DIALOG)
}

/// Route one pointer message (`down`: `None` for move) on the surrender box
/// and return any modal outcomes to apply.
pub fn pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    presentation: &mut MatchPresentationState,
    rules: Option<&RuleSet>,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    down: Option<bool>,
) -> Vec<ModalOutcome> {
    let layout = layout(renderer, screen);
    let (x, y) = input.cursor_px();
    let event = super::dialog_page::event_at(x, y, down);
    let ui = presentation.dialog_ui_mut();
    let rect = |id| rect_of(&layout, id);
    let events =
        super::dialog_page::route(ui, DIALOG, nodes, rect, super::dialog_page::no_sync, event);
    let mut sounds = UiSounds::default();
    let events = super::dialog_page::take_cues(&mut sounds, events);
    play_ui_sounds(rules, process_assets.audio_catalog(), &mut audio.sfx_player, sounds);
    let mut outcomes = Vec::new();
    for event in events {
        match event {
            PageEvent::Activated(0x5AE) => outcomes.push(resolve_button(SurrenderButton::Ok)),
            PageEvent::Activated(2) => outcomes.push(resolve_button(SurrenderButton::Cancel)),
            _ => {}
        }
    }
    platform.window.request_redraw();
    outcomes
}

/// Whether `button` currently shows pushed.
pub fn pressed(presentation: &MatchPresentationState, button: SurrenderButton) -> bool {
    super::dialog_page::pressed(presentation.dialog_ui(), button as u16)
}

/// Enter and Escape both cancel the surrender box.
pub fn key() -> ModalOutcome {
    resolve_button(SurrenderButton::Cancel)
}

/// OK queues self-destruct and leaves the match; Cancel closes the box.
pub fn resolve_button(button: SurrenderButton) -> ModalOutcome {
    match button {
        SurrenderButton::Ok => ModalOutcome::LeaveMatch { destruct: true },
        SurrenderButton::Cancel => ModalOutcome::Enter(InGameMenuState::Closed),
    }
}
