//! Inputs belonging exclusively to the streamer's window. They have no
//! battlefield coordinates, command bindings or cheat-console hit targets.
use super::{
    Button, CheatPanelState, Field, Guide, Layout, Menu, Page, Streamer, Target, WindowProfile,
};
use crate::util::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

// A half-second desktop double-click plus time for the window to resize.
// This only guards the controls that can replace Stop under the pointer.
const STOP_CLICK_GUARD: Duration = Duration::from_millis(650);

#[derive(Default)]
pub(in crate::app::cheat_panel) struct Input {
    pub request_open: bool,
    pub open: bool,
    pub extra_rows: usize,
    pub menu: Option<Menu>,
    pub picker: Option<super::picker::Picker>,
    pub browse_page: usize,
    // A gift delivery may replace the connection line at any time. Keep
    // responses to the streamer's own actions visible in the status bar.
    pub feedback: Option<(&'static str, Instant)>,
    pub field: Option<Field>,
    pub hovered: Option<Target>,
    pub pressed: Option<Target>,
    guard_until: Option<Instant>,
}

impl Input {
    pub(super) fn dismiss(&mut self) {
        self.menu = None;
        self.picker = None;
        self.pressed = None;
        self.hovered = None;
        self.field = None;
    }

    pub(super) fn show_feedback(&mut self, key: &'static str) {
        self.feedback = Some((key, Instant::now() + Duration::from_secs(4)));
    }

    pub(super) fn expire_feedback(&mut self, now: Instant) -> bool {
        self.feedback.take_if(|(_, end)| now >= *end).is_some()
    }
}

impl Streamer {
    fn resize_editor(&mut self, extra_rows: usize) {
        let previous = self.first..self.first + self.editor_rows();
        self.dashboard.extra_rows = extra_rows.min(super::presets::MAX_PRESETS - super::ROWS);
        if let Some(selected) = self.selected.filter(|i| previous.contains(i)) {
            self.first = self
                .first
                .max((selected + 1).saturating_sub(self.editor_rows()));
        }
        self.first = self
            .first
            .min(self.rows.len().saturating_sub(self.editor_rows()));
    }

    /// Keep short-lived responses and warnings readable even when the match
    /// is paused or the queue and skipped counters are both nonzero.
    pub(in crate::app::cheat_panel) fn dashboard_notice(&self) -> Option<&'static str> {
        if self.dashboard.hovered == Some(Target::Button(Button::Start))
            && self.visible(Button::Start)
        {
            Some("VERA:StreamReplay")
        } else if let Some((key, _)) = self.dashboard.feedback {
            Some(key)
        } else if self.connected && self.game_paused {
            Some(if self.live {
                "VERA:StreamGamePaused"
            } else {
                "VERA:StreamResumeToStart"
            })
        } else {
            None
        }
    }

    pub fn guide_page(&self) -> usize {
        if self.live && self.page == Page::Editor {
            self.dashboard
                .browse_page
                .min(self.guide.lines.len().saturating_sub(1) / Guide::ROWS)
        } else {
            self.guide.index / Guide::ROWS
        }
    }

    pub(super) fn page_guide(&mut self, d: i8) {
        if self.live {
            // Browsing rules must not change the viewer-facing rotation.
            let pages = self.guide.lines.len().div_ceil(Guide::ROWS).max(1);
            self.dashboard.browse_page =
                (self.guide_page() + if d < 0 { pages - 1 } else { 1 }) % pages;
        } else {
            self.guide.change_page(d);
        }
    }
}

impl CheatPanelState {
    pub fn dashboard_profile(&self) -> WindowProfile {
        self.data.streamer.profile()
    }

    pub fn request_dashboard(&mut self) {
        if self.gifts_enabled() {
            self.data.streamer.dashboard.request_open = true;
        }
    }

    pub fn open_gifts_for_match(&mut self) {
        self.gifts_for_match = true;
        // First use is admitted and opened by the normal offline service.
        self.request_dashboard();
    }

    pub fn gifts_for_match(&self) -> bool {
        self.gifts_for_match
    }

    pub fn persist_gift_mode(
        &mut self,
        settings: &mut crate::app::persistence::options_profile::RetailOptionsProfile,
        dir: Option<&std::path::Path>,
    ) {
        let stream = &mut self.data.streamer;
        let Some(mode) = stream.mode_to_save.take() else {
            return;
        };
        if !dir.is_some_and(|path| settings.remember_viewer_gifts_mode(path, mode).is_ok()) {
            stream.dashboard.show_feedback("VERA:StreamModeSaveFailed");
            self.data.touch();
        }
    }

    pub fn take_dashboard_request(&mut self) -> bool {
        std::mem::take(&mut self.data.streamer.dashboard.request_open)
    }

    pub fn dashboard_opened(&mut self) {
        self.data.streamer.dashboard.open = true;
    }

    pub fn dashboard_resized(&mut self, size: (u32, u32)) {
        let stream = &mut self.data.streamer;
        if stream.profile() == WindowProfile::Details {
            let spare = Layout::new(size, stream).extra_height;
            stream.resize_editor((spare / 27.) as usize);
        }
        stream.dashboard.hovered = None;
        stream.dashboard.pressed = None;
        self.data.touch();
    }

    pub fn dashboard_closed(&mut self) {
        let stream = &mut self.data.streamer;
        stream.resize_editor(0);
        if stream.live {
            stream.page = Page::Play;
        }
        stream.dashboard = Input::default();
        stream.confirm_delete = false;
        self.data.touch();
    }

    pub fn dashboard_blur(&mut self) {
        let input = &mut self.data.streamer.dashboard;
        input.menu = None;
        input.pressed = None;
        input.hovered = None;
        self.data.streamer.confirm_delete = false;
        self.data.touch();
    }

    pub fn toggle_gifts_paused(&mut self) {
        let stream = &mut self.data.streamer;
        if stream.live && stream.connected {
            stream.set_paused(!stream.paused);
            self.data.touch();
        }
    }

    pub fn dashboard_pointer(&mut self, size: (u32, u32), x: f32, y: f32) {
        let stream = &mut self.data.streamer;
        let hover = Layout::new(size, stream).hit(stream, x, y);
        if stream.dashboard.hovered != hover {
            stream.dashboard.hovered = hover;
            self.data.touch();
        }
    }

    pub fn dashboard_cursor(&self) -> CursorIcon {
        match self.data.streamer.dashboard.hovered {
            Some(Target::Field(_) | Target::Search) => CursorIcon::Text,
            Some(Target::Button(_)) => CursorIcon::Pointer,
            None => CursorIcon::Default,
        }
    }

    pub fn dashboard_click(&mut self, down: bool) {
        self.dashboard_click_at(down, Instant::now());
    }

    pub(super) fn dashboard_click_at(&mut self, down: bool, now: Instant) {
        let input = &mut self.data.streamer.dashboard;
        if down {
            // Stop can put Start (or Disconnect on Activity) under the
            // pointer. Reject the second press even if its release is late.
            if matches!(
                input.hovered,
                Some(Target::Button(Button::Start | Button::Disconnect))
            ) && input.guard_until.is_some_and(|until| now <= until)
            {
                input.pressed = None;
                return;
            }
            if input.hovered.is_none() {
                input.menu = None;
            }
            input.pressed = input.hovered;
            input.field = match input.hovered {
                Some(Target::Field(field)) => Some(field),
                _ => None,
            };
        } else if let Some(Target::Button(button)) = input.pressed.take()
            && input.hovered == Some(Target::Button(button))
        {
            if button == Button::Stop {
                input.guard_until = Some(now + STOP_CLICK_GUARD);
            }
            if let Some(action) = self.data.stream_button(button) {
                self.queue_action(action);
            }
        }
        self.data.touch();
    }

    pub fn dashboard_scroll(&mut self, delta: f32) {
        let stream = &mut self.data.streamer;
        if delta == 0. || stream.dashboard.menu.is_some() {
            return;
        }
        let direction = if delta > 0. { -1 } else { 1 };
        if let Some(picker) = &mut stream.dashboard.picker {
            picker.turn(direction);
        } else {
            match stream.page {
                _ if stream.visible(Button::GuidePage(direction)) => stream.page_guide(direction),
                Page::Editor if !stream.live => stream.scroll(direction),
                _ => return,
            }
        }
        stream.dashboard.pressed = None;
        self.data.touch();
    }

    pub fn dashboard_ime_rect(&self, size: (u32, u32)) -> Option<super::super::PanelRect> {
        let stream = &self.data.streamer;
        if stream.dashboard.picker.is_some() && stream.dashboard.menu.is_none() {
            return Some(Layout::new(size, stream).search());
        }
        let field = stream.dashboard.field?;
        (stream.editing() && stream.edit.visible(field))
            .then(|| Layout::new(size, stream).field(field))
    }

    /// Handle a physical key press from either desktop window.
    pub fn dashboard_shortcut(
        &mut self,
        modifiers: winit::keyboard::ModifiersState,
        key: winit::keyboard::PhysicalKey,
        repeat: bool,
    ) -> bool {
        use winit::keyboard::{KeyCode, PhysicalKey};
        if !modifiers.control_key()
            || !modifiers.alt_key()
            || modifiers.shift_key()
            || modifiers.super_key()
        {
            return false;
        }
        match key {
            PhysicalKey::Code(KeyCode::KeyV) => {
                if !repeat {
                    self.open_gifts_for_match();
                }
            }
            PhysicalKey::Code(KeyCode::KeyP) if self.gifts_enabled() => {
                if !repeat {
                    self.toggle_gifts_paused();
                }
            }
            _ => return false,
        }
        true
    }

    /// Escape dismisses a menu or leaves a field before closing the dashboard.
    pub fn dashboard_key(&mut self, key: &Key, text: Option<&str>) -> bool {
        let stream = &mut self.data.streamer;
        if let Some(menu) = stream.dashboard.menu {
            let choices: Vec<_> = menu.items().filter(|&b| stream.visible(b)).collect();
            let hover = stream.dashboard.hovered;
            let active = choices
                .iter()
                .position(|&b| hover == Some(Target::Button(b)));
            match key {
                Key::Named(NamedKey::Escape | NamedKey::Tab) => {
                    stream.dashboard.menu = None;
                    stream.dashboard.pressed = None;
                    stream.dashboard.hovered = None;
                }
                Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) => {
                    let selected = active
                        .or_else(|| choices.iter().position(|&b| b == Button::Mode(stream.mode)));
                    let d = if *key == Key::Named(NamedKey::ArrowUp) {
                        -1
                    } else {
                        1
                    };
                    stream.dashboard.hovered = super::cycle(&choices, selected, d)
                        .copied()
                        .map(Target::Button);
                    stream.dashboard.pressed = None;
                }
                Key::Named(NamedKey::Enter | NamedKey::Space) => {
                    if let Some(i) = active {
                        self.data.stream_button(choices[i]);
                    } else {
                        stream.dashboard.dismiss();
                    }
                }
                _ => return false,
            }
            self.data.touch();
            return false;
        }
        if let Some(picker) = &mut stream.dashboard.picker {
            stream.dashboard.pressed = None;
            match key {
                Key::Named(NamedKey::Escape) => stream.dashboard.dismiss(),
                Key::Named(NamedKey::Backspace) => {
                    picker.query.pop();
                    picker.filter();
                    stream.dashboard.hovered = None;
                }
                Key::Named(
                    NamedKey::PageUp
                    | NamedKey::ArrowLeft
                    | NamedKey::PageDown
                    | NamedKey::ArrowRight,
                ) => {
                    let back = matches!(key, Key::Named(NamedKey::PageUp | NamedKey::ArrowLeft));
                    picker.turn(if back { -1 } else { 1 });
                    stream.dashboard.hovered = None;
                }
                Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) => {
                    let backwards = *key == Key::Named(NamedKey::ArrowUp);
                    let current = match stream.dashboard.hovered {
                        Some(Target::Button(Button::Pick(i))) => Some(i),
                        _ => None,
                    };
                    let count = picker.visible().len();
                    if count > 0 {
                        let index = match current {
                            Some(0) if backwards => {
                                picker.turn(-1);
                                picker.visible().len() - 1
                            }
                            Some(i) if backwards => i - 1,
                            Some(i) if i + 1 >= count => {
                                picker.turn(1);
                                0
                            }
                            Some(i) => i + 1,
                            None if backwards => count - 1,
                            None => 0,
                        };
                        stream.dashboard.hovered = Some(Target::Button(Button::Pick(index)));
                    }
                }
                Key::Named(NamedKey::Enter) => {
                    let row = match stream.dashboard.hovered {
                        Some(Target::Button(Button::Pick(i))) => i,
                        _ => 0,
                    };
                    stream.pick_gift(row);
                }
                _ => {
                    if let Some(text) = text {
                        self.dashboard_text(text);
                    }
                    return false;
                }
            }
            self.data.touch();
            return false;
        }
        let editing = stream.editing();
        let input = &mut stream.dashboard;
        match key {
            Key::Named(NamedKey::Escape) => {
                if input.field.take().is_none() {
                    return true;
                }
            }
            Key::Named(NamedKey::Tab) if editing => {
                let mut next = input.field.map_or(Field::Gift, Field::next);
                while !stream.edit.visible(next) {
                    next = next.next();
                }
                input.field = Some(next);
            }
            Key::Named(NamedKey::Enter) => input.field = None,
            Key::Named(NamedKey::Backspace) => {
                if let Some(field) = input.field {
                    stream.edit.field(field).pop();
                }
            }
            _ => {
                if let Some(text) = text {
                    self.dashboard_text(text);
                }
                return false;
            }
        }
        self.data.touch();
        false
    }

    pub fn dashboard_text(&mut self, text: &str) {
        let stream = &mut self.data.streamer;
        if let Some(picker) = &mut stream.dashboard.picker {
            if stream.dashboard.menu.is_none() {
                let room = 64usize.saturating_sub(picker.query.chars().count());
                picker
                    .query
                    .extend(text.chars().filter(|ch| !ch.is_control()).take(room));
                picker.filter();
                stream.dashboard.pressed = None;
                stream.dashboard.hovered = None;
                self.data.touch();
            }
            return;
        }
        let Some(field) = stream.dashboard.field else {
            return;
        };
        if !stream.editing() || !stream.edit.visible(field) {
            return;
        }
        let limit: usize = match field {
            Field::Threshold => 6,
            Field::Cooldown => 3,
            Field::Count if stream.edit.effect == super::Effect::Credits => 4,
            Field::Count => 2,
            _ => 64,
        };
        let value = stream.edit.field(field);
        let count = matches!(field, Field::Count | Field::Threshold | Field::Cooldown);
        let room = limit.saturating_sub(value.chars().count());
        value.extend(
            text.chars()
                .filter(|ch| !ch.is_control() && (!count || ch.is_ascii_digit()))
                .take(room),
        );
        self.data.touch();
    }
}
