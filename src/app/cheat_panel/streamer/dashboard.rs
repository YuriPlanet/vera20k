//! Inputs belonging exclusively to the streamer's window. They have no
//! battlefield coordinates, command bindings or cheat-console hit targets.
use super::{CheatPanelState, Field, Layout, Page, Target};
use crate::util::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

#[derive(Default)]
pub(in crate::app::cheat_panel) struct Input {
    pub request_open: bool,
    pub open: bool,
    pub extra_rows: usize,
    // A gift delivery may replace the connection line at any time. Keep
    // responses to the streamer's own actions visible in the status bar.
    pub feedback: Option<(&'static str, Instant)>,
    pub field: Option<Field>,
    pub hovered: Option<Target>,
    pub pressed: Option<Target>,
}

impl Input {
    pub(super) fn show_feedback(&mut self, key: &'static str) {
        self.feedback = Some((key, Instant::now() + Duration::from_secs(4)));
    }

    pub(super) fn expire_feedback(&mut self, now: Instant) -> bool {
        self.feedback.take_if(|(_, end)| now >= *end).is_some()
    }
}

impl CheatPanelState {
    pub fn request_dashboard(&mut self) {
        if self.gifts_enabled() {
            self.data.streamer.dashboard.request_open = true;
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
        let previous = stream.first..stream.first + stream.editor_rows();
        let spare = Layout::new(size, stream).extra_height;
        stream.dashboard.extra_rows =
            ((spare / 27.) as usize).min(super::presets::MAX_PRESETS - super::ROWS);
        if let Some(selected) = stream.selected.filter(|i| previous.contains(i)) {
            stream.first = stream
                .first
                .max((selected + 1).saturating_sub(stream.editor_rows()));
        }
        stream.scroll(0);
        stream.dashboard.hovered = None;
        stream.dashboard.pressed = None;
        self.data.touch();
    }

    pub fn dashboard_closed(&mut self) {
        if self.data.streamer.dashboard.extra_rows != 0 {
            self.dashboard_resized(super::WINDOW_SIZE);
        }
        self.data.streamer.dashboard = Input::default();
        self.data.streamer.confirm_delete = false;
        self.data.touch();
    }

    pub fn dashboard_blur(&mut self) {
        let input = &mut self.data.streamer.dashboard;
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
            Some(Target::Field(_)) => CursorIcon::Text,
            Some(Target::Button(_)) => CursorIcon::Pointer,
            None => CursorIcon::Default,
        }
    }

    pub fn dashboard_click(&mut self, down: bool) {
        let input = &mut self.data.streamer.dashboard;
        if down {
            input.pressed = input.hovered;
            input.field = match input.hovered {
                Some(Target::Field(field)) => Some(field),
                _ => None,
            };
        } else if let Some(Target::Button(button)) = input.pressed.take()
            && input.hovered == Some(Target::Button(button))
            && let Some(action) = self.data.stream_button(button)
        {
            self.queue_action(action);
        }
        self.data.touch();
    }

    pub fn dashboard_scroll(&mut self, delta: f32) {
        let stream = &mut self.data.streamer;
        if delta == 0. {
            return;
        }
        let direction = if delta > 0. { -1 } else { 1 };
        match stream.page {
            Page::Play if stream.visible(super::Button::GuidePage(direction)) => {
                stream.guide.change_page(direction)
            }
            Page::Editor => stream.scroll(direction),
            _ => return,
        }
        stream.dashboard.pressed = None;
        self.data.touch();
    }

    pub fn dashboard_ime_rect(&self, size: (u32, u32)) -> Option<super::super::PanelRect> {
        let field = self.data.streamer.dashboard.field?;
        Some(Layout::new(size, &self.data.streamer).field(field))
    }

    /// Escape first leaves an editor, then closes only the dashboard.
    pub fn dashboard_key(&mut self, key: &Key, text: Option<&str>) -> bool {
        let stream = &mut self.data.streamer;
        let input = &mut stream.dashboard;
        match key {
            Key::Named(NamedKey::Escape) => {
                if input.field.take().is_none() {
                    return true;
                }
            }
            Key::Named(NamedKey::Tab) if stream.page == Page::Editor => {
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
        let Some(field) = stream.dashboard.field else {
            return;
        };
        if stream.page != Page::Editor || !stream.edit.visible(field) {
            return;
        }
        let digits: usize = if stream.edit.effect == super::Effect::Credits {
            4
        } else {
            2
        };
        let value = stream.edit.field(field);
        let count = field == Field::Count;
        let room = (if count { digits } else { 64 }).saturating_sub(value.chars().count());
        value.extend(
            text.chars()
                .filter(|ch| !ch.is_control() && (!count || ch.is_ascii_digit()))
                .take(room),
        );
        self.data.touch();
    }
}
