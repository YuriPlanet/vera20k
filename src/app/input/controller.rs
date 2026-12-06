//! Interactive Switch input settings. The window backend owns the raw sample
//! and translates the same saved profile into gameplay events.
use crate::app::frontend::state::FrontendState;
use crate::app::{AppState, PlatformState};
use crate::ui::shell::geom::{RectPx, ShellScale, shell_scale};
use crate::ui::shell::keyboard::{KeyboardLayout, KeyboardParent};
use crate::util::time::{Duration, Instant};
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::platform::horizon::{ACTIONS, Chord, MAX_DEAD_ZONE, PadSample, PadSettings};

use super::keyboard::{self, KeyboardExit};

const MAPPING_ROWS: usize = ACTIONS.len().div_ceil(2);
const LONG_PRESS: Duration = Duration::from_millis(650);

pub(crate) use crate::util::input_device::keyboard_present;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Test,
    Mapping,
    Sticks,
}

impl Tab {
    pub(crate) const ALL: [Self; 3] = [Self::Test, Self::Mapping, Self::Sticks];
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
pub(crate) struct Layout {
    pub scale: ShellScale,
}

impl Layout {
    pub(crate) fn new(width: i32, height: i32) -> Self {
        Self {
            scale: shell_scale(width, height),
        }
    }

    pub(crate) fn rect(self, x: i32, y: i32, w: i32, h: i32) -> RectPx {
        self.scale.scale_rect(RectPx::new(x, y, w, h))
    }

    pub(crate) fn tab(self, index: usize) -> RectPx {
        self.rect(56 + index as i32 * 230, 110, 228, 34)
    }

    pub(crate) fn row(self, index: usize) -> RectPx {
        let col = index / MAPPING_ROWS;
        let row = index % MAPPING_ROWS;
        self.rect(56 + col as i32 * 345, 160 + row as i32 * 29, 337, 26)
    }

    pub(crate) fn dead_zone(self, stick: usize, delta: i8) -> RectPx {
        self.rect(
            150 + stick as i32 * 345 + (delta > 0) as i32 * 150,
            441,
            46,
            34,
        )
    }

    pub(crate) fn footer(self, index: usize) -> RectPx {
        self.rect(56 + index as i32 * 173, 528, 166, 35)
    }

    fn hit(self, tab: Tab, (x, y): (i32, i32)) -> Option<Control> {
        let at = |r: RectPx| contains(r, x, y);
        for (index, tab) in Tab::ALL.into_iter().enumerate() {
            if at(self.tab(index)) {
                return Some(Control::Tab(tab));
            }
        }
        for (index, action) in [
            Control::Reset,
            Control::Save,
            Control::Keyboard,
            Control::Back,
        ]
        .into_iter()
        .enumerate()
        {
            if at(self.footer(index)) {
                return Some(action);
            }
        }
        match tab {
            Tab::Test => None,
            Tab::Mapping => (0..ACTIONS.len())
                .find(|&index| at(self.row(index)))
                .map(Control::Row),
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

pub(crate) fn keyboard_link(layout: KeyboardLayout) -> RectPx {
    let back = layout.back;
    RectPx::new(back.x, back.y - back.h, back.w, back.h)
}

#[derive(Clone, Copy)]
struct Capture {
    action: usize,
    ready: bool,
    first: Option<(u8, Instant)>,
}

pub(crate) struct ControllerPage {
    pub tab: Tab,
    pub settings: PadSettings,
    pub selected: usize,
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
        self.notice = None;
    }

    fn finish_capture(&mut self, action: usize, chord: Chord) {
        let conflict = self.settings.bind(action, chord);
        self.capture = None;
        self.suppress_until_release = true;
        self.notice = Some(match conflict {
            Some(index) => {
                crate::i18n::tr_fill("VERA:PadSwapped", &[("action", &action_label(index))])
            }
            None => crate::i18n::tr("VERA:PadRecorded"),
        });
    }

    pub fn scroll(&mut self, lines: f32) {
        if self.tab == Tab::Mapping && self.capture.is_none() {
            self.select(-lines.signum() as i32);
        }
    }

    fn select(&mut self, delta: i32) {
        self.selected = (self.selected as i32 + delta).clamp(0, ACTIONS.len() as i32 - 1) as usize;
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

    fn pad(&mut self, pressed: u64, now: Instant) -> Option<Control> {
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
                    );
                    return None;
                }
                if first == 1 && now.duration_since(started) >= LONG_PRESS {
                    self.capture = None;
                    self.suppress_until_release = true;
                    return None;
                }
                if held & (1 << first) == 0 {
                    self.finish_capture(capture.action, Chord::new(first, None));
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

pub(crate) fn action_label(index: usize) -> String {
    let key = ACTIONS[index].key;
    for (prefix, text) in [("Create", "VERA:PadCreate"), ("Select", "VERA:PadSelect")] {
        if let Some(number) = key.strip_prefix(prefix) {
            return crate::i18n::tr_fill(text, &[("number", &number)]);
        }
    }
    crate::i18n::tr(&format!("VERA:Pad{key}"))
}

pub(crate) fn open(
    platform: &mut PlatformState,
    game_config: Option<&crate::util::config::GameConfig>,
    frontend: &mut FrontendState,
) {
    let settings = game_config.map_or_else(PadSettings::default, |config| {
        crate::app::persistence::controller::load(config.paths.settings_dir())
    });
    if let Some(keyboard) = frontend.keyboard_dialog.as_mut() {
        keyboard.reset_interaction();
    }
    frontend.controller_dialog = Some(ControllerPage::new(settings));
    platform.window.horizon_set_pad_diagnostic(true);
    platform.window.request_redraw();
}

pub(crate) fn poll(state: &mut AppState) {
    let Some(page) = state.frontend.controller_dialog.as_mut() else {
        return;
    };
    let (sample, pressed, released) = state.platform.window.horizon_take_pad_sample();
    let now = Instant::now();
    page.observe(sample, pressed, released, now);
    if state.frontend.shell_exit.is_none()
        && let Some(control) = page.pad(pressed, now)
    {
        activate(state, control);
    }
}

fn activate(state: &mut AppState, control: Control) {
    let Some(page) = state.frontend.controller_dialog.as_mut() else {
        return;
    };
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
            let result = state
                .config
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
                    state
                        .platform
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
            state.frontend.controller_dialog = None;
            state.platform.window.horizon_set_pad_diagnostic(false);
        }
        Control::Back => keyboard::close(state, KeyboardExit::ControllerBack),
    }
    state.platform.window.request_redraw();
}

pub(super) fn key(state: &mut AppState, event: &KeyEvent) -> bool {
    if let Some(page) = state.frontend.controller_dialog.as_mut() {
        if event.state.is_pressed() && !event.repeat {
            match event.physical_key {
                PhysicalKey::Code(KeyCode::Escape) if page.recording() => {
                    page.capture = None;
                }
                PhysicalKey::Code(KeyCode::Escape) => activate(state, Control::Back),
                PhysicalKey::Code(KeyCode::Tab) => page.next_tab(1),
                _ => {}
            }
        }
        return true;
    }
    if event.state.is_pressed()
        && !event.repeat
        && event.physical_key == PhysicalKey::Code(KeyCode::Tab)
        && state
            .frontend
            .keyboard_dialog
            .as_ref()
            .is_some_and(|dialog| !dialog.capture_focused())
    {
        open(&mut state.platform, state.config.game_config(), &mut state.frontend);
        return true;
    }
    false
}

pub(super) fn mouse(state: &mut AppState, button: MouseButton, pressed: bool) -> bool {
    let active = state.frontend.controller_dialog.is_some();
    if button != MouseButton::Left || !pressed || state.frontend.shell_exit.is_some() {
        return active;
    }
    let Some((keyboard, point)) = keyboard::layout_and_pointer(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.shell_layout,
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
        &state.settings,
    ) else {
        return active;
    };
    if let Some(page) = state.frontend.controller_dialog.as_ref() {
        let dimensions = if state
            .frontend
            .keyboard_dialog
            .as_ref()
            .is_some_and(|d| d.parent == KeyboardParent::GameControls)
        {
            crate::app::frontend::skirmish_shell_render::current_in_game_shell_layout(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    &state.match_state.sim_runtime,
                ),
                &state.settings,
            )
            .map(|shell| (shell.width, shell.height))
        } else {
            None
        };
        let (width, height) = dimensions.unwrap_or_else(|| {
            (
                state.renderer.render_width(&state.frontend.screen) as i32,
                state.renderer.render_height(&state.frontend.screen) as i32,
            )
        });
        if let Some(control) = Layout::new(width, height).hit(page.tab, point) {
            activate(state, control);
        } else if page.recording() {
            state.frontend.controller_dialog.as_mut().unwrap().capture = None;
        }
        return true;
    }
    if contains(keyboard_link(keyboard), point.0, point.1) {
        open(&mut state.platform, state.config.game_config(), &mut state.frontend);
        return true;
    }
    false
}
