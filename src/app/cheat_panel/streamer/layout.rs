//! The native dashboard uses the same geometry for painting and hit testing.
use super::super::PanelRect;
use super::{Button, Field, ROWS, Streamer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::cheat_panel) enum Target {
    Button(Button),
    Field(Field),
}

pub(in crate::app::cheat_panel) struct Layout {
    x: f32,
    y: f32,
    pub scale: f32,
}

impl Layout {
    pub fn new((width, height): (u32, u32)) -> Self {
        let (w, h) = (width as f32, height as f32);
        let scale = (w / 444.).min(h / 528.);
        Self {
            x: (w - 420. * scale) * 0.5,
            y: (h - 528. * scale) * 0.5 + 78. * scale,
            scale,
        }
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> PanelRect {
        PanelRect::new(
            self.x + x * self.scale,
            self.y + y * self.scale,
            w * self.scale,
            h * self.scale,
        )
    }

    pub fn field(&self, field: Field) -> PanelRect {
        match field {
            Field::Gift => self.rect(0., 230., 157., 26.),
            Field::Unit => self.rect(193., 230., 130., 26.),
            Field::Count => self.rect(360., 230., 60., 26.),
        }
    }

    pub fn row(&self, i: usize) -> PanelRect {
        self.rect(3., 79. + i as f32 * 23., 389., 23.)
    }

    pub fn button(&self, b: Button) -> PanelRect {
        match b {
            Button::Presets => self.rect(0., -34., 207., 26.),
            Button::Activity => self.rect(213., -34., 207., 26.),
            Button::Connect => self.rect(224., 0., 196., 29.),
            Button::Disconnect => self.rect(309., 0., 111., 29.),
            Button::Pause | Button::Resume => self.rect(224., 0., 80., 29.),
            Button::UseLast => self.rect(331., 33., 89., 21.),
            Button::Row(i) => self.row(i),
            Button::Scroll(d) => self.rect(395., if d < 0 { 79. } else { 127. }, 22., 44.),
            Button::New => self.rect(0., 179., 102., 25.),
            Button::Copy => self.rect(107., 179., 101., 25.),
            Button::Paste => self.rect(213., 179., 101., 25.),
            Button::Delete => self.rect(319., 179., 101., 25.),
            Button::Unit(d) => self.rect(if d < 0 { 165. } else { 326. }, 230., 25., 26.),
            Button::Player(d) => self.rect(if d < 0 { 0. } else { 197. }, 284., 25., 28.),
            Button::Location(d) => self.rect(if d < 0 { 230. } else { 395. }, 284., 25., 28.),
            Button::Test => self.rect(0., 342., 205., 32.),
            Button::Save => self.rect(213., 342., 207., 32.),
        }
    }

    pub fn hit(&self, stream: &Streamer, x: f32, y: f32) -> Option<Target> {
        for b in [Button::Presets, Button::Activity] {
            if self.button(b).contains(x, y) {
                return Some(Target::Button(b));
            }
        }
        if stream.activity_open && y >= self.y + 55. * self.scale {
            return None;
        }
        for field in [Field::Gift, Field::Unit, Field::Count] {
            if self.field(field).contains(x, y) {
                return Some(Target::Field(field));
            }
        }
        for slot in 0..ROWS {
            let i = slot + stream.first;
            if i < stream.rows.len() && self.row(slot).contains(x, y) {
                return Some(Target::Button(Button::Row(i)));
            }
        }
        let mut buttons = [
            Button::Connect,
            Button::Pause,
            Button::UseLast,
            Button::Scroll(-1),
            Button::Scroll(1),
            Button::New,
            Button::Copy,
            Button::Paste,
            Button::Delete,
            Button::Unit(-1),
            Button::Unit(1),
            Button::Player(-1),
            Button::Player(1),
            Button::Location(-1),
            Button::Location(1),
            Button::Test,
            Button::Save,
        ];
        if stream.running() {
            buttons[0] = Button::Disconnect;
        }
        if stream.paused {
            buttons[1] = Button::Resume;
        }
        buttons
            .into_iter()
            .find(|&b| self.button(b).contains(x, y) && stream.visible(b))
            .map(Target::Button)
    }
}

impl Streamer {
    pub fn visible(&self, button: Button) -> bool {
        match button {
            Button::Pause | Button::Resume => self.connected,
            Button::UseLast => !self.activity_open && self.last_gift.is_some(),
            Button::Scroll(_) => self.rows.len() > ROWS,
            _ => true,
        }
    }
}
