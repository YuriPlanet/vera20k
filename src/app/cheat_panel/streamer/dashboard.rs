//! Inputs belonging exclusively to the streamer's window. They have no
//! battlefield coordinates, command bindings or cheat-console hit targets.
use super::{CheatPanelState, Field, Layout, Target};
use winit::keyboard::{Key, NamedKey};

#[derive(Default)]
pub(in crate::app::cheat_panel) struct Input {
    pub request_open: bool,
    pub open: bool,
    pub focused: bool,
    pub field: Option<Field>,
    pub hovered: Option<Target>,
    pub pressed: Option<Target>,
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

    pub fn dashboard_closed(&mut self) {
        self.data.streamer.dashboard = Input::default();
        self.data.streamer.confirm_delete = false;
        self.data.touch();
    }

    pub fn dashboard_focused(&self) -> bool {
        self.data.streamer.dashboard.focused
    }

    pub fn dashboard_focus(&mut self, focused: bool) {
        let input = &mut self.data.streamer.dashboard;
        input.focused = focused;
        if !focused {
            input.pressed = None;
            input.hovered = None;
            self.data.streamer.confirm_delete = false;
        }
        self.data.touch();
    }

    pub fn toggle_gifts_paused(&mut self) {
        let stream = &mut self.data.streamer;
        if stream.connected {
            stream.set_paused(!stream.paused);
            self.data.touch();
        }
    }

    pub fn dashboard_pointer(&mut self, size: (u32, u32), x: f32, y: f32) {
        let stream = &mut self.data.streamer;
        let hover = Layout::new(size).hit(stream, x, y);
        if stream.dashboard.hovered != hover {
            stream.dashboard.hovered = hover;
            self.data.touch();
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
        if !stream.activity_open && delta != 0. {
            stream.scroll(if delta > 0. { -1 } else { 1 });
            stream.dashboard.pressed = None;
            self.data.touch();
        }
    }

    pub fn dashboard_ime_rect(&self, size: (u32, u32)) -> Option<super::super::PanelRect> {
        let field = self.data.streamer.dashboard.field?;
        Some(Layout::new(size).field(field))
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
            Key::Named(NamedKey::Tab) if !stream.activity_open => {
                input.field = Some(input.field.map_or(Field::Gift, Field::next));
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
        let value = stream.edit.field(field);
        let count = field == Field::Count;
        let room = (if count { 2usize } else { 64 }).saturating_sub(value.chars().count());
        value.extend(
            text.chars()
                .filter(|ch| !ch.is_control() && (!count || ch.is_ascii_digit()))
                .take(room),
        );
        self.data.touch();
    }
}
