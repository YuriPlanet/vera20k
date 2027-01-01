//! Shared Keyboard Options dialog lifecycle, key capture, and input (`Layer::Menus`).
//!
//! Operates on disjoint platform, renderer, input, presentation, menu, and
//! `KeyboardState` borrows and returns plain close/parent-rebuild requests for
//! the host shell to execute.

use crate::app::PlatformState;
use crate::app::config::Config;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::input::hotkeys::{self, BindingAssignmentError, catalog::registered_commands};
use crate::app::input::in_game_shell_layout::{self, InGameShellSurface};
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
#[cfg(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android"
))]
use crate::app::keyboard_shim::KeyEventExtModifierSupplement;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformWindow;
use crate::app::strings::Strings;
use crate::app::ui_modules::UiModules;
use crate::app::ui_sound::UiSounds;
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::keyboard::*;
use crate::ui::shell::page::PageEvent;
use crate::util::time::Instant;
use vera20k_gui::{Prop, Value};
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::{Key, ModifiersState, NamedKey};
#[cfg(not(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android"
)))]
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

pub use hotkeys::key_name;

/// One input of the open page.
#[derive(Debug, Clone, Copy)]
pub enum KeyboardInput<'a> {
    /// A controller page requested the same transition as Keyboard Options.
    #[cfg(target_os = "horizon")]
    ControllerClose(KeyboardCloseRequest),
    Key(&'a KeyEvent),
    Move,
    Button(MouseButton, bool),
    /// Wheel lines.
    Wheel(f32),
    /// Android's BACK, which is the page's Cancel.
    Cancel,
}

/// What the host does after one [`KeyboardInput`]: draw, play the cues, then
/// close the page.
#[derive(Debug, Default)]
pub struct KeyboardOutput {
    pub redraw: bool,
    pub sounds: UiSounds,
    pub close: Option<KeyboardCloseRequest>,
}

/// Where the open page draws and the pointer on it, in the same pixels: the
/// active-game shell's in game, or the window's on the front end.
#[derive(Debug, Clone, Copy)]
pub struct KeyboardSurface {
    layout: KeyboardLayout,
    pointer: (i32, i32),
}

/// The surface of the page `parent` opened; `in_game` is the active-game
/// shell, which the page needs over a running game.
pub fn surface(
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    parent: KeyboardParent,
    in_game: Option<InGameShellSurface>,
    input: &MatchInputState,
) -> Option<KeyboardSurface> {
    let (width, height, shell, pointer) = match parent {
        KeyboardParent::GameControls => {
            let InGameShellSurface { shell, pointer } = in_game?;
            let art = (shell.layout, shell.button_size);
            (shell.width, shell.height, Some(art), pointer)
        }
        KeyboardParent::Launcher => (
            renderer.render_width(screen) as i32,
            renderer.render_height(screen) as i32,
            None,
            input.cursor_px(),
        ),
    };
    let layout = crate::app::frontend::shell_layout::keyboard_layout(
        &renderer.gpu,
        width,
        height,
        shell,
        shell_layout.wide(),
    );
    Some(KeyboardSurface { layout, pointer })
}

/// Resolve the open Keyboard Options dialog's layout.
pub fn layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    dialog: Option<&KeyboardState>,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<KeyboardLayout> {
    layout_and_pointer(
        platform,
        renderer,
        screen,
        shell_layout,
        dialog,
        sim_runtime,
        input,
        presentation,
        menus,
        rules,
        settings,
    )
    .map(|(layout, _)| layout)
}

/// [`layout`] and the pointer in its pixel space: the active-game shell's in
/// game, or the window's on the front end.
pub(super) fn layout_and_pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    dialog: Option<&KeyboardState>,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<(KeyboardLayout, (i32, i32))> {
    let parent = dialog?.parent;
    let in_game = match parent {
        KeyboardParent::GameControls => in_game_shell_layout::current_surface(
            platform,
            renderer,
            screen,
            sim_runtime,
            input,
            presentation,
            menus,
            rules,
            settings,
        ),
        KeyboardParent::Launcher => None,
    };
    surface(renderer, screen, shell_layout, parent, in_game, input)
        .map(|surface| (surface.layout, surface.pointer))
}

/// Synchronize Keyboard Options nodes before painting.
pub fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    dialog: &mut Option<KeyboardState>,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) -> Option<KeyboardLayout> {
    let layout = layout(
        platform,
        renderer,
        screen,
        shell_layout,
        dialog.as_ref(),
        sim_runtime,
        input,
        presentation,
        menus,
        rules,
        settings,
    )?;
    let dialog_ref = dialog.as_ref()?;
    let catalog = registered_commands();
    let bindings = input.hotkey_bindings();
    let selected = dialog_ref
        .selected()
        .and_then(|row| dialog_ref.rows.get(row).copied());
    let shortcut = selected
        .and_then(|row| catalog.get(dialog_ref.commands[row].command_index))
        .map(|metadata| {
            bindings
                .first_key(metadata.command)
                .map(key_name)
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let owner = shortcut_owner(bindings, &dialog_ref.commands, dialog_ref.captured)
        .filter(|_| dialog_ref.current_owner_visible)
        .and_then(|owner| catalog.iter().find(|meta| meta.command == owner))
        .map(|meta| {
            let name = localized(strings, meta.name_key, meta.parameter);
            if name.starts_with("MISSING:") || name == meta.name_key {
                meta.ini_name.to_owned()
            } else {
                name
            }
        });
    let capture = key_name(dialog_ref.captured);
    let error = dialog_ref.error.map(|key| strings.label(key, key));
    let dialog_mut = dialog.as_mut()?;
    let rows = Value::Rect(layout.category_rows(dialog_mut.categories.len()));
    dialog_mut.ui.set_scale(layout.scale);
    let KeyboardState {
        ui,
        commands,
        categories,
        category,
        title,
        ..
    } = dialog_mut;
    super::dialog_page::sync_dialog(
        ui,
        KEYBOARD_PAGE.dialog,
        || vera20k_gui::NodeSpec::new(vera20k_gui::NodeKind::Dialog),
        |id| layout.rect(id),
        |gui, root| {
            use crate::ui::shell::page::{set, set_text};
            let heading = crate::ui::shell::in_game_shell::TITLE;
            set_text(gui, root, heading, Prop::Text, title.text());
            let face = KeyboardControl::Category.id();
            set(gui, root, face, Prop::PopupRect, rows);
            let name = categories.get(*category).map_or("", String::as_str);
            set_text(gui, root, face, Prop::Text, name);
            let description = selected.map_or("", |row| commands[row].description.as_str());
            set_text(gui, root, DESCRIPTION_TEXT, Prop::Text, description);
            let id = KeyboardControl::CurrentShortcut.id();
            set_text(gui, root, id, Prop::Text, &shortcut);
            let name = owner.as_deref().unwrap_or("");
            set_text(
                gui,
                root,
                KeyboardControl::CurrentOwner.id(),
                Prop::Text,
                name,
            );
            set_text(gui, root, CAPTURE_TEXT, Prop::Text, &capture);
            let error = error.as_deref().unwrap_or("");
            set_text(gui, root, KeyboardControl::Error.id(), Prop::Text, error);
        },
    );
    Some(layout)
}

pub(super) fn localized(strings: &Strings, key: &str, parameter: Option<u8>) -> String {
    // Extension commands can be available without the matching string table.
    // Keep an installed or mod-supplied command name whenever one exists.
    let fallback = match key {
        "TXT_TOGGLE_POWER" => Some("VERA:TogglePower"),
        "TXT_TOGGLE_POWER_DESC" => Some("VERA:TogglePowerDesc"),
        "TXT_FPS_COUNTER" => Some("VERA:AresFpsCounter"),
        "TXT_FPS_COUNTER_DESC" => Some("VERA:AresFpsCounterDesc"),
        "TXT_DEVELOPMENT" => Some(hotkeys::catalog::VERA_CATEGORY_KEY),
        "TXT_FIRE_TACTICAL_SW_XX" => Some("VERA:SidebarSlot"),
        "TXT_FIRE_TACTICAL_SW_XX_DESC" => Some("VERA:SidebarSlotDesc"),
        "TXT_TOGGLE_SW_SIDEBAR" => Some("VERA:ToggleLeftSidebar"),
        "TXT_TOGGLE_SW_SIDEBAR_DESC" => Some("VERA:ToggleLeftSidebarDesc"),
        _ => None,
    };
    let text = match fallback {
        Some(vera) if strings.table().and_then(|csf| csf.get(key)).is_none() => {
            crate::i18n::tr(vera)
        }
        _ => strings.label(key, key),
    };
    match parameter {
        Some(value) => text
            .replace("%2d", &format!("{value:2}"))
            .replace("%d", &value.to_string()),
        None => text,
    }
}

/// Both desktop editors offer the commands enabled by the selected game's rules.
pub fn command_rows(rules: Option<&RuleSet>, strings: &Strings) -> Vec<KeyboardCommandRow> {
    command_rows_for(rules, strings, hotkeys::offline_controller_configured())
}

fn command_rows_for(
    rules: Option<&RuleSet>,
    strings: &Strings,
    controller: bool,
) -> Vec<KeyboardCommandRow> {
    let sw_sidebar_globals = rules
        .filter(|rules| rules.phobos())
        .map(|rules| rules.sw_sidebar);
    let ares = rules.is_some_and(RuleSet::ares);
    let offline_power = rules.is_some_and(crate::app::input::power_mode::offers_offline_shortcut);
    registered_commands()
        .iter()
        .enumerate()
        .filter(|(_, metadata)| controller || !hotkeys::is_controller_command(metadata.command))
        .filter(|(_, metadata)| {
            ares || !hotkeys::catalog::is_ares_command(metadata.command)
                || (offline_power && metadata.command == hotkeys::HotkeyCommand::TogglePower)
        })
        .filter(|(_, metadata)| {
            use hotkeys::HotkeyCommand::{FireTacticalSw, ToggleSwSidebar};
            match metadata.command {
                FireTacticalSw(_) => sw_sidebar_globals.is_some_and(|globals| globals.keys_enabled),
                ToggleSwSidebar => {
                    sw_sidebar_globals.is_some_and(|globals| globals.toggle_key_enabled)
                }
                _ => true,
            }
        })
        .map(|(index, metadata)| KeyboardCommandRow {
            command_index: index,
            name: localized(strings, metadata.name_key, metadata.parameter),
            category: localized(strings, metadata.category_key, None),
            description: localized(strings, metadata.description_key, metadata.parameter),
        })
        .collect()
}

/// Populate and install a fresh Keyboard Options dialog state for `parent`.
/// When opening from `KeyboardParent::GameControls`, the host shell must enter
/// `InGameMenuState::Keyboard` first.
pub fn install(
    window: &PlatformWindow,
    dialog: &mut Option<KeyboardState>,
    rules: Option<&RuleSet>,
    strings: &Strings,
    parent: KeyboardParent,
    controller: bool,
) {
    let commands = command_rows_for(rules, strings, controller);
    *dialog = Some(KeyboardState::new(
        parent,
        commands,
        vec![localized(
            strings,
            hotkeys::catalog::VERA_CATEGORY_KEY,
            None,
        )],
    ));
    refresh_title(dialog, strings);
    window.request_redraw();
}

/// Resolve the open page's heading into its static after opening or language changes.
pub fn refresh_title(dialog: &mut Option<KeyboardState>, strings: &Strings) {
    let text = strings.label(KEYBOARD_PAGE.title_key, "Keyboard Options");
    if let Some(dialog) = dialog.as_mut() {
        dialog.title.set_text(&text, Instant::now());
    }
}

fn reload(
    config: &Config,
    input: &mut MatchInputState,
    ui_modules: &mut Option<UiModules>,
    process_assets: &ProcessAssets,
    reset: bool,
) {
    let Some(config) = config.game_config() else {
        return;
    };
    let archive = process_assets
        .manager()
        .and_then(|a| a.get_archive_ref("KEYBOARDMD.INI"));
    *input.hotkey_bindings_mut() = if reset {
        crate::app::persistence::keyboard::reset(config.paths.settings_dir(), archive)
    } else {
        crate::app::persistence::keyboard::reload(config.paths.settings_dir(), archive)
    };
    crate::app::ui_modules::rebind_game_keys(ui_modules, input);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardExit {
    Back,
    Cancel,
    PumpTerminated,
    #[cfg(target_os = "horizon")]
    ControllerBack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BindingExit {
    Save,
    Reload,
    Retain,
}

impl KeyboardExit {
    fn binding_action(self) -> BindingExit {
        match self {
            Self::Back => BindingExit::Save,
            Self::Cancel => BindingExit::Reload,
            Self::PumpTerminated => BindingExit::Retain,
            #[cfg(target_os = "horizon")]
            Self::ControllerBack => BindingExit::Retain,
        }
    }

    fn recreate_parent(self, parent: KeyboardParent) -> bool {
        self != Self::PumpTerminated || parent == KeyboardParent::Launcher
    }
}

/// Close transition requested by the Keyboard Options dialog for the host shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardCloseRequest {
    /// Slide the front-end dialog out before committing `KeyboardExit`.
    SlideOutLauncher(KeyboardExit),
    /// Commit `KeyboardExit` immediately (in-game menu or terminal teardown).
    CommitImmediate(KeyboardExit),
}

/// Decide whether closing `dialog` with `exit` slides out the front-end page
/// or commits immediately.
pub fn plan_close(dialog: Option<&KeyboardState>, exit: KeyboardExit) -> KeyboardCloseRequest {
    let launcher = dialog.is_some_and(|dialog| dialog.parent == KeyboardParent::Launcher);
    if launcher && exit != KeyboardExit::PumpTerminated {
        KeyboardCloseRequest::SlideOutLauncher(exit)
    } else {
        KeyboardCloseRequest::CommitImmediate(exit)
    }
}

/// Finalize closing the Keyboard Options dialog: save or reload bindings,
/// rebind UI module hotkeys, and return which parent menu (if any) the host
/// should rebuild.
pub fn commit_close(
    window: &PlatformWindow,
    config: &Config,
    dialog: &mut Option<KeyboardState>,
    input: &mut MatchInputState,
    ui_modules: &mut Option<UiModules>,
    process_assets: &ProcessAssets,
    exit: KeyboardExit,
) -> Option<KeyboardParent> {
    let dialog = dialog.take()?;
    if exit.binding_action() == BindingExit::Save {
        if let Some(config) = config.game_config()
            && let Err(error) = crate::app::persistence::keyboard::save(
                config.paths.settings_dir(),
                input.hotkey_bindings(),
            )
        {
            log::warn!("Could not save VERA.INI keyboard settings: {error}");
        }
    } else if exit.binding_action() == BindingExit::Reload {
        reload(config, input, ui_modules, process_assets, false);
    }
    if !exit.recreate_parent(dialog.parent) {
        return None;
    }
    window.request_redraw();
    Some(dialog.parent)
}

/// Dormant controller keys do not claim a shortcut in the editor. Keep them
/// in the profile until the player deliberately reassigns that exact key.
fn shortcut_owner(
    bindings: &hotkeys::HotkeyBindings,
    rows: &[KeyboardCommandRow],
    key: u16,
) -> Option<hotkeys::HotkeyCommand> {
    let owner = bindings.command_at(key)?;
    let catalog = registered_commands();
    (!hotkeys::is_controller_command(owner)
        || rows.iter().any(|row| catalog[row.command_index].command == owner))
        .then_some(owner)
}

/// Other hidden commands keep their shortcuts until their feature is enabled
/// or the player explicitly resets the keyboard.
pub fn assign_key(
    bindings: &mut hotkeys::HotkeyBindings,
    rows: &[KeyboardCommandRow],
    command: hotkeys::HotkeyCommand,
    key: u16,
) -> Result<(), BindingAssignmentError> {
    let catalog = registered_commands();
    if let Some(owner) = shortcut_owner(bindings, rows, key)
        && owner != command
        && !rows
            .iter()
            .any(|row| catalog[row.command_index].command == owner)
    {
        return Err(BindingAssignmentError::CannotRemap);
    }
    bindings.assign(command, key)
}

fn activate(
    config: &Config,
    dialog: &mut Option<KeyboardState>,
    input: &mut MatchInputState,
    ui_modules: &mut Option<UiModules>,
    process_assets: &ProcessAssets,
    id: KeyboardButton,
) -> Option<KeyboardCloseRequest> {
    match id {
        KeyboardButton::Back => Some(plan_close(dialog.as_ref(), KeyboardExit::Back)),
        KeyboardButton::ResetAll => {
            reload(config, input, ui_modules, process_assets, true);
            if let Some(dialog) = dialog.as_mut() {
                dialog.reset_categories();
            }
            None
        }
        KeyboardButton::Assign => {
            let Some(dialog) = dialog.as_mut() else {
                return None;
            };
            let Some(command) = dialog
                .selected_command()
                .map(|r| registered_commands()[r.command_index].command)
            else {
                return None;
            };
            let result = assign_key(
                input.hotkey_bindings_mut(),
                &dialog.commands,
                command,
                dialog.captured,
            );
            dialog.error = result.err().map(|error| match error {
                BindingAssignmentError::CannotMap => "Error:CannotMap",
                BindingAssignmentError::CannotRemap => "Error:CannotRemap",
            });
            dialog.captured = 0;
            dialog.current_owner_visible = false;
            crate::app::ui_modules::rebind_game_keys(ui_modules, input);
            None
        }
    }
}

fn apply(
    config: &Config,
    dialog: &mut Option<KeyboardState>,
    input: &mut MatchInputState,
    ui_modules: &mut Option<UiModules>,
    process_assets: &ProcessAssets,
    events: Vec<PageEvent>,
) -> (UiSounds, Option<KeyboardCloseRequest>) {
    let mut sounds = UiSounds::default();
    let events = super::dialog_page::take_cues(&mut sounds, events);
    let mut close = None;
    for event in events {
        match event {
            PageEvent::Activated(CANCEL) => {
                close = Some(plan_close(dialog.as_ref(), KeyboardExit::Cancel));
            }
            PageEvent::Activated(id) => {
                if let Some(KeyboardControl::Button(button)) = KeyboardControl::from_id(id)
                    && let Some(req) =
                        activate(config, dialog, input, ui_modules, process_assets, button)
                {
                    close = Some(req);
                }
            }
            PageEvent::Selected(_, row) => {
                if let Some(dialog) = dialog.as_mut() {
                    dialog.select_command(row as usize);
                }
            }
            PageEvent::Picked(_, row) => {
                if let Some(dialog) = dialog.as_mut() {
                    dialog.select_category(row.max(0) as usize);
                }
            }
            _ => {}
        }
    }
    (sounds, close)
}

/// Poll the captured list scroll-repeat gesture and return its next wake deadline.
pub fn poll_scroll_repeat(
    window: &PlatformWindow,
    dialog: &mut Option<KeyboardState>,
) -> Option<Instant> {
    let dialog = dialog.as_mut()?;
    dialog.ui.poll_then(|| window.request_redraw())
}

/// Run one input on the open page: `surface` is where it draws, and
/// `modifiers` the keys a captured shortcut is held with.
pub fn input(
    config: &Config,
    dialog: &mut Option<KeyboardState>,
    match_input: &mut MatchInputState,
    ui_modules: &mut Option<UiModules>,
    process_assets: &ProcessAssets,
    surface: Option<KeyboardSurface>,
    modifiers: ModifiersState,
    input: KeyboardInput<'_>,
) -> KeyboardOutput {
    let Some(page) = dialog.as_mut() else {
        return KeyboardOutput::default();
    };
    let mut redraw = false;
    let mut typed = None;
    let events = match (input, surface) {
        #[cfg(target_os = "horizon")]
        (KeyboardInput::ControllerClose(close), _) => {
            return KeyboardOutput {
                close: Some(close),
                ..Default::default()
            };
        }
        (KeyboardInput::Key(event), _) => {
            let (events, taken) = key_events(page, event);
            typed = (!taken).then_some(event);
            events
        }
        (KeyboardInput::Move, Some(surface)) => {
            redraw = true;
            pointer_events(page, surface, None)
        }
        (KeyboardInput::Button(MouseButton::Left, pressed), Some(surface)) => {
            redraw = true;
            pointer_events(page, surface, Some(pressed))
        }
        (KeyboardInput::Wheel(lines), Some(surface)) => wheel_events(page, surface, lines),
        (KeyboardInput::Cancel, _) => vec![PageEvent::Activated(CANCEL)],
        (KeyboardInput::Move | KeyboardInput::Button(..) | KeyboardInput::Wheel(_), _) => {
            return KeyboardOutput::default();
        }
    };
    let (sounds, close) = apply(
        config,
        dialog,
        match_input,
        ui_modules,
        process_assets,
        events,
    );
    if close.is_none()
        && let Some(event) = typed
        && let Some(page) = dialog.as_mut()
    {
        capture_shortcut(page, modifiers, event);
    }
    KeyboardOutput {
        redraw,
        sounds,
        close,
    }
}

fn pointer_events(
    page: &mut KeyboardState,
    KeyboardSurface {
        layout,
        pointer: (x, y),
    }: KeyboardSurface,
    down: Option<bool>,
) -> Vec<PageEvent> {
    let rows = Value::Rect(layout.category_rows(page.categories.len()));
    page.ui.set_scale(layout.scale);
    super::dialog_page::route(
        &mut page.ui,
        KEYBOARD_PAGE.dialog,
        || vera20k_gui::NodeSpec::new(vera20k_gui::NodeKind::Dialog),
        |id| layout.rect(id),
        |gui, root| {
            let category = KeyboardControl::Category.id();
            crate::ui::shell::page::set(gui, root, category, Prop::PopupRect, rows)
        },
        super::dialog_page::event_at(x, y, down),
    )
}

fn wheel_events(
    page: &mut KeyboardState,
    KeyboardSurface {
        layout,
        pointer: (x, y),
    }: KeyboardSurface,
    lines: f32,
) -> Vec<PageEvent> {
    let lines = match page.category_open() {
        true => lines.signum() as i32,
        false => (lines * 3.0) as i32,
    };
    page.ui.set_scale(layout.scale);
    page.ui
        .on_input(vera20k_gui::InputEvent::Wheel { lines, x, y });
    let events = page.ui.drain_events();
    crate::ui::shell::page::page_events(page.ui.gui(), events)
}

/// A key on the page's controls: their events, and whether they took it. The
/// open category list takes every key.
fn key_events(page: &mut KeyboardState, event: &KeyEvent) -> (Vec<PageEvent>, bool) {
    let open = page.category_open();
    let key = match event.physical_key {
        winit::keyboard::PhysicalKey::Code(code) if event.state.is_pressed() => {
            crate::ui::shell::controller::gui_key(code, false)
        }
        _ => None,
    };
    let Some(key) = key else {
        return (Vec::new(), open);
    };
    let taken = if open {
        let now = page.ui.now();
        page.ui.gui_mut().key_popup(key, now);
        true
    } else {
        page.ui.on_input(vera20k_gui::InputEvent::Key(key))
    };
    let mut events = page.ui.drain_events();
    events.extend(page.ui.gui_mut().drain_events());
    (
        crate::ui::shell::page::page_events(page.ui.gui(), events),
        taken,
    )
}

/// A key the controls left to the focused capture field.
fn capture_shortcut(page: &mut KeyboardState, modifiers: ModifiersState, event: &KeyEvent) {
    if !page.capture_focused() {
        return;
    }
    let unmodified = event.key_without_modifiers();
    let logical = hotkeys::binding_logical_key(&event.logical_key, &unmodified, event.location);
    let Some(vk) = hotkeys::logical_virtual_key(logical, event.location) else {
        return;
    };
    let extended = event.location != winit::keyboard::KeyLocation::Numpad
        && matches!(
            event.logical_key,
            Key::Named(
                NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::ArrowUp
                    | NamedKey::ArrowDown
                    | NamedKey::Home
                    | NamedKey::End
                    | NamedKey::PageUp
                    | NamedKey::PageDown
                    | NamedKey::Insert
            )
        );
    if let Some(captured) = capture_key(
        page.captured,
        vk,
        hotkeys::modifier_bits(modifiers),
        event.state.is_pressed(),
        extended,
    ) {
        page.captured = captured;
        page.current_owner_visible = true;
        page.error = None;
    }
}

fn capture_key(before: u16, vk: u16, modifiers: u16, pressed: bool, extended: bool) -> Option<u16> {
    let modifier = match vk {
        16 => Some(0x100),
        17 => Some(0x200),
        18 => Some(0x400),
        _ => None,
    };
    if let Some(bit) = modifier {
        return if pressed {
            Some(modifiers | bit)
        } else if before & 0xff == 0 {
            Some(modifiers & !bit)
        } else {
            None
        };
    }
    if !pressed {
        return None;
    }
    if matches!(vk, 8 | 9 | 13 | 27 | 32 | 46) || extended {
        Some(0)
    } else {
        Some(vk | modifiers)
    }
}

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;

    #[test]
    fn copilot_controller_commands_are_separate_from_player_overlays() {
        let strings = Strings::new(None);
        let commands = registered_commands();
        let offered = |controller| {
            command_rows_for(None, &strings, controller)
                .into_iter()
                .map(|row| &commands[row.command_index])
                .filter(|row| row.ini_name.starts_with("Copilot"))
                .map(|row| row.ini_name)
                .collect::<Vec<_>>()
        };
        assert!(offered(false).is_empty());
        assert_eq!(
            offered(true),
            [
                "Copilot", "CopilotBeacon", "CopilotClearBeacon", "CopilotBeaconPriority",
                "CopilotPause", "CopilotDelegateAll", "CopilotDelegateSelected",
            ]
        );
    }

    #[test]
    fn copilot_keys_can_be_reassigned_while_the_controller_is_absent() {
        use hotkeys::HotkeyCommand::{Copilot, CopilotBeacon, StopObject};
        let mut bindings = hotkeys::HotkeyBindings::reload_from_ini_bytes(Some(
            b"[Hotkey]\nCopilotBeacon=88\nStopObject=83\n",
        ));
        let strings = Strings::new(None);
        let rows = command_rows_for(None, &strings, false);
        let visible = command_rows_for(None, &strings, true);
        let key = bindings.first_key(Copilot).unwrap();
        assert_eq!(shortcut_owner(&bindings, &visible, key), Some(Copilot));
        assert_eq!(shortcut_owner(&bindings, &rows, key), None);
        assert_eq!(shortcut_owner(&bindings, &rows, 88), None);
        assign_key(&mut bindings, &rows, StopObject, key).unwrap();
        let saved = bindings.to_ini_string();
        let restored = hotkeys::HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
        assert_eq!(restored.command_at(key), Some(StopObject));
        assert_eq!(restored.first_key(Copilot), None);
        assert_eq!(restored.command_at(88), Some(CopilotBeacon));
    }

    #[test]
    fn offline_power_has_one_keyboard_entry_and_uses_supplied_labels() {
        let stock = {
            let _way = crate::rules::ares_switch::read_ares_way(false);
            RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\nBuildSpeed=0.5\n",
            ))
            .unwrap()
        };
        let ares = {
            let _way = crate::rules::ares_switch::read_ares_way(true);
            RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[General]\nTogglePowerAllowed=yes\n",
            ))
            .unwrap()
        };
        let strings = Strings::new(Some(vera20k_rules::assets::csf_file::test_csf(&[(
            "TXT_INTERFACE",
            "Interface",
        )])));
        let commands = registered_commands();
        for rules in [&stock, &ares] {
            let rows = command_rows(Some(rules), &strings);
            let power: Vec<_> = rows
                .iter()
                .filter(|row| commands[row.command_index].ini_name == "TogglePower")
                .collect();
            assert_eq!(power.len(), 1);
            assert!(!power[0].name.starts_with("MISSING:"));
            assert!(!power[0].description.starts_with("MISSING:"));
            assert_eq!(power[0].name, crate::i18n::tr("VERA:TogglePower"));
            assert_eq!(power[0].category, "Interface");
            assert_eq!(
                power[0].description,
                crate::i18n::tr("VERA:TogglePowerDesc")
            );
            let fps = rows
                .iter()
                .find(|row| commands[row.command_index].ini_name == "FPSCounter");
            assert_eq!(fps.is_some(), rules.ares());
            if let Some(row) = fps {
                assert!(!row.name.starts_with("MISSING:"));
                assert!(!row.description.starts_with("MISSING:"));
                assert_eq!(row.name, crate::i18n::tr("VERA:AresFpsCounter"));
                assert_eq!(row.description, crate::i18n::tr("VERA:AresFpsCounterDesc"));
                assert_eq!(
                    row.category,
                    crate::i18n::tr(hotkeys::catalog::VERA_CATEGORY_KEY)
                );
            }
        }
        let labels = [
            ("TXT_TOGGLE_POWER", "Mod power"),
            ("TXT_TOGGLE_POWER_DESC", "Mod details"),
            ("TXT_DEVELOPMENT", "Mod tools"),
            ("TXT_FPS_COUNTER", "Mod FPS"),
            ("TXT_FPS_COUNTER_DESC", "Mod FPS details"),
        ];
        let custom = Strings::new(Some(vera20k_rules::assets::csf_file::test_csf(&labels)));
        for (key, label) in labels {
            assert_eq!(localized(&custom, key, None), label);
        }
    }

    #[test]
    fn sidebar_shortcut_names_keep_slot_numbers_and_custom_text() {
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nPhobos=yes\n[GlobalControls]\nSuperWeaponSidebarKeysEnabled=yes\n",
        ))
        .unwrap();
        let fallback = Strings::new(Some(vera20k_rules::assets::csf_file::test_csf(&[(
            "TXT_INTERFACE",
            "Interface",
        )])));
        let rows = command_rows(Some(&rules), &fallback);
        let catalog = registered_commands();
        let by_name = |name: &str| {
            rows.iter()
                .find(|row| catalog[row.command_index].ini_name == name)
                .unwrap()
        };
        for number in 1..=10 {
            let item = by_name(&format!("FireTacticalSW{number}"));
            for text in [&item.name, &item.description] {
                assert!(text.contains(&number.to_string()));
                assert!(!text.contains("%d") && !text.starts_with("MISSING:"));
            }
        }
        let toggle = by_name("Toggle Super Weapon Sidebar");
        assert!(!toggle.name.starts_with("MISSING:"));
        assert!(!toggle.description.starts_with("MISSING:"));
        let custom = Strings::new(Some(vera20k_rules::assets::csf_file::test_csf(&[
            ("TXT_FIRE_TACTICAL_SW_XX", "Custom %2d"),
            ("TXT_TOGGLE_SW_SIDEBAR", "Custom bar"),
        ])));
        assert_eq!(
            localized(&custom, "TXT_FIRE_TACTICAL_SW_XX", Some(3)),
            "Custom  3"
        );
        assert_eq!(
            localized(&custom, "TXT_TOGGLE_SW_SIDEBAR", None),
            "Custom bar"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn a3_punctuation_capture_assignment_and_reload_use_the_same_virtual_key() {
        use winit::keyboard::KeyLocation;
        for (plain, shifted, vk) in [
            (";", ":", 0xba),
            ("=", "+", 0xbb),
            (",", "<", 0xbc),
            ("-", "_", 0xbd),
            (".", ">", 0xbe),
            ("/", "?", 0xbf),
            ("`", "~", 0xc0),
            ("[", "{", 0xdb),
            ("\\", "|", 0xdc),
            ("]", "}", 0xdd),
            ("'", "\"", 0xde),
        ] {
            let raw = Key::Character(shifted.into());
            let unmodified = Key::Character(plain.into());
            let key = hotkeys::binding_logical_key(&raw, &unmodified, KeyLocation::Standard);
            let mapped = hotkeys::logical_virtual_key(key, KeyLocation::Standard).unwrap();
            assert_eq!(mapped, vk);
            let captured = capture_key(0, mapped, 0x100, true, false).unwrap();
            assert_eq!(capture_key(captured, mapped, 0x100, false, false), None);
            assert_eq!(key_name(captured), format!("Shift+{plain}"));
            let mut bindings = hotkeys::HotkeyBindings::default();
            bindings
                .assign(hotkeys::HotkeyCommand::StopObject, captured)
                .unwrap();
            let encoded = bindings.to_ini_string();
            let restored = hotkeys::HotkeyBindings::reload_from_ini_bytes(Some(encoded.as_bytes()));
            assert_eq!(
                restored.resolve_event(key, KeyLocation::Standard, ModifiersState::SHIFT),
                hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::StopObject)
            );
        }
    }

    #[test]
    fn terminal_child_exit_preserves_binding_io_distinction_and_parent_final_write() {
        assert_eq!(KeyboardExit::Back.binding_action(), BindingExit::Save);
        assert_eq!(KeyboardExit::Cancel.binding_action(), BindingExit::Reload);
        assert_eq!(
            KeyboardExit::PumpTerminated.binding_action(),
            BindingExit::Retain
        );
        for parent in [KeyboardParent::Launcher, KeyboardParent::GameControls] {
            assert!(KeyboardExit::Back.recreate_parent(parent));
            assert!(KeyboardExit::Cancel.recreate_parent(parent));
        }
        assert!(KeyboardExit::PumpTerminated.recreate_parent(KeyboardParent::Launcher));
        assert!(!KeyboardExit::PumpTerminated.recreate_parent(KeyboardParent::GameControls));
    }

    #[test]
    fn hidden_sidebar_keys_survive_unrelated_edits_and_rejected_conflicts() {
        use hotkeys::HotkeyCommand::{FireTacticalSw, StopObject, ToggleSwSidebar};

        let mut bindings = hotkeys::HotkeyBindings::reload_from_ini_bytes(Some(
            b"[Hotkey]\nFireTacticalSW1=88\nToggle Super Weapon Sidebar=89\nStopObject=83\n",
        ));
        let strings = Strings::new(None);
        let rows = command_rows(None, &strings);
        assert_eq!(bindings.command_at(88), Some(FireTacticalSw(0)));
        assert_eq!(bindings.command_at(89), Some(ToggleSwSidebar));
        for key in [88, 89] {
            assert_eq!(
                assign_key(&mut bindings, &rows, StopObject, key),
                Err(BindingAssignmentError::CannotRemap)
            );
            assert_eq!(bindings.first_key(StopObject), Some(83));
        }
        assign_key(&mut bindings, &rows, StopObject, 90).unwrap();
        let saved = bindings.to_ini_string();
        let restored = hotkeys::HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
        assert_eq!(restored.command_at(88), Some(FireTacticalSw(0)));
        assert_eq!(restored.command_at(89), Some(ToggleSwSidebar));
        assert_eq!(restored.command_at(90), Some(StopObject));

        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nPhobos=yes\n[GlobalControls]\nSuperWeaponSidebarKeysEnabled=yes\n",
        ))
        .unwrap();
        let visible = command_rows(Some(&rules), &strings);
        assign_key(&mut bindings, &visible, StopObject, 88).unwrap();
        assert_eq!(bindings.command_at(88), Some(StopObject));
        assert_eq!(bindings.first_key(FireTacticalSw(0)), None);
        assign_key(&mut bindings, &visible, StopObject, 0).unwrap();
        assert_eq!(bindings.first_key(StopObject), None);
    }

    #[test]
    fn sidebar_shortcuts_require_phobos_and_their_own_switch() {
        use hotkeys::HotkeyCommand::{CenterView, FireTacticalSw, ToggleSwSidebar};
        let strings = Strings::new(None);
        let catalog = registered_commands();
        let check = |rules: Option<&RuleSet>, slots: bool, toggle: bool| {
            let commands: Vec<_> = command_rows(rules, &strings)
                .iter()
                .map(|row| catalog[row.command_index].command)
                .collect();
            assert!(commands.contains(&CenterView));
            assert_eq!(commands.contains(&ToggleSwSidebar), toggle);
            for slot in 0..10 {
                assert_eq!(commands.contains(&FireTacticalSw(slot)), slots);
            }
        };
        check(None, false, false);
        for (phobos, keys, toggle) in [
            ("no", "yes", "yes"),
            ("yes", "no", "no"),
            ("yes", "yes", "no"),
            ("yes", "no", "yes"),
            ("yes", "yes", "yes"),
        ] {
            let ini = format!(
                "[General]\nPhobos={phobos}\n[GlobalControls]\n\
                 SuperWeaponSidebarKeysEnabled={keys}\nToggleSuperWeaponSidebarKeyEnabled={toggle}\n"
            );
            let rules =
                RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&ini)).unwrap();
            let active = phobos == "yes";
            assert_eq!(rules.phobos(), active);
            check(
                Some(&rules),
                active && keys == "yes",
                active && toggle == "yes",
            );
        }
    }

    #[test]
    fn field_state_matches_scoped_windows_control_probe_and_native_ext_rejection() {
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/keyboard_key_names.json",
        ))
        .unwrap();
        let cases = fixture["capture"].as_array().unwrap();
        assert_eq!(cases.len(), 13);
        for case in cases {
            let before = case["before"].as_u64().unwrap() as u16;
            let vk = case["vk"].as_u64().unwrap() as u16;
            let extended = case["extended"].as_bool().unwrap();
            let native_to_game = |raw: u16| if raw & 0x800 != 0 { 0 } else { raw };
            let down = capture_key(before, vk, 0, true, extended).unwrap_or(before);
            let up = capture_key(down, vk, 0, false, extended).unwrap_or(down);
            assert_eq!(
                down,
                native_to_game(case["down"].as_u64().unwrap() as u16),
                "down VK{vk}"
            );
            assert_eq!(
                up,
                native_to_game(case["up"].as_u64().unwrap() as u16),
                "up VK{vk}"
            );
        }
    }
}
