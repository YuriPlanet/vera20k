//! Dialog 0x102 shell layout recovered from gamemd.exe.

pub use crate::ui::shell::geom::{RectPx, RightPanelRects};
use crate::ui::shell::geom::{
    ScaledRects, ShellScale, child_window, dialog_origin, dlu_rect, right_panel_rects,
};
use crate::ui::shell::layout_data;
use vera20k_gui::scaled_rects;
use vera20k_gui::shell::list::ListMetrics;

pub const SHELL_BASE_W: i32 = 800;
pub const SHELL_BASE_H: i32 = 600;
pub const RIGHT_PANEL_WIDTH: i32 = crate::ui::shell::geom::RIGHT_PANEL_WIDTH;
pub const SDBTNBKGD_H: i32 = crate::ui::shell::geom::RIGHT_PANEL_TILE_H;
pub const CHECKBOX_ICON_W: i32 = 18;
pub const CHECKBOX_ICON_H: i32 = 18;
pub const CHECKBOX_TEXT_LEFT_OFFSET: i32 = 26;
pub const SKIRMISH_ROW_COUNT: usize = 8;
/// VERA: the most player rows the page shows at once. On a map with more
/// than eight starts the retail eight grow into the room under the options
/// ([`SkirmishShellLayout::shown_rows`]); the rest scroll.
pub const SKIRMISH_LONG_ROW_COUNT: usize = 13;

/// VERA: the player rows the page shows for a map admitting `rows`: the
/// retail eight up to eight starts, then one per start up to
/// [`SKIRMISH_LONG_ROW_COUNT`].
pub fn shown_player_rows(rows: usize) -> usize {
    rows.clamp(SKIRMISH_ROW_COUNT, SKIRMISH_LONG_ROW_COUNT)
}

/// The `0x102` template's player rows start at y 36 DLU, 16 DLU apart; the
/// rows VERA adds past the eighth keep the pitch.
const ROW_TOP_DLU: i32 = 36;
const ROW_PITCH_DLU: i32 = 16;
/// VERA: the row-number column sits in the page's blank left margin, before
/// the name box (38 DLU, the `0x6A0` template) and the Players heading
/// (39 DLU, `0x7500`), so it never covers retail art.
const ROW_NUMBER_X_DLU: i32 = 4;
const ROW_NUMBER_W_DLU: i32 = 30;
const ROW_NUMBER_H_DLU: i32 = 13;

/// One control column of the player rows from row `first` on: the template
/// rect of row `first + index` for each index.
fn row_column<const N: usize>(first: usize, x: i32, w: i32, h: i32) -> [RectPx; N] {
    std::array::from_fn(|index| {
        dlu_rect(
            x,
            ROW_TOP_DLU + ROW_PITCH_DLU * (first + index) as i32,
            w,
            h,
        )
    })
}
pub use vera20k_gui::shell::combobox::{
    COMBO_ARROW_RESERVE_W, COMBO_DROPDOWN_ROW_H, COMBO_FACE_H, combo_arrow_hit_rect,
    combo_face_rect,
};
pub const COMBO_ARROW_X_FROM_RIGHT: i32 = 19;
pub const COMBO_ARROW_Y: i32 = 1;
pub const COMBO_TEXT_LEFT_INSET: i32 = 2;
pub const COMBO_SWATCH_INSET: i32 = 2;

/// Visible row `visible_row` of an open combo dropdown, on the one row grid the
/// item text, the highlight, the colour swatches and both pointer hit tests
/// share: [`ListMetrics::combo`]'s row height steps from the content top.
pub fn combo_dropdown_row_rect(content: RectPx, scale: ShellScale, visible_row: usize) -> RectPx {
    let row_h = ListMetrics::combo(scale).row_h;
    RectPx::new(
        content.x,
        content.y + visible_row as i32 * row_h,
        content.w,
        row_h,
    )
}
/// A framed edit's text field in its rect (base px, a `TextInset`): the
/// two-pixel bevel's client one pixel in, the text two more from its left
/// (`0x102`'s name box `0x6A0`, the saved-file description `0x526`).
pub const FRAMED_EDIT_TEXT_INSET: RectPx = RectPx::new(3, 1, 1, 1);

// Random-map setup dialog 0x105. Same 533x369-DLU frame, font and background as
// choose-map. Its right-column controls sit 2-3 DLU left of choose-map's in the
// resource (and the preview 2 DLU right), but every right-column rule here is
// panel-anchored and discards the source x, so those differences do not reach
// the output. The left column is plain dlu_rect, where x and y both matter.
const SETUP_LABEL_X: i32 = 74;
const SETUP_LABEL_W: i32 = 93;
const SETUP_CONTROL_X: i32 = 179;
const SETUP_CONTROL_W: i32 = 150;
const SETUP_TRACKBAR_H: i32 = 13;
/// Rows map type, time, theater, size, resources, players: the control's top,
/// the label's top and height, and the control's height. The 14-DLU labels
/// sit one DLU above their control; the time combo's dropdown is two DLU
/// shorter than the others, and players is a trackbar.
const SETUP_ROWS: [(i32, i32, i32, i32); 6] = [
    (41, 40, 14, 103),
    (65, 64, 14, 101),
    (90, 90, 12, 103),
    (114, 114, 12, 103),
    (138, 138, 12, 103),
    (163, 162, 14, SETUP_TRACKBAR_H),
];
/// VERA: the Advanced view's seven sliders, at the option rows' 24-unit pitch
/// from the first row; the last ends above the progress widgets (217).
const SETUP_ADVANCED_ROW_Y: [i32; 7] = [41, 65, 90, 114, 138, 163, 187];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishCheckboxId {
    ShortGame0x54e,
    McvRepacks0x693,
    CratesAppear0x696,
    SuperWeapons0x69a,
    BuildOffAlly0x69d,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishTrackbarId {
    GameSpeed0x529,
    Credits0x511,
    UnitCount0x50c,
}

/// `0x102`'s statics in [`SkirmishShellLayout::statics`]: the heading, the
/// game type and map name (as `0x102` numbers them), and VERA's ids for the
/// player columns' and the sliders' headings (Players, Side, Color, Start,
/// Team, then Game Speed, Credits, Unit Count).
pub const TITLE_STATIC: u16 = 0x694;
pub const GAME_TYPE_STATIC: u16 = 0x6EC;
pub const MAP_LABEL_STATIC: u16 = 0x5A8;
pub const HEADINGS: u16 = 0x7500;
/// VERA's Quick Team Setup, Bulk Seat Actions, and Play Profile switcher lists
/// under the options ([`place_menus`]); gamemd's `0x102` has none of these.
pub const TEAM_MENU: u16 = 0x7105;
pub const SEAT_MENU: u16 = 0x7106;
/// VERA's Switch Layout, the tile under Setups, on the wide pages alone.
pub const LAYOUT_SWITCH: u16 = 0x7107;
/// VERA's Play Profile quick switcher under Quick Team Setup / Bulk Seat Actions.
pub const PROFILE_MENU: u16 = 0x7108;
/// VERA's Co-pilot module switcher beside the Play Profile switcher.
pub const COPILOT_MENU: u16 = 0x7109;
/// The options under the player rows, which a longer list moves down: the
/// option boxes, the sliders and the sliders' headings, and VERA's menus.
const OPTIONS: [u16; 15] = [
    0x54E,
    0x693,
    0x696,
    0x69A,
    0x69D,
    0x529,
    0x511,
    0x50C,
    0x7505,
    0x7506,
    0x7507,
    TEAM_MENU,
    SEAT_MENU,
    PROFILE_MENU,
    COPILOT_MENU,
];

/// VERA's menus under the options: their top, in DLU, the options' next line
/// past Build Off Ally (227 DLU), the second row's pitch in 800x600 pixels
/// (keeps `PROFILE_MENU` clear of the status line even on 13-row maps), and
/// each one's width in pixels, one the shell has face art for (`combo_face_207`).
const MENU_TOP_DLU: i32 = 242;
const PROFILE_MENU_DY: i32 = 28;
const MENU_W: i32 = 207;

/// Quick Team Setup and Bulk Seat Actions on the options' next line, one
/// under each of their columns: Quick Team Setup under Short Game's, Bulk
/// Seat Actions under Build Off Ally's, the Play Profile switcher directly
/// underneath Quick Team Setup, and the Co-pilot switcher directly underneath
/// Bulk Seat Actions.
fn place_menus(statics: &mut crate::ui::shell::layout::RectTable) {
    let top = dlu_rect(0, MENU_TOP_DLU, 0, 0).y;
    for (menu, under) in [(TEAM_MENU, 0x54E), (SEAT_MENU, 0x69D)] {
        let x = statics.get(under).map_or(0, |rect| rect.x);
        statics.insert(menu, RectPx::new(x, top, MENU_W, COMBO_FACE_H));
    }
    for (menu, under) in [(PROFILE_MENU, 0x54E), (COPILOT_MENU, 0x69D)] {
        let x = statics.get(under).map_or(0, |rect| rect.x);
        statics.insert(
            menu,
            RectPx::new(x, top + PROFILE_MENU_DY, MENU_W, COMBO_FACE_H),
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkirmishRowRects {
    /// Rows 1 on: the player's own row has a name box instead.
    pub ai_type_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT - 1],
    pub side_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT],
    pub start_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT],
    pub team_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishShellLayout {
    /// How far these rects sit from the 800x600 art they were authored against.
    /// `RETAIL` on the retail layout at every screen size.
    pub scale: ShellScale,
    pub screen: RectPx,
    pub right_panel: RightPanelRects,
    /// Every fixed control and static by resource id ([`TITLE_STATIC`],
    /// the buttons, option boxes and sliders), from `shell_layout.ini`'s
    /// `[0x102]`.
    pub statics: crate::ui::shell::layout::RectTable,
    pub map_preview: RectPx,
    pub player_name: RectPx,
    /// Every row slot the page can show; the first [`Self::shown_rows`] show.
    pub rows: SkirmishRowRects,
    pub color_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT],
    pub flags: [RectPx; SKIRMISH_LONG_ROW_COUNT],
    /// VERA: the row numbers down the list's left margin, one per visible
    /// slot, so a long roster (up to [`crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT`]
    /// players) still reads as an ordered list. They sit left of the name
    /// box and the heading, in the margin the retail page leaves blank.
    pub row_numbers: [RectPx; SKIRMISH_LONG_ROW_COUNT],
    /// The player rows this page shows: the retail eight, or VERA's longer
    /// list for a map with more than eight starts ([`shown_player_rows`]).
    pub shown_rows: usize,
    /// VERA's scrollbar for a map with more than eight starts: the list frame
    /// round it, beside the player rows ([`opponent_scrollbar_rect`]).
    pub opponent_scrollbar: RectPx,
    pub status_help: RectPx,
    /// The right panel's animated monitor, where the main menu has it, on
    /// VERA's wide page with the large map preview alone
    /// ([`compute_wide_layout`]): the preview, which takes its place on the
    /// other pages, stands under the player rows there.
    pub warning_monitor: Option<RectPx>,
    /// Whether this is one of VERA's wide pages.
    pub wide: bool,
}

impl SkirmishShellLayout {
    /// Static `id`'s rect ([`Self::statics`]).
    pub fn static_rect(&self, id: u16) -> RectPx {
        self.statics.get(id).unwrap_or_default()
    }

    /// Whether this is one of VERA's wide pages ([`compute_wide_layout`],
    /// [`compute_wide_panel_map_layout`]).
    pub fn is_wide(&self) -> bool {
        self.wide
    }

    /// Whether the panel keeps its monitor, as the map preview is not in it.
    pub fn keeps_monitor(&self) -> bool {
        self.warning_monitor.is_some()
    }

    /// VERA: the player rows, their numbers and headings, the player's name
    /// and the opponents' scrollbar moved `dx` 800x600 pixels across, as both
    /// wide pages move them.
    fn shift_player_rows(&mut self, dx: i32) {
        let rows = &mut self.rows;
        (rows.ai_type_combos.iter_mut())
            .chain(&mut rows.side_combos)
            .chain(&mut rows.start_combos)
            .chain(&mut rows.team_combos)
            .chain(&mut self.color_combos)
            .chain(&mut self.flags)
            .chain(&mut self.row_numbers)
            .chain([&mut self.player_name, &mut self.opponent_scrollbar])
            .for_each(|rect| *rect = rect.translate(dx, 0));
        for id in (HEADINGS..HEADINGS + 5).chain([0x6A0]) {
            if let Some(rect) = self.statics.get(id) {
                self.statics.insert(id, rect.translate(dx, 0));
            }
        }
    }

    /// A wide page has the switch between the two, a tile under Setups.
    fn with_layout_switch(mut self) -> Self {
        self.wide = true;
        if let Some(setups) = self.statics.get(0x7102) {
            let tile = setups.translate(0, SDBTNBKGD_H);
            self.statics.insert(LAYOUT_SWITCH, tile);
        }
        self
    }

    /// The mapping of what stands over the page's middle, such as Game
    /// Options and the empty backdrop's art: the 4:3 page's, which the wide
    /// page's docked panel leaves centred in the space beside it.
    pub fn content_scale(&self) -> ShellScale {
        if self.is_wide() {
            self.scale.centred()
        } else {
            self.scale
        }
    }

    /// Where the shell's own art sits: gamemd's [`dialog_origin`] on the retail
    /// layout, and the scaled dialog's top-left once the 800x600 space is
    /// scaled into the window — every child rect already carries that scale.
    pub fn shell_origin(&self) -> (i32, i32) {
        let (x, y) = dialog_origin(self.screen.w, self.screen.h);
        self.content_scale()
            .dialog_origin_or((self.screen.x + x, self.screen.y + y))
    }

    /// The live height of the shell space: the authored 600 rows letterboxed
    /// below the strip on the retail layout, the scaled dialog's once scaled.
    pub fn shell_height(&self) -> i32 {
        if self.scale.is_unscaled() {
            if self.screen.h > 767 {
                600
            } else {
                self.screen.h
            }
        } else {
            self.scale.dialog_rect().h
        }
    }

    /// The width the shell *assets* are selected by. The 640-wide shapes belong to
    /// the unscaled layout only; a stretched page always takes the large art.
    pub fn authored_width(&self) -> i32 {
        if self.scale.is_unscaled() {
            self.screen.w
        } else {
            SHELL_BASE_W
        }
    }
}

/// Heading `0x694` of Choose Map `0x6B`.
pub const CHOOSE_MAP_TITLE_KEY: &str = "GUI:ChooseMap";
/// The random-map dialog `0x105`'s heading (its template text).
pub const RANDOM_MAP_TITLE_KEY: &str = "GUI:GenerateMap";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapModalButton {
    UseMap0x6c5,
    Cancel0x5c0,
    CreateRandomMap0x583,
    /// VERA: stars or unstars the highlighted map. `0x6B` has no such button.
    Favorite,
}

/// VERA: the generator fields the Advanced view sets, each a 0..100 slider.
/// The original derives all of them from the map type on every Generate
/// (`MapSeedClass::RandomizeDerivedFields @ 0x00597260`) and shows none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvancedField {
    Water,
    Hills,
    Buildings,
    Vegetation,
    OreFields,
    /// `RegionSize`: the largest plateau, one height level, the Inland and
    /// Mountainous map types keep before cutting it into levels with cliffs.
    PlateauSize,
    Accessibility,
    /// VERA extension (Advanced page 2): neutral tech-building amount.
    TechBuildings,
    /// VERA extension (Advanced page 2): derelict combat buildings amount.
    Derelicts,
    /// VERA extension (Advanced page 2): whole-map building damage level.
    Damage,
    /// VERA extension: extra civilian infantry and vehicles on Neutral.
    Civilians,
    /// VERA extension: `Name=Animal …` units on Neutral.
    Animals,
    /// VERA extension: player-buildable units left neutral and hostile.
    Wild,
}

impl AdvancedField {
    /// Row order in the Advanced view: the original seven, then VERA's
    /// sliders on the following pages.
    pub const ALL: [Self; 13] = [
        Self::Water,
        Self::Hills,
        Self::Buildings,
        Self::Vegetation,
        Self::OreFields,
        Self::PlateauSize,
        Self::Accessibility,
        Self::TechBuildings,
        Self::Derelicts,
        Self::Damage,
        Self::Civilians,
        Self::Animals,
        Self::Wild,
    ];

    /// Sliders on a page. The dialog has room for the original seven rows.
    pub const PAGE_SIZE: usize = 7;
    pub const PAGE_COUNT: usize = 2;

    pub const fn row(self) -> usize {
        self as usize
    }

    /// The page this slider is on: the original seven first, then VERA's.
    pub const fn page(self) -> usize {
        self.row() / Self::PAGE_SIZE
    }

    /// The row within the page, used to index the seven dialog control rects.
    pub const fn page_row(self) -> usize {
        self.row() % Self::PAGE_SIZE
    }

    /// The Advanced view's native vertical scrollbar, to the right of the
    /// reusable slider windows. Its span is exactly the sliders' span, so it
    /// stays aligned at every page scale.
    pub fn advanced_scrollbar_rect(layout: &RandomMapSetupLayout) -> RectPx {
        let first = layout.advanced_control_rects[0];
        let last = layout.advanced_control_rects[Self::PAGE_SIZE - 1];
        RectPx::new(
            first.x + first.w + 4,
            first.y,
            ListMetrics::scaled(layout.scale).scrollbar_w,
            last.y + last.h - first.y,
        )
    }

    /// The row label: the string table's own names where it has one.
    pub const fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Water => ("GUI:Water", "Water"),
            Self::Hills => ("GUI:Hills", "Hills"),
            Self::Buildings => ("GUI:Buildings", "Buildings"),
            Self::Vegetation => ("GUI:Vegetation", "Vegetation"),
            Self::OreFields => ("GUI:TiberiumFields", "Ore Fields"),
            Self::PlateauSize => ("VERA:RandomMapPlateauSize", "Plateau Size"),
            Self::Accessibility => ("GUI:Accessability", "Accessibility"),
            Self::TechBuildings => ("VERA:RandomMapTechBuildings", "Tech Buildings"),
            Self::Derelicts => ("VERA:RandomMapDerelicts", "Derelicts"),
            Self::Damage => ("VERA:RandomMapDamage", "Damage"),
            Self::Civilians => ("VERA:RandomMapCivilians", "Civilians"),
            Self::Animals => ("VERA:RandomMapAnimals", "Animals"),
            Self::Wild => ("VERA:RandomMapWild", "Neutral Defenders"),
        }
    }
}

/// Every interactive control in the random-map setup dialog `0x105`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RandomMapSetupControl {
    MapType0x405,
    Time0x3ea,
    Theater0x407,
    Size0x406,
    Resources0x408,
    Players0x3eb,
    Randomize0x621,
    Generate0x620,
    Ok0x6c5,
    Load0x6c2,
    Save0x6c3,
    Delete0x6c4,
    Cancel0x5c0,
    /// VERA: switches the option rows between the original controls and
    /// the Advanced sliders.
    AdvancedToggle,
    /// VERA: one of the Advanced view's sliders.
    Advanced(AdvancedField),
    /// VERA: the vertical scrollbar that pages the Advanced sliders.
    AdvancedScrollbar,
    /// VERA: writes the generated map as a `.yrm` file.
    ExportMap,
    /// VERA: turns Fair Starts on or off.
    FairStartsToggle,
    /// VERA: applies the next ready-made option set.
    PresetCycle,
    /// VERA: a row of the Extras view, top down from 0.
    ExtrasRow(usize),
    /// Ares' Urban Areas box (`ARES_CHK_RMG_URBAN_AREAS`, Ares' dialog 261).
    /// Hit-tested only when Ares.dll is loaded (the game is read the Ares
    /// way).
    UrbanAreas5000,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChooseMapModalLayout {
    /// The 800x600 -> window mapping these rects went through.
    pub scale: ShellScale,
    pub screen: RectPx,
    pub dialog: RectPx,
    pub mode_list: RectPx,
    pub map_filters: [RectPx; 2],
    pub map_list: RectPx,
    /// VERA: the search box between the Game Map heading and the map list,
    /// framed like the list. `0x6B` has none; its list starts where the box
    /// does and is one row longer.
    pub map_search: RectPx,
    pub title: RectPx,
    pub status_help: RectPx,
    pub preview: RectPx,
    /// The buttons and headings by id, from `shell_layout.ini`'s `[0x6B]`.
    pub rects: crate::ui::shell::layout::RectTable,
}

impl ChooseMapModalLayout {
    /// Control `id`'s rect ([`Self::rects`]).
    pub fn rect(&self, id: u16) -> RectPx {
        self.rects.get(id).unwrap_or_default()
    }

    /// Whether this is VERA's wide page ([`compute_wide_choose_map_layout`]).
    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }

    /// The width the chooser's background assets are selected by: they exist at
    /// 640 and 800, so a stretched chooser takes the 800 shape.
    pub fn authored_width(&self) -> i32 {
        if self.scale.is_unscaled() {
            self.screen.w
        } else {
            SHELL_BASE_W
        }
    }
}

/// Pixel rects for the random-map setup dialog `0x105`.
///
/// Rows are ordered map type, time, theater, size, resources, players.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomMapSetupLayout {
    /// The 800x600 -> window mapping these rects went through.
    pub scale: ShellScale,
    pub screen: RectPx,
    pub dialog: RectPx,
    pub label_rects: [RectPx; 6],
    pub control_rects: [RectPx; 6],
    pub title: RectPx,
    pub preview: RectPx,
    /// VERA: the Advanced view's labels and slider windows, by
    /// [`AdvancedField::row`].
    pub advanced_label_rects: [RectPx; 7],
    pub advanced_control_rects: [RectPx; 7],
    /// Status line `0x695` (the family static, template 303x12 DLU).
    pub status_help: RectPx,
    /// The buttons, the progress text `0x6C6` and bar
    /// ([`Self::PROGRESS_BAR`]) and Ares' Urban Areas box (`5000`, drawn and
    /// hit-tested only when Ares.dll is loaded), from `shell_layout.ini`'s
    /// `[0x105]`.
    pub rects: crate::ui::shell::layout::RectTable,
}

impl RandomMapSetupLayout {
    /// VERA's layout key for the progress meter at retail control 0x639.
    pub const PROGRESS_BAR: u16 = 0x7452;

    /// What stands under the option rows, by id: Surprise Me, Generate, the
    /// progress text, VERA's report and bar, and Ares' Urban Areas.
    const UNDER_OPTIONS: [u16; 6] = [0x621, 0x620, 0x6C6, 0x7451, Self::PROGRESS_BAR, 5000];

    /// Whether this is VERA's wide page ([`compute_wide_random_map_setup_layout`]).
    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }

    /// VERA: the one ground behind the wide page's options and what stands
    /// under them, in any of its views, a little larger than them all.
    pub fn options_ground(&self) -> RectPx {
        let scrollbar = AdvancedField::advanced_scrollbar_rect(self);
        // A combo's rect runs down over its list; only the face shows.
        let faces = self.control_rects.map(|rect| combo_face_rect(rect, self.scale));
        let parts = (self.label_rects.into_iter())
            .chain(faces)
            .chain(self.advanced_label_rects)
            .chain(self.advanced_control_rects)
            .chain(Self::UNDER_OPTIONS.map(|id| self.rect(id)));
        let pad = (8.0 * self.scale.factor()).round() as i32;
        parts.fold(scrollbar, RectPx::union).outset(pad)
    }

    /// Control `id`'s rect ([`Self::rects`]).
    pub fn rect(&self, id: u16) -> RectPx {
        self.rects.get(id).unwrap_or_default()
    }
}

/// The icon plate inside a checkbox. `scale` maps the control's own device rect
/// back to its authored 18x18 plate, so paint and hit-testing agree on one rect.
pub fn checkbox_icon_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        RectPx::new(rect.x, rect.y, CHECKBOX_ICON_W, CHECKBOX_ICON_H)
    })
}

pub fn checkbox_text_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        RectPx::new(
            rect.x + CHECKBOX_TEXT_LEFT_OFFSET,
            rect.y,
            rect.w - CHECKBOX_TEXT_LEFT_OFFSET,
            rect.h,
        )
    })
}

/// The combo arrow's top-left anchor: a zero-size rect, because the arrow glyph
/// is placed from it rather than fitted into it.
pub fn combo_arrow_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        RectPx::new(
            rect.x + rect.w - COMBO_ARROW_X_FROM_RIGHT,
            rect.y + COMBO_ARROW_Y,
            0,
            0,
        )
    })
}

pub fn combo_text_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        let w = rect.w - COMBO_ARROW_RESERVE_W;
        RectPx::new(
            rect.x + COMBO_TEXT_LEFT_INSET,
            rect.y,
            if w > 0 { w } else { 0 },
            COMBO_FACE_H,
        )
    })
}

/// Where VERA's wide page centres a combo's caption: the dark part of its
/// face left of the arrow, and three pixels more. A caption's advance ends
/// in a gap and its ink starts ahead of it, so it shows left of the middle
/// of its rect by about half of that.
pub fn combo_centred_text_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        let w = (rect.w - COMBO_ARROW_RESERVE_W).max(0);
        RectPx::new(rect.x + COMBO_TEXT_LEFT_INSET, rect.y, w + 2, COMBO_FACE_H)
    })
}

pub fn combo_swatch_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        let w = rect.w - COMBO_ARROW_RESERVE_W - COMBO_SWATCH_INSET * 2;
        // Compact room rows can be shorter than the retail combo face.
        // Size the fill from the actual row so it stays inside the bevel.
        let h = rect.h.min(COMBO_FACE_H) - COMBO_SWATCH_INSET * 2;
        RectPx::new(
            rect.x + COMBO_SWATCH_INSET,
            rect.y + COMBO_SWATCH_INSET,
            if w > 0 { w } else { 0 },
            if h > 0 { h } else { 0 },
        )
    })
}

/// The retail `0x102` page, its eight player rows.
pub fn compute_layout(screen_w: u32, screen_h: u32) -> SkirmishShellLayout {
    compute_layout_for_rows(screen_w, screen_h, SKIRMISH_ROW_COUNT)
}

/// The `0x102` page for a map admitting `player_rows` rows: the retail page
/// up to eight; past eight, VERA's longer list
/// ([`SkirmishShellLayout::with_rows`]).
pub fn compute_layout_for_rows(
    screen_w: u32,
    screen_h: u32,
    player_rows: usize,
) -> SkirmishShellLayout {
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);
    let rows = SkirmishRowRects {
        ai_type_combos: row_column(1, 39, 100, 74),
        side_combos: row_column(0, 191, 78, 74),
        start_combos: row_column(0, 324, 25, 73),
        team_combos: row_column(0, 364, 25, 73),
    };
    let mut statics = layout_data::place(
        "0x102",
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w,
        screen_h,
    );
    place_menus(&mut statics);
    let at = |id| statics.get(id).unwrap_or_default();
    SkirmishShellLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        right_panel: right_panel_rects(screen_w, screen_h),
        map_preview: at(0x468),
        player_name: at(0x6A0),
        status_help: at(0x695),
        opponent_scrollbar: opponent_scrollbar_rect(&rows, SKIRMISH_ROW_COUNT),
        rows,
        color_combos: row_column(0, 282, 29, 73),
        flags: row_column(0, 150, 32, 12),
        row_numbers: row_column(0, ROW_NUMBER_X_DLU, ROW_NUMBER_W_DLU, ROW_NUMBER_H_DLU),
        shown_rows: SKIRMISH_ROW_COUNT,
        warning_monitor: None,
        wide: false,
        statics,
    }
    .with_rows(player_rows)
}

/// The wide page's two columns, in the shell's 800x600 pixels: the player
/// rows with the map preview under them, then the options.
const WIDE_ROSTER_W: i32 = 554;
/// The row numbers' width left of the name box, and the gap after it.
const WIDE_NUMBER_W: i32 = 24;
const WIDE_NAME_X: i32 = 28;
/// The options stand clear of the player rows' scrollbar.
const WIDE_OPTIONS_X: i32 = 613;
const WIDE_OPTIONS_W: i32 = 232;
/// Both columns, and the least margin on either side of them.
const WIDE_W: i32 = WIDE_OPTIONS_X + WIDE_OPTIONS_W;
const WIDE_MARGIN: i32 = 16;
/// The map preview's top and height, from under the eighth row to above the
/// lower strip.
const WIDE_PREVIEW_Y: i32 = 283;
const WIDE_PREVIEW_H: i32 = 273;
/// The option boxes from the first row's top down, the sliders, and VERA's
/// two lists.
const WIDE_BOX_PITCH: i32 = 28;
const WIDE_SLIDERS_Y: i32 = 215;
const WIDE_MENUS_Y: [i32; 4] = [312, 344, 376, 408];

/// VERA's wide `0x102` (`[VERA] WideMainMenu=`), eight rows at every map size
/// ([`SkirmishShellState::shown_rows`](super::SkirmishShellState::shown_rows)):
/// the right panel at the window's right edge with the main menu's monitor
/// and heading, and left of it the player rows over a large map preview, and
/// the options beside them. Every control but the preview keeps its authored
/// size, which its frame art is made for; they only move, in 800x600 pixels,
/// and then scale as on the 4:3 page. None where the space beside the panel
/// cannot hold both columns, below about 16:9.
pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<SkirmishShellLayout> {
    let WideFrame { scale, spare, left } = wide_frame(screen_w, screen_h)?;
    let mut page = compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);

    page.shift_player_rows(left + WIDE_NAME_X - page.player_name.x);
    for number in &mut page.row_numbers {
        (number.x, number.w) = (left, WIDE_NUMBER_W);
    }

    let mut place = |id: u16, to: &dyn Fn(RectPx) -> RectPx| {
        if let Some(rect) = page.statics.get(id) {
            page.statics.insert(id, to(rect));
        }
    };
    let options = left + WIDE_OPTIONS_X;
    let first_row = page.rows.side_combos[0].y;
    for (row, id) in (0..).zip([0x54E, 0x693, 0x696, 0x69A, 0x69D]) {
        let y = first_row + WIDE_BOX_PITCH * row;
        place(id, &|rect| {
            RectPx::new(options, y, rect.w.min(WIDE_OPTIONS_W), rect.h)
        });
    }
    // The sliders keep their places beside their headings.
    let heading = page.statics.get(HEADINGS + 5).unwrap_or_default();
    let (slide_x, slide_y) = (options - heading.x, WIDE_SLIDERS_Y - heading.y);
    let mut place = |id: u16, to: &dyn Fn(RectPx) -> RectPx| {
        if let Some(rect) = page.statics.get(id) {
            page.statics.insert(id, to(rect));
        }
    };
    for id in [0x529, 0x511, 0x50C, 0x7505, 0x7506, 0x7507] {
        place(id, &|rect| rect.translate(slide_x, slide_y));
    }
    for (id, y) in [TEAM_MENU, SEAT_MENU, PROFILE_MENU, COPILOT_MENU]
        .into_iter()
        .zip(WIDE_MENUS_Y)
    {
        place(id, &|rect| RectPx::new(options, y, rect.w, rect.h));
    }

    let menu = crate::ui::main_menu_shell::compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    page.map_preview = RectPx::new(left, WIDE_PREVIEW_Y, WIDE_ROSTER_W, WIDE_PREVIEW_H);
    page.status_help = page.status_help.translate(-spare, 0);
    page.warning_monitor = Some(menu.warning_monitor);
    page.statics.insert(0x468, page.map_preview);
    page.statics.insert(0x695, page.status_help);
    page.statics.insert(TITLE_STATIC, menu.title);
    Some(page.with_layout_switch().scaled_rects(scale))
}

/// VERA's other wide `0x102` (`[VERA] SkirmishPanelMap=`), in the windows
/// where [`compute_wide_layout`] stands: the 4:3 page's map preview in the
/// docked panel, and its player rows, for a map admitting `player_rows`,
/// over its options in the middle of the space beside it.
pub fn compute_wide_panel_map_layout(
    screen_w: u32,
    screen_h: u32,
    player_rows: usize,
) -> Option<SkirmishShellLayout> {
    let WideFrame { scale, spare, .. } = wide_frame(screen_w, screen_h)?;
    let (base_w, base_h) = (SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    let mut page = compute_layout_for_rows(base_w, base_h, player_rows);

    let dx = -(spare / 2);
    page.shift_player_rows(dx);
    for id in OPTIONS {
        if let Some(rect) = page.statics.get(id) {
            page.statics.insert(id, rect.translate(dx, 0));
        }
    }
    page.status_help = page.status_help.translate(-spare, 0);
    page.statics.insert(0x695, page.status_help);
    Some(page.with_layout_switch().scaled_rects(scale))
}

/// The wide pages' docked mapping, and in its 800x600 pixels the space it
/// opens left of the authored page and where their columns start.
struct WideFrame {
    scale: ShellScale,
    spare: i32,
    left: i32,
}

/// None where the space beside the panel cannot hold [`WIDE_W`], for every
/// page alike, so the panel stays put between them.
fn wide_frame(screen_w: u32, screen_h: u32) -> Option<WideFrame> {
    let scale = crate::ui::shell::geom::shell_scale(screen_w as i32, screen_h as i32)
        .anchored_right();
    let spare = (scale.dialog_rect().x as f32 / scale.factor()).floor() as i32;
    let content = spare + SHELL_BASE_W - RIGHT_PANEL_WIDTH;
    (content >= WIDE_W + 2 * WIDE_MARGIN).then(|| WideFrame {
        scale,
        spare,
        left: (content - WIDE_W) / 2 - spare,
    })
}

/// The wide chooser's gap between its lists and the map preview, the
/// preview's height, and the gap above the author's name.
const WIDE_CHOOSER_GAP: i32 = 24;
const WIDE_CHOOSER_PREVIEW_H: i32 = 230;
const WIDE_CHOOSER_AUTHOR_GAP: i32 = 8;
/// How many rows longer than the 4:3 page's its lists are, leaving room for
/// the aligned search and filter bar above the lower strip.
const WIDE_CHOOSER_MORE_ROWS: i32 = 2;

/// VERA's wide `0x6B` (`[VERA] WideMainMenu=`), in the windows where `0x102`
/// is wide ([`compute_wide_layout`]): its panel where that page has it, with
/// the monitor and heading, then the two lists, longer, with the search and
/// filter bar underneath, and beside them a large map preview over the
/// dimensions and author credit.
pub fn compute_wide_choose_map_layout(
    screen_w: u32,
    screen_h: u32,
) -> Option<ChooseMapModalLayout> {
    let WideFrame { scale, spare, left } = wide_frame(screen_w, screen_h)?;
    let mut page = compute_choose_map_modal_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);

    let dx = left - page.mode_list.x;
    let longer = WIDE_CHOOSER_MORE_ROWS * ListMetrics::RETAIL.row_h;
    for list in [&mut page.mode_list, &mut page.map_list] {
        *list = list.translate(dx, 0);
        list.h += longer;
    }
    page.map_search = page.map_search.translate(dx, longer);
    page.map_filters = page.map_filters.map(|rect| rect.translate(dx, longer));

    let preview_x = page.map_list.x + page.map_list.w + WIDE_CHOOSER_GAP;
    page.preview = RectPx::new(
        preview_x,
        page.mode_list.y,
        left + WIDE_W - preview_x,
        WIDE_CHOOSER_PREVIEW_H,
    );
    let menu = crate::ui::main_menu_shell::compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    page.title = menu.title;
    page.status_help = page.status_help.translate(-spare, 0);

    let preview = page.preview;
    let mut place = |id: u16, to: &dyn Fn(RectPx) -> RectPx| {
        if let Some(rect) = page.rects.get(id) {
            page.rects.insert(id, to(rect));
        }
    };
    place(0x468, &|_| preview);
    place(0x694, &|_| menu.title);
    place(0x695, &|rect| rect.translate(-spare, 0));
    // Select Engagement over the whole page, the lists' headings over them.
    place(0x7130, &|rect| RectPx::new(left, rect.y, WIDE_W, rect.h));
    for id in [0x7131, 0x7132] {
        place(id, &|rect| rect.translate(dx, 0));
    }
    place(CHOOSE_MAP_AUTHOR, &|rect| {
        let y = preview.y + preview.h + WIDE_CHOOSER_AUTHOR_GAP;
        RectPx::new(preview.x, y, preview.w, rect.h)
    });
    Some(page.scaled_rects(scale))
}

/// The wide Setups and Random Map pages retain their existing preview
/// placement, independent of the width of the chooser's map title column.
fn wide_side_preview(left: i32) -> RectPx {
    const PREVIEW_OFFSET: i32 = 486;
    RectPx::new(
        left + PREVIEW_OFFSET,
        127,
        WIDE_W - PREVIEW_OFFSET,
        WIDE_CHOOSER_PREVIEW_H,
    )
}

/// Where wide Setups shows its preview while the panel keeps its monitor.
pub fn compute_wide_side_preview(screen_w: u32, screen_h: u32) -> Option<RectPx> {
    let WideFrame { scale, left, .. } = wide_frame(screen_w, screen_h)?;
    Some(scale.scale_rect(wide_side_preview(left)))
}

/// VERA's wide `0x105` (`[VERA] WideMainMenu=`), where the wide chooser
/// stands: that page's panel and large preview, and the options, in any of
/// their views, beside it where its lists are.
pub fn compute_wide_random_map_setup_layout(
    screen_w: u32,
    screen_h: u32,
) -> Option<RandomMapSetupLayout> {
    let WideFrame { scale, spare, left } = wide_frame(screen_w, screen_h)?;
    let mut page = compute_random_map_setup_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);

    let dx = left - page.label_rects[0].x;
    let shift = |rect: &mut RectPx| *rect = rect.translate(dx, 0);
    page.label_rects.iter_mut().for_each(shift);
    page.control_rects.iter_mut().for_each(shift);
    page.advanced_label_rects.iter_mut().for_each(shift);
    page.advanced_control_rects.iter_mut().for_each(shift);
    for id in RandomMapSetupLayout::UNDER_OPTIONS {
        if let Some(rect) = page.rects.get(id) {
            page.rects.insert(id, rect.translate(dx, 0));
        }
    }

    let menu = crate::ui::main_menu_shell::compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    page.title = menu.title;
    page.status_help = page.status_help.translate(-spare, 0);
    page.preview = wide_side_preview(left);
    page.rects.insert(0x694, page.title);
    page.rects.insert(0x695, page.status_help);
    page.rects.insert(0x468, page.preview);
    Some(page.scaled_rects(scale))
}

/// A wide pre-match browser on `page`, an 800x600 one: its buttons in the
/// docked panel, its list beside the large preview where the chooser has its
/// lists, or with `preview` off, in the middle of the space beside the panel.
fn wide_browser(
    mut page: SavedSeedLayout,
    frame: WideFrame,
    preview: bool,
) -> SavedSeedLayout {
    let WideFrame { scale, spare, left } = frame;
    let dx = match preview {
        true => left - page.list.x,
        false => -(spare / 2),
    };
    page.prompt = page.prompt.translate(dx, 0);
    page.list = page.list.translate(dx, 0);
    page.name_edit = page.name_edit.map(|rect| rect.translate(dx, 0));
    let menu = crate::ui::main_menu_shell::compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    page.title = menu.title;
    page.blank = page.blank.translate(-spare, 0);
    page.scaled_rects(scale)
}

/// VERA's wide saved-seed browser, over wide `0x105`
/// ([`compute_wide_random_map_setup_layout`]), whose preview stays up.
pub fn compute_wide_saved_seed_layout(
    mode: SavedSeedMode,
    screen_w: u32,
    screen_h: u32,
) -> Option<SavedSeedLayout> {
    let frame = wide_frame(screen_w, screen_h)?;
    let page = compute_saved_seed_layout(mode, SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    Some(wide_browser(page, frame, true))
}

/// VERA's wide Setups page, over either wide `0x102`: beside the large
/// preview ([`compute_wide_side_preview`]), or with the map in the panel
/// (`panel_map`), centred. The heading keeps its 4:3 place over that map.
pub fn compute_wide_setups_layout(
    screen_w: u32,
    screen_h: u32,
    panel_map: bool,
) -> Option<SavedSeedLayout> {
    let frame = wide_frame(screen_w, screen_h)?;
    let page = compute_setups_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    let title = frame.scale.scale_rect(page.title);
    let mut layout = wide_browser(page, frame, !panel_map);
    if panel_map {
        layout.title = title;
    }
    Some(layout)
}

impl SkirmishShellLayout {
    /// VERA: the page for a map admitting `rows` player rows. gamemd's
    /// `0x102` shows eight; past eight the rows grow one per start, up to
    /// [`SKIRMISH_LONG_ROW_COUNT`], into the empty room between the options
    /// and the status line. The options move down by as many rows and the
    /// scrollbar beside the computer rows grows with them. Eight or fewer
    /// keep the retail page. On the unscaled template, before any scaling.
    fn with_rows(mut self, rows: usize) -> Self {
        let shown = shown_player_rows(rows);
        let pitch = self.rows.side_combos[1].y - self.rows.side_combos[0].y;
        // Keep the options band (including `PROFILE_MENU`) clear of the 32 px
        // lower status strip (`SHELL_BASE_H - 32 = 568`) even on 13-row maps.
        const LOWER_STRIP_TOP: i32 = SHELL_BASE_H - 32;
        const LOWER_STRIP_GAP: i32 = 3;
        let profile_bottom = self
            .statics
            .get(PROFILE_MENU)
            .map_or(0, |rect| rect.y + rect.h);
        let max_dy = (LOWER_STRIP_TOP - LOWER_STRIP_GAP - profile_bottom).max(0);
        let dy = ((shown - SKIRMISH_ROW_COUNT) as i32 * pitch).min(max_dy);
        for id in OPTIONS {
            if let Some(rect) = self.statics.get(id) {
                self.statics.insert(id, rect.translate(0, dy));
            }
        }
        self.shown_rows = shown;
        self.opponent_scrollbar = opponent_scrollbar_rect(&self.rows, shown);
        self
    }
}

/// How far right of the Team column VERA's scrollbar frame starts.
const OPPONENT_SCROLLBAR_GAP: i32 = 12;

/// VERA's scrollbar right of Team, from the player's row to row `shown`: the
/// shared list's frame window round the native scrollbar child
/// (`0x0061C690`), its outer ring level with the rows' faces. It scrolls only
/// the computer rows, but its top is flush with the top row. The width is
/// the retail scrollbar's; a scaled page takes the scaled scrollbar's.
fn opponent_scrollbar_rect(rows: &SkirmishRowRects, shown: usize) -> RectPx {
    let first = rows.team_combos[0];
    let last = rows.team_combos[shown - 1];
    let top = first.y + 1;
    let bottom = last.y + COMBO_FACE_H - 1;
    RectPx::new(
        first.x + first.w + OPPONENT_SCROLLBAR_GAP,
        top,
        ListMetrics::RETAIL.scrollbar_w + 2,
        bottom - top,
    )
}

// Keep the filter faces at the artwork's native width on both shell sizes.
const CHOOSE_MAP_FILTER_W: i32 = 118;
const CHOOSE_MAP_FILTER_GAP: i32 = 8;
/// VERA: the credit band under the preview bezel (two lines tall so long
/// author names wrap cleanly instead of squeezing into one cramped line).
const CHOOSE_MAP_AUTHOR_SHIFT_Y: i32 = -5;
const CHOOSE_MAP_AUTHOR_H: i32 = 33;

/// VERA: the selected map's author under the chooser's preview.
pub const CHOOSE_MAP_AUTHOR: u16 = 0x7133;

pub fn compute_choose_map_modal_layout(screen_w: u32, screen_h: u32) -> ChooseMapModalLayout {
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);
    // The 640 shell has its own unscaled art. Keep the lists inside the
    // left canvas and leave whole rows above the search and filter bar.
    let compact = (screen_w, screen_h) == (640, 480);
    let (left, mode_w, map_w, rows) = if compact {
        (20, 162, 252, 15)
    } else {
        (56, 188, 314, 19)
    };
    let list_h = rows * ListMetrics::RETAIL.row_h + 1;
    let mode_list = RectPx::new(left, 104, mode_w, list_h);
    let map_list = RectPx::new(left + mode_w + 18, mode_list.y, map_w, list_h);
    let total_w = map_list.x + map_list.w - left;
    let bar_y = mode_list.y + list_h + 12;
    let filter_pitch = CHOOSE_MAP_FILTER_W + CHOOSE_MAP_FILTER_GAP;
    let map_search = RectPx::new(left, bar_y, total_w - 2 * filter_pitch, COMBO_FACE_H);
    let map_filters = [0, 1].map(|i| {
        let x = map_search.x + map_search.w + CHOOSE_MAP_FILTER_GAP + i * filter_pitch;
        RectPx::new(x, bar_y, CHOOSE_MAP_FILTER_W, COMBO_FACE_H)
    });

    let mut rects = layout_data::place(
        "0x6B",
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w,
        screen_h,
    );
    if compact {
        for (id, x, width) in [
            (0x7130, left, total_w),
            (0x7131, mode_list.x, mode_list.w),
            (0x7132, map_list.x, map_list.w),
        ] {
            if let Some(heading) = rects.get(id) {
                rects.insert(id, RectPx::new(x, heading.y, width, heading.h));
            }
        }
    }
    // VERA's dimensions/author band sits centred in the dark metal recess
    // between the preview bezel and the Use Map tile.
    if let Some(author) = rects.get(CHOOSE_MAP_AUTHOR) {
        rects.insert(
            CHOOSE_MAP_AUTHOR,
            RectPx::new(
                author.x,
                author.y + CHOOSE_MAP_AUTHOR_SHIFT_Y,
                author.w,
                CHOOSE_MAP_AUTHOR_H,
            ),
        );
    }
    let at = |id| rects.get(id).unwrap_or_default();
    ChooseMapModalLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        dialog: RectPx::new(0, 0, screen_w, screen_h),
        mode_list,
        map_filters,
        map_list,
        map_search,
        title: at(0x694),
        status_help: at(0x695),
        preview: at(0x468),
        rects,
    }
}

/// Layout for the random-map setup dialog `0x105`.
///
/// Shares choose-map's frame and right-panel anchoring; only the left column
/// differs. Rows are map type, time, theater, size, resources, players — the
/// players row is a trackbar, so it is shorter than the five combos.
pub fn compute_random_map_setup_layout(screen_w: u32, screen_h: u32) -> RandomMapSetupLayout {
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);
    let rects = layout_data::place(
        "0x105",
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w,
        screen_h,
    );
    let at = |id| rects.get(id).unwrap_or_default();
    RandomMapSetupLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        dialog: RectPx::new(0, 0, screen_w, screen_h),
        label_rects: SETUP_ROWS.map(|(_, y, h, _)| dlu_rect(SETUP_LABEL_X, y, SETUP_LABEL_W, h)),
        // The players trackbar takes its runtime window; the combos keep the
        // resource conversion, which their face paint expects.
        control_rects: SETUP_ROWS.map(|(y, _, _, h)| {
            let window = if h == SETUP_TRACKBAR_H {
                child_window
            } else {
                dlu_rect
            };
            window(SETUP_CONTROL_X, y, SETUP_CONTROL_W, h)
        }),
        title: at(0x694),
        preview: at(0x468),
        advanced_label_rects: SETUP_ADVANCED_ROW_Y
            .map(|y| dlu_rect(SETUP_LABEL_X, y - 1, SETUP_LABEL_W, SETUP_TRACKBAR_H + 2)),
        advanced_control_rects: SETUP_ADVANCED_ROW_Y
            .map(|y| child_window(SETUP_CONTROL_X, y, SETUP_CONTROL_W, SETUP_TRACKBAR_H)),
        status_help: at(0x695),
        rects,
    }
}

/// The open list of a combo row: directly under the face, as tall as its
/// entries. The resource reserves a taller extent per combo, but a Windows
/// dropdown sizes itself to the item count up to that reserve, and none of
/// these lists come close to it.
pub fn random_map_setup_dropdown_rect(
    layout: &RandomMapSetupLayout,
    row: usize,
    item_count: usize,
) -> RectPx {
    let face = combo_face_rect(layout.control_rects[row], layout.scale);
    let top = face.y + face.h;
    let mut bottom = top + ListMetrics::combo(layout.scale).row_h * item_count as i32;
    // VERA: a list longer than the original's four rows (Archipelago, the added
    // theaters) can end inside a lower row's text; it then runs on to that
    // text's bottom so the row is hidden whole, never cut. The original lists
    // never end inside one, so they keep their height.
    for (index, &control) in layout.control_rects.iter().enumerate().skip(row + 1) {
        let text = if index + 1 == layout.control_rects.len() {
            vera20k_gui::shell::trackbar::value_text_rect(control, layout.scale)
        } else {
            combo_text_rect(control, layout.scale)
        };
        if text.y < bottom && bottom < text.y + text.h {
            bottom = text.y + text.h;
        }
    }
    RectPx::new(face.x, top, face.w, bottom - top)
}

// Saved-seed browser (Load 0xB7 / Save 0x2B4 / Delete 0x2B5). All three share
// the 533x369 frame, the right column and the bottom status line with the
// chooser; only the list extent, the prompt and the action button differ
// (`shell_layout.ini`'s sections).
/// Which of the three saved-seed dialogs is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedSeedMode {
    Load,
    Save,
    Delete,
}

impl SavedSeedMode {
    /// The dialog's `shell_layout.ini` section and its list's and action
    /// button's ids; the prompt is `0x40C`, Save's name edit `0x526`.
    pub const fn template(self) -> (&'static str, u16, u16) {
        match self {
            Self::Load => ("0xB7", 0x525, 0x40F),
            Self::Save => ("0x2B4", 0x527, 0x6C7),
            Self::Delete => ("0x2B5", 0x528, 0x6C8),
        }
    }

    /// Caption key and English fallback for the action button.
    pub const fn action_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Load => ("GUI:Load", "Load"),
            Self::Save => ("GUI:Save", "Save"),
            Self::Delete => ("GUI:Delete", "Delete"),
        }
    }

    /// Caption key and fallback for the top-right title.
    pub const fn title_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Load => ("GUI:LoadMapMenu", "Load Map"),
            Self::Save => ("GUI:SaveMapMenu", "Save Map"),
            Self::Delete => ("GUI:DeleteMapMenu", "Delete Map"),
        }
    }

    /// Caption key and fallback for the prompt above the list.
    pub const fn prompt_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Load => ("GUI:SelectMission", "Select a mission"),
            Self::Save => ("GUI:SaveMission", "Save mission"),
            Self::Delete => ("GUI:DeleteMission", "Delete mission"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedSeedLayout {
    /// The 800x600 -> window mapping these rects went through.
    pub scale: ShellScale,
    pub screen: RectPx,
    pub dialog: RectPx,
    pub title: RectPx,
    pub prompt: RectPx,
    pub list: RectPx,
    /// Present only in Save mode.
    pub name_edit: Option<RectPx>,
    pub action: RectPx,
    /// Player saved-game Load screens offer a separate conversion action.
    pub convert: Option<RectPx>,
    /// VERA's Setups page only: Load and Delete under the action, Save.
    pub load: Option<RectPx>,
    pub delete: Option<RectPx>,
    /// Only on Single Player's Load Saved Game page.
    pub replays: Option<RectPx>,
    pub back: RectPx,
    pub blank: RectPx,
}

impl SavedSeedLayout {
    /// Whether this is one of VERA's wide pages ([`compute_wide_saved_seed_layout`],
    /// [`compute_wide_setups_layout`]).
    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }
}

pub fn compute_saved_seed_layout(
    mode: SavedSeedMode,
    screen_w: u32,
    screen_h: u32,
) -> SavedSeedLayout {
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);
    let (dialog, list, action) = mode.template();
    let rects = layout_data::place(
        dialog,
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w,
        screen_h,
    );
    let at = |id| rects.get(id).unwrap_or_default();
    SavedSeedLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        dialog: RectPx::new(0, 0, screen_w, screen_h),
        title: at(0x694),
        prompt: at(0x40C),
        list: at(list),
        name_edit: rects.get(0x526),
        action: at(action),
        convert: None,
        load: None,
        delete: None,
        replays: None,
        back: at(0x686),
        blank: at(0x695),
    }
}

// --- Responsive (window-filling) variants -------------------------------
//
// Each layout scales the verified 800x600 dialog to fit the live window. The
// `ScaledRects` impls below are exhaustive struct literals, so a rect field
// added to a layout must be scaled too or the crate stops building. `screen`
// is the exception: it stays the whole window, as on the retail layout.

scaled_rects!(SkirmishRowRects {
    ai_type_combos,
    side_combos,
    start_combos,
    team_combos
});
scaled_rects!(SkirmishShellLayout {
    [scale, screen]
    right_panel, statics, map_preview, player_name, rows, color_combos, flags, row_numbers,
    opponent_scrollbar, status_help, warning_monitor;
    keep: shown_rows, wide
});
scaled_rects!(ChooseMapModalLayout {
    [scale, screen]
    dialog, mode_list, map_filters, map_list, map_search, title, status_help, preview, rects
});
scaled_rects!(RandomMapSetupLayout {
    [scale, screen]
    dialog, label_rects, control_rects, title, preview, advanced_label_rects,
    advanced_control_rects, status_help, rects
});
scaled_rects!(SavedSeedLayout {
    [scale, screen]
    dialog, title, prompt, list, name_edit, action, convert, load, delete, replays, back, blank
});

/// The `0x102` common shell on the mapping a page already holds: the retail
/// layout for `RETAIL_SCALE`, the responsive one otherwise. Pages drawn
/// over the common shell (Launcher Options, Keyboard) rebuild it through this,
/// so they cannot pick a different mapping than their own rects use.
pub fn compute_layout_on(scale: ShellScale, screen_w: u32, screen_h: u32) -> SkirmishShellLayout {
    if scale.is_unscaled() {
        compute_layout(screen_w, screen_h)
    } else {
        compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32).scaled_rects(scale)
    }
}

/// VERA's Setups page: the Save browser (list, name field, Save), with Load
/// and Delete on the two tiles under Save, above Back at 640x480 too.
pub fn compute_setups_layout(screen_w: u32, screen_h: u32) -> SavedSeedLayout {
    let mut layout = compute_saved_seed_layout(SavedSeedMode::Save, screen_w, screen_h);
    layout.load = Some(layout.action.translate(0, SDBTNBKGD_H));
    layout.delete = Some(layout.action.translate(0, 2 * SDBTNBKGD_H));
    layout
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::{
        RectPx, SavedSeedMode, checkbox_icon_rect, checkbox_text_rect, combo_arrow_rect,
        combo_face_rect, combo_swatch_rect, combo_text_rect, compute_choose_map_modal_layout,
        compute_random_map_setup_layout, compute_saved_seed_layout, dlu_rect,
    };

    /// VERA's Setups page puts Load and Delete on the two tiles under Save,
    /// above Back on the smallest window too.
    #[test]
    fn setups_page_stacks_load_and_delete_under_save_above_back() {
        use super::{SDBTNBKGD_H, compute_setups_layout};
        for layout in [
            compute_setups_layout(640, 480),
            compute_setups_layout(800, 600),
        ] {
            let load = layout.load.unwrap();
            let delete = layout.delete.unwrap();
            assert_eq!(load, layout.action.translate(0, SDBTNBKGD_H));
            assert_eq!(delete, load.translate(0, SDBTNBKGD_H));
            assert!(delete.y + delete.h <= layout.back.y, "{layout:?}");
        }
        // The retail browsers have neither.
        let seeds = compute_saved_seed_layout(SavedSeedMode::Save, 800, 600);
        assert_eq!((seeds.load, seeds.delete), (None, None));
    }

    #[test]
    fn setup_left_column_matches_800x600_resource_geometry() {
        let setup = compute_random_map_setup_layout(800, 600);
        // Rows: map type, time, theater, size, resources, players.
        assert_eq!(setup.control_rects[0], dlu_rect(179, 41, 150, 103));
        assert_eq!(
            setup.control_rects[1],
            dlu_rect(179, 65, 150, 101),
            "the time combo's dropdown is two DLU shorter"
        );
        assert_eq!(setup.control_rects[2], dlu_rect(179, 90, 150, 103));
        assert_eq!(
            setup.control_rects[5],
            RectPx::new(269, 265, 226, 22),
            "players is a trackbar, in its runtime window"
        );
        assert_eq!(setup.rect(0x621), dlu_rect(74, 257, 83, 15));
        assert_eq!(setup.rect(0x620), dlu_rect(246, 257, 83, 15));
        assert_eq!(setup.rect(0x6C6), dlu_rect(74, 219, 150, 11));
        assert_eq!(
            setup.rect(super::RandomMapSetupLayout::PROGRESS_BAR),
            dlu_rect(229, 217, 100, 21)
        );
    }

    #[test]
    fn setup_label_heights_are_not_uniform() {
        // The resource gives rows 0/1/5 a 14-DLU label and rows 2/3/4 a 12-DLU
        // one; a single shared height would make three rows too tall.
        let setup = compute_random_map_setup_layout(800, 600);
        assert_eq!(setup.label_rects[0], dlu_rect(74, 40, 93, 14));
        assert_eq!(setup.label_rects[1], dlu_rect(74, 64, 93, 14));
        assert_eq!(setup.label_rects[2], dlu_rect(74, 90, 93, 12));
        assert_eq!(setup.label_rects[4], dlu_rect(74, 138, 93, 12));
        assert_eq!(setup.label_rects[5], dlu_rect(74, 162, 93, 14));
    }

    #[test]
    fn collapsed_combo_helpers_follow_owner_draw_constants() {
        let rect = RectPx::new(423, 59, 44, 119);

        assert_eq!(
            combo_face_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(423, 59, 44, 24)
        );
        assert_eq!(
            combo_arrow_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(448, 60, 0, 0)
        );
        assert_eq!(
            combo_text_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(425, 59, 24, 24)
        );
        assert_eq!(
            combo_swatch_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(425, 61, 20, 20)
        );
    }

    #[test]
    fn compact_combo_swatch_stays_inside_the_row_and_arrow_reserve() {
        let rect = RectPx::new(40, 70, 34, 20);
        let swatch = combo_swatch_rect(rect, crate::ui::shell::geom::RETAIL_SCALE);

        assert_eq!(swatch, RectPx::new(42, 72, 10, 16));
        assert!(swatch.x >= rect.x && swatch.y >= rect.y);
        assert!(swatch.x + swatch.w <= rect.x + rect.w - super::COMBO_ARROW_RESERVE_W);
        assert!(swatch.y + swatch.h <= rect.y + rect.h);
    }

    #[test]
    fn checkbox_icon_and_text_rects_follow_owner_draw_constants() {
        let rect = RectPx::new(71, 286, 150, 16);

        assert_eq!(
            checkbox_icon_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(71, 286, 18, 18)
        );
        assert_eq!(
            checkbox_text_rect(rect, crate::ui::shell::geom::RETAIL_SCALE).x,
            rect.x + 26
        );
    }

    #[test]
    fn choose_map_modal_layout_matches_verified_0x6b_geometry() {
        let layout = compute_choose_map_modal_layout(800, 600);

        assert_eq!(layout.screen, RectPx::new(0, 0, 800, 600));
        assert_eq!(layout.dialog, RectPx::new(0, 0, 800, 600));
        // VERA: both lists align top and bottom on 19 exact rows, centred on
        // the 632-wide canvas with a wider Game Map column for long titles.
        assert_eq!(layout.mode_list, RectPx::new(56, 104, 188, 362));
        assert_eq!(layout.map_list, RectPx::new(262, 104, 314, 362));
        // Search and size/player filters share one 24-px bar flush beneath
        // the lists, with exact combo_face_118 widths on both filters.
        assert_eq!(layout.map_search, RectPx::new(56, 478, 268, 24));
        assert_eq!(layout.map_filters[0], RectPx::new(332, 478, 118, 24));
        assert_eq!(layout.map_filters[1], RectPx::new(458, 478, 118, 24));
        assert_eq!(layout.rect(0x6C5), RectPx::new(644, 199, 156, 42));
        assert_eq!(layout.rect(0x583), RectPx::new(644, 241, 156, 42));
        assert_eq!(layout.rect(0x5C0), RectPx::new(644, 535, 156, 42));
        assert_eq!(layout.title, RectPx::new(635, 3, 163, 17));
        assert_eq!(layout.rect(0x7130), RectPx::new(56, 33, 520, 20));
        assert_eq!(layout.rect(0x7131), RectPx::new(56, 78, 188, 18));
        assert_eq!(layout.rect(0x7132), RectPx::new(262, 78, 314, 18));
        assert_eq!(
            layout.rect(super::CHOOSE_MAP_AUTHOR),
            RectPx::new(650, 162, 136, 33)
        );
        assert_eq!(layout.rect(0x7120), RectPx::new(644, 283, 156, 42));
        assert_eq!(layout.status_help, RectPx::new(10, 578, 456, 21));
        assert_eq!(layout.preview, RectPx::new(644, 37, 144, 112));
    }

    #[test]
    fn choose_map_compact_shell_keeps_controls_clear_of_panel_and_status_strip() {
        let layout = compute_choose_map_modal_layout(640, 480);
        for rect in [
            layout.mode_list,
            layout.map_list,
            layout.map_search,
            layout.map_filters[0],
            layout.map_filters[1],
            layout.rect(0x7130),
            layout.rect(0x7131),
            layout.rect(0x7132),
        ] {
            assert!(rect.x >= 0 && rect.x + rect.w <= 640 - super::RIGHT_PANEL_WIDTH);
            assert!(rect.y >= 0 && rect.y + rect.h <= 480 - crate::ui::shell::geom::LOWER_STRIP_H);
        }
        assert!(layout.map_search.y > layout.map_list.y + layout.map_list.h);
        assert_eq!(
            layout.map_filters[1].x + layout.map_filters[1].w,
            layout.map_list.x + layout.map_list.w
        );
    }

    #[test]
    fn choose_map_modal_high_res_preserves_lists_and_offsets_shell_helpers() {
        let layout = compute_choose_map_modal_layout(1024, 768);

        assert_eq!(layout.screen, RectPx::new(0, 0, 1024, 768));
        assert_eq!(layout.dialog, RectPx::new(0, 0, 1024, 768));
        assert_eq!(layout.mode_list, RectPx::new(56, 104, 188, 362));
        assert_eq!(layout.map_list, RectPx::new(262, 104, 314, 362));
        assert_eq!(layout.map_search, RectPx::new(56, 478, 268, 24));
        assert_eq!(layout.map_filters[0], RectPx::new(332, 478, 118, 24));
        assert_eq!(layout.map_filters[1], RectPx::new(458, 478, 118, 24));
        assert_eq!(layout.rect(0x6C5), RectPx::new(756, 283, 156, 42));
        assert_eq!(layout.rect(0x583), RectPx::new(756, 325, 156, 42));
        assert_eq!(layout.rect(0x5C0), RectPx::new(756, 619, 156, 42));
        assert_eq!(layout.title, RectPx::new(747, 87, 163, 17));
        assert_eq!(layout.rect(0x7130), RectPx::new(56, 33, 520, 20));
        assert_eq!(layout.rect(0x7131), RectPx::new(56, 78, 188, 18));
        assert_eq!(layout.rect(0x7132), RectPx::new(262, 78, 314, 18));
        assert_eq!(
            layout.rect(super::CHOOSE_MAP_AUTHOR),
            RectPx::new(762, 246, 136, 33)
        );
        assert_eq!(layout.status_help, RectPx::new(122, 662, 456, 21));
        assert_eq!(layout.preview, RectPx::new(756, 121, 144, 112));
    }

    #[test]
    fn choose_map_wide_and_scaled_layouts_align_lists_filters_and_preview() {
        let scaled = crate::ui::shell::geom::fit_window(1600, 900, compute_choose_map_modal_layout);
        let wide = super::compute_wide_choose_map_layout(1600, 900).expect("1600x900 wide");
        for layout in [&scaled, &wide] {
            assert_eq!(layout.mode_list.y, layout.map_list.y);
            assert_eq!(layout.mode_list.h, layout.map_list.h);
            assert!(layout.map_list.w > layout.mode_list.w);
            assert_eq!(layout.map_search.x, layout.mode_list.x);
            assert_eq!(
                layout.map_filters[1].x + layout.map_filters[1].w,
                layout.map_list.x + layout.map_list.w,
            );
            assert_eq!(layout.map_search.y, layout.map_filters[0].y);
            assert_eq!(layout.map_search.y, layout.map_filters[1].y);
            assert_eq!(layout.map_search.h, layout.map_filters[0].h);
            assert_eq!(layout.map_search.h, layout.map_filters[1].h);
            assert!(layout.map_search.y > layout.map_list.y + layout.map_list.h);
            assert!(layout.map_search.y + layout.map_search.h < layout.status_help.y);
            for filter in layout.map_filters {
                assert_eq!(layout.scale.base_rect(filter).w, super::CHOOSE_MAP_FILTER_W);
            }
        }
        assert_eq!(wide.preview.y, wide.mode_list.y);
        assert!(wide.preview.x > wide.map_list.x + wide.map_list.w);
        assert!(wide.rect(super::CHOOSE_MAP_AUTHOR).y > wide.preview.y + wide.preview.h);
    }
}
