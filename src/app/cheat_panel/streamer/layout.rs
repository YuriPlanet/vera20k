//! The native dashboard uses the same geometry for painting and hit testing.
use super::super::PanelRect;
use super::{Button, Effect, Field, Menu, Mode, Page, ROWS, Source, Streamer, picker::PAGE_SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowProfile {
    Setup,
    Compact,
    Details,
}

impl WindowProfile {
    pub fn size(self) -> (u32, u32) {
        (
            444,
            match self {
                Self::Setup => 354,
                Self::Compact => 264,
                Self::Details => 532,
            },
        )
    }

    pub fn minimum(self) -> (u32, u32) {
        let (w, h) = self.size();
        (400, (400 * h).div_ceil(w))
    }
}

pub(in crate::app::cheat_panel) const CONTENT: f32 = 404.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::cheat_panel) enum Target {
    Button(Button),
    Field(Field),
    Search,
}

pub(in crate::app::cheat_panel) struct Layout {
    x: f32,
    y: f32,
    pub profile: WindowProfile,
    pub scale: f32,
    pub column_scale: f32,
    pub extra_height: f32,
    pub row_count: usize,
    effect: Effect,
    first: usize,
    scrollable: bool,
    live: bool,
    page: Page,
}

impl Menu {
    pub(super) fn items(self) -> impl Iterator<Item = Button> {
        let modes = if self == Self::Modes {
            &Mode::ALL[..]
        } else {
            &[]
        };
        let guide = if self == Self::Guide {
            &[Button::Guide, Button::Preview, Button::CopyGuide][..]
        } else {
            &[]
        };
        modes
            .iter()
            .copied()
            .map(Button::Mode)
            .chain(guide.iter().copied())
    }
}

impl Layout {
    // Coordinates start at the first row of controls, below the tab strip.
    pub fn new((width, height): (u32, u32), stream: &Streamer) -> Self {
        let (w, h) = (width as f32, height as f32);
        let profile = stream.profile();
        let (base_w, base_h) = profile.size();
        let scale = (w / base_w as f32).min(h / base_h as f32).max(0.01);
        // Give wide displays more room for names and effects. Keep text and
        // symbols proportional and the controls together even at full screen.
        let column_scale = (w / base_w as f32).min(1.5 * scale);
        Self {
            x: (w - CONTENT * column_scale) * 0.5,
            column_scale,
            profile,
            live: stream.live,
            page: stream.page,
            y: 48. * scale,
            extra_height: (h / scale - base_h as f32).max(0.),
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

    pub fn search(&self) -> PanelRect {
        self.rect(0., 37., 370., 30.)
    }

    pub fn field(&self, field: Field) -> PanelRect {
        match field {
            Field::Threshold => self.below_list(0., 303., 62., 27.),
            Field::Cooldown => self.below_list(69., 303., 85., 27.),
            Field::Gift => {
                let width = match self.effect {
                    Effect::Units => 154.,
                    Effect::Credits => 286.,
                    _ => CONTENT,
                };
                self.below_list(0., 303., width, 27.)
            }
            Field::Unit => self.below_list(191., 303., 112., 27.),
            Field::Count if self.effect == Effect::Credits => {
                self.below_list(296., 303., 108., 27.)
            }
            Field::Count => self.below_list(340., 303., 64., 27.),
        }
    }

    pub fn actions_y(&self) -> f32 {
        self.profile.size().1 as f32 - 99.
    }

    fn guide_menu_height(&self) -> f32 {
        if self.live { 62. } else { 92. }
    }

    pub fn menu(&self, menu: Menu) -> PanelRect {
        match menu {
            Menu::Modes => self.rect(70., 68., CONTENT - 70., 138.),
            Menu::Guide => {
                let h = self.guide_menu_height();
                self.below_list(0., self.actions_y() - h - 4., 236., h)
            }
            Menu::Help => self.rect(20., -8., CONTENT - 20., 136.),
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
            Button::Menu(Menu::Help) => self.rect(386., -39., 28., 25.),
            Button::Menu(Menu::Modes) => self.rect(70., 36., CONTENT - 70., 30.),
            Button::Menu(Menu::Guide) => self.below_list(0., self.actions_y(), 161., 31.),
            Button::Mode(mode) => {
                let i = Mode::ALL.iter().position(|&m| m == mode).unwrap();
                self.rect(71., 69. + 34. * i as f32, CONTENT - 72., 34.)
            }
            Button::Guide | Button::Preview | Button::CopyGuide => {
                let row = match b {
                    Button::Guide => 0.,
                    Button::Preview => 1.,
                    _ if self.live => 1.,
                    _ => 2.,
                };
                self.below_list(
                    1.,
                    self.actions_y() - self.guide_menu_height() - 3. + 30. * row,
                    234.,
                    30.,
                )
            }
            Button::GuidePage(d) => {
                self.below_list(if d < 0 { 343. } else { 375. }, 226., 29., 23.)
            }
            Button::Start => self.below_list(186., self.actions_y(), 218., 31.),
            Button::Test => self.below_list(90., self.actions_y(), 140., 31.),
            Button::Save => self.below_list(237., self.actions_y(), 167., 31.),
            Button::Stop if self.page != Page::Activity => {
                self.below_list(310., self.actions_y(), 94., 31.)
            }
            Button::Pause | Button::Resume if self.page != Page::Activity => {
                self.below_list(207., self.actions_y(), 95., 31.)
            }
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
            Button::Browse(Source::Catalog) => self.below_list(0., 238., 128., 29.),
            Button::Browse(Source::Recent) => self.below_list(136., 238., 144., 29.),
            Button::Likes => self.below_list(288., 238., 116., 29.),
            Button::ClearSearch => self.rect(374., 37., 30., 30.),
            Button::Back => self.rect(304., 0., 100., 28.),
            Button::Pick(slot) => {
                let h = (300. + self.extra_height) / PAGE_SIZE as f32;
                self.rect(1., 101. + h * slot as f32, CONTENT - 2., h)
            }
            Button::Turn(d) => self.below_list(if d < 0 { 262. } else { 371. }, 426., 33., 30.),
            Button::New => self.below_list(0., 201., 95., 27.),
            Button::Copy => self.below_list(103., 201., 95., 27.),
            Button::Paste => self.below_list(206., 201., 95., 27.),
            Button::Delete => self.below_list(309., 201., 95., 27.),
            Button::Effect(d) => self.rect(if d < 0 { 115. } else { 377. }, 0., 27., 27.),
            Button::Unit(d) => self.below_list(if d < 0 { 164. } else { 303. }, 303., 27., 27.),
            Button::Player(d) => {
                let end = if self.effect == Effect::Credits {
                    377.
                } else {
                    172.
                };
                self.below_list(if d < 0 { 0. } else { end }, 364., 27., 27.)
            }
            Button::Location(d) => self.below_list(if d < 0 { 211. } else { 377. }, 364., 27., 27.),
        }
    }

    pub fn hit(&self, stream: &Streamer, x: f32, y: f32) -> Option<Target> {
        let hit = |b: Button| self.button(b).contains(x, y).then_some(Target::Button(b));
        // Only an item in the open menu can claim a click within its frame.
        if let Some(menu) = stream.dashboard.menu
            && self.menu(menu).contains(x, y)
        {
            return menu.items().filter(|&b| stream.visible(b)).find_map(hit);
        }

        // Uncovered live controls stay one click away. A click anywhere
        // else outside a menu dismisses it without starting or testing a rule.
        let enabled = |b| stream.visible(b).then(|| hit(b)).flatten();
        if let Some(target) = [
            Button::Menu(Menu::Help),
            Button::Tab(Page::Play),
            Button::Tab(Page::Editor),
            Button::Tab(Page::Activity),
            Button::Menu(Menu::Modes),
            Button::Menu(Menu::Guide),
            Button::Pause,
            Button::Resume,
            Button::Stop,
        ]
        .into_iter()
        .find_map(enabled)
        {
            return Some(target);
        }
        if stream.dashboard.menu.is_some() {
            return None;
        }
        if let Some(picker) = &stream.dashboard.picker {
            if self.search().contains(x, y) {
                return Some(Target::Search);
            }
            return hit(Button::Back)
                .or_else(|| enabled(Button::ClearSearch))
                .or_else(|| (0..picker.visible().len()).map(Button::Pick).find_map(hit))
                .or_else(|| {
                    [Button::Turn(-1), Button::Turn(1)]
                        .into_iter()
                        .find_map(enabled)
                });
        }
        if let Some(target) = [Button::Connect, Button::Disconnect, Button::UseLast]
            .into_iter()
            .find_map(enabled)
        {
            return Some(target);
        }
        if !stream.editing() {
            return [Button::GuidePage(-1), Button::GuidePage(1), Button::Start]
                .into_iter()
                .find_map(enabled);
        }
        for field in [
            Field::Gift,
            Field::Threshold,
            Field::Cooldown,
            Field::Unit,
            Field::Count,
        ] {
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
            Button::Browse(Source::Catalog),
            Button::Browse(Source::Recent),
            Button::Likes,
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
        buttons.into_iter().find_map(enabled)
    }
}

impl Streamer {
    pub fn profile(&self) -> WindowProfile {
        match (self.page, self.live) {
            (Page::Play, true) => WindowProfile::Compact,
            (Page::Play, false) | (Page::Editor, true) => WindowProfile::Setup,
            _ => WindowProfile::Details,
        }
    }

    pub fn editing(&self) -> bool {
        self.page == Page::Editor && !self.live
    }

    pub fn editor_rows(&self) -> usize {
        ROWS + self.dashboard.extra_rows
    }

    pub fn visible(&self, button: Button) -> bool {
        match button {
            Button::Menu(Menu::Modes) => self.page == Page::Play && !self.live,
            Button::Menu(Menu::Guide) => {
                self.page == Page::Play || (self.live && self.page == Page::Editor)
            }
            Button::Unit(_) => self.edit.effect == super::Effect::Units,
            Button::Location(_) => self.edit.effect != super::Effect::Credits,
            Button::Connect => self.page != Page::Editor && !self.live && !self.connected,
            Button::Disconnect => self.page != Page::Editor && self.connected && !self.live,
            Button::Stop => self.live,
            Button::Pause => self.live && !self.paused,
            Button::Resume => self.live && self.paused,
            Button::UseLast => self.editing() && !self.edit.likes && !self.recent_gifts.is_empty(),
            Button::Browse(_) | Button::Likes => self.editing(),
            Button::ClearSearch => self
                .dashboard
                .picker
                .as_ref()
                .is_some_and(|p| !p.query.is_empty()),
            Button::Turn(_) => self
                .dashboard
                .picker
                .as_ref()
                .is_some_and(|p| p.pages() > 1),
            Button::GuidePage(_) => {
                ((self.live && self.page == Page::Editor)
                    || (!self.live && self.page == Page::Play && !self.guide.preview))
                    && self.guide.lines.len() > super::Guide::ROWS
            }
            Button::Preview => !self.live && !self.guide.lines.is_empty(),
            Button::CopyGuide => !self.guide.lines.is_empty(),
            Button::Start => {
                self.page == Page::Play
                    && !self.live
                    && self.connected
                    && self.blocked_reason().is_none()
            }
            Button::Scroll(_) => self.rows.len() > self.editor_rows(),
            _ => true,
        }
    }
}
