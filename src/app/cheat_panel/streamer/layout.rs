//! The native dashboard uses the same geometry for painting and hit testing.
use super::super::PanelRect;
use super::{Button, Effect, Field, Mode, Page, ROWS, Streamer};

pub const WINDOW_SIZE: (u32, u32) = (444, 542);
pub const MIN_SIZE: (u32, u32) = (400, 488);
pub(in crate::app::cheat_panel) const CONTENT: f32 = 404.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::cheat_panel) enum Target {
    Button(Button),
    Field(Field),
}

pub(in crate::app::cheat_panel) struct Layout {
    x: f32,
    y: f32,
    pub scale: f32,
    pub column_scale: f32,
    pub extra_height: f32,
    pub row_count: usize,
    effect: Effect,
    first: usize,
    scrollable: bool,
}

impl Layout {
    // Coordinates start at the first row of controls, below the tab strip.
    pub fn new((width, height): (u32, u32), stream: &Streamer) -> Self {
        let (w, h) = (width as f32, height as f32);
        let scale = (w / WINDOW_SIZE.0 as f32)
            .min(h / WINDOW_SIZE.1 as f32)
            .max(0.01);
        // Give wide displays more room for names and effects. Keep text and
        // symbols proportional and the controls together even at full screen.
        let column_scale = (w / WINDOW_SIZE.0 as f32).min(1.5 * scale);
        Self {
            x: (w - CONTENT * column_scale) * 0.5,
            column_scale,
            y: 48. * scale,
            extra_height: (h / scale - WINDOW_SIZE.1 as f32).max(0.),
            row_count: stream.editor_rows(),
            scale,
            effect: stream.edit.effect,
            first: stream.first,
            scrollable: stream.visible(Button::Scroll(1)),
        }
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> PanelRect {
        PanelRect::new(
            self.x + x * self.column_scale,
            self.y + y * self.scale,
            w * self.column_scale,
            h * self.scale,
        )
    }

    // The list takes spare vertical space. Actions and the status bar stay at the bottom.
    pub fn below_list(&self, x: f32, y: f32, w: f32, h: f32) -> PanelRect {
        self.rect(x, y + self.extra_height, w, h)
    }

    pub fn editor_row_height(&self) -> f32 {
        (108. + self.extra_height) / self.row_count as f32
    }

    pub fn field(&self, field: Field) -> PanelRect {
        match field {
            Field::Gift => {
                let width = match self.effect {
                    Effect::Units => 154.,
                    Effect::Credits => 286.,
                    _ => CONTENT,
                };
                self.below_list(0., 265., width, 27.)
            }
            Field::Unit => self.below_list(191., 265., 112., 27.),
            Field::Count if self.effect == Effect::Credits => {
                self.below_list(296., 265., 108., 27.)
            }
            Field::Count => self.below_list(340., 265., 64., 27.),
        }
    }

    pub fn button(&self, b: Button) -> PanelRect {
        match b {
            Button::Tab(page) => {
                let (x, width) = match page {
                    Page::Play => (-11., 76.),
                    Page::Editor => (65., 106.),
                    Page::Activity => (171., 91.),
                };
                self.rect(x, -40., width, 29.)
            }
            Button::Mode(mode) => {
                let i = Mode::ALL.iter().position(|&m| m == mode).unwrap();
                self.rect(5., 70. + 25. * i as f32, CONTENT - 10., 25.)
            }
            Button::Guide => self.rect(0., 183., 208., 28.),
            Button::GuidePage(d) => self.rect(if d < 0 { 209. } else { 236. }, 183., 24., 28.),
            Button::CopyGuide => self.rect(267., 183., 137., 28.),
            Button::Preview | Button::Test => self.below_list(90., 397., 140., 30.),
            Button::Start | Button::Save => self.below_list(237., 397., 167., 30.),
            Button::Stop | Button::Connect | Button::Disconnect => self.rect(302., 0., 102., 27.),
            Button::Pause | Button::Resume => self.rect(211., 0., 85., 27.),
            Button::UseLast => self.rect(302., 30., 102., 23.),
            Button::Row(i) => {
                if !(self.first..self.first + self.row_count).contains(&i) {
                    return PanelRect::default();
                }
                let slot = i - self.first;
                let width = if self.scrollable { 378. } else { CONTENT - 2. };
                let h = self.editor_row_height();
                self.rect(1., 84. + slot as f32 * h, width, h)
            }
            Button::Scroll(d) => {
                let half = 54. + self.extra_height * 0.5;
                self.rect(380., if d < 0 { 84. } else { 85. + half }, 23., half - 1.)
            }
            Button::New => self.below_list(0., 201., 95., 27.),
            Button::Copy => self.below_list(103., 201., 95., 27.),
            Button::Paste => self.below_list(206., 201., 95., 27.),
            Button::Delete => self.below_list(309., 201., 95., 27.),
            Button::Effect(d) => self.rect(if d < 0 { 115. } else { 377. }, 0., 27., 27.),
            Button::Unit(d) => self.below_list(if d < 0 { 164. } else { 303. }, 265., 27., 27.),
            Button::Player(d) => {
                let end = if self.effect == Effect::Credits {
                    377.
                } else {
                    172.
                };
                self.below_list(if d < 0 { 0. } else { end }, 326., 27., 27.)
            }
            Button::Location(d) => self.below_list(if d < 0 { 211. } else { 377. }, 326., 27., 27.),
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
        for i in self.first..(self.first + self.row_count).min(stream.rows.len()) {
            if let Some(t) = hit(Button::Row(i)) {
                return Some(t);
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
    pub fn editor_rows(&self) -> usize {
        ROWS + self.dashboard.extra_rows
    }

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
            Button::Scroll(_) => self.rows.len() > self.editor_rows(),
            _ => true,
        }
    }
}
