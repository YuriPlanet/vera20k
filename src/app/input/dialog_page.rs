//! In-game shell dialog controls on `vera20k-gui` (`ui::shell::page`).
//!
//! Each dialog declares its control tree once, syncs control bounds and values
//! against its layout, and routes pointer input into UI sound cues and control
//! events. Modal dialogs share `MatchPresentationState::dialog_ui`, while
//! stateful dialogs (Sound, Connection) keep their own controllers on
//! `MatchMenusState`.

use vera20k_gui::{Gui, InputEvent, MouseButton, NodeId, NodeKind, NodeSpec};

use crate::app::PlatformState;
use crate::app::input::in_game_shell_layout;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::ui_sound::UiSounds;
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::in_game_shell::InGameShellLayout;
use crate::ui::shell::page::{self, PageEvent};

/// A left-button message at `(x, y)`: `down`, or a pointer move for `None`.
pub fn event_at(x: i32, y: i32, down: Option<bool>) -> InputEvent {
    let button = MouseButton::Left;
    match down {
        None => InputEvent::PointerMove { x, y },
        Some(true) => InputEvent::PointerDown { x, y, button },
        Some(false) => InputEvent::PointerUp { x, y, button },
    }
}

/// [`event_at`] at the active-game shell's cursor position.
pub fn shell_event(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
    down: Option<bool>,
) -> InputEvent {
    let (x, y) = in_game_shell_layout::in_game_shell_cursor(
        platform,
        renderer,
        screen,
        input,
        presentation,
        settings,
    );
    event_at(x, y, down)
}

/// Builds `dialog`'s controls on `ui` once, places them on `rect_of` (a
/// control without a rect is hidden), lets `sync` update control values,
/// routes `event` and returns its control events (including sound cues) in
/// order.
pub fn route(
    ui: &mut DialogController,
    dialog: DialogResourceId,
    nodes: impl FnOnce() -> NodeSpec,
    rect_of: impl Fn(u16) -> Option<RectPx>,
    sync: impl FnOnce(&mut Gui, NodeId),
    event: InputEvent,
) -> Vec<PageEvent> {
    sync_dialog(ui, dialog, nodes, rect_of, sync);
    ui.on_input(event);
    let events = ui.drain_events();
    page::page_events(ui.gui(), events)
}

/// Ensures `dialog` is active on `ui`, builds its controls once, updates
/// bounds from `rect_of`, and lets `sync` populate control values without
/// routing any input event.
pub fn sync_dialog(
    ui: &mut DialogController,
    dialog: DialogResourceId,
    nodes: impl FnOnce() -> NodeSpec,
    rect_of: impl Fn(u16) -> Option<RectPx>,
    sync: impl FnOnce(&mut Gui, NodeId),
) {
    ui.ensure_active(dialog);
    crate::ui::shell::menu_page::sync_nodes(ui, dialog, nodes, rect_of, &[]);
    if let Some(root) = ui.root_in(dialog) {
        sync(ui.gui_mut(), root);
    }
}

/// No-op callback for [`route`] and [`sync_dialog`].
pub fn no_sync(_: &mut Gui, _: NodeId) {}

/// Which controller owns an [`InGameDialog`]'s `vera20k-gui` nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InGameDialogController {
    Shared,
    Connection,
    Sound,
}

/// Shared descriptor for an in-game dialog rendered over the active-game
/// shell (right-panel title, lower right-panel button, and bottom status line).
pub struct InGameDialog {
    pub id: DialogResourceId,
    /// Optional title caption `(string_key, fallback)`.
    pub title: Option<(&'static str, &'static str)>,
    /// Lower right-panel button control ID and `(string_key, fallback)`.
    pub lower: (u16, (&'static str, &'static str)),
    /// Render pass label.
    pub label: &'static str,
    /// Controller that owns the dialog's nodes.
    pub controller: InGameDialogController,
    /// Suppress automatic checkbox cue sounds when the dialog plays them itself.
    pub own_checkbox_sound: bool,
    /// While a trackbar holds pointer capture, show status help for the control
    /// currently under the pointer rather than the captured trackbar.
    pub help_under_held: bool,
    /// Fallback text for a status help key when no string table is loaded.
    pub help_fallback: fn(&str) -> &'static str,
}

impl InGameDialog {
    pub fn ui<'a>(
        &self,
        presentation: &'a MatchPresentationState,
        menus: &'a MatchMenusState,
    ) -> Option<&'a DialogController> {
        match self.controller {
            InGameDialogController::Shared => Some(presentation.dialog_ui()),
            InGameDialogController::Connection => Some(menus.connection_ui()),
            InGameDialogController::Sound => Some(&menus.sound_dialog()?.ui),
        }
    }

    pub fn ui_mut<'a>(
        &self,
        presentation: &'a mut MatchPresentationState,
        menus: &'a mut MatchMenusState,
    ) -> Option<&'a mut DialogController> {
        match self.controller {
            InGameDialogController::Shared => Some(presentation.dialog_ui_mut()),
            InGameDialogController::Connection => Some(menus.connection_ui_mut()),
            InGameDialogController::Sound => Some(&mut menus.sound_dialog_mut()?.ui),
        }
    }

    /// Synchronize the dialog's nodes on its owning controller before painting.
    pub fn sync(
        &self,
        presentation: &mut MatchPresentationState,
        menus: &mut MatchMenusState,
        nodes: impl FnOnce() -> NodeSpec,
        rect_of: impl Fn(u16) -> Option<RectPx>,
        sync: impl FnOnce(&mut Gui, NodeId),
    ) {
        if let Some(ui) = self.ui_mut(presentation, menus) {
            sync_dialog(ui, self.id, nodes, rect_of, sync);
        }
    }

    /// Route one pointer message at the active-game shell cursor, pushing cue
    /// sounds into `sounds` and returning the remaining page events.
    pub fn route(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        screen: &GameScreen,
        input: &MatchInputState,
        presentation: &mut MatchPresentationState,
        menus: &mut MatchMenusState,
        sounds: &mut UiSounds,
        settings: &RetailOptionsProfile,
        down: Option<bool>,
        nodes: impl FnOnce() -> NodeSpec,
        rect_of: impl Fn(u16) -> Option<RectPx>,
        sync: impl FnOnce(&mut Gui, NodeId),
    ) -> Vec<PageEvent> {
        let event = shell_event(
            platform,
            renderer,
            screen,
            input,
            presentation,
            settings,
            down,
        );
        let Some(ui) = self.ui_mut(presentation, menus) else {
            return Vec::new();
        };
        let mut events = route(ui, self.id, nodes, rect_of, sync, event);
        if self.own_checkbox_sound {
            events.retain(|event| *event != PageEvent::Cue(page::PageCue::Checkbox));
        }
        take_cues(sounds, events)
    }
}

/// Place a dialog's layout on the active-game shell geometry.
pub fn layout<L>(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
    layout: impl FnOnce(i32, i32, InGameShellLayout, [i32; 2]) -> L,
) -> Option<L> {
    Some(
        in_game_shell_layout::current_in_game_shell_layout(
            platform,
            renderer,
            screen,
            sim_runtime,
            presentation,
            menus,
            rules,
            settings,
        )?
        .place(layout),
    )
}

/// Move sound cues from `events` into `sounds` and return the non-cue events.
pub fn take_cues(sounds: &mut UiSounds, events: Vec<PageEvent>) -> Vec<PageEvent> {
    let mut rest = Vec::with_capacity(events.len());
    for event in events {
        match event {
            PageEvent::Cue(cue) => sounds.push(cue.into()),
            event => rest.push(event),
        }
    }
    rest
}

/// Whether control `id` currently appears pushed (captured and under pointer).
pub fn pressed(ui: &DialogController, id: u16) -> bool {
    let gui = ui.gui();
    let Some(root) = ui.top_id().and_then(|dialog| ui.root_in(dialog)) else {
        return false;
    };
    gui.find_id(root, id.into())
        .is_some_and(|node| gui.shows_pressed(node))
}

/// Control ID currently under the pointer, if any.
pub fn hovered(ui: &DialogController) -> Option<u16> {
    u16::try_from(ui.gui().id_of(ui.gui().hovered()?)?).ok()
}

/// Status-line help key for the control under the pointer (or the held trackbar).
pub fn help(ui: &DialogController, under: Option<(i32, i32)>) -> Option<&str> {
    let gui = ui.gui();
    let held = gui
        .pressed()
        .filter(|node| gui.tree().kind(*node) == Ok(NodeKind::Trackbar));
    let node = match (held, under) {
        (Some(_), Some((x, y))) => gui.hit_at(ui.root_in(ui.top_id()?)?, x, y, true),
        (Some(held), None) => Some(held),
        (None, _) => gui.hovered(),
    }?;
    page::help_key(gui, node).filter(|key| !key.is_empty())
}
