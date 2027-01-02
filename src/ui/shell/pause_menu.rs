//! In-game menu (scenario state 1), original4F10E0 and callback4F11B0.
//! 4F10E1..4F1130 picks the template by GameMode: B5 (BEF9D0) for modes0/5,
//! FF (BFAB00) for WOL while Session+0x300 (set by MPlayer_Defeated4FC205 for
//! the local House) is clear, and BBA (C019C8) for every other mode. Top
//! buttons enrol in60B000 (B5609253, BBA609291, FF60954B); Resume686/675
//! uses60B350 (FF609A25). FF's group box, trackbars and statics take the
//! ordinary60B7A0 placement. App owns action dispatch.
//!
//! The pause menu shows match actions only. Game Controls takes over the
//! button column while its settings are visible. Internet controls belong
//! to the Game Options page.

use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};

use super::descriptor::DialogResourceId;
use super::geom::RectPx;
use super::in_game_shell::{self, InGameShellLayout};
use super::layout_data;
use crate::ui::shell::geom::ShellAlign;
use vera20k_gui::shell::trackbar::TrackbarRange;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum PauseMenuButton {
    GameControls,
    Load,
    Save,
    Delete,
    Abort,
    Resume,
    /// VERA relay control, independent of the native local Options dialog.
    SharedPause,
    /// Visibility of the in-game Cheat Panel when cheats are allowed.
    CheatMenu,
    /// Visibility of the separate streamer window for an offline skirmish.
    ViewerGifts,
}

impl PauseMenuButton {
    pub const fn is_toggle(self) -> bool {
        matches!(self, Self::CheatMenu | Self::ViewerGifts)
    }

    pub const NATIVE: [Self; 6] = [
        Self::GameControls,
        Self::Load,
        Self::Save,
        Self::Delete,
        Self::Abort,
        Self::Resume,
    ];
    pub const ALL: [Self; 9] = [
        Self::GameControls,
        Self::Load,
        Self::Save,
        Self::Delete,
        Self::Abort,
        Self::Resume,
        Self::SharedPause,
        Self::CheatMenu,
        Self::ViewerGifts,
    ];
}

/// The RT_DIALOG4F10E0 begins for the running mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PauseMenuTemplate {
    /// B5: campaign and skirmish.
    #[default]
    Offline,
    /// BBA: LAN, and WOL once the local player is defeated.
    Network,
    /// FF: WOL with the Internet Game Controls sliders.
    Internet,
}

impl PauseMenuTemplate {
    /// `0x004F10E1..0x004F1130`: GameMode0/5 take B5; mode4 takes FF unless
    /// Session+0x300 is set, then BBA; every other mode takes BBA.
    pub const fn select(offline: bool, wol: bool, local_defeated: bool) -> Self {
        if offline {
            Self::Offline
        } else if wol && !local_defeated {
            Self::Internet
        } else {
            Self::Network
        }
    }

    pub const fn dialog(self) -> DialogResourceId {
        match self {
            Self::Offline => DialogResourceId(0xB5),
            Self::Network => DialogResourceId(0xBBA),
            Self::Internet => DialogResourceId(0xFF),
        }
    }

    /// Button `button`'s control id; VERA's own buttons take ids no template
    /// uses.
    pub fn id(self, button: PauseMenuButton) -> u16 {
        match button {
            PauseMenuButton::SharedPause => 0x7E60,
            button => self.control(button).map_or(0, |control| control.id),
        }
    }

    /// The button control `id` is.
    pub fn button(self, id: u16) -> Option<PauseMenuButton> {
        PauseMenuButton::ALL
            .into_iter()
            .find(|button| self.id(*button) == id)
    }

    /// The template's buttons in resource order of their sidebar rows, Resume
    /// last.
    pub const fn buttons(self) -> &'static [PauseMenuButton] {
        match self {
            Self::Offline => &PauseMenuButton::NATIVE,
            Self::Network | Self::Internet => &[
                PauseMenuButton::GameControls,
                PauseMenuButton::Abort,
                PauseMenuButton::Resume,
            ],
        }
    }

    const fn extra_buttons(self) -> &'static [PauseMenuButton] {
        match self {
            Self::Offline => &[PauseMenuButton::CheatMenu, PauseMenuButton::ViewerGifts],
            Self::Network | Self::Internet => &[PauseMenuButton::SharedPause],
        }
    }

    /// The template's section in `shell_layout.ini`.
    const fn section(self) -> &'static str {
        match self {
            Self::Offline => "0xB5",
            Self::Network => "0xBBA",
            Self::Internet => "0xFF",
        }
    }

    pub fn control(self, button: PauseMenuButton) -> Option<&'static PauseMenuControl> {
        if button == PauseMenuButton::CheatMenu && self == Self::Offline {
            return Some(&CHEAT_MENU);
        }
        if button == PauseMenuButton::ViewerGifts && self == Self::Offline {
            return Some(&VIEWER_GIFTS);
        }
        let table: &[PauseMenuControl] = match self {
            Self::Offline => &B5_BUTTONS,
            Self::Network => &BBA_BUTTONS,
            Self::Internet => &FF_BUTTONS,
        };
        let index = self.buttons().iter().position(|b| *b == button)?;
        Some(&table[index])
    }

    pub const fn title(self) -> PauseMenuControl {
        match self {
            Self::Offline | Self::Network => PauseMenuControl {
                id: TITLE,
                csf_key: "GUI:GameOptions",
                fallback: "Game Options",
                help: None,
            },
            Self::Internet => PauseMenuControl {
                id: TITLE,
                csf_key: "GUI:OptionsInternet",
                fallback: "Internet Options",
                help: None,
            },
        }
    }
}

/// One retained owner-draw state per button; eligibility is supplied by the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseMenuButtonState {
    pub pressed: bool,
    pub highlighted: bool,
    pub enabled: bool,
}

impl Default for PauseMenuButtonState {
    fn default() -> Self {
        Self {
            pressed: false,
            highlighted: false,
            enabled: true,
        }
    }
}

/// A template control: id, CSF caption (and its text while no string table
/// is loaded) and executed `0x006040B0` help key. The rects are
/// `shell_layout.ini`'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseMenuControl {
    pub id: u16,
    pub csf_key: &'static str,
    pub fallback: &'static str,
    pub help: Option<&'static str>,
}

impl PauseMenuControl {
    pub const fn caption(self) -> (&'static str, &'static str) {
        (self.csf_key, self.fallback)
    }
}

const fn button(
    id: u16,
    (csf_key, fallback): (&'static str, &'static str),
    help: &'static str,
) -> PauseMenuControl {
    PauseMenuControl {
        id,
        csf_key,
        fallback,
        help: Some(help),
    }
}

const GAME_CONTROLS: (&str, &str) = ("GUI:GameControls", "Game Controls");
const ABORT: (&str, &str) = ("GUI:AbortMission", "Abort Mission");
const RESUME: (&str, &str) = ("GUI:ResumeMission", "Resume Mission");

const VIEWER_GIFTS: PauseMenuControl = button(
    0x7E61,
    ("VERA:ViewerGifts", "Viewer Gifts"),
    "VERA:ViewerGiftsOpen",
);

const CHEAT_MENU: PauseMenuControl = button(
    0x7E62,
    ("VERA:CheatPanel", "Cheat Panel"),
    "VERA:CheatMenuHelp",
);

/// B5 in [`PauseMenuButton::NATIVE`] order.
const B5_BUTTONS: [PauseMenuControl; 6] = [
    button(0x521, GAME_CONTROLS, "STT:IGSingleOptButtonControls"),
    button(0x51e, ("GUI:LoadGame", "Load Game"), "STT:IGSingleOptButtonLoad"),
    button(0x51f, ("GUI:SaveGame", "Save Game"), "STT:IGSingleOptButtonSave"),
    button(0x520, ("GUI:DeleteGame", "Delete Game"), "STT:IGSingleOptButtonDelete"),
    button(0x522, ABORT, "STT:IGSingleOptButtonAbort"),
    button(0x686, RESUME, "STT:IGSingleOptButtonBack"),
];

/// BBA (C019C8, five controls): Game Controls, Abort, Resume.
const BBA_BUTTONS: [PauseMenuControl; 3] = [
    button(0x521, GAME_CONTROLS, "STT:IGMultiOptButtonControls"),
    button(0x522, ABORT, "STT:IGMultiOptButtonAbort"),
    button(0x686, RESUME, "STT:IGMultiOptButtonResume"),
];

/// FF (BFAB00, twelve controls): Resume is control675, not686.
const FF_BUTTONS: [PauseMenuControl; 3] = [
    button(0x521, GAME_CONTROLS, "STT:OptionInternetGameControls"),
    button(0x522, ABORT, "STT:OptionInternetAbortMission"),
    button(0x675, RESUME, "STT:IGMultiOptButtonResume"),
];

/// The right-panel title static and the status line: every template has
/// both, each a node of its own ([`spec`]).
pub use super::in_game_shell::{FOOTER, TITLE};

pub const PAUSE_MENU_FOOTER: PauseMenuControl = PauseMenuControl {
    id: FOOTER,
    csf_key: "GUI:Blank",
    fallback: "",
    help: None,
};

/// FF's two `msctls_trackbar32` children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum InternetSlider {
    /// 0x3EF, GUI:Connection: position `3 - LatencyFudge`.
    Connection,
    /// 0x529, GUI:GameSpeed: position `6 - GameSpeed`.
    Speed,
}

impl InternetSlider {
    pub const ALL: [Self; 2] = [Self::Connection, Self::Speed];

    /// The trackbars 0x3EF and 0x529.
    pub const fn id(self) -> u16 {
        match self {
            Self::Connection => 0x3EF,
            Self::Speed => 0x529,
        }
    }

    pub fn from_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|slider| slider.id() == id)
    }

    /// Init4F1720 sends `TBM_SETRANGE (1, MAKELONG(0, n))`: 0..3 and 0..6. It
    /// never sends `0x4AC`, so both keep the default value plaque.
    pub const fn range(self) -> TrackbarRange {
        match self {
            Self::Connection => TrackbarRange::new(0, 3, 1),
            Self::Speed => TrackbarRange::new(0, super::game_speed::MAX_POSITION, 1),
        }
    }

    pub const fn help(self) -> &'static str {
        match self {
            Self::Connection => "STT:OptionInternetLatency",
            Self::Speed => "STT:OptionInternetSpeedSlider",
        }
    }

    /// The left caption static (template id -1).
    pub const fn caption(self) -> (&'static str, &'static str) {
        match self {
            Self::Connection => ("GUI:Connection", "Connection"),
            Self::Speed => ("GUI:GameSpeed", "Game Speed"),
        }
    }

    /// The right static (0x672 / 0x671): the position's label from the
    /// tables at 0x00823FD4 and 0x00822730 (callback4F11D9..4F1250). Init's
    /// `TBM_SETRANGE` already notifies (61E609..61E6AF), so the template
    /// caption `GUI:Better` / `GUI:Faster` never shows.
    pub const fn value_caption(self, position: i32) -> (&'static str, &'static str) {
        match (self, position) {
            (Self::Connection, 0) => ("TXT_WORST_CONNECTION", "Worst"),
            (Self::Connection, 1) => ("TXT_POOR_CONNECTION", "Poor"),
            (Self::Connection, 2) => ("TXT_GOOD_CONNECTION", "Good"),
            (Self::Connection, _) => ("TXT_BEST_CONNECTION", "Best"),
            (Self::Speed, 0) => ("TXT_SLOWEST", "Slowest"),
            (Self::Speed, 1) => ("TXT_SLOWER", "Slower"),
            (Self::Speed, 2) => ("TXT_SLOW", "Slow"),
            (Self::Speed, 3) => ("TXT_MEDIUM", "Medium"),
            (Self::Speed, 4) => ("TXT_FAST", "Fast"),
            (Self::Speed, 5) => ("TXT_FASTER", "Faster"),
            (Self::Speed, 6) => ("VERA:GameSpeed60", "60 ticks/s"),
            (Self::Speed, _) => ("VERA:GameSpeed90", "90 ticks/s"),
        }
    }
}

/// FF's ordinary children, each placed by60B7A0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InternetControlsLayout {
    /// The `BS_GROUPBOX` captioned GUI:InternetGameControls.
    pub group: RectPx,
    pub sliders: [RectPx; 2],
    pub captions: [RectPx; 2],
    pub values: [RectPx; 2],
}

/// Seven match tabs fit above Back at the minimum 640x480 size.
const OPTIONS_COLUMN: usize = crate::ui::main_menu_dialogs::options::shell::MATCH_TABS.len() + 1;

pub type PauseMenuButtonStates = [PauseMenuButtonState; PauseMenuButton::ALL.len()];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseMenuLayout {
    pub template: PauseMenuTemplate,
    buttons: [Option<RectPx>; PauseMenuButton::ALL.len()],
    page_rows: Option<[RectPx; OPTIONS_COLUMN]>,
    pub title: RectPx,
    pub footer: RectPx,
    pub internet: Option<InternetControlsLayout>,
}

impl PauseMenuLayout {
    pub fn button(&self, button: PauseMenuButton) -> Option<RectPx> {
        self.buttons[button as usize]
    }

    /// The template's buttons with their rectangles.
    pub fn buttons(&self) -> impl Iterator<Item = (PauseMenuButton, RectPx)> + '_ {
        self.template
            .buttons()
            .iter()
            .chain(self.template.extra_buttons())
            .filter_map(|button| Some((*button, self.button(*button)?)))
    }

    /// Control `id`'s rect: a shown button, the title or the status line,
    /// or one of FF's trackbars, its group box and statics.
    pub fn rect(&self, id: u16) -> Option<RectPx> {
        if let Some(button) = self.template.button(id) {
            return self.button(button);
        }
        match id {
            TITLE => return Some(self.title),
            FOOTER => return Some(self.footer),
            _ => {}
        }
        let internet = self.internet?;
        let slot = |ids: [u16; 2]| ids.iter().position(|of| *of == id);
        if id == INTERNET_GROUP {
            Some(internet.group)
        } else if let Some(slider) = InternetSlider::from_id(id) {
            Some(internet.sliders[slider as usize])
        } else if let Some(index) = slot(INTERNET_CAPTIONS) {
            Some(internet.captions[index])
        } else {
            slot(INTERNET_VALUES).map(|index| internet.values[index])
        }
    }

    /// Available settings rows, with Back last. Empty on the pause menu.
    pub fn page_column(&self) -> &[RectPx] {
        self.page_rows.as_ref().map_or(&[], |rows| rows.as_slice())
    }

    /// Replace the match actions with settings. Back takes Resume's place.
    pub fn show_options_column(&mut self) {
        let (Some(controls), Some(resume)) = (
            self.button(PauseMenuButton::GameControls),
            self.button(PauseMenuButton::Resume),
        ) else {
            return;
        };
        // 60B000's rows are one button high.
        self.page_rows = Some(std::array::from_fn(|row| {
            if row + 1 < OPTIONS_COLUMN {
                controls.translate(0, row as i32 * controls.h)
            } else {
                resume
            }
        }));
        self.buttons.fill(None);
    }

    /// FF's group heads the Game Options page, which VERA shows on the left of
    /// the screen that gamemd leaves to the group: up from its native 118 DLUs.
    pub fn raise_internet_group(&mut self) {
        if let Some(internet) = self.internet.as_mut() {
            let raise = |rect: RectPx| rect.translate(0, -INTERNET_GROUP_RAISE);
            internet.group = raise(internet.group);
            internet.sliders = internet.sliders.map(raise);
            internet.captions = internet.captions.map(raise);
            internet.values = internet.values.map(raise);
        }
    }

    /// Continue the Game Controls checkbox grid below See Hidden Objects.
    pub fn show_offline_tools(&mut self, width: i32, height: i32, cheats: bool, gifts: bool) {
        if self.template != PauseMenuTemplate::Offline || self.page_rows.is_none() {
            return;
        }
        let position = |x, w| {
            let rect = super::geom::dlu_rect(x, 242, w, 10);
            in_game_shell::ordinary_child_rect(rect, width, height)
        };
        self.buttons[PauseMenuButton::CheatMenu as usize] = cheats.then(|| position(89, 119));
        self.buttons[PauseMenuButton::ViewerGifts as usize] =
            gifts.then(|| if cheats { position(214, 127) } else { position(89, 160) });
    }

    /// Add one relay control in the row under Abort Mission, the last button
    /// of BBA and FF above Resume. No other button moves for it.
    pub fn enable_shared_pause(&mut self) {
        if self.template == PauseMenuTemplate::Offline {
            return;
        }
        // None once the Options column has the sidebar.
        let Some(abort) = self.button(PauseMenuButton::Abort) else {
            return;
        };
        // 60B000's rows are one button high.
        self.buttons[PauseMenuButton::SharedPause as usize] = Some(abort.translate(0, abort.h));
    }
}

/// The match actions, optional mode-specific buttons and Internet controls.
pub fn spec(template: PauseMenuTemplate, positions: [i32; 2]) -> NodeSpec {
    let buttons = template
        .buttons()
        .iter()
        .chain(template.extra_buttons())
        .map(|button| {
            let help = template.control(*button).and_then(|control| control.help);
            let kind = if button.is_toggle() {
                NodeKind::Checkbox
            } else {
                NodeKind::Button
            };
            NodeSpec::new(kind)
                .id(template.id(*button).into())
                .tooltip(help.unwrap_or_default())
        });
    let sliders = InternetSlider::ALL
        .into_iter()
        .filter(|_| template == PauseMenuTemplate::Internet)
        .map(|slider| {
            let range = slider.range();
            NodeSpec::new(NodeKind::Trackbar)
                .id(slider.id().into())
                .tooltip(slider.help())
                .with(Prop::Min, Value::Int(range.min))
                .with(Prop::Max, Value::Int(range.max))
                .with(Prop::Pos, Value::Int(positions[slider as usize]))
        });
    let text = |id: u16, align: Option<ShellAlign>| {
        let node = NodeSpec::new(NodeKind::Text).id(id.into());
        match align {
            Some(align) => node.with(Prop::Align, Value::Int(i32::from(align.0))),
            None => node,
        }
    };
    let statics = in_game_shell::panel_statics();
    // The group's caption takes no alignment.
    let internet = (template == PauseMenuTemplate::Internet)
        .then(|| {
            [
                text(INTERNET_GROUP, None),
                text(INTERNET_CAPTIONS[0], Some(ShellAlign::H_RIGHT)),
                text(INTERNET_CAPTIONS[1], Some(ShellAlign::H_RIGHT)),
                text(INTERNET_VALUES[0], Some(ShellAlign::NONE)),
                text(INTERNET_VALUES[1], Some(ShellAlign::NONE)),
            ]
        })
        .into_iter()
        .flatten();
    NodeSpec::new(NodeKind::Dialog)
        .children(buttons)
        .children(sliders)
        .children(statics)
        .children(internet)
}

/// FF's group box and the sliders' left captions (template statics `0xFFFF`).
pub const INTERNET_GROUP: u16 = 0xFF02;
/// The group box's caption.
pub const INTERNET_GROUP_LABEL: (&str, &str) =
    ("GUI:InternetGameControls", "Internet Game Controls");
pub const INTERNET_CAPTIONS: [u16; 2] = [0xFF00, 0xFF01];
/// The sliders' value statics 0x672 and 0x671.
pub const INTERNET_VALUES: [u16; 2] = [0x672, 0x671];

/// 72 DLUs in pixels, a multiple of 8 so each rect keeps its authored size
/// ([`super::geom::dlu_rect`] is `y * 13 / 8`).
const INTERNET_GROUP_RAISE: i32 = 117;

/// Layout uses the same loaded-art geometry as the parent compositor. Control
/// rectangles are physical pixels; no battlefield camera applies.
pub fn pause_menu_layout(
    width: i32,
    height: i32,
    shell: InGameShellLayout,
    button_size: [i32; 2],
    template: PauseMenuTemplate,
) -> PauseMenuLayout {
    let rects = layout_data::in_game(template.section(), &shell, width, height, button_size);
    let mut buttons = [None; PauseMenuButton::ALL.len()];
    for button in template.buttons() {
        buttons[*button as usize] = rects.get(template.id(*button));
    }
    let rect = |id| rects.get(id).unwrap_or_default();
    let internet = (template == PauseMenuTemplate::Internet).then(|| InternetControlsLayout {
        group: rect(INTERNET_GROUP),
        sliders: InternetSlider::ALL.map(|slider| rect(slider.id())),
        captions: INTERNET_CAPTIONS.map(rect),
        values: INTERNET_VALUES.map(rect),
    });
    PauseMenuLayout {
        template,
        buttons,
        page_rows: None,
        title: in_game_shell::right_panel_title_rect(width),
        footer: in_game_shell::status_line_rect(height),
        internet,
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::in_game_shell::InGameShellSizes;

    fn geometry() -> serde_json::Value {
        serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/in_game_shell_geometry.json",
        ))
        .unwrap()
    }

    fn shell_for(fixture: &serde_json::Value, case: &serde_json::Value) -> InGameShellLayout {
        let width = case["width"].as_i64().unwrap() as i32;
        let height = case["height"].as_i64().unwrap() as i32;
        let assets = &fixture["assets"][case["theme"].as_str().unwrap()];
        let size = |address: &str| {
            [
                assets[address]["width"].as_i64().unwrap() as i32,
                assets[address]["height"].as_i64().unwrap() as i32,
            ]
        };
        InGameShellLayout::new(
            width,
            height,
            InGameShellSizes {
                background_small: size("00b0fad4"),
                background_medium: size("00b0fac8"),
                background_large: size("00b0fa50"),
                credits: size("00b0fb08"),
                top: size("00b0f9e0"),
                radar: size("00b0fa68"),
                side1: size("00b0fa70"),
                side2: size("00b0fafc"),
                side3: size("00b0fa8c"),
                addon: size("00b0fa48"),
                bottom_spacer: size("00b0fa3c"),
                left_cap: size("00b0fa90"),
                button_background: size("00b0faa8"),
                right_cap: size("00b0fabc"),
            },
        )
        .unwrap()
    }

    #[test]
    fn pause_rows_and_resume_follow_native_shell_geometry_at_each_stock_resolution() {
        let fixture = geometry();
        for case in fixture["cases"].as_array().unwrap() {
            let width = case["width"].as_i64().unwrap() as i32;
            let height = case["height"].as_i64().unwrap() as i32;
            let shell = shell_for(&fixture, case);
            let native_side3_y = case["rects"]["00b0fc4c"][1].as_i64().unwrap() as i32;
            let resume = RectPx::new(width - 147, native_side3_y - 25, 125, 25);
            let row = |row: i32| RectPx::new(width - 147, 227 + row * 25, 125, 25);

            let b5 = pause_menu_layout(width, height, shell, [125, 25], PauseMenuTemplate::Offline);
            for (index, button) in PauseMenuButton::ALL[..5].iter().enumerate() {
                assert_eq!(b5.button(*button), Some(row(index as i32)));
            }
            assert_eq!(b5.button(PauseMenuButton::Resume), Some(resume));
            assert_eq!(b5.title, RectPx::new(width - 165, 2, 162, 16));
            assert_eq!(b5.footer, RectPx::new(10, height - 21, 455, 20));
            assert!(b5.internet.is_none());
            let mut offline = b5;
            offline.enable_shared_pause();
            assert_eq!(offline, b5);
            let cheat = PauseMenuButton::CheatMenu;
            let gift = PauseMenuButton::ViewerGifts;
            let cheat_id = b5.template.id(cheat);
            let gift_id = b5.template.id(gift);
            assert_ne!(cheat_id, gift_id);
            offline.show_offline_tools(width, height, true, true);
            assert_eq!(offline, b5);
            offline.show_options_column();
            for (button, other) in [(cheat, gift), (gift, cheat)] {
                let mut single = offline;
                let id = single.template.id(button);
                assert_eq!(single.rect(id), None);
                single.show_offline_tools(width, height, button == cheat, button == gift);
                assert_eq!(single.template.button(id), Some(button));
                let rect = single.rect(id).unwrap();
                assert!(rect.x + rect.w < row(0).x);
                assert!(rect.y + rect.h < single.footer.y);
                assert_eq!(single.button(other), None);
            }
            offline.show_offline_tools(width, height, true, true);
            let left = offline.rect(cheat_id).unwrap();
            let right = offline.rect(gift_id).unwrap();
            assert_eq!(left.y, right.y);
            assert!(left.x + left.w < right.x);
            assert!(right.x + right.w < row(0).x);
            assert!(left.y + left.h < offline.footer.y);

            // BBA (425,122)/(425,149) and FF (424,128)/(424,154) both land on
            // the first two60B000 rows; Load/Save/Delete are absent.
            for template in [PauseMenuTemplate::Network, PauseMenuTemplate::Internet] {
                let layout = pause_menu_layout(width, height, shell, [125, 25], template);
                assert_eq!(layout.button(PauseMenuButton::GameControls), Some(row(0)));
                assert_eq!(layout.button(PauseMenuButton::Abort), Some(row(1)));
                assert_eq!(layout.button(PauseMenuButton::Resume), Some(resume));
                let mut shared = layout;
                let mut controls = layout;
                controls.show_options_column();
                controls.show_offline_tools(width, height, true, true);
                assert_eq!(controls.button(cheat), None);
                assert_eq!(controls.button(gift), None);
                assert_eq!(template.button(cheat_id), None);
                assert_eq!(template.button(gift_id), None);
                shared.enable_shared_pause();
                assert_eq!(shared.button(PauseMenuButton::SharedPause), Some(row(2)));
                assert_eq!(shared.button(PauseMenuButton::Resume), Some(resume));
                for absent in [
                    PauseMenuButton::Load,
                    PauseMenuButton::Save,
                    PauseMenuButton::Delete,
                ] {
                    assert_eq!(layout.button(absent), None);
                }
                assert_eq!(layout.title, b5.title);
                assert_eq!(layout.footer, b5.footer);
                assert_eq!(
                    layout.internet.is_some(),
                    template == PauseMenuTemplate::Internet
                );
            }
        }
    }

    /// Settings replace every match action, including shared pause.
    #[test]
    fn the_options_column_fills_the_rows_above_resume_and_takes_its_place() {
        let fixture = geometry();
        for case in fixture["cases"].as_array().unwrap() {
            let width = case["width"].as_i64().unwrap() as i32;
            let height = case["height"].as_i64().unwrap() as i32;
            let shell = shell_for(&fixture, case);
            let row = |row: i32| RectPx::new(width - 147, 227 + row * 25, 125, 25);
            for template in [
                PauseMenuTemplate::Offline,
                PauseMenuTemplate::Network,
                PauseMenuTemplate::Internet,
            ] {
                let native = pause_menu_layout(width, height, shell, [125, 25], template);
                assert!(native.page_column().is_empty());
                let resume = native.button(PauseMenuButton::Resume).unwrap();
                let mut menu = native;
                menu.enable_shared_pause();
                menu.show_options_column();
                let (back, rows) = menu.page_column().split_last().unwrap();
                assert_eq!(rows, (0..7).map(row).collect::<Vec<_>>());
                assert!(row(6).y + row(6).h <= resume.y, "{width}x{height}");
                assert_eq!(*back, resume);
                assert_eq!(menu.buttons().count(), 0);
            }
        }
    }

    #[test]
    fn template_follows_game_mode_and_local_defeat() {
        use PauseMenuTemplate::*;
        assert_eq!(PauseMenuTemplate::select(true, false, false), Offline);
        assert_eq!(PauseMenuTemplate::select(true, false, true), Offline);
        assert_eq!(PauseMenuTemplate::select(false, false, false), Network);
        assert_eq!(PauseMenuTemplate::select(false, true, false), Internet);
        assert_eq!(PauseMenuTemplate::select(false, true, true), Network);
        assert_eq!(Internet.control(PauseMenuButton::Resume).unwrap().id, 0x675);
        assert_eq!(Network.control(PauseMenuButton::Resume).unwrap().id, 0x686);
        assert_eq!(Internet.title().csf_key, "GUI:OptionsInternet");
        assert!(Network.control(PauseMenuButton::Save).is_none());
    }

    /// Resource controls, help keys and ordinary-child placements of BBA and
    /// FF, from tools/storage_oracle/pause_menu_layout.json.
    #[test]
    fn network_templates_match_the_retail_resources_and_native_placements() {
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/pause_menu_layout.json",
        ))
        .unwrap();
        for (template, dialog) in [
            (PauseMenuTemplate::Network, 0xBBA),
            (PauseMenuTemplate::Internet, 0xFF),
        ] {
            let controls = fixture["dialogs"][format!("{dialog:#x}")]["controls"]
                .as_array()
                .unwrap();
            let find = |id: u16| {
                controls
                    .iter()
                    .find(|c| c["control_id"] == u64::from(id))
                    .unwrap_or_else(|| panic!("{dialog:#x} has {id:#x}"))
            };
            for button in template.buttons() {
                let control = template.control(*button).unwrap();
                let native = find(control.id);
                assert_eq!(native["caption"], control.csf_key, "{dialog:#x}");
                assert_eq!(native["help"].as_str(), control.help, "{dialog:#x}");
                let r = layout_data::entry_of(template.section(), control.id)
                    .unwrap()
                    .rect;
                assert_eq!(native["dlu_rect"], serde_json::json!([r.x, r.y, r.w, r.h]));
            }
            assert_eq!(find(0x694)["caption"], template.title().csf_key);
            // Every control is a button, a title/footer static or FF's
            // Internet Game Controls group.
            let expected = if template == PauseMenuTemplate::Internet {
                12
            } else {
                5
            };
            assert_eq!(controls.len(), expected);
        }
        let ff = &fixture["dialogs"]["0xff"];
        for slider in InternetSlider::ALL {
            let id = match slider {
                InternetSlider::Connection => 0x3EF,
                InternetSlider::Speed => 0x529,
            };
            let native = ff["controls"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["control_id"] == id)
                .unwrap();
            assert_eq!(native["help"].as_str(), Some(slider.help()));
        }
        for case in ff["cases"].as_array().unwrap() {
            let width = case["width"].as_i64().unwrap() as i32;
            let height = case["height"].as_i64().unwrap() as i32;
            let native: Vec<i32> = case["rect"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_i64().unwrap() as i32)
                .collect();
            let native = RectPx::new(native[0], native[1], native[2], native[3]);
            let shell = shell_for(&geometry(), &geometry()["cases"][0]);
            let layout =
                pause_menu_layout(width, height, shell, [125, 25], PauseMenuTemplate::Internet)
                    .internet
                    .unwrap();
            let dlu: Vec<i32> = case["dlu_rect"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_i64().unwrap() as i32)
                .collect();
            let ours = match (case["control_id"].as_u64().unwrap(), dlu[0], dlu[1]) {
                (0x3EF, ..) => layout.sliders[0],
                (0x529, ..) => layout.sliders[1],
                (0x672, ..) => layout.values[0],
                (0x671, ..) => layout.values[1],
                (0xFFFF, 58, _) => layout.group,
                (0xFFFF, 61, 136) => layout.captions[0],
                (0xFFFF, 61, 158) => layout.captions[1],
                _ => continue,
            };
            assert_eq!(ours, native, "{case}");
        }
    }
}
