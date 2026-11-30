//! Campaign selection dialog `0x94` (Single Player -> New Campaign).
//!
//! gamemd.exe reaches it from Single Player result `0x688` (state 8,
//! `0x0052DF05`): the art loader `0x0072D9A0` loads the faction emblems and
//! the background, `0x00622650` creates `0x94` with proc `0x0052EC00`, and the
//! state loops until the proc writes its result. Back (`0x686`) writes -1 and
//! state 1 recreates the Single Player page. Releasing the mouse on the emblem
//! it was pressed on writes that campaign's index (`0x0046CC90` by name:
//! `0x6EA` -> "all1", `0x6EC` -> "sov1") and stores the difficulty slider into
//! OptionsClass `Difficulty` (`[0x00A8EB64]`, `0x0052F2C3`).
//!
//! Hovering an emblem starts its animation (`0x4D3`, one frame per 100 ms from
//! `0x006033F0`) and, after 500 ms on it, its faction voice (the state loop at
//! `0x0052DFAF`). The static notifies the dialog of every painted frame
//! (`0x4D8`, `0x00615A34`); the wrap to frame 0 stops it (`0x0052F3C8`).
//!
//! When Ares plays (the front end's `RuleSet::ares`), the emblems come from
//! uimd.ini's `[UISettings]` campaign buttons ([`CampaignMenu::ares`]): up
//! to four, numbered by Ares's slots (`Interface::getSlotIndex`), each with
//! its own campaign, art, caption, status help and hover sound, placed by
//! `Interface::updateMenu` ([`CampaignLayout::emblem_rect`]). With
//! `CampaignList=yes` Ares lists the campaigns instead ([`ares_list`]).

pub mod ares_list;
pub(crate) mod catalog;

use crate::util::time::{Duration, Instant};

use crate::rules::ares_ui_settings::{CampaignButton, CampaignButtons};
use crate::rules::campaigns::CampaignRegistry;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ScaledRects, ShellScale, center_offset};
use crate::ui::shell::layout_data;
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use ares_list::{AresCampaignList, ListLayout};
use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};

pub const CAMPAIGN_DIALOG: DialogResourceId = DialogResourceId(0x0094);
/// Allied emblem static (FSALG.SHP, kind 4).
pub const ALLIED_EMBLEM: u16 = 0x06EA;
/// Boot Camp emblem static (FSBCLG.SHP, kind 4). Original RA2 only; the
/// control id `0x6EB` sits between the Allied and Soviet emblems in dialog
/// `0x94`, but YR leaves it unused (`gamemd.exe 0x0052EE78` still handles it).
pub const BOOTCAMP_EMBLEM: u16 = 0x06EB;
/// Soviet emblem static (FSSLG.SHP, kind 4).
pub const SOVIET_EMBLEM: u16 = 0x06EC;
/// Ares's fourth campaign static (`CampaignDialog::FourthImage`; its third,
/// `ThirdImage`, is [`BOOTCAMP_EMBLEM`]), from Ares's own `0x94` template
/// (`UI/CampaignDialog.rc`).
pub const FOURTH_EMBLEM: u16 = 0x06ED;
/// The emblem statics by slot, Ares's numbering (`Interface::getSlotIndex`):
/// Allied, Soviet, third, fourth. The stock sides keep these slots.
pub const EMBLEMS: [u16; 4] = [ALLIED_EMBLEM, SOVIET_EMBLEM, BOOTCAMP_EMBLEM, FOURTH_EMBLEM];

/// The slot of emblem static `id` (`Interface::getSlotIndex`).
pub fn emblem_slot(id: u16) -> Option<usize> {
    EMBLEMS.iter().position(|&emblem| emblem == id)
}
/// Difficulty trackbar `msctls_trackbar32`.
pub const DIFFICULTY_SLIDER: u16 = 0x050F;
pub const BACK_BUTTON: u16 = 0x0686;
/// Load `0x40E` and the campaign list `0x455`, which gamemd's emblem menu
/// hides (`0x0052F05C`): Ares's list shows them, and a client's mission
/// catalog takes their ids.
pub const LOAD_BUTTON: u16 = 0x040E;
pub const CAMPAIGN_LIST: u16 = 0x0455;

/// Slider positions `0..=2` (`TBM_SETRANGE 0x20000`, `0x0052F105`).
pub const DIFFICULTY_MAX: i32 = 2;
/// Difficulty names by slider position (table `0x00822774`).
pub const DIFFICULTY_LABEL_KEYS: [&str; 3] = ["TXT_EASY", "TXT_NORMAL", "TXT_HARD"];
/// Delay before a hovered emblem's voice plays (`0x0052ED9C`).
pub const HOVER_VOICE_DELAY: Duration = Duration::from_millis(500);
/// Emblem animation step (`0x006033F0` for `0x94`'s emblems).
pub const EMBLEM_FRAME_INTERVAL: Duration = Duration::from_millis(100);

/// RT_DIALOG `0x94` right panel: only Back. Load `0x40E` and the campaign list
/// `0x455` stay hidden while `[0x00A8F7AD]` is clear (`0x0052F05C`), which
/// nothing in retail sets; Ares's list shows them ([`ares_list::PAGE`]).
pub const CAMPAIGN_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: CAMPAIGN_DIALOG,
    title_key: "GUI:CampaignMenu",
    stacked: &[],
    back: MenuPageButtonSpec::new(BACK_BUTTON, 253, "GUI:Back", "STT:CampaignButtonBack")
        .returning(-1),
};

/// `0x94`'s nodes: Back, the emblems and the difficulty slider, each with
/// its status help. An emblem takes a press like a button: the proc
/// captures it (`0x0052EEFA`) and a release on it selects its campaign
/// (`0x0052F26B`). The slider is a shell trackbar without the value plaque:
/// the value static `0x670` names the position instead. Ares's list shows
/// Load, the list and the slider instead of the emblems.
pub fn nodes(menu: &CampaignMenu) -> NodeSpec {
    let slider = NodeSpec::new(NodeKind::Trackbar)
        .id(DIFFICULTY_SLIDER.into())
        .tooltip("STT:CampaignSliderDifficulty")
        .with(Prop::Max, Value::Int(DIFFICULTY_MAX))
        .with(Prop::ShowValue, Value::Bool(false));
    if let Some(list) = menu.list() {
        return ares_list::PAGE.nodes().child(list.node()).child(slider);
    }
    // Every emblem static is built; `CampaignLayout::control_rect` gives a
    // window only to the slots `menu` shows. An Ares emblem with an empty
    // tooltip has no status help (0x6041ED falls through to 0x604120's
    // null).
    let emblems = [BOOTCAMP_EMBLEM, ALLIED_EMBLEM, SOVIET_EMBLEM, FOURTH_EMBLEM].map(|id| {
        let node = NodeSpec::new(NodeKind::Button).id(id.into());
        let tooltip = emblem_slot(id)
            .and_then(|slot| menu.campaign(slot))
            .map(|campaign| campaign.tooltip)
            .filter(|key| !key.is_empty());
        match tooltip {
            Some(key) => node.tooltip(key),
            None => node,
        }
    });
    CAMPAIGN_PAGE.nodes().children(emblems).child(slider)
}

/// The campaigns `0x94` offers. Original RA2 has three: Boot Camp, Allied and
/// Soviet (`gamemd.exe 0x0052EFCE..0x0052EFF1` resolves all three select
/// voices). VERA enables Boot Camp only under `-ra2`, since the YR campaign
/// menu has no boot camp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampaignSide {
    Allied,
    Soviet,
    BootCamp,
}

impl CampaignSide {
    /// The two emblems YR shows. Kept as the default so YR behaviour and the
    /// existing diagnostics/tests are unchanged.
    pub const ALL: [CampaignSide; 2] = [CampaignSide::Allied, CampaignSide::Soviet];
    /// All three emblems, including Boot Camp (original RA2 only).
    pub const ALL_RA2: [CampaignSide; 3] = [
        CampaignSide::BootCamp,
        CampaignSide::Allied,
        CampaignSide::Soviet,
    ];

    /// The emblems active for the current launch mode.
    pub fn active() -> &'static [CampaignSide] {
        if crate::util::ra2_launch::enabled() {
            &Self::ALL_RA2
        } else {
            &Self::ALL
        }
    }

    pub fn emblem(self) -> u16 {
        match self {
            CampaignSide::Allied => ALLIED_EMBLEM,
            CampaignSide::Soviet => SOVIET_EMBLEM,
            CampaignSide::BootCamp => BOOTCAMP_EMBLEM,
        }
    }

    pub fn from_emblem(id: u16) -> Option<Self> {
        Self::ALL_RA2.into_iter().find(|side| side.emblem() == id)
    }

    /// The active side whose emblem is slot `slot`'s.
    pub fn in_slot(slot: usize) -> Option<Self> {
        Self::active()
            .iter()
            .copied()
            .find(|side| side.slot() == slot)
    }

    /// `[Battles]` campaign name the proc looks up (`0x00825C68`, `0x00825C6C`).
    pub fn campaign_name(self) -> &'static str {
        match self {
            CampaignSide::Allied => "all1",
            CampaignSide::Soviet => "sov1",
            CampaignSide::BootCamp => "tut1",
        }
    }

    /// Sound the hover schedules (`0x0052EFCE..0x0052EFF1`).
    pub fn voice(self) -> &'static str {
        match self {
            CampaignSide::Allied => "AlliedCampaignSelect",
            CampaignSide::Soviet => "SovietCampaignSelect",
            CampaignSide::BootCamp => "BootCampSelect",
        }
    }

    /// Caption static under the emblem (`0x7A7`, `0x7A8`) and its text, set on
    /// `0x497` (`0x0052F07F..0x0052F0DF`). It is also the emblem's status help.
    pub fn caption_key(self) -> &'static str {
        match self {
            CampaignSide::Allied => "STT:AlliedCampaignIcon",
            CampaignSide::Soviet => "STT:SovietCampaignIcon",
            CampaignSide::BootCamp => "STT:CampaignAnimTutorial",
        }
    }

    /// Its emblem's slot ([`EMBLEMS`]).
    pub fn slot(self) -> usize {
        match self {
            CampaignSide::Allied => 0,
            CampaignSide::Soviet => 1,
            CampaignSide::BootCamp => 2,
        }
    }
}

/// What one emblem starts and shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmblemCampaign<'a> {
    /// The `[Battles]` ID a release on it starts (`0x0046CC90` by name).
    pub battle: &'a str,
    /// The label of the caption under it.
    pub caption: &'a str,
    /// The label of its status help; empty for none.
    pub tooltip: &'a str,
}

/// What `0x94` offers: its emblem slots' campaigns, or Ares's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CampaignMenu {
    /// gamemd's emblems: Allied and Soviet, and original RA2's Boot Camp
    /// ([`CampaignSide::active`]).
    Stock,
    /// Ares's: uimd.ini's campaign buttons and the one each slot shows
    /// (`Interface::Instance.slots`).
    Ares {
        buttons: CampaignButtons,
        slots: [Option<usize>; 4],
    },
    /// Ares's campaign list (`CampaignList=yes`), with no emblem.
    AresList(AresCampaignList),
}

impl CampaignMenu {
    /// Ares's slots (`CampaignMenu_InitializeMoreButtons`, hook 0x52F191,
    /// Ares.dll 100669E0): with a valid fourth campaign each slot shows its
    /// own; otherwise the Allied slot shows the first, the Soviet slot none
    /// and the third and fourth slots the second and third, so three
    /// campaigns stand one above two. A slot whose campaign is not valid
    /// shows none.
    pub fn ares(buttons: CampaignButtons) -> Self {
        let valid = buttons.valid();
        let order = if valid[3] {
            [Some(0), Some(1), Some(2), Some(3)]
        } else {
            [Some(0), None, Some(1), Some(2)]
        };
        let slots = order.map(|campaign| campaign.filter(|&index| valid[index]));
        Self::Ares { buttons, slots }
    }

    /// Ares's campaign list, when the menu is one.
    pub fn list(&self) -> Option<&AresCampaignList> {
        match self {
            Self::AresList(list) => Some(list),
            Self::Stock | Self::Ares { .. } => None,
        }
    }

    /// The Ares button slot `slot` shows; `None` on the other menus.
    pub fn ares_button(&self, slot: usize) -> Option<&CampaignButton> {
        match self {
            Self::Stock | Self::AresList(_) => None,
            Self::Ares { buttons, slots } => buttons.button((*slots.get(slot)?)?),
        }
    }

    /// What the emblem in `slot` starts; `None` where the slot shows none.
    pub fn campaign(&self, slot: usize) -> Option<EmblemCampaign<'_>> {
        match self {
            Self::Stock => CampaignSide::in_slot(slot).map(|side| EmblemCampaign {
                battle: side.campaign_name(),
                caption: side.caption_key(),
                tooltip: side.caption_key(),
            }),
            // 0x52F191 sets the label to the Subline; 0x6041ED shows the
            // ToolTip as status help; 0x52F232 starts the Battle.
            Self::Ares { .. } => self.ares_button(slot).map(|button| EmblemCampaign {
                battle: button.battle(),
                caption: button.subline(),
                tooltip: button.tooltip(),
            }),
            Self::AresList(_) => None,
        }
    }

    /// The sound hovering the emblem in `slot` queues: the stock side's
    /// (`0x0052EFCE..0x0052EFF1`), or the Ares `HoverSound` of the campaign
    /// its Battle names (hook 0x52EE04, Ares.dll 10066DE0, through
    /// `CampaignClass::Find`); none for an unknown campaign or an empty
    /// sound.
    pub fn voice<'a>(
        &'a self,
        slot: usize,
        campaigns: Option<&'a CampaignRegistry>,
    ) -> Option<&'a str> {
        match self {
            Self::Stock => CampaignSide::in_slot(slot).map(CampaignSide::voice),
            Self::Ares { .. } => {
                let campaigns = campaigns?;
                let index = campaigns.find_index(self.campaign(slot)?.battle)?;
                Some(campaigns.get(index)?.hover_sound()).filter(|sound| !sound.is_empty())
            }
            Self::AresList(_) => None,
        }
    }
}

/// Where Ares's `moveToPlace` (`Interface::updateMenu`, Ares.dll 10065F50)
/// puts slot `slot`'s emblem: beside its row neighbour when that slot shows
/// one too, else centred. `None`: the slot shows none, and Ares moves it off
/// the dialog (place 6) and hides its caption.
fn ares_place(slots: &[Option<usize>; 4], slot: usize) -> Option<usize> {
    // (neighbour, side place, centred place) by slot.
    const MOVES: [(usize, usize, usize); 4] = [(1, 2, 0), (0, 3, 0), (3, 4, 1), (2, 5, 1)];
    slots.get(slot)?.as_ref()?;
    let (neighbour, side, centre) = MOVES[slot];
    Some(if slots[neighbour].is_some() {
        side
    } else {
        centre
    })
}

/// Ares's six emblem places and their captions (`Interface::updateMenu`,
/// Ares.dll 10065F50, hook 0x6226EE, after gamemd's wide-screen rects), in
/// dialog client pixels: the Allied emblem's size with four fifths of its
/// width, on the Allied and the Soviet emblem's rows: centred (places 0, 1),
/// left (2, 4) or right (3, 5). `width` mirrors the Allied emblem's left
/// margin on its right. A caption is its place moved down by the emblem's
/// height, 20 high, widened by the centred margin (places 0, 1) or by 15.
fn ares_places(allied: RectPx, soviet_top: i32) -> ([RectPx; 6], [RectPx; 6]) {
    // 3.0 (Ares.dll 10065F50) scales the width by 4 / 5 in integers.
    let (cx, cy) = (allied.w * 4 / 5, allied.h);
    // The second row is the Allied top plus the Soviet emblem's offset.
    let row2 = soviet_top;
    let width = allied.x + allied.x + allied.w;
    let side = (width - 2 * cx) / 3;
    let lefts = [(width - cx) / 2, side, width - side - cx];
    let place = |x, y| RectPx::new(x, y, cx, cy);
    let emblems = [
        place(lefts[0], allied.y),
        place(lefts[0], row2),
        place(lefts[1], allied.y),
        place(lefts[2], allied.y),
        place(lefts[1], row2),
        place(lefts[2], row2),
    ];
    let captions = std::array::from_fn(|index| {
        let emblem = emblems[index];
        let widen = if index < 2 { (width - cx) / 2 } else { 15 };
        RectPx::new(emblem.x - widen, emblem.y + cy, cx + 2 * widen, 20)
    });
    (emblems, captions)
}

/// Dialog `0x94` geometry. The right panel, heading, monitor, status line and
/// Back follow the menu page rules. From 800 pixels wide, the emblems,
/// captions, slider and labels take fixed pixel rectangles
/// (`ShellDialog__GetControlOverrideRect` `0x00608500`, applied by
/// `0x0060AF50` with the half-margins beyond 800x600); narrower screens keep
/// the template rectangles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignLayout {
    pub page: MenuPageLayout,
    /// The right panel with Ares's list's Load ([`ares_list::PAGE`]).
    pub list_page: MenuPageLayout,
    pub allied: RectPx,
    pub soviet: RectPx,
    /// Boot Camp emblem. Only meaningful under `-ra2`; in YR it is a copy of
    /// the Allied rect so code that reads it unconditionally stays safe.
    pub bootcamp: RectPx,
    pub allied_caption: RectPx,
    pub soviet_caption: RectPx,
    pub bootcamp_caption: RectPx,
    pub slider: RectPx,
    pub difficulty_label: RectPx,
    pub difficulty_value: RectPx,
    /// Ares's emblem places ([`ares_places`]); only an Ares menu uses them.
    pub ares_emblems: [RectPx; 6],
    pub ares_captions: [RectPx; 6],
    /// The mapping `fit_window` stretched the authored dialog
    /// with; [`compute_layout`] always reports `RETAIL_SCALE`. Paint and
    /// hit-testing both read their rects through this.
    pub scale: ShellScale,
}

impl CampaignLayout {
    pub fn emblem(&self, side: CampaignSide) -> RectPx {
        match side {
            CampaignSide::Allied => self.allied,
            CampaignSide::Soviet => self.soviet,
            CampaignSide::BootCamp => self.bootcamp,
        }
    }

    pub fn caption(&self, side: CampaignSide) -> RectPx {
        match side {
            CampaignSide::Allied => self.allied_caption,
            CampaignSide::Soviet => self.soviet_caption,
            CampaignSide::BootCamp => self.bootcamp_caption,
        }
    }

    /// VERA: the wide page's one ground behind the slider and its labels.
    pub fn difficulty_ground(&self, menu: &CampaignMenu) -> RectPx {
        let (mut ground, labels) = match menu.list().map(|list| self.list(list)) {
            Some(list) => (list.slider, [list.difficulty_label, list.difficulty_value]),
            None => (self.slider, [self.difficulty_label, self.difficulty_value]),
        };
        for part in labels {
            let right = (ground.x + ground.w).max(part.x + part.w);
            let bottom = (ground.y + ground.h).max(part.y + part.h);
            let (x, y) = (ground.x.min(part.x), ground.y.min(part.y));
            ground = RectPx::new(x, y, right - x, bottom - y);
        }
        let pad = (8.0 * self.scale.factor()).round() as i32;
        let RectPx { x, y, w, h } = ground;
        RectPx::new(x - pad, y - pad, w + 2 * pad, h + 2 * pad)
    }

    /// The window of the emblem in `slot`; `None` where `menu` shows none
    /// there (Boot Camp under YR, which offers only Allied and Soviet).
    pub fn emblem_rect(&self, menu: &CampaignMenu, slot: usize) -> Option<RectPx> {
        match menu {
            CampaignMenu::Stock => CampaignSide::in_slot(slot).map(|side| self.emblem(side)),
            CampaignMenu::Ares { slots, .. } => {
                ares_place(slots, slot).map(|place| self.ares_emblems[place])
            }
            CampaignMenu::AresList(_) => None,
        }
    }

    /// The caption under the emblem in `slot`.
    pub fn caption_rect(&self, menu: &CampaignMenu, slot: usize) -> Option<RectPx> {
        match menu {
            CampaignMenu::Stock => CampaignSide::in_slot(slot).map(|side| self.caption(side)),
            CampaignMenu::Ares { slots, .. } => {
                ares_place(slots, slot).map(|place| self.ares_captions[place])
            }
            CampaignMenu::AresList(_) => None,
        }
    }

    /// The right panel `menu` shows: with Load on Ares's list.
    pub fn page(&self, menu: &CampaignMenu) -> &MenuPageLayout {
        match menu.list() {
            Some(_) => &self.list_page,
            None => &self.page,
        }
    }

    /// Ares's list page on this layout's mapping.
    pub fn list(&self, list: &AresCampaignList) -> ListLayout {
        let mut layout = ListLayout::new(list);
        if self.page.is_wide() {
            layout.move_left(self.page.wide_shift());
        }
        layout.scaled_rects(self.scale)
    }

    /// The difficulty slider's window.
    pub fn slider_rect(&self, menu: &CampaignMenu) -> RectPx {
        match menu.list() {
            Some(list) => self.list(list).slider,
            None => self.slider,
        }
    }

    /// The window of node `id` (see [`nodes`]).
    pub fn control_rect(&self, menu: &CampaignMenu, id: u16) -> Option<RectPx> {
        if let Some(list) = menu.list() {
            let list = self.list(list);
            return list
                .control_rect(id)
                .or_else(|| self.list_page.button_rect(id));
        }
        match emblem_slot(id) {
            Some(slot) => self.emblem_rect(menu, slot),
            None if id == DIFFICULTY_SLIDER => Some(self.slider),
            None => self.page.button_rect(id),
        }
    }
}

/// Shells at least this wide take the fixed control rectangles
/// (`[0x007F5BE4]`).
const OVERRIDE_MIN_WIDTH: u32 = 800;

/// Original RA2 `game.exe` dialog `0x94` has a pixel override installed by
/// `ShellDialog__GetControlOverrideRect` (RA2 `0x001E64A0`), just like YR's
/// `0x00608500`. The RT_DIALOG template only carries the small DLU statics;
/// reading those directly puts the emblems/slider dozens of pixels too high.
/// These are the values RA2 writes at runtime:
///   0x6EA Allied (30,26,570,135), 0x6EB Boot Camp (82,187,468,108),
///   0x6EC Soviet (98,298,444,149), 0x50F slider (177,509,272,21),
///   0x670 difficulty value (309,476,141,20).
/// Captions are not separate overridden statics in RA2; the proc draws them
/// directly under each emblem, so they sit at the emblem's lower edge.
fn compute_ra2_layout(
    page: MenuPageLayout,
    list_page: MenuPageLayout,
    screen_w: u32,
    screen_h: u32,
) -> CampaignLayout {
    let dx = if screen_w < OVERRIDE_MIN_WIDTH {
        0
    } else {
        center_offset(screen_w as i32, 800)
    };
    let dy = if screen_w < OVERRIDE_MIN_WIDTH {
        0
    } else {
        center_offset(screen_h as i32, 600)
    };
    let at = |x: i32, y: i32, w: i32, h: i32| RectPx::new(x + dx, y + dy, w, h);
    let (allied, soviet) = (at(30, 26, 570, 135), at(98, 298, 444, 149));
    let (ares_emblems, ares_captions) = ares_places(allied, soviet.y);
    CampaignLayout {
        page,
        list_page,
        allied,
        bootcamp: at(82, 187, 468, 108),
        soviet,
        allied_caption: at(30, 161, 570, 20),
        bootcamp_caption: at(82, 295, 468, 20),
        soviet_caption: at(98, 447, 444, 20),
        slider: at(177, 509, 272, 21),
        difficulty_label: at(177, 476, 141, 20),
        difficulty_value: at(309, 476, 141, 20),
        ares_emblems,
        ares_captions,
        scale: crate::ui::shell::geom::RETAIL_SCALE,
    }
}

pub fn compute_layout(screen_w: u32, screen_h: u32) -> CampaignLayout {
    let page = menu_page::compute_layout(&CAMPAIGN_PAGE, screen_w, screen_h);
    let list_page = menu_page::compute_layout(&ares_list::PAGE, screen_w, screen_h);
    // Original RA2 installs its own control override rects for dialog 0x94;
    // the YR layout_data table does not describe them. Use the native RA2
    // geometry when launched with -ra2.
    if crate::util::ra2_launch::enabled() {
        return compute_ra2_layout(page, list_page, screen_w, screen_h);
    }
    // : 0x00608564..0x006086CF.
    let section = if screen_w < OVERRIDE_MIN_WIDTH {
        "0x94"
    } else {
        "0x94.Wide"
    };
    let rects = layout_data::place(
        section,
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w as i32,
        screen_h as i32,
    );
    let rect = |id| rects.get(id).unwrap_or_default();
    let (allied, soviet) = (rect(ALLIED_EMBLEM), rect(SOVIET_EMBLEM));
    let (ares_emblems, ares_captions) = ares_places(allied, soviet.y);
    CampaignLayout {
        page,
        list_page,
        allied,
        soviet,
        // YR has no Boot Camp; keep a valid copy so unconditional readers stay
        // safe, but  hides the node from hit-testing.
        bootcamp: rect(ALLIED_EMBLEM),
        allied_caption: rect(0x7A7),
        soviet_caption: rect(0x7A8),
        bootcamp_caption: rect(0x7A7),
        slider: rect(DIFFICULTY_SLIDER),
        difficulty_label: rect(0xFF00),
        difficulty_value: rect(0xFF01),
        ares_emblems,
        ares_captions,
        scale: crate::ui::shell::geom::RETAIL_SCALE,
    }
}

/// VERA's wide page (`[VERA] WideMainMenu=`): the panel as
/// [`menu_page::compute_wide_layout`] docks it, the rest moved to the middle
/// of the space left of it. None in a window no wider than 4:3.
pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<CampaignLayout> {
    let page = menu_page::compute_wide_layout(&CAMPAIGN_PAGE, screen_w, screen_h)?;
    let list_page = menu_page::compute_wide_layout(&ares_list::PAGE, screen_w, screen_h)?;
    let authored = compute_layout(800, 600);
    let placed = |rect| page.wide_content(rect);
    Some(CampaignLayout {
        allied: placed(authored.allied),
        soviet: placed(authored.soviet),
        bootcamp: placed(authored.bootcamp),
        allied_caption: placed(authored.allied_caption),
        soviet_caption: placed(authored.soviet_caption),
        bootcamp_caption: placed(authored.bootcamp_caption),
        slider: placed(authored.slider),
        difficulty_label: placed(authored.difficulty_label),
        difficulty_value: placed(authored.difficulty_value),
        ares_emblems: authored.ares_emblems.map(placed),
        ares_captions: authored.ares_captions.map(placed),
        scale: page.scale,
        page,
        list_page,
    })
}

vera20k_gui::scaled_rects!(CampaignLayout {
    [scale]
    page, list_page, allied, soviet, bootcamp, allied_caption, soviet_caption,
    bootcamp_caption, slider, difficulty_label, difficulty_value, ares_emblems, ares_captions
});

/// One emblem static's kind-4 animation (`+0x98` frame, `+0xA8` running).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EmblemAnimation {
    /// Frame the next paint draws (`+0x98`).
    next_frame: usize,
    /// Frame on screen: the last one painted.
    shown_frame: usize,
    /// Timer running, with the next step due at this time.
    next_step_at: Option<Instant>,
}

impl EmblemAnimation {
    pub fn shown_frame(&self) -> usize {
        self.shown_frame
    }

    pub fn running(&self) -> bool {
        self.next_step_at.is_some()
    }

    /// `0x4D5` with frame 0 then `0x4D4`: reset, repaint, stop.
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// `0x4D3`: start the timer unless it already runs (`0x00615E40`).
    fn start(&mut self, now: Instant) {
        if self.next_step_at.is_none() {
            self.next_step_at = Some(now + EMBLEM_FRAME_INTERVAL);
        }
    }

    /// One due `WM_TIMER` paints the next frame and advances the counter
    /// (`0x006159FC`); missed periods coalesce into that one message. When
    /// the counter wraps to 0 the static reports `0x4D8` with frame 0 and the
    /// dialog stops it (`0x4D4`), leaving the last painted frame on screen
    /// until the static repaints.
    fn advance(&mut self, now: Instant, frame_count: usize) {
        let Some(due) = self.next_step_at else {
            return;
        };
        if now < due || frame_count == 0 {
            return;
        }
        self.shown_frame = self.next_frame;
        self.next_frame = (self.next_frame + 1) % frame_count;
        if self.next_frame == 0 {
            self.next_step_at = None;
            return;
        }
        let mut next = due + EMBLEM_FRAME_INTERVAL;
        while next <= now {
            next += EMBLEM_FRAME_INTERVAL;
        }
        self.next_step_at = Some(next);
    }
}

/// One `0x94` instance: what its emblems offer, the emblem under the cursor
/// (`[0x00A8F7A8]`), the pending hover voice (`[0x00825C20]` with its due
/// time `[0x00A8F7A0]`), the emblem animations and the slider position its
/// `WM_HSCROLL` names. Emblems are named by slot ([`EMBLEMS`]). The press
/// capture (`[0x00A8F7B0]`), the slider's hold and the list's selection are
/// the gui nodes'.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignShellState {
    menu: CampaignMenu,
    hovered: Option<usize>,
    pending_voice: Option<(usize, Instant)>,
    emblems: [EmblemAnimation; 4],
    /// Slider position `0..=DIFFICULTY_MAX`.
    difficulty: i32,
    /// The registry index of the campaign Ares's list last selected
    /// (`CampaignExt::lastSelectedCampaign`, which `updateMenu` clears).
    listed: Option<usize>,
}

impl CampaignShellState {
    /// `0x497`: the slider starts at OptionsClass `Difficulty` (0..=4, the
    /// trackbar clamps it into its range) and both emblems at frame 0. The
    /// posted range change already sends `WM_HSCROLL`, so the value static
    /// names the position from the first paint.
    pub fn open(options_difficulty: i32, menu: CampaignMenu) -> Self {
        Self {
            menu,
            hovered: None,
            pending_voice: None,
            emblems: [EmblemAnimation::default(); 4],
            difficulty: options_difficulty.clamp(0, DIFFICULTY_MAX),
            listed: None,
        }
    }

    /// What the emblems offer.
    pub fn menu(&self) -> &CampaignMenu {
        &self.menu
    }

    /// Ares's list selected row `row` (`LBN_SELCHANGE`, hook 0x52EC18): a
    /// campaign other than the last selected becomes it, and its summary
    /// shows. Returns that campaign, whose `HoverSound` plays.
    pub fn list_selected(&mut self, row: usize) -> Option<usize> {
        let campaign = self.menu.list()?.campaign(row)?;
        if self.listed == Some(campaign) {
            return None;
        }
        self.listed = Some(campaign);
        Some(campaign)
    }

    /// The campaign Ares's list last selected, whose summary shows.
    pub fn listed(&self) -> Option<usize> {
        self.listed
    }

    /// The control the dialog runtime-disables: Ares's Load until the list
    /// has a selection (hooks 0x52F00B and 0x52EC18).
    pub fn enabled(&self) -> Option<(u16, bool)> {
        self.menu
            .list()
            .map(|_| (LOAD_BUTTON, self.listed.is_some()))
    }

    /// Slider position `0..=DIFFICULTY_MAX` (`TBM_GETPOS`).
    pub fn difficulty(&self) -> i32 {
        self.difficulty
    }

    /// The difficulty name the value static `0x670` shows.
    pub fn difficulty_label_key(&self) -> &'static str {
        DIFFICULTY_LABEL_KEYS[self.difficulty as usize]
    }

    /// The slot of the emblem under the cursor.
    pub fn hovered(&self) -> Option<usize> {
        self.hovered
    }

    /// The animation of the emblem in `slot` (below 4).
    pub fn emblem(&self, slot: usize) -> &EmblemAnimation {
        &self.emblems[slot]
    }

    fn emblem_mut(&mut self, slot: usize) -> &mut EmblemAnimation {
        &mut self.emblems[slot]
    }

    /// `WM_NCHITTEST` (`0x0052ED60`), which the host sends only while no
    /// press holds the mouse. `ChildWindowFromPointEx` returns the dialog
    /// itself over its background, so what matters is the emblem under the
    /// cursor, if any. A change of target stops the old emblem (`0x4D5`
    /// frame 0, `0x4D4`) and forgets the queued voice; a newly hovered emblem
    /// animates (`0x4D3`) and queues its voice 500 ms out.
    pub fn pointer_moved(&mut self, emblem_under: Option<usize>, now: Instant) {
        if emblem_under == self.hovered {
            return;
        }
        if let Some(old) = self.hovered.take() {
            self.emblem_mut(old).reset();
        }
        self.pending_voice = None;
        if let Some(slot) = emblem_under {
            self.pending_voice = Some((slot, now + HOVER_VOICE_DELAY));
            self.emblem_mut(slot).start(now);
            self.hovered = Some(slot);
        }
    }

    /// Released on the pressed emblem (`0x0052F26B`): the proc selects its
    /// campaign and stops the hovered emblem, which stays hovered
    /// (`0x0052F276..0x0052F2A3`).
    pub fn select(&mut self) {
        if let Some(hovered) = self.hovered {
            self.emblem_mut(hovered).reset();
        }
    }

    /// Any other `WM_LBUTTONUP` reaching the dialog (`0x0052F1CF`): with an
    /// emblem's capture, or over the background or an emblem. Releasing on
    /// an emblem stops the hovered one and restarts the one under the cursor
    /// from frame 0 (`0x0052F34C..0x0052F38D`); anywhere else stops and
    /// clears the hover (`0x0052F31F`, `0x0052F395`). The queued voice is
    /// kept.
    pub fn pointer_up(&mut self, emblem_under: Option<usize>, now: Instant) {
        match emblem_under {
            Some(slot) => {
                if let Some(old) = self.hovered.take() {
                    self.emblem_mut(old).reset();
                }
                self.emblem_mut(slot).reset();
                self.emblem_mut(slot).start(now);
                self.hovered = Some(slot);
            }
            None => {
                if let Some(old) = self.hovered.take() {
                    self.emblem_mut(old).reset();
                }
            }
        }
    }

    /// The voice to play at once on a selection: the pending hover voice, if
    /// any (`0x0052F333`).
    pub fn take_selection_voice(&mut self) -> Option<usize> {
        self.pending_voice.take().map(|(slot, _)| slot)
    }

    /// The state loop's hover voice (`0x0052DFAF`): once due, play it once.
    pub fn take_due_voice(&mut self, now: Instant) -> Option<usize> {
        let (slot, due) = self.pending_voice?;
        // 0x0052DFAF plays it only once the time is past the due time.
        if now <= due {
            return None;
        }
        self.pending_voice = None;
        Some(slot)
    }

    /// Step the running emblem animations, `frame_counts` by slot; the
    /// hovered emblem's wrap stops it. Every slot's static animates (Ares
    /// hook 0x60357E gives the third and fourth the 100 ms timer too).
    /// Returns whether any frame changed.
    pub fn advance_emblems(&mut self, now: Instant, frame_counts: [usize; 4]) -> bool {
        let mut changed = false;
        for (emblem, frames) in self.emblems.iter_mut().zip(frame_counts) {
            let before = emblem.shown_frame;
            let running = emblem.running();
            emblem.advance(now, frames);
            changed |= running && emblem.shown_frame != before;
        }
        changed
    }

    /// The next time something on the dialog changes without input.
    pub fn next_deadline(&self) -> Option<Instant> {
        let voice = self.pending_voice.map(|(_, due)| due);
        let emblems = self.emblems.iter().filter_map(|emblem| emblem.next_step_at);
        voice.into_iter().chain(emblems).min()
    }

    /// A position change sends `WM_HSCROLL` (`0x0061E672..0x0061E6AF`), whose
    /// handler (`0x0052EC59`) names the new position. Returns whether it
    /// changed.
    pub fn set_difficulty(&mut self, position: i32) -> bool {
        let position = position.clamp(0, DIFFICULTY_MAX);
        let changed = position != self.difficulty;
        self.difficulty = position;
        changed
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::rules::ares_ui_settings::CampaignMenuSettings;

    fn t0() -> Instant {
        Instant::now()
    }

    fn open() -> CampaignShellState {
        CampaignShellState::open(1, CampaignMenu::Stock)
    }

    const ALLIED: usize = 0;
    const SOVIET: usize = 1;

    #[test]
    fn wide_screens_take_the_fixed_control_rects_centred() {
        let layout = compute_layout(800, 600);
        assert_eq!(layout.allied, RectPx::new(141, 58, 348, 136));
        assert_eq!(layout.slider, RectPx::new(177, 265, 272, 22));
        assert_eq!(layout.difficulty_value, RectPx::new(309, 291, 141, 20));
        let wide = compute_layout(1024, 768);
        assert_eq!(wide.soviet, RectPx::new(141 + 112, 364 + 84, 348, 136));
        let small = compute_layout(640, 480);
        assert_eq!(
            small.slider,
            crate::ui::shell::geom::dlu_rect(137, 140, 140, 14)
        );
    }

    #[test]
    fn layout_puts_back_on_the_last_row() {
        let layout = compute_layout(800, 600);
        assert_eq!(
            layout.page.button_rect(BACK_BUTTON),
            Some(RectPx::new(644, 535, 156, 42))
        );
        assert!(
            layout.page.buttons.len() == 1,
            "only Back is on the right panel"
        );
    }

    #[test]
    fn slider_starts_at_the_options_difficulty_clamped_to_its_range() {
        let open = |difficulty| CampaignShellState::open(difficulty, CampaignMenu::Stock);
        assert_eq!(open(1).difficulty(), 1);
        assert_eq!(open(4).difficulty(), 2);
        assert_eq!(open(-3).difficulty(), 0);
        assert_eq!(open(1).difficulty_label_key(), "TXT_NORMAL");
    }

    /// The page's nodes on a stretched 1600x1200 window, the slider at 1.
    fn page() -> (vera20k_gui::Gui, CampaignLayout) {
        use crate::ui::shell::page as shell_page;
        let scale = crate::ui::shell::geom::shell_scale(1600, 1200);
        let layout = crate::ui::shell::geom::fit_window(1600, 1200, compute_layout);
        let mut gui = vera20k_gui::Gui::new(16);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        let dialog = gui
            .push_dialog(root, vera20k_gui::DialogKind::Page)
            .unwrap();
        gui.set_dialog_scale(dialog, scale);
        shell_page::ensure_built(&mut gui, root, || nodes(&CampaignMenu::Stock));
        shell_page::sync_rects(&mut gui, root, |id| {
            layout.control_rect(&CampaignMenu::Stock, id)
        });
        shell_page::set(&mut gui, root, DIFFICULTY_SLIDER, Prop::Pos, Value::Int(1));
        (gui, layout)
    }

    fn click(gui: &mut vera20k_gui::Gui, (x, y): (i32, i32), up: Option<(i32, i32)>) {
        use vera20k_gui::{InputEvent, MouseButton::Left};
        gui.input(InputEvent::PointerMove { x, y }, 0);
        gui.input(InputEvent::PointerDown { x, y, button: Left }, 0);
        let (x, y) = up.unwrap_or((x, y));
        gui.input(InputEvent::PointerMove { x, y }, 0);
        gui.input(InputEvent::PointerUp { x, y, button: Left }, 0);
    }

    fn events(gui: &mut vera20k_gui::Gui) -> Vec<crate::ui::shell::page::PageEvent> {
        let events = gui.drain_events();
        crate::ui::shell::page::page_events(gui, events)
    }

    #[test]
    fn an_emblem_selects_on_a_release_over_its_own_press() {
        use crate::ui::shell::page::{PageCue, PageEvent};
        let (mut gui, layout) = page();
        let centre = |r: RectPx| (r.x + r.w / 2, r.y + r.h / 2);
        click(&mut gui, centre(layout.soviet), None);
        assert_eq!(
            events(&mut gui),
            [
                PageEvent::Cue(PageCue::Button),
                PageEvent::Activated(SOVIET_EMBLEM)
            ]
        );
        click(&mut gui, centre(layout.allied), Some(centre(layout.soviet)));
        assert_eq!(events(&mut gui), [PageEvent::Cue(PageCue::Button)]);
    }

    #[test]
    fn a_stretched_slider_presses_and_drags_on_its_authored_track() {
        use crate::ui::shell::page::PageEvent;
        // The 272x22 slider at 177,265 doubled. Authored, its thumbs sit at
        // x 1, 130 and 260 (executed 178/307/437 on screen) and a press
        // jumps to 0 below x 94; only the strip above y 4 takes a press.
        let (mut gui, _) = page();
        let at = |x: i32, y: i32| (2 * (177 + x), 2 * (265 + y));
        click(&mut gui, at(40, 3), None);
        let slid = |value, final_| PageEvent::Slid {
            id: DIFFICULTY_SLIDER,
            value,
            final_,
        };
        assert_eq!(
            events(&mut gui),
            [slid(1, true)],
            "above the admitted strip"
        );
        click(&mut gui, at(40, 10), Some(at(200, 10)));
        assert_eq!(
            events(&mut gui),
            [slid(0, false), slid(0, true)],
            "a rail press does not drag"
        );
        click(&mut gui, at(5, 10), Some(at(200, 10)));
        assert_eq!(events(&mut gui), [slid(2, false), slid(2, true)]);
    }

    #[test]
    fn hovering_an_emblem_queues_its_voice_after_half_a_second() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        assert_eq!(state.hovered(), Some(ALLIED));
        assert_eq!(
            state.take_due_voice(start + Duration::from_millis(500)),
            None
        );
        assert_eq!(
            state.take_due_voice(start + Duration::from_millis(501)),
            Some(ALLIED)
        );
        assert_eq!(
            state.take_due_voice(start + Duration::from_secs(2)),
            None,
            "plays once"
        );
    }

    #[test]
    fn leaving_the_emblem_before_the_delay_cancels_the_voice() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        // Another child or the dialog background: stop and forget.
        state.pointer_moved(None, start + Duration::from_millis(200));
        assert_eq!(state.hovered(), None);
        assert_eq!(state.take_due_voice(start + Duration::from_secs(1)), None);
        assert!(!state.emblem(ALLIED).running());
    }

    #[test]
    fn a_hovered_emblem_plays_once_at_100_ms_a_frame_and_keeps_its_last_frame() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        let frames = [4; 4];
        assert!(!state.advance_emblems(start + Duration::from_millis(99), frames));
        assert_eq!(state.emblem(ALLIED).shown_frame(), 0);
        for (ms, frame) in [(100, 0), (200, 1), (300, 2), (400, 3)] {
            state.advance_emblems(start + Duration::from_millis(ms), frames);
            assert_eq!(state.emblem(ALLIED).shown_frame(), frame, "at {ms} ms");
        }
        assert!(!state.emblem(ALLIED).running(), "the wrap stops it");
        state.advance_emblems(start + Duration::from_secs(5), frames);
        assert_eq!(state.emblem(ALLIED).shown_frame(), 3);
        // Leaving resets it to frame 0 (0x4D5).
        state.pointer_moved(None, start + Duration::from_secs(6));
        assert_eq!(state.emblem(ALLIED).shown_frame(), 0);
    }

    #[test]
    fn a_release_on_another_emblem_moves_the_highlight_there() {
        let start = t0();
        let mut state = open();
        state.pointer_up(Some(SOVIET), start);
        assert_eq!(state.hovered(), Some(SOVIET));
        assert!(state.emblem(SOVIET).running());
    }

    #[test]
    fn a_selection_keeps_the_emblem_hovered_so_moving_on_it_queues_no_voice() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        state.advance_emblems(start + Duration::from_millis(100), [5; 4]);
        let at = start + Duration::from_millis(150);
        state.select();
        assert_eq!(state.take_selection_voice(), Some(ALLIED));
        assert_eq!(state.hovered(), Some(ALLIED));
        assert_eq!(state.emblem(ALLIED).shown_frame(), 0);
        assert!(!state.emblem(ALLIED).running());
        state.pointer_moved(Some(ALLIED), at);
        assert_eq!(state.take_due_voice(at + Duration::from_secs(1)), None);
        assert!(!state.emblem(ALLIED).running());
    }

    #[test]
    fn an_uncaptured_release_on_the_hovered_emblem_restarts_it() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(SOVIET), start);
        for ms in [100, 200] {
            state.advance_emblems(start + Duration::from_millis(ms), [5; 4]);
        }
        assert_eq!(state.emblem(SOVIET).shown_frame(), 1);
        let at = start + Duration::from_millis(250);
        state.pointer_up(Some(SOVIET), at);
        assert_eq!(state.emblem(SOVIET).shown_frame(), 0);
        state.advance_emblems(at + Duration::from_millis(100), [5; 4]);
        assert_eq!(state.emblem(SOVIET).shown_frame(), 0);
        assert!(
            state
                .take_due_voice(start + Duration::from_millis(501))
                .is_some(),
            "the queued voice survives the release"
        );
    }

    #[test]
    fn a_stalled_timer_paints_one_step() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        state.advance_emblems(start + Duration::from_millis(450), [5; 4]);
        assert_eq!(state.emblem(ALLIED).shown_frame(), 0);
        assert_eq!(
            state.next_deadline(),
            Some(start + Duration::from_millis(500))
        );
    }

    #[test]
    fn ares_three_campaigns_stand_one_above_two() {
        let uimd = b"[UISettings]\nCampaign3=YURI1\nCampaign3.Image=FSYLG.SHP\n";
        let settings = CampaignMenuSettings::from_uimd_bytes(Some(uimd), |_| true);
        let menu = CampaignMenu::ares(settings.buttons);
        let battles: Vec<_> = (0..4)
            .map(|slot| menu.campaign(slot).map(|campaign| campaign.battle))
            .collect();
        assert_eq!(battles, [Some("ALL1"), None, Some("SOV1"), Some("YURI1")]);
        // Ares.dll 10065F50 on the 800x600 rects: Allied (141,58,348,136)
        // gives 278x136 places at x 176, 24 and 328; Soviet's row is at 364.
        let layout = compute_layout(800, 600);
        let emblems: Vec<_> = (0..4).map(|slot| layout.emblem_rect(&menu, slot)).collect();
        let place = |x, y| Some(RectPx::new(x, y, 278, 136));
        assert_eq!(
            emblems,
            [place(176, 58), None, place(24, 364), place(328, 364)]
        );
        assert_eq!(
            layout.caption_rect(&menu, 0),
            Some(RectPx::new(0, 194, 630, 20))
        );
        assert_eq!(
            layout.caption_rect(&menu, 3),
            Some(RectPx::new(313, 500, 308, 20))
        );
        assert_eq!(layout.control_rect(&menu, SOVIET_EMBLEM), None);
        assert_eq!(layout.control_rect(&menu, FOURTH_EMBLEM), place(328, 364));
    }

    #[test]
    fn ares_lists_the_visible_campaigns_and_enables_play_on_a_new_selection() {
        use crate::rules::ini_parser::IniFile;
        let mut campaigns = CampaignRegistry::default();
        let battles = "[Battles]\n1=ALL1\n2=SOV1\n3=TEST1\n4=YURI1\n\
                       [ALL1]\nCD=1\n[SOV1]\nCD=1\n[TEST1]\nDebugOnly=yes\n[YURI1]\nCD=1\n";
        let movies = crate::rules::movies::MovieRegistry::default();
        campaigns.apply_ini(&IniFile::from_str(battles), &movies);
        let uimd = b"[UISettings]\nCampaignList=yes\nCampaignListSize=2\n";
        let settings = CampaignMenuSettings::from_uimd_bytes(Some(uimd), |_| true).list;
        let list = AresCampaignList::new(settings, Some(&campaigns));
        assert_eq!(list.campaigns(), [0, 1, 3], "TEST1 is DebugOnly");
        let menu = CampaignMenu::AresList(list);

        // updateMenu at 800x600: three rows (the least) that hold every
        // campaign, so the list gives the scrollbar 2 pixels.
        let layout = compute_layout(800, 600);
        let list = layout.list(menu.list().unwrap());
        assert_eq!(list.list, RectPx::new(126, 70, 377, 59));
        assert_eq!(list.slider, RectPx::new(180, 158, 272, 22));
        assert_eq!(list.difficulty_value, RectPx::new(316, 184, 136, 20));
        assert_eq!(list.summary, Some(RectPx::new(126, 223, 379, 120)));
        assert_eq!(layout.control_rect(&menu, ALLIED_EMBLEM), None);
        assert!(layout.control_rect(&menu, LOAD_BUTTON).is_some());

        let mut state = CampaignShellState::open(1, menu);
        assert_eq!(state.enabled(), Some((LOAD_BUTTON, false)));
        assert_eq!(state.list_selected(2), Some(3), "YURI1's sound plays");
        assert_eq!(state.enabled(), Some((LOAD_BUTTON, true)));
        assert_eq!(state.list_selected(2), None, "the same campaign is quiet");
        assert_eq!(state.list_selected(0), Some(0));
        assert_eq!(state.listed(), Some(0));
    }

    /// The wide page docks the panel and keeps the rest, at its size, in the
    /// middle of the space beside it, with a ground clear of the emblems.
    #[test]
    fn the_wide_page_centres_its_emblems_beside_the_docked_panel() {
        use crate::rules::ini_parser::IniFile;
        let stock = CampaignMenu::Stock;
        let uimd = b"[UISettings]\nCampaign3=YURI1\nCampaign3.Image=FSYLG.SHP\n";
        let settings = CampaignMenuSettings::from_uimd_bytes(Some(uimd), |_| true);
        let ares = CampaignMenu::ares(settings.buttons);
        let mut campaigns = CampaignRegistry::default();
        let battles = "[Battles]\n1=ALL1\n[ALL1]\nCD=1\n";
        let movies = crate::rules::movies::MovieRegistry::default();
        campaigns.apply_ini(&IniFile::from_str(battles), &movies);
        let uimd = b"[UISettings]\nCampaignList=yes\n";
        let settings = CampaignMenuSettings::from_uimd_bytes(Some(uimd), |_| true).list;
        let listed = CampaignMenu::AresList(AresCampaignList::new(settings, Some(&campaigns)));
        let apart = |a: RectPx, b: RectPx| a.y + a.h <= b.y || b.y + b.h <= a.y;
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = compute_wide_layout(w, h).unwrap();
            let page = crate::ui::shell::geom::fit_window(w, h, compute_layout);
            assert!(wide.page.is_wide(), "{w}x{h}");
            assert!(!page.page.is_wide(), "{w}x{h}");
            assert_eq!(wide.scale, wide.page.scale, "{w}x{h}");
            let panel_x = wide.page.right_panel.top.x;
            let step = wide.scale.factor().ceil() as i32 + 1;
            for (placed, centred) in [
                (wide.allied, page.allied),
                (wide.soviet, page.soviet),
                (wide.allied_caption, page.allied_caption),
                (wide.soviet_caption, page.soviet_caption),
                (wide.slider, page.slider),
                (wide.difficulty_label, page.difficulty_label),
                (wide.difficulty_value, page.difficulty_value),
            ] {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                assert!(placed.x + placed.w < panel_x, "{w}x{h}");
            }
            // The slider's art is made for its authored size.
            let slider = wide.scale.base_rect(wide.slider);
            let authored = compute_layout(800, 600).slider;
            assert_eq!((slider.w, slider.h), (authored.w, authored.h), "{w}x{h}");

            let ground = wide.difficulty_ground(&stock);
            for part in [wide.slider, wide.difficulty_label, wide.difficulty_value] {
                assert!(ground.contains(part.x, part.y), "{w}x{h}");
                assert!(ground.contains(part.x + part.w - 1, part.y + part.h - 1));
            }
            for part in [wide.allied, wide.allied_caption, wide.soviet] {
                assert!(apart(ground, part), "{w}x{h}");
            }
            // Pressing reads the rects the page paints.
            assert_eq!(wide.control_rect(&stock, ALLIED_EMBLEM), Some(wide.allied));
            assert_eq!(wide.control_rect(&stock, DIFFICULTY_SLIDER), Some(wide.slider));
            assert_eq!(
                wide.control_rect(&stock, BACK_BUTTON),
                wide.page.button_rect(BACK_BUTTON)
            );

            // Ares's buttons and its list move the same way, and the list's
            // Load stays with the panel.
            let beside = |placed: RectPx, centred: RectPx| {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                assert!(placed.x >= 0 && placed.x + placed.w <= panel_x, "{w}x{h}");
            };
            for slot in (0..4).filter(|&slot| ares.campaign(slot).is_some()) {
                let emblem = |layout: &CampaignLayout| layout.emblem_rect(&ares, slot);
                beside(emblem(&wide).unwrap(), emblem(&page).unwrap());
            }
            for id in [CAMPAIGN_LIST, DIFFICULTY_SLIDER] {
                let control = |layout: &CampaignLayout| layout.control_rect(&listed, id);
                beside(control(&wide).unwrap(), control(&page).unwrap());
            }
            let (list, centred) = (listed.list().unwrap(), listed.list().unwrap());
            let (list, centred) = (wide.list(list), page.list(centred));
            beside(list.summary.unwrap(), centred.summary.unwrap());
            let ground = wide.difficulty_ground(&listed);
            assert!(ground.contains(list.slider.x, list.slider.y), "{w}x{h}");
            assert!(apart(ground, list.list), "{w}x{h}");
            assert!(wide.page(&listed).is_wide(), "{w}x{h}");
            let load = wide.control_rect(&listed, LOAD_BUTTON).unwrap();
            assert!(load.x >= panel_x, "{w}x{h}");
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(compute_wide_layout(w, h).is_none(), "{w}x{h}");
        }
    }
}
