//! Process-local platform lifecycle and frame-pacing state.

use winit::dpi::PhysicalSize;
use winit::event::ElementState;
use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};

use super::PlatformWindow;

use crate::app::frontend::startup_options::ScreenSize;
use crate::app::input::hotkeys::HeldModifierKeys;
use crate::app::match_runtime::frame_pacer::LocalFramePacer;
use crate::ui::main_menu_dialogs::options::DisplayTarget;

mod focus;
pub mod hardware_cursor;
pub mod ime;
mod pointer;

pub use focus::WindowFocus;
pub use hardware_cursor::HardwareCursor;
pub use ime::ImeState;
pub use pointer::OsPointer;

/// Window lifecycle and wall-clock pacing owned by the platform layer.
///
/// This state is process-local: it is never serialized, hashed, or read by the
/// deterministic simulation.
pub struct PlatformState {
    pub window: PlatformWindow,
    /// The OS pointer over the window: the player's cursor lock, whether the
    /// pointer is over the client area, and the system arrow.
    pub pointer: OsPointer,
    /// What the window system shows at the pointer.
    pub hardware_cursor: HardwareCursor,
    /// The modifier keys held, and the live set shell controls read.
    pub modifiers: KeyboardModifiers,
    /// The input method's state for the chat edits (`app::input::ime`).
    pub ime: ImeState,
    /// Whether the shell shows the LAN chat's send key and the narrower chat
    /// edit beside it. On everywhere by default: a desktop player can also
    /// send with the key, and the LAN room's layout already asks for it. A
    /// platform layer may turn it off, or tune it to its input devices.
    touch_send: bool,
    /// Whether the window is in front and visible, and the attention asked
    /// for while it is not.
    pub focus: WindowFocus,
    /// Local wall-clock admission state. Never serialized or read by the sim.
    pub frame_pacer: LocalFramePacer,
    /// Whether the next visible pass must draw, or may only service the
    /// match because the presented picture still stands. Presentation-only.
    pub redraw_gate: crate::app::match_runtime::redraw_gate::RedrawGate,
    /// Window events wait for a tick still on the simulation thread
    /// (`App::release_held_events`). While they do, the keys they would
    /// release still read as held, so passes beside the tick queue no
    /// keyboard scroll. Presentation-only.
    window_events_held: bool,
    /// A sealed capture's surface and its presentation choices.
    pub capture: CaptureRun,
    /// The window as a launch opens it, and the windowed placement leaving
    /// full screen still owes.
    pub launch_window: LaunchWindow,
    /// The OS clipboard, for the random-map share codes.
    pub clipboard: crate::app::os_clipboard::OsClipboard,
    /// The Cmd+Q monitor, which swallows the shortcut during a match. AppKit
    /// calls it from its own event dispatch, so it shares its flags with the
    /// block it hands AppKit (`app::quit_guard`).
    #[cfg(target_os = "macos")]
    pub quit_guard: crate::app::quit_guard::QuitGuard,
    /// Root package version (`env!("CARGO_PKG_VERSION")` of `vera20k`), passed
    /// in from the process entry so extracted crates send the game's version.
    client_version: &'static str,
    /// Network compatibility version (`<package_version>:<VERA20K_NETWORK_BUILD>`),
    /// computed once by the root crate and shared down to network services.
    network_build_version: String,
}

/// The Options presentation choices a capture runs its battle at. A sealed
/// map profile may set them (`MapPresentationProfile`); otherwise a capture
/// keeps zoom 100%, the Normal sidebar, the native radar and the sidebar's
/// own pixels, whatever its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapturePresentation {
    pub zoom: crate::ui::main_menu_dialogs::options::Zoom,
    pub sidebar: crate::ui::main_menu_dialogs::options::SidebarSize,
    pub hd_radar: bool,
    pub smooth_sidebar: bool,
    /// A map picture (`app::map_picture`) draws the battlefield alone,
    /// without the build description over it, and its camera goes past the
    /// playable area's edges.
    pub map_picture: bool,
}

impl Default for CapturePresentation {
    fn default() -> Self {
        Self {
            zoom: crate::ui::main_menu_dialogs::options::Zoom::Percent(100),
            sidebar: crate::ui::main_menu_dialogs::options::SidebarSize::Normal,
            hd_radar: false,
            smooth_sidebar: false,
            map_picture: false,
        }
    }
}

/// A sealed capture's surface and the presentation choices its battle runs
/// at.
pub struct CaptureRun {
    /// A sealed capture's exact surface. Present only in capture runs, which
    /// keep it through match launch and never go full screen.
    client_size: Option<PhysicalSize<u32>>,
    /// A capture's battle zoom and sidebar size in place of the Options
    /// choices; read only while `client_size` is set.
    presentation: CapturePresentation,
    /// A frozen map helper. Other captures can draw as a map picture
    /// while still needing an interactive world and the full art library.
    world_only_preview: bool,
    /// Only the dedicated picture helper ever installs a non-ticking world.
    scenario_purpose: crate::sim::runtime::ScenarioPurpose,
}

impl CaptureRun {
    /// Whether this run is a sealed capture.
    pub fn running(&self) -> bool {
        self.client_size.is_some()
    }

    /// A capture's own presentation choices, which stand in for the Options
    /// ones; `None` outside captures.
    pub fn choices(&self) -> Option<&CapturePresentation> {
        self.client_size.is_some().then_some(&self.presentation)
    }

    /// Play filters sidebar and command bar art automatically.
    /// Reference captures keep their original pixels unless they opt in.
    pub fn draws_smooth_sidebar(&self) -> bool {
        self.choices().is_none_or(|capture| capture.smooth_sidebar)
    }

    /// Whether the battle is drawn as a map picture
    /// (`CapturePresentation::map_picture`).
    pub fn map_picture(&self) -> bool {
        self.presentation.map_picture
    }

    /// A sealed map profile's presentation choices
    /// (`MapPresentationProfile`).
    pub fn choose_presentation(&mut self, presentation: CapturePresentation) {
        self.presentation = presentation;
    }

    /// A map picture (`app::map_picture`) is about to load its battle.
    pub fn start_map_picture(
        &mut self,
        world_only_preview: bool,
        purpose: crate::sim::runtime::ScenarioPurpose,
    ) {
        self.scenario_purpose = purpose;
        self.presentation.map_picture = true;
        self.world_only_preview = world_only_preview;
    }

    /// Only a still picture whose world will never advance can omit match UI
    /// and effects that would be created during play.
    pub fn world_only_preview(&self) -> bool {
        self.world_only_preview
    }

    pub fn scenario_purpose(&self) -> crate::sim::runtime::ScenarioPurpose {
        self.scenario_purpose
    }
}

/// The modifier keys held, and the modifier set shell controls read.
#[derive(Default)]
pub struct KeyboardModifiers {
    /// Live message-pump modifiers for focused shell controls. Gameplay keeps
    /// its separate paused-input admission snapshot.
    live: ModifiersState,
    /// The physical modifier keys held, the source both modifier views are
    /// derived from (see `HeldModifierKeys`).
    held: HeldModifierKeys,
}

impl KeyboardModifiers {
    /// Live message-pump modifiers for focused shell controls.
    pub fn live(&self) -> ModifiersState {
        self.live
    }

    /// Record one keyboard edge into the held modifier keys and refresh the
    /// two modifier views, this live set and gameplay's admission snapshot
    /// `gameplay` (`hotkeys::record_modifier_key`). `logical` is the edge's
    /// logical key, which is how a layout-remapped modifier is seen; a
    /// synthetic edge passes `None`. False, changing nothing, when the edge is
    /// not a modifier.
    pub fn record_key(
        &mut self,
        gameplay: &mut ModifiersState,
        code: KeyCode,
        logical: Option<&Key>,
        pressed: bool,
        paused: bool,
    ) -> bool {
        crate::app::input::hotkeys::record_modifier_key(
            &mut self.held,
            &mut self.live,
            gameplay,
            code,
            logical,
            pressed,
            paused,
        )
    }

    /// Record the platform's keyboard event through the same owner as
    /// [`Self::record_key`]. The handler passes the event's physical and logical
    /// keys here, so a layout-remapped modifier reaches the game.
    pub fn record_key_event(
        &mut self,
        gameplay: &mut ModifiersState,
        physical: PhysicalKey,
        logical: &Key,
        state: ElementState,
        paused: bool,
    ) -> bool {
        let PhysicalKey::Code(code) = physical else {
            return false;
        };
        self.record_key(gameplay, code, Some(logical), state.is_pressed(), paused)
    }

    /// A focus edge: every held key goes up, since the modifier that
    /// performed an Alt+Tab never delivers its release to this window.
    pub fn release_all(&mut self) {
        self.live = ModifiersState::empty();
        self.held.clear();
    }
}

/// The window as a launch opens it, and the windowed placement leaving full
/// screen still owes. Presentation-only, never serialized.
pub struct LaunchWindow {
    /// Whether the windowed window still has to be put on the Display choice's
    /// screen. Set when the window comes back from full screen, because winit
    /// restores the placement it saved on entry and does that on its own
    /// thread, so the choice is re-asserted over the next passes until the
    /// window is really there.
    recenter_windowed: bool,
    /// The size a launch opens the player's window at, in logical units:
    /// `player_launch_window_size` of gamemd's startup size
    /// (`RetailOptionsLoad::startup_shell_screen`), 1024x768 by default. The
    /// Esc menu's Set Window Size button and Full Screen going off go back to
    /// it.
    size: ScreenSize,
    /// Whether that button is still waiting for the window to come out of full
    /// screen.
    owed: bool,
}

impl LaunchWindow {
    /// The size a launch opens the player's window at.
    pub fn size(&self) -> ScreenSize {
        self.size
    }
}

impl PlatformState {
    /// `pause_on_focus_loss` is VERA.INI's choice
    /// (`Config::pauses_on_focus_loss`).
    pub fn new(
        window: PlatformWindow,
        pause_on_focus_loss: bool,
        capture_client_size: Option<PhysicalSize<u32>>,
        launch_window_size: ScreenSize,
        client_version: &'static str,
        network_build_version: String,
    ) -> Self {
        Self {
            window,
            pointer: OsPointer::default(),
            hardware_cursor: Default::default(),
            modifiers: KeyboardModifiers {
                live: ModifiersState::empty(),
                held: Default::default(),
            },
            ime: Default::default(),
            touch_send: true,
            focus: WindowFocus::new(pause_on_focus_loss),
            frame_pacer: LocalFramePacer::new(),
            redraw_gate: crate::app::match_runtime::redraw_gate::RedrawGate::from_environment(),
            window_events_held: false,
            capture: CaptureRun {
                client_size: capture_client_size,
                presentation: CapturePresentation::default(),
                world_only_preview: false,
                scenario_purpose: crate::sim::runtime::ScenarioPurpose::Play,
            },
            launch_window: LaunchWindow {
                recenter_windowed: false,
                size: launch_window_size,
                owed: false,
            },
            clipboard: Default::default(),
            // AppKit's default menu owns Cmd+Q; the monitor sees it first and
            // only swallows it during a match (see `app::quit_guard`).
            #[cfg(target_os = "macos")]
            quit_guard: crate::app::quit_guard::QuitGuard::install(),
            client_version,
            network_build_version,
        }
    }

    /// The game package version (e.g. `"0.4.9"`).
    pub fn client_version(&self) -> &'static str {
        self.client_version
    }

    /// The network compatibility build string (`<version>:<VERA20K_NETWORK_BUILD>`).
    pub fn network_build_version(&self) -> &str {
        &self.network_build_version
    }

    /// Whether the shell shows the LAN chat's send key and the narrower chat
    /// edit beside it.
    pub fn touch_send(&self) -> bool {
        self.touch_send
    }

    /// Window events wait for a tick on the simulation thread.
    pub fn hold_window_events(&mut self) {
        self.window_events_held = true;
    }

    /// The tick is back and the held window events replay.
    pub fn release_window_events(&mut self) {
        self.window_events_held = false;
    }

    /// Whether window events wait for a tick on the simulation thread, so
    /// the keys they would release still read as held.
    pub fn window_events_held(&self) -> bool {
        self.window_events_held
    }

    /// The main menu Esc menu's Set Window Size button, and the Full Screen
    /// switch going off: the window as a launch opens it.
    /// A full-screen window leaves full screen first and macOS animates that,
    /// so `follow_window_placement` does the rest once the window is out.
    pub fn restore_launch_window(&mut self) {
        if !self.capture.running() {
            self.launch_window.owed = true;
            self.window.set_fullscreen(None);
        }
    }

    /// Each event-loop pass, with the window `full_screen` or not and the
    /// profile's last copy of that state `leaving_full_screen`: leaving full
    /// screen re-asserts the Display choice's screen `display`. winit puts
    /// the window back at the placement it saved on entry, which is not the
    /// chosen screen when the choice changed while the window was full
    /// screen. That restore lands on winit's own thread, so the placement is
    /// re-asserted every pass until the window really is on that screen. A
    /// launch window owed by [`Self::restore_launch_window`] follows once the
    /// window is out of full screen.
    pub fn follow_window_placement(
        &mut self,
        full_screen: bool,
        leaving_full_screen: bool,
        display: &DisplayTarget,
    ) {
        let launch = &mut self.launch_window;
        if full_screen {
            launch.recenter_windowed = false;
            return;
        }
        // Only a placement still owed asks the system for its screens: the
        // list costs a display-list query, too much for every pass.
        if leaving_full_screen || launch.recenter_windowed {
            let displays = crate::app::display_target::current_displays(&self.window);
            let on_choice =
                crate::app::display_target::window_is_on(&self.window, &displays, display);
            if !on_choice {
                crate::app::display_target::center_windowed(&self.window, &displays, display);
            }
            launch.recenter_windowed = !on_choice;
        }
        if std::mem::take(&mut launch.owed) {
            let displays = crate::app::display_target::current_displays(&self.window);
            let size = launch.size;
            crate::app::display_target::restore_launch_placement(
                &self.window,
                &displays,
                display,
                winit::dpi::LogicalSize::new(size.width, size.height),
            );
        }
    }
}

#[cfg(all(test, tests_app_leaf))]
#[test]
fn sidebar_filter_is_automatic_in_play_and_optional_for_reference_captures() {
    let mut capture = CaptureRun {
        client_size: None,
        presentation: CapturePresentation::default(),
        world_only_preview: false,
        scenario_purpose: crate::sim::runtime::ScenarioPurpose::Play,
    };
    assert!(capture.draws_smooth_sidebar());
    capture.client_size = Some(PhysicalSize::new(1920, 1080));
    assert!(!capture.draws_smooth_sidebar());
    capture.choose_presentation(CapturePresentation {
        smooth_sidebar: true,
        ..CapturePresentation::default()
    });
    assert!(capture.draws_smooth_sidebar());
    assert!(!capture.choices().unwrap().hd_radar);
}

#[cfg(all(test, tests_app_leaf))]
mod modifier_event_tests {
    use super::KeyboardModifiers;
    use winit::event::ElementState;
    use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

    /// The production event adapter the handler calls must pass a layout
    /// remap's logical identity through to both live and gameplay modifiers.
    #[test]
    fn handler_keyboard_event_records_a_layout_remapped_control() {
        let mut modifiers = KeyboardModifiers {
            live: ModifiersState::empty(),
            held: Default::default(),
        };
        let mut gameplay = ModifiersState::empty();
        let control = Key::Named(NamedKey::Control);

        assert!(modifiers.record_key_event(
            &mut gameplay,
            PhysicalKey::Code(KeyCode::CapsLock),
            &control,
            ElementState::Pressed,
            false,
        ));
        assert_eq!(modifiers.live(), ModifiersState::CONTROL);
        assert_eq!(gameplay, ModifiersState::CONTROL);

        assert!(modifiers.record_key_event(
            &mut gameplay,
            PhysicalKey::Code(KeyCode::CapsLock),
            &control,
            ElementState::Released,
            false,
        ));
        assert!(modifiers.live().is_empty());
        assert!(gameplay.is_empty());
    }
}
