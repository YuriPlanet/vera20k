//! Interactive Switch input settings. The window backend owns the raw sample
//! and translates the same saved profile into gameplay events.

use crate::app::config::Config;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::input::in_game_shell_layout;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::geom::{RectPx, ShellScale, shell_scale};
use crate::ui::shell::keyboard::{KeyboardLayout, KeyboardParent, KeyboardState};
use crate::util::config::GameConfig;
use crate::util::time::{Duration, Instant};
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::platform::horizon::{ACTIONS, Chord, MAX_DEAD_ZONE, PadSample, PadSettings};

use super::keyboard::{self, KeyboardCloseRequest, KeyboardExit};

/// Rows shown in each of the two mapping columns. The list stops above the
/// hint line, which must not run into the footer buttons.
pub const MAPPING_ROWS: usize = 11;
/// Mapping rows on screen at once (two columns).
pub const MAPPING_VISIBLE: usize = MAPPING_ROWS * 2;
const LONG_PRESS: Duration = Duration::from_millis(650);

pub use crate::util::input_device::keyboard_present;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Test,
    Mapping,
    Sticks,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::Test, Self::Mapping, Self::Sticks];
}

#[derive(Clone, Copy)]
enum Control {
    Tab(Tab),
    Row(usize),
    DeadZone(usize, i8),
    Reset,
    Save,
    Keyboard,
    Back,
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub scale: ShellScale,
    width: i32,
    height: i32,
    shell_side2_y: Option<i32>,
}

impl Layout {
    pub fn new(width: i32, height: i32, shell_side2_y: Option<i32>) -> Self {
        Self {
            scale: shell_scale(width, height),
            width,
            height,
            shell_side2_y,
        }
    }

    pub fn rect(self, x: i32, y: i32, w: i32, h: i32) -> RectPx {
        self.scale.scale_rect(RectPx::new(x, y, w, h))
    }

    /// The three page tabs stacked top-to-bottom on the right sidebar panel,
    /// above the Keyboard and Back buttons.
    pub fn tab(self, keyboard: KeyboardLayout, index: usize) -> RectPx {
        tab_rect(keyboard, self.width, self.height, self.shell_side2_y, index)
    }

    /// The mapping list's window: the native list box's frame, scrollbar and
    /// rows, left of the right panel's chrome.
    pub fn list(self) -> RectPx {
        self.rect(95, 140, 515, 322)
    }

    /// The viewport's range, right above the top-right corner of the list.
    pub fn range(self) -> RectPx {
        self.rect(497, 112, 113, 24)
    }

    /// Row rectangle for a slot on screen, not for an action index; the page
    /// offsets the slot by its scroll position.
    pub fn row(self, position: usize) -> RectPx {
        let col = position / MAPPING_ROWS;
        let row = position % MAPPING_ROWS;
        self.rect(96 + col as i32 * 253, 141 + row as i32 * 29, 240, 28)
    }

    /// One of the test page's buttons, four to a row.
    pub fn test_button(self, index: usize) -> RectPx {
        self.rect(
            95 + (index % 4) as i32 * 129,
            140 + (index / 4) as i32 * 62,
            128,
            26,
        )
    }

    /// A stick's group box.
    pub fn stick_box(self, stick: usize) -> RectPx {
        self.rect(95 + stick as i32 * 265, 140, 250, 322)
    }

    pub fn dead_zone(self, stick: usize, delta: i8) -> RectPx {
        self.rect(
            135 + stick as i32 * 265 + (delta > 0) as i32 * 124,
            384,
            46,
            26,
        )
    }

    /// The hint and notice line above the page's own buttons.
    pub fn hint(self) -> RectPx {
        self.rect(95, 466, 515, 24)
    }

    /// Restore defaults and Save and apply, where the keyboard page keeps
    /// Assign and Reset All.
    pub fn footer(self, index: usize) -> RectPx {
        self.rect(95 + index as i32 * 137, 496, 128, 26)
    }

    fn hit(
        self,
        tab: Tab,
        (x, y): (i32, i32),
        scroll_top: usize,
        keyboard: KeyboardLayout,
    ) -> Option<Control> {
        let at = |r: RectPx| contains(r, x, y);
        for (index, tab) in Tab::ALL.into_iter().enumerate() {
            if at(self.tab(keyboard, index)) {
                return Some(Control::Tab(tab));
            }
        }
        // The right panel's column, as the keyboard page's: Back, with the
        // other page's button above it.
        if at(keyboard.back) {
            return Some(Control::Back);
        }
        if at(keyboard_link(keyboard)) {
            return Some(Control::Keyboard);
        }
        for (index, action) in [Control::Reset, Control::Save].into_iter().enumerate() {
            if at(self.footer(index)) {
                return Some(action);
            }
        }
        match tab {
            Tab::Test => None,
            Tab::Mapping => (0..MAPPING_VISIBLE).find_map(|position| {
                let index = scroll_top + position;
                (index < ACTIONS.len() && at(self.row(position))).then_some(Control::Row(index))
            }),
            Tab::Sticks => (0..2).find_map(|stick| {
                [-1, 1]
                    .into_iter()
                    .find(|&delta| at(self.dead_zone(stick, delta)))
                    .map(|delta| Control::DeadZone(stick, delta))
            }),
        }
    }
}

fn contains(rect: RectPx, x: i32, y: i32) -> bool {
    x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

pub fn keyboard_link(layout: KeyboardLayout) -> RectPx {
    let back = layout.back;
    RectPx::new(back.x, back.y - back.h, back.w, back.h)
}

pub fn tab_rect(
    keyboard: KeyboardLayout,
    width: i32,
    height: i32,
    shell_side2_y: Option<i32>,
    index: usize,
) -> RectPx {
    let back = keyboard.back;
    let top_y = match shell_side2_y {
        Some(side2_y) => side2_y,
        None if keyboard.scale.is_unscaled() => {
            crate::ui::shell::geom::right_panel_rects(width, height)
                .tile
                .y
        }
        None => keyboard
            .scale
            .scale_rect(RectPx::new(
                0,
                crate::ui::shell::geom::RIGHT_PANEL_TOP_H,
                0,
                0,
            ))
            .y,
    };
    let max_first_y = keyboard_link(keyboard).y - (Tab::ALL.len() as i32) * back.h;
    let first_y = top_y.min(max_first_y);
    RectPx::new(back.x, first_y + index as i32 * back.h, back.w, back.h)
}

#[derive(Clone, Copy)]
struct Capture {
    action: usize,
    ready: bool,
    first: Option<(u8, Instant)>,
}

pub struct ControllerPage {
    pub tab: Tab,
    pub settings: PadSettings,
    pub selected: usize,
    /// First action index drawn in the two mapping columns.
    pub scroll_top: usize,
    pub sample: PadSample,
    pub pressed: u64,
    pub released: u64,
    pub peak: [[i32; 2]; 2],
    pub notice: Option<String>,
    capture: Option<Capture>,
    edge_display_until: Option<Instant>,
    plus_started: Option<Instant>,
    suppress_until_release: bool,
}

impl ControllerPage {
    fn new(settings: PadSettings) -> Self {
        Self {
            tab: Tab::Test,
            settings,
            selected: 0,
            scroll_top: 0,
            sample: PadSample::default(),
            pressed: 0,
            released: 0,
            peak: [[0; 2]; 2],
            notice: None,
            capture: None,
            edge_display_until: None,
            plus_started: None,
            suppress_until_release: true,
        }
    }

    pub fn recording(&self) -> bool {
        self.capture.is_some()
    }

    fn tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.capture = None;
        self.selected = 0;
        self.scroll_top = 0;
        self.notice = None;
    }

    fn next_tab(&mut self, direction: i32) {
        let index = Tab::ALL
            .iter()
            .position(|tab| *tab == self.tab)
            .unwrap_or(0);
        self.tab(Tab::ALL[(index as i32 + direction).rem_euclid(3) as usize]);
    }

    fn record(&mut self, action: usize) {
        self.capture = Some(Capture {
            action,
            ready: false,
            first: None,
        });
        self.selected = action;
        self.ensure_visible();
        self.notice = None;
    }

    fn finish_capture(&mut self, action: usize, chord: Chord, strings: &Strings) {
        let conflict = self.settings.bind(action, chord);
        self.capture = None;
        self.suppress_until_release = true;
        self.notice = Some(match conflict {
            Some(index) => crate::i18n::tr_fill(
                "VERA:PadSwapped",
                &[("action", &action_label(index, strings))],
            ),
            None => crate::i18n::tr("VERA:PadRecorded"),
        });
    }

    pub fn scroll(&mut self, lines: f32) {
        if self.tab == Tab::Mapping && self.capture.is_none() {
            let steps = lines.round() as i32;
            self.scroll_by(if steps == 0 {
                -lines.signum() as i32
            } else {
                -steps
            });
        }
    }

    pub fn max_scroll_top(&self) -> usize {
        ACTIONS.len().saturating_sub(MAPPING_VISIBLE)
    }

    /// Keep the selected row inside the two visible columns.
    fn ensure_visible(&mut self) {
        if self.selected < self.scroll_top {
            self.scroll_top = self.selected;
        } else if self.selected >= self.scroll_top + MAPPING_VISIBLE {
            self.scroll_top = self.selected + 1 - MAPPING_VISIBLE;
        }
        self.scroll_top = self.scroll_top.min(self.max_scroll_top());
    }

    /// Move the viewport, pulling the selection along so a pointer or wheel
    /// scroll never hides the focused row.
    fn scroll_by(&mut self, delta: i32) {
        self.scroll_top =
            (self.scroll_top as i32 + delta).clamp(0, self.max_scroll_top() as i32) as usize;
        if self.selected < self.scroll_top {
            self.selected = self.scroll_top;
        } else if self.selected >= self.scroll_top + MAPPING_VISIBLE {
            self.selected = self.scroll_top + MAPPING_VISIBLE - 1;
        }
    }

    fn select(&mut self, delta: i32) {
        self.selected = (self.selected as i32 + delta).clamp(0, ACTIONS.len() as i32 - 1) as usize;
        self.ensure_visible();
    }

    fn stick_adjust(&mut self, stick: usize, delta: i8) {
        let value = i16::from(self.settings.dead_zones[stick]) + i16::from(delta);
        self.settings.dead_zones[stick] = value.clamp(0, i16::from(MAX_DEAD_ZONE)) as u8;
        self.selected = stick;
        self.notice = None;
    }

    fn observe(&mut self, sample: PadSample, pressed: u64, released: u64, now: Instant) {
        self.sample = sample;
        for (peak, stick) in self.peak.iter_mut().zip(sample.sticks) {
            for (peak, axis) in peak.iter_mut().zip(stick) {
                *peak = (*peak).max(axis.saturating_abs());
            }
        }
        if pressed | released != 0 {
            self.pressed |= pressed;
            self.released |= released;
            self.edge_display_until = Some(now + Duration::from_millis(240));
        } else if self.edge_display_until.is_some_and(|until| now >= until) {
            self.pressed = 0;
            self.released = 0;
            self.edge_display_until = None;
        }
    }

    fn pad(&mut self, pressed: u64, now: Instant, strings: &Strings) -> Option<Control> {
        let held = self.sample.held;
        if self.suppress_until_release {
            self.suppress_until_release = held != 0;
            return None;
        }

        if let Some(mut capture) = self.capture {
            if !capture.ready {
                capture.ready = held == 0;
                self.capture = Some(capture);
                return None;
            }
            if capture.first.is_none() && pressed != 0 {
                // In one sample, prefer a shoulder as the prefix for the
                // familiar Switch chords. Otherwise use the lower button ID.
                let shoulder = pressed & 0x3c0;
                let first = if shoulder != 0 { shoulder } else { pressed }.trailing_zeros() as u8;
                capture.first = Some((first, now));
            }
            if let Some((first, started)) = capture.first {
                let other = pressed & held & !(1 << first);
                if held & (1 << first) != 0 && other != 0 {
                    self.finish_capture(
                        capture.action,
                        Chord::new(other.trailing_zeros() as u8, Some(first)),
                        strings,
                    );
                    return None;
                }
                if first == 1 && now.duration_since(started) >= LONG_PRESS {
                    // Long B means "leave this action unbound"; a short tap
                    // still records B itself or cancels with the page's Back.
                    self.settings.unbind(capture.action);
                    self.capture = None;
                    self.suppress_until_release = true;
                    self.notice = Some(crate::i18n::tr("VERA:PadCleared"));
                    return None;
                }
                if held & (1 << first) == 0 {
                    self.finish_capture(capture.action, Chord::new(first, None), strings);
                    return None;
                }
            }
            self.capture = Some(capture);
            return None;
        }

        if self.tab == Tab::Test {
            // Every button can be tapped and tested. A long Plus press exits
            // this mode and the release gate keeps it out of the next tab.
            if held & (1 << 10) != 0 {
                let started = *self.plus_started.get_or_insert(now);
                if now.duration_since(started) >= LONG_PRESS {
                    self.tab(Tab::Mapping);
                    self.suppress_until_release = true;
                    self.plus_started = None;
                }
            } else {
                self.plus_started = None;
            }
            return None;
        }

        for (mask, control) in [
            (1 << 1, Control::Back),
            (1 << 11, Control::Save),
            (1 << 10, Control::Keyboard),
        ] {
            if pressed & mask != 0 {
                return Some(control);
            }
        }
        if pressed & (1 << 2) != 0 {
            return Some(Control::Reset);
        }
        if pressed & (1 << 6) != 0 {
            self.next_tab(-1);
        } else if pressed & (1 << 7) != 0 {
            self.next_tab(1);
        } else if self.tab == Tab::Mapping {
            for (id, delta) in [
                (12, -(MAPPING_ROWS as i32)),
                (13, -1),
                (14, MAPPING_ROWS as i32),
                (15, 1),
            ] {
                if pressed & (1 << id) != 0 {
                    self.select(delta);
                }
            }
            if pressed & 1 != 0 {
                self.record(self.selected);
            }
        } else if self.tab == Tab::Sticks {
            if pressed & ((1 << 13) | (1 << 15)) != 0 {
                self.selected ^= 1;
            }
            for (id, delta) in [(12, -1), (14, 1)] {
                if pressed & (1 << id) != 0 {
                    self.stick_adjust(self.selected, delta);
                }
            }
            if pressed & 1 != 0 {
                self.peak = [[0; 2]; 2];
            }
        }
        None
    }
}

pub fn action_label(index: usize, strings: &Strings) -> String {
    let key = ACTIONS[index].key;
    if let Some(metadata) = super::hotkeys::catalog::registered_commands()
        .iter()
        .find(|metadata| metadata.ini_name == key)
    {
        // Command names live in the game's string table (`TXT_*`) or VERA's
        // language files (`VERA:*`); only `Strings` resolves both.
        return strings.command_label(metadata.name_key, metadata.parameter);
    }
    for (prefix, text) in [("Create", "VERA:PadCreate"), ("Select", "VERA:PadSelect")] {
        if let Some(number) = key.strip_prefix(prefix) {
            return crate::i18n::tr_fill(text, &[("number", number)]);
        }
    }
    crate::i18n::tr(&format!("VERA:Pad{key}"))
}

pub fn open(
    platform: &PlatformState,
    game_config: Option<&GameConfig>,
    keyboard_dialog: Option<&mut KeyboardState>,
    controller_dialog: &mut Option<ControllerPage>,
) {
    let settings = game_config.map_or_else(PadSettings::default, |config| {
        crate::app::persistence::controller::load(config.paths.settings_dir())
    });
    if let Some(keyboard) = keyboard_dialog {
        keyboard.reset_interaction();
    }
    *controller_dialog = Some(ControllerPage::new(settings));
    platform.window.horizon_set_pad_diagnostic(true);
    platform.window.request_redraw();
}

pub fn poll(
    platform: &PlatformState,
    config: &Config,
    keyboard_dialog: Option<&KeyboardState>,
    controller_dialog: &mut Option<ControllerPage>,
    shell_exiting: bool,
    strings: &Strings,
) -> Option<KeyboardCloseRequest> {
    let page = controller_dialog.as_mut()?;
    let (sample, pressed, released) = platform.window.horizon_take_pad_sample();
    let now = Instant::now();
    page.observe(sample, pressed, released, now);
    if !shell_exiting
        && let Some(control) = page.pad(pressed, now, strings)
    {
        return activate(
            platform,
            config,
            keyboard_dialog,
            controller_dialog,
            control,
        );
    }
    None
}

fn activate(
    platform: &PlatformState,
    config: &Config,
    keyboard_dialog: Option<&KeyboardState>,
    controller_dialog: &mut Option<ControllerPage>,
    control: Control,
) -> Option<KeyboardCloseRequest> {
    let page = controller_dialog.as_mut()?;
    let mut close = None;
    match control {
        Control::Tab(tab) => page.tab(tab),
        Control::Row(action) => page.record(action),
        Control::DeadZone(stick, delta) => page.stick_adjust(stick, delta),
        Control::Reset if page.tab == Tab::Sticks => page.peak = [[0; 2]; 2],
        Control::Reset => {
            page.settings = PadSettings::default();
            page.capture = None;
            page.notice = Some(crate::i18n::tr("VERA:PadDefaultsPending"));
        }
        Control::Save => {
            page.capture = None;
            let result = config
                .game_config()
                .ok_or_else(|| std::io::Error::other("settings directory unavailable"))
                .and_then(|config| {
                    crate::app::persistence::controller::save(
                        config.paths.settings_dir(),
                        &page.settings,
                    )
                });
            page.notice = Some(match result {
                Ok(()) => {
                    platform
                        .window
                        .horizon_set_pad_settings(page.settings.clone());
                    crate::i18n::tr("VERA:PadSaved")
                }
                Err(error) => {
                    log::warn!("Could not save Switch controller settings: {error}");
                    crate::i18n::tr("VERA:PadSaveFailed")
                }
            });
        }
        Control::Keyboard => {
            *controller_dialog = None;
            platform.window.horizon_set_pad_diagnostic(false);
        }
        Control::Back => {
            close = Some(keyboard::plan_close(
                keyboard_dialog,
                KeyboardExit::ControllerBack,
            ));
        }
    }
    platform.window.request_redraw();
    close
}

pub fn key(
    platform: &PlatformState,
    config: &Config,
    keyboard_dialog: &mut Option<KeyboardState>,
    controller_dialog: &mut Option<ControllerPage>,
    event: &KeyEvent,
) -> (bool, Option<KeyboardCloseRequest>) {
    if let Some(page) = controller_dialog.as_mut() {
        let mut close = None;
        if event.state.is_pressed() && !event.repeat {
            match event.physical_key {
                PhysicalKey::Code(KeyCode::Escape) if page.recording() => {
                    page.capture = None;
                }
                PhysicalKey::Code(KeyCode::Escape) => {
                    close = activate(
                        platform,
                        config,
                        keyboard_dialog.as_ref(),
                        controller_dialog,
                        Control::Back,
                    );
                }
                PhysicalKey::Code(KeyCode::Tab) => page.next_tab(1),
                _ => {}
            }
        }
        return (true, close);
    }
    if event.state.is_pressed()
        && !event.repeat
        && event.physical_key == PhysicalKey::Code(KeyCode::Tab)
        && keyboard_dialog
            .as_ref()
            .is_some_and(|dialog| !dialog.capture_focused())
    {
        open(
            platform,
            config.game_config(),
            keyboard_dialog.as_mut(),
            controller_dialog,
        );
        return (true, None);
    }
    (false, None)
}

#[allow(clippy::too_many_arguments)]
pub fn mouse(
    platform: &PlatformState,
    config: &Config,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    keyboard_dialog: &mut Option<KeyboardState>,
    controller_dialog: &mut Option<ControllerPage>,
    shell_exiting: bool,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
    button: MouseButton,
    pressed: bool,
) -> (bool, Option<KeyboardCloseRequest>) {
    let active = controller_dialog.is_some();
    if button != MouseButton::Left || !pressed || shell_exiting {
        return (active, None);
    }
    let Some((keyboard, point)) = keyboard::layout_and_pointer(
        platform,
        renderer,
        screen,
        shell_layout,
        keyboard_dialog.as_ref(),
        sim_runtime,
        input,
        presentation,
        menus,
        rules,
        settings,
    ) else {
        return (active, None);
    };
    if let Some(page) = controller_dialog.as_ref() {
        let dimensions = if keyboard_dialog
            .as_ref()
            .is_some_and(|d| d.parent == KeyboardParent::GameControls)
        {
            in_game_shell_layout::current_in_game_shell_layout(
                platform,
                renderer,
                screen,
                sim_runtime,
                presentation,
                menus,
                rules,
                settings,
            )
            .map(|shell| (shell.width, shell.height, Some(shell.layout.side2.y)))
        } else {
            None
        };
        let (width, height, shell_side2_y) = dimensions.unwrap_or_else(|| {
            (
                renderer.window_chrome_width(screen) as i32,
                renderer.window_chrome_height(screen) as i32,
                None,
            )
        });
        let close = if let Some(control) =
            Layout::new(width, height, shell_side2_y).hit(page.tab, point, page.scroll_top, keyboard)
        {
            activate(
                platform,
                config,
                keyboard_dialog.as_ref(),
                controller_dialog,
                control,
            )
        } else {
            if let Some(page) = controller_dialog.as_mut()
                && page.recording()
            {
                page.capture = None;
            }
            None
        };
        return (true, close);
    }
    if contains(keyboard_link(keyboard), point.0, point.1) {
        open(
            platform,
            config.game_config(),
            keyboard_dialog.as_mut(),
            controller_dialog,
        );
        return (true, None);
    }
    (false, None)
}
