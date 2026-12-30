//! The native dashboard uses the same geometry for painting and hit testing.
use super::super::PanelRect;
use super::{Button, Field, Mode, Page, ROWS, Streamer};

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
            Button::Tab(page) => {
                let i = match page {
                    Page::Play => 0.,
                    Page::Editor => 1.,
                    Page::Activity => 2.,
                };
                self.rect(i * 142., -34., 136., 26.)
            }
            Button::Mode(mode) => {
                let i = Mode::ALL.iter().position(|&m| m == mode).unwrap();
                self.rect(213. * (i % 2) as f32, 60. + 59. * (i / 2) as f32, 207., 53.)
            }
            Button::Guide => self.rect(0., 180., 212., 25.),
            Button::GuidePage(d) => self.rect(if d < 0 { 215. } else { 245. }, 180., 26., 25.),
            Button::CopyGuide => self.rect(278., 180., 142., 25.),
            Button::Preview => self.rect(0., 342., 132., 32.),
            Button::Start => self.rect(139., 342., 281., 32.),
            Button::Stop => self.rect(309., 0., 111., 29.),
            Button::Connect | Button::Disconnect => self.rect(309., 0., 111., 29.),
            Button::Pause | Button::Resume => self.rect(224., 0., 80., 29.),
            Button::UseLast => self.rect(331., 33., 89., 21.),
            Button::Row(i) => self.row(i),
            Button::Scroll(d) => self.rect(395., if d < 0 { 79. } else { 127. }, 22., 44.),
            Button::New => self.rect(0., 179., 102., 25.),
            Button::Copy => self.rect(107., 179., 101., 25.),
            Button::Paste => self.rect(213., 179., 101., 25.),
            Button::Delete => self.rect(319., 179., 101., 25.),
            Button::Effect(d) => self.rect(if d < 0 { 0. } else { 391. }, 0., 29., 29.),
            Button::Unit(d) => self.rect(if d < 0 { 165. } else { 326. }, 230., 25., 26.),
            Button::Player(d) => self.rect(if d < 0 { 0. } else { 197. }, 284., 25., 28.),
            Button::Location(d) => self.rect(if d < 0 { 230. } else { 395. }, 284., 25., 28.),
            Button::Test => self.rect(0., 342., 205., 32.),
            Button::Save => self.rect(213., 342., 207., 32.),
        }
    }

    pub fn hit(&self, stream: &Streamer, x: f32, y: f32) -> Option<Target> {
        let hit = |b: Button| self.button(b).contains(x, y).then_some(Target::Button(b));
        for page in [Page::Play, Page::Editor, Page::Activity] {
            if let Some(t) = hit(Button::Tab(page)) {
                return Some(t);
            }
        }
        for b in [
            Button::Connect,
            Button::Disconnect,
            Button::Pause,
            Button::Resume,
            Button::Stop,
            Button::UseLast,
        ] {
            if stream.visible(b)
                && let Some(t) = hit(b)
            {
                return Some(t);
            }
        }
        match stream.page {
            Page::Play => {
                return Mode::ALL
                    .into_iter()
                    .map(Button::Mode)
                    .chain([
                        Button::Guide,
                        Button::GuidePage(-1),
                        Button::GuidePage(1),
                        Button::CopyGuide,
                        Button::Preview,
                        Button::Start,
                    ])
                    .filter(|&b| stream.visible(b))
                    .find_map(hit);
            }
            Page::Activity => return None,
            Page::Editor => {}
        }
        for field in [Field::Gift, Field::Unit, Field::Count] {
            if stream.edit.visible(field) && self.field(field).contains(x, y) {
                return Some(Target::Field(field));
            }
        }
        for slot in 0..ROWS {
            let i = slot + stream.first;
            if i < stream.rows.len() && self.row(slot).contains(x, y) {
                return Some(Target::Button(Button::Row(i)));
            }
        }
        let buttons = [
            Button::Scroll(-1),
            Button::Scroll(1),
            Button::New,
            Button::Copy,
            Button::Paste,
            Button::Delete,
            Button::Effect(-1),
            Button::Effect(1),
            Button::Unit(-1),
            Button::Unit(1),
            Button::Player(-1),
            Button::Player(1),
            Button::Location(-1),
            Button::Location(1),
            Button::Test,
            Button::Save,
        ];
        buttons
            .into_iter()
            .find(|&b| self.button(b).contains(x, y) && stream.visible(b))
            .map(Target::Button)
    }
}

impl Streamer {
    pub fn visible(&self, button: Button) -> bool {
        match button {
            Button::Unit(_) => self.edit.effect == super::Effect::Units,
            Button::Location(_) => self.edit.effect != super::Effect::Credits,
            Button::Connect => self.page != Page::Editor && !self.connected,
            Button::Disconnect => self.page != Page::Editor && self.connected && !self.live,
            Button::Stop => self.live,
            Button::Pause => self.live && !self.paused,
            Button::Resume => self.live && self.paused,
            Button::UseLast => self.page == Page::Editor && self.last_gift.is_some(),
            Button::GuidePage(_) => {
                !self.live && !self.guide.preview && self.guide.lines.len() > super::Guide::ROWS
            }
            Button::Preview => !self.live && !self.guide.lines.is_empty(),
            Button::CopyGuide => !self.guide.lines.is_empty(),
            Button::Start => !self.live && self.connected && self.blocked_reason().is_none(),
            Button::Scroll(_) => self.rows.len() > ROWS,
            _ => true,
        }
    }
}
