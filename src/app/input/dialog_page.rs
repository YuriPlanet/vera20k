//! The in-game dialogs' controls on `vera20k-gui` ([`crate::ui::shell::page`]):
//! each dialog describes its controls once (resource id and status help in
//! every node), keeps them on its layout and reads what the pointer did as
//! the shell's cues and control-id events. The scenario's modal dialogs share
//! [`crate::app::presentation::state::MatchPresentationState::dialog_ui`];
//! a dialog with state of its own (B8, A3, 0xEA) owns its controller.

use vera20k_gui::{Gui, InputEvent, MouseButton, NodeId, NodeKind, NodeSpec};

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::page::{self, PageEvent};

/// A left-button message at `(x, y)`: `down`, or a move for `None`.
pub(crate) fn event_at(x: i32, y: i32, down: Option<bool>) -> InputEvent {
    let button = MouseButton::Left;
    match down {
        None => InputEvent::PointerMove { x, y },
        Some(true) => InputEvent::PointerDown { x, y, button },
        Some(false) => InputEvent::PointerUp { x, y, button },
    }
}

/// [`event_at`] the active-game shell's cursor.
pub(crate) fn shell_event(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
    down: Option<bool>,
) -> InputEvent {
    let (x, y) = crate::app::frontend::skirmish_shell_render::in_game_shell_cursor(
        platform,
        renderer,
        screen,
        match_state,
        settings,
    );
    event_at(x, y, down)
}

/// Builds `dialog`'s controls on `ui` once, keeps them on `rect_of` (a
/// control without a rect is hidden), lets `sync` put the dialog's values on
/// them, routes `event` and returns its control events, cues included, in
/// order.
pub(crate) fn route(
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

/// What [`route`] does before its event, with no event: makes `dialog` the
/// controller's top dialog, builds its controls once, puts them on
/// `rect_of` (a control without a rect is hidden) and lets `sync` put the
/// dialog's values on them.
///
/// A renderer that paints from the nodes (`gui_paint`)
/// calls it, through [`InGameDialog::sync`], every drawn frame before it
/// paints: input syncs the nodes only when the pointer sends a message, so
/// the first frame, a resize or a control a mode hides would otherwise
/// paint stale nodes or none. Already active and built, it allocates
/// nothing (`ensure_active`, `ensure_built` and `sync_rects` only compare
/// and set); `sync` should set text props with
/// [`crate::ui::shell::page::set_text`] to keep it so.
pub(crate) fn sync_dialog(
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

/// [`route`] with nothing to sync.
pub(crate) fn no_sync(_: &mut Gui, _: NodeId) {}

/// Which controller owns an [`InGameDialog`]'s `vera20k-gui` nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InGameDialogController {
    Shared,
    Connection,
    Sound,
}

/// An in-game shell dialog over the active-game shell (`0x00621E90` ->
/// `0x0072F540`), as its router and painter
/// ([`crate::app::frontend::skirmish_shell_render`]) share it. Every one has
/// the right-panel title static 0x694, a lower right-panel button
/// (`0x0060B000`) and the status line 0x695 in the same places, each a node
/// of its [`NodeSpec`] ([`crate::ui::shell::in_game_shell::panel_statics`])
/// kept on its layout's rects with its own controls.
pub(crate) struct InGameDialog {
    pub(crate) id: DialogResourceId,
    /// Title 0x694's caption, when it shows one.
    pub(crate) title: Option<(&'static str, &'static str)>,
    /// The lower right-panel button's id and caption.
    pub(crate) lower: (u16, (&'static str, &'static str)),
    /// The render pass's label.
    pub(crate) label: &'static str,
    /// The controller its controls live on.
    pub(crate) controller: InGameDialogController,
    /// Its boxes play GUICheckboxSound where their proc cases do, not at
    /// the toggle.
    pub(crate) own_checkbox_sound: bool,
    /// While a trackbar holds the pointer the status line shows the help
    /// of the control under it ([`help`]).
    pub(crate) help_under_held: bool,
    /// The status help's text by its key while no string table is loaded.
    pub(crate) help_fallback: fn(&str) -> &'static str,
}

impl InGameDialog {
    pub(crate) fn ui<'a>(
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

    pub(crate) fn ui_mut<'a>(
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

    /// [`sync_dialog`] on the dialog's controller: its renderer's per-frame
    /// call before it paints from the nodes.
    pub(crate) fn sync(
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

    /// One pointer message at the shell cursor (`down`: `None` moves),
    /// [`route`]d on the dialog's controller, its cues' sounds put in
    /// `sounds`; returns the rest.
    pub(crate) fn route(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &mut MatchState,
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
            &frontend.screen,
            match_state,
            settings,
            down,
        );
        let Some(ui) = self.ui_mut(&mut match_state.match_presentation, &mut match_state.menus)
        else {
            return Vec::new();
        };
        let mut events = route(ui, self.id, nodes, rect_of, sync, event);
        if self.own_checkbox_sound {
            events.retain(|event| *event != PageEvent::Cue(page::PageCue::Checkbox));
        }
        take_cues(sounds, events)
    }
}

/// A dialog's `layout` on the active-game shell as it stands.
pub(crate) fn layout<L>(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    layout: impl FnOnce(i32, i32, crate::ui::shell::in_game_shell::InGameShellLayout, [i32; 2]) -> L,
) -> Option<L> {
    Some(
        crate::app::frontend::skirmish_shell_render::current_in_game_shell_layout(
            platform,
            renderer,
            frontend,
            match_state,
            rules,
            settings,
        )?
        .place(layout),
    )
}

/// One left-button message (`down`: `None` moves) on the in-game shell
/// dialog `menu` shows, if it is one of these.
pub(crate) fn in_game_pointer(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    menu: crate::ui::pause_menu::InGameMenuState,
    down: Option<bool>,
) {
    use crate::ui::pause_menu::InGameMenuState;
    match menu {
        InGameMenuState::Menu => super::pause_menu::pointer(
            platform,
            config,
            renderer,
            diag,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            down,
        ),
        InGameMenuState::AbortConfirm => super::abort::pointer(
            platform,
            config,
            renderer,
            diag,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            down,
        ),
        InGameMenuState::Surrender => super::surrender::pointer(
            platform,
            config,
            renderer,
            diag,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            down,
        ),
        InGameMenuState::Sound => super::sound::pointer(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            down,
        ),
        InGameMenuState::Diplomacy => super::diplomacy::pointer(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            down,
        ),
        InGameMenuState::MissionBriefing => super::restate::pointer(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            down,
        ),
        _ => {}
    }
}

/// Moves the sounds of the cues among `events` (an enabled button's
/// GUIMainButtonSound at mouse down, `0x0061374B`) into `sounds` and returns
/// the rest.
pub(crate) fn take_cues(sounds: &mut UiSounds, events: Vec<PageEvent>) -> Vec<PageEvent> {
    let mut rest = Vec::with_capacity(events.len());
    for event in events {
        match event {
            PageEvent::Cue(cue) => sounds.push(cue.into()),
            event => rest.push(event),
        }
    }
    rest
}

/// Whether control `id` shows pushed: captured and still under the pointer
/// (612B70).
pub(crate) fn pressed(ui: &DialogController, id: u16) -> bool {
    let gui = ui.gui();
    let Some(root) = ui.top_id().and_then(|dialog| ui.root_in(dialog)) else {
        return false;
    };
    gui.find_id(root, id.into())
        .is_some_and(|node| gui.shows_pressed(node))
}

/// The control under the pointer.
pub(crate) fn hovered(ui: &DialogController) -> Option<u16> {
    u16::try_from(ui.gui().id_of(ui.gui().hovered()?)?).ok()
}

/// The status help (`0x006040B0`) of the control under the pointer: its
/// node's help key. While a trackbar holds the pointer the GUI hovers
/// nothing until its release (`SetCapture` 0x0061E4DF): the held trackbar
/// keeps its own help (FF's), or with `under` (the pointer) the control a
/// press there lands on shows its (B8 reads it on every move).
pub(crate) fn help(ui: &DialogController, under: Option<(i32, i32)>) -> Option<&str> {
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
