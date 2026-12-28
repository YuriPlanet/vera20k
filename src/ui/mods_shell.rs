//! VERA's Mods page, opened by the Mods button of Options; gamemd has none.
//! A family page shaped like the movie list `0x129`: the mods in the `Mods`
//! folder with the original game first, what the selected one says of itself,
//! and Use This Mod, Check Files, New Mod, Get Mods, Add Mod, Open Mods Folder
//! and Back (docs/en/modding.md).
//!
//! The rows and the choice belong to `app::mods`; this is the page's shape,
//! which Get Mods ([`crate::ui::get_mods_shell`]) shares.

use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ShellAlign, right_panel_rects};
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use vera20k_gui::shell::list::{ListMetrics, ROW_HEIGHT, ShellListGeometry, list_box_rect};
use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};

/// Not a retail dialog: their ids stop near `0xBC7`.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7E02);
pub const USE: u16 = 0x7E31;
pub const OPEN_FOLDER: u16 = 0x7E32;
pub const BACK: u16 = 0x7E33;
pub const CHECK: u16 = 0x7E34;
pub const NEW: u16 = 0x7E35;
#[cfg(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
))]
pub const ADD: u16 = 0x7E36;
/// Opens Get Mods, in the desktop game.
pub const GET: u16 = 0x7E47;
/// Android: remove the selected mod's folder (the app owns it).
#[cfg(target_os = "android")]
pub const DELETE: u16 = 0x7E37;
/// Android: add a home-screen shortcut for the selected mod.
#[cfg(target_os = "android")]
pub const PIN: u16 = 0x7E38;
/// Android: rename the selected mod's folder.
#[cfg(target_os = "android")]
pub const RENAME: u16 = 0x7E39;
/// Multi-Mod Mode: enable or disable the selected mod without deleting files.
pub const MULTI_TOGGLE: u16 = 0x7E3A;
/// Multi-Mod Mode: move the selected enabled mod earlier in load order.
pub const MULTI_UP: u16 = 0x7E3B;
/// Multi-Mod Mode: move the selected enabled mod later in load order.
pub const MULTI_DOWN: u16 = 0x7E3C;

/// The Options button's caption and the page's heading.
pub const TITLE_KEY: &str = "VERA:Mods";
pub const BUTTON_HELP_KEY: &str = "VERA:ModsHelp";
/// The caption over the list, and the list's status help.
pub const PROMPT_KEY: &str = "VERA:ModsPrompt";
/// The list's host id, past the dialog's 16-bit control ids as the movie
/// list's ([`crate::ui::movies_credits_shell::FAMILY_LIST_ID`]): the rect
/// sync leaves its window alone and no press names it; the painter finds its
/// rows by it.
pub const LIST_ID: i32 = 0x1_0001;
/// The page's own statics, VERA's: the empty folder's hint across the list,
/// the selected mod's lines in the box under it (name, state, maker, what
/// it is, terms) and the caption over the list. A static with no text
/// shows nothing.
pub const HINT_TEXT: u16 = 0x7E40;
pub const DETAIL_TEXTS: [u16; 5] = [0x7E41, 0x7E42, 0x7E43, 0x7E44, 0x7E45];
pub const PROMPT_TEXT: u16 = 0x7E46;
/// Multi-Mod Mode: non-blocking top banner warning when 2+ enabled mods ship
/// conflicting full-conversion rulesets. Hidden (empty text) otherwise.
// Get Mods shares this layout and uses 0x7E48 for Download.
pub const WARNING_TEXT: u16 = 0x7E4A;

/// Android: New Mod's and Rename Mod's name dialog, a page dialog rather than
/// a message box so the edit keeps its text and focus across frames. Hidden
/// until one of them opens it (`app::shell_mods`).
#[cfg(target_os = "android")]
pub const NAME_EDIT: u16 = 0x7E62;
#[cfg(target_os = "android")]
pub const NAME_OK: u16 = 0x7E63;
#[cfg(target_os = "android")]
pub const NAME_CLOSE: u16 = 0x7E64;

/// The page's buttons, then its statics in the order they paint.
pub fn nodes() -> NodeSpec {
    nodes_for(false)
}

/// The page's buttons and statics for single-mod (`false`) or Multi-Mod (`true`).
pub fn nodes_for(multi_mod: bool) -> NodeSpec {
    let spec = if multi_mod { &MULTI_PAGE } else { &PAGE };
    let mut page = nodes_of(spec, PROMPT_KEY);
    if multi_mod {
        let align = ShellAlign(ShellAlign::H_CENTER.0 | ShellAlign::V_CENTER.0);
        page = page.child(
            NodeSpec::new(NodeKind::Text)
                .id(WARNING_TEXT.into())
                .with(Prop::Align, Value::Int(align.0.into())),
        );
    }
    #[cfg(target_os = "android")]
    let page = page.children(name_dialog_nodes());
    page
}

/// [`nodes`] for `page`, with `prompt` as the caption over its list.
pub(super) fn nodes_of(page: &MenuPageSpec, prompt: &'static str) -> NodeSpec {
    let text = |id: u16, align: ShellAlign| {
        NodeSpec::new(NodeKind::Text)
            .id(id.into())
            .with(Prop::Align, Value::Int(align.0.into()))
    };
    page.nodes()
        .child(text(HINT_TEXT, ShellAlign::NONE))
        .children(DETAIL_TEXTS.map(|id| text(id, ShellAlign::NONE)))
        .child(text(PROMPT_TEXT, ShellAlign::H_CENTER).label(prompt))
}

/// Android: the name dialog in window pixels, on the message box template's
/// dialog, text body and two buttons, so it sits where the Mods page's boxes
/// do (`App::name_dialog_parts`).
#[cfg(target_os = "android")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameDialogRects {
    /// The panel: the template's dialog in `PUDLGBGN.SHP`'s shape.
    pub panel: RectPx,
    /// Where the hint and the name field start, as a box's text does.
    pub body: RectPx,
    pub ok: RectPx,
    pub close: RectPx,
}

#[cfg(target_os = "android")]
impl NameDialogRects {
    /// `aspect`: the panel art's height over its width, when it is loaded;
    /// the panel keeps that shape, centred on the template's dialog.
    pub fn new(
        dialog: RectPx,
        body: RectPx,
        ok: RectPx,
        close: RectPx,
        aspect: Option<f32>,
    ) -> Self {
        let h = aspect
            .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
            .map_or(dialog.h, |aspect| {
                ((dialog.w as f32 * aspect).round() as i32).max(80)
            });
        let y = dialog.y + (dialog.h - h) / 2;
        Self {
            panel: RectPx::new(dialog.x, y.max(0), dialog.w, h),
            body,
            ok,
            close,
        }
    }

    /// OK's or Close's window.
    pub fn rect_of(&self, id: u16) -> Option<RectPx> {
        match id {
            NAME_OK => Some(self.ok),
            NAME_CLOSE => Some(self.close),
            _ => None,
        }
    }
}

/// Android: the name dialog's widgets, flat under the page's dialog: the edit,
/// which only takes keys (the overlay paints its field and the hint), OK and
/// Close. `app::shell_mods` shows them and places them.
#[cfg(target_os = "android")]
fn name_dialog_nodes() -> [NodeSpec; 3] {
    let hidden = |spec: NodeSpec| spec.with(Prop::Visible, Value::Bool(false));
    let button =
        |id: u16, key: &str| hidden(NodeSpec::new(NodeKind::Button).id(id.into()).label(key));
    [
        hidden(NodeSpec::new(NodeKind::Edit).id(NAME_EDIT.into())),
        button(NAME_OK, "TXT_OK"),
        button(NAME_CLOSE, "VERA:Close"),
    ]
}

/// The mod actions in the right column, Back on the bottom row.
///
/// Android has no file manager path into the app's storage: Add Mod picks
/// through the system file manager, Open Folder becomes Export Mod through
/// its folder picker, and Rename, Delete and Add Desktop Entry join the
/// column (`docs/en/android.md`).
#[cfg(target_os = "android")]
pub const ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(USE, 122, "VERA:ModUse", "VERA:ModUseHelp"),
    MenuPageButtonSpec::new(CHECK, 149, "VERA:ModCheck", "VERA:ModCheckHelp"),
    MenuPageButtonSpec::new(NEW, 176, "VERA:ModNew", "VERA:ModNewHelp"),
    MenuPageButtonSpec::new(ADD, 203, "VERA:ModAdd", "VERA:ModAddHelp"),
    MenuPageButtonSpec::new(OPEN_FOLDER, 230, "VERA:ModExport", "VERA:ModExportHelp"),
    MenuPageButtonSpec::new(RENAME, 257, "VERA:ModRename", "VERA:ModRenameHelp"),
    MenuPageButtonSpec::new(DELETE, 284, "VERA:ModDelete", "VERA:ModDeleteHelp"),
    MenuPageButtonSpec::new(PIN, 311, "VERA:ModPin", "VERA:ModPinHelp"),
];

#[cfg(not(target_os = "android"))]
pub const ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(USE, 122, "VERA:ModUse", "VERA:ModUseHelp"),
    MenuPageButtonSpec::new(CHECK, 149, "VERA:ModCheck", "VERA:ModCheckHelp"),
    MenuPageButtonSpec::new(NEW, 176, "VERA:ModNew", "VERA:ModNewHelp"),
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    MenuPageButtonSpec::new(GET, 203, "VERA:GetMods", "VERA:GetModsHelp"),
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    MenuPageButtonSpec::new(ADD, 230, "VERA:ModAdd", "VERA:ModAddHelp"),
    MenuPageButtonSpec::new(
        OPEN_FOLDER,
        257,
        "VERA:ModsOpenFolder",
        "VERA:ModsOpenFolderHelp",
    ),
];

pub const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: TITLE_KEY,
    stacked: ACTIONS,
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

/// Multi-Mod Mode actions: deliberately omits [`ADD`] so players do not mix
/// destructive on-disk part merging with non-destructive multi-mod composition.
#[cfg(target_os = "android")]
pub const MULTI_ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(USE, 122, "VERA:ModApplyOrder", "VERA:ModApplyOrderHelp"),
    MenuPageButtonSpec::new(MULTI_TOGGLE, 149, "VERA:ModEnable", "VERA:ModEnableHelp"),
    MenuPageButtonSpec::new(MULTI_UP, 176, "VERA:ModMoveUp", "VERA:ModMoveUpHelp"),
    MenuPageButtonSpec::new(MULTI_DOWN, 203, "VERA:ModMoveDown", "VERA:ModMoveDownHelp"),
    MenuPageButtonSpec::new(CHECK, 230, "VERA:ModCheck", "VERA:ModCheckHelp"),
    MenuPageButtonSpec::new(NEW, 257, "VERA:ModNew", "VERA:ModNewHelp"),
    MenuPageButtonSpec::new(OPEN_FOLDER, 284, "VERA:ModExport", "VERA:ModExportHelp"),
];

#[cfg(not(target_os = "android"))]
pub const MULTI_ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(USE, 122, "VERA:ModApplyOrder", "VERA:ModApplyOrderHelp"),
    MenuPageButtonSpec::new(MULTI_TOGGLE, 149, "VERA:ModEnable", "VERA:ModEnableHelp"),
    MenuPageButtonSpec::new(MULTI_UP, 176, "VERA:ModMoveUp", "VERA:ModMoveUpHelp"),
    MenuPageButtonSpec::new(MULTI_DOWN, 203, "VERA:ModMoveDown", "VERA:ModMoveDownHelp"),
    MenuPageButtonSpec::new(CHECK, 230, "VERA:ModCheck", "VERA:ModCheckHelp"),
    MenuPageButtonSpec::new(NEW, 257, "VERA:ModNew", "VERA:ModNewHelp"),
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    MenuPageButtonSpec::new(GET, 284, "VERA:GetMods", "VERA:GetModsHelp"),
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    MenuPageButtonSpec::new(
        OPEN_FOLDER,
        311,
        "VERA:ModsOpenFolder",
        "VERA:ModsOpenFolderHelp",
    ),
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    MenuPageButtonSpec::new(
        OPEN_FOLDER,
        284,
        "VERA:ModsOpenFolder",
        "VERA:ModsOpenFolderHelp",
    ),
];

pub const MULTI_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: TITLE_KEY,
    stacked: MULTI_ACTIONS,
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

/// Whether the button column of a retail-size window holds the page. In a
/// window too short for it, this page and Get Mods are the 800x600 ones scaled
/// down.
pub fn retail_column_fits(screen_w: i32, screen_h: i32) -> bool {
    retail_column_fits_for(screen_w, screen_h, false)
}

/// [`retail_column_fits`] for single-mod (`false`) or Multi-Mod (`true`).
pub fn retail_column_fits_for(screen_w: i32, screen_h: i32, multi_mod: bool) -> bool {
    let spec = if multi_mod { &MULTI_PAGE } else { &PAGE };
    right_panel_rects(screen_w, screen_h).tile_count > spec.stacked.len() as i32
}

/// Where the page's own parts go, left of the right panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModsLayout {
    pub page: MenuPageLayout,
    /// The caption over the list.
    pub prompt: RectPx,
    pub list: RectPx,
    /// The box under the list that holds the selected mod's own account.
    pub details: RectPx,
    /// Its lines, top to bottom: the name, its state (in use, or what it
    /// needs), who made it, what it is, and its terms.
    pub name: RectPx,
    pub state: RectPx,
    pub author: RectPx,
    pub about: RectPx,
    pub terms: RectPx,
}

/// The detail box's single lines stand a list row apart: GAME.FNT's 17 px
/// lines are tight for the taller letters of Chinese.
const LINE: i32 = ROW_HEIGHT;

/// Pixels under the list's last row at 800x600 (the movie list has 19).
const ROW_SLACK: i32 = 10;

pub fn compute_layout(screen_w: u32, screen_h: u32) -> ModsLayout {
    compute_layout_for(screen_w, screen_h, false)
}

pub fn compute_layout_for(screen_w: u32, screen_h: u32, multi_mod: bool) -> ModsLayout {
    let spec = if multi_mod { &MULTI_PAGE } else { &PAGE };
    layout_of(spec, screen_w, screen_h)
}

/// [`compute_layout`] with the buttons of `page`.
pub(super) fn layout_of(page: &MenuPageSpec, screen_w: u32, screen_h: u32) -> ModsLayout {
    let page = menu_page::compute_layout(page, screen_w, screen_h);
    // The page left of the right panel and above the lower strip: 632x568 at
    // 800x600 and 472x448 at 640x480, the two sizes the retail layout runs at.
    let width = page.right_panel.top.x;
    let height = page.lower_strip.y;
    let x = width / 10;
    let w = width - 2 * x;
    let prompt = RectPx::new(x, height / 10, w, LINE + 1);
    // Nine rows at 800x600, seven at 640x480, and room under the last: a
    // fitted window rounds its row height, and a list that ends on its last
    // row at 800x600 loses that row at some sizes.
    let rows = (height / 63).max(1);
    let list = RectPx::new(x, prompt.y + 26, w, rows * ROW_HEIGHT + ROW_SLACK);
    let details_y = list.y + list.h + 16;
    let details = RectPx::new(x, details_y, w, (height - 20 - details_y).max(0));
    // Inside the box: one line each for the name, the state and the maker,
    // then what is left shared by the two texts that wrap.
    let inset = 8;
    let text = |y: i32, h: i32| RectPx::new(x + inset, y, w - 2 * inset, h);
    let name = text(details.y + inset, LINE);
    let state = text(name.y + LINE, LINE);
    let author = text(state.y + LINE, LINE);
    let wrapped_y = author.y + LINE + 6;
    let wrapped_h = ((details.y + details.h - inset - wrapped_y - 6) / 2).max(0);
    let about = text(wrapped_y, wrapped_h);
    let terms = text(wrapped_y + wrapped_h + 6, wrapped_h);
    ModsLayout {
        page,
        prompt,
        list,
        details,
        name,
        state,
        author,
        about,
        terms,
    }
}

/// VERA's wide page (`[VERA] WideMainMenu=`): the panel as
/// [`menu_page::compute_wide_layout`] docks it, the rest moved to the middle
/// of the space left of it. None in a window no wider than 4:3.
pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<ModsLayout> {
    compute_wide_layout_for(screen_w, screen_h, false)
}

pub fn compute_wide_layout_for(
    screen_w: u32,
    screen_h: u32,
    multi_mod: bool,
) -> Option<ModsLayout> {
    let spec = if multi_mod { &MULTI_PAGE } else { &PAGE };
    wide_layout_of(spec, screen_w, screen_h)
}

/// [`compute_wide_layout`] with the buttons of `page`.
pub(super) fn wide_layout_of(
    page: &MenuPageSpec,
    screen_w: u32,
    screen_h: u32,
) -> Option<ModsLayout> {
    let authored = layout_of(page, 800, 600);
    let page = menu_page::compute_wide_layout(page, screen_w, screen_h)?;
    let placed = |rect| page.wide_content(rect);
    Some(ModsLayout {
        prompt: placed(authored.prompt),
        list: placed(authored.list),
        details: placed(authored.details),
        name: placed(authored.name),
        state: placed(authored.state),
        author: placed(authored.author),
        about: placed(authored.about),
        terms: placed(authored.terms),
        page,
    })
}

vera20k_gui::scaled_rects!(ModsLayout {
    page,
    prompt,
    list,
    details,
    name,
    state,
    author,
    about,
    terms
});

impl ModsLayout {
    fn scaled_px(&self, px: i32) -> i32 {
        (px as f32 * self.page.scale.factor()).round() as i32
    }

    /// Non-blocking Multi-Mod warning banner above [`Self::prompt`], flush
    /// with the list column and clear of the top frame border.
    pub fn warning_banner_rect(&self) -> RectPx {
        let top = self.page.scale.dialog_rect().y + self.scaled_px(10);
        let gap = self.scaled_px(4);
        let bottom = (self.prompt.y - gap).max(top);
        RectPx::new(self.list.x, top, self.list.w, (bottom - top).max(0))
    }

    /// Control `id`'s window: a button, or one of the page's statics. The
    /// hint runs across the list's rows from the third, eight pixels in from
    /// either side, to the list's end; it shows only while no mod is in the
    /// folder, so the list then has no scrollbar.
    pub fn rect_of(&self, id: u16) -> Option<RectPx> {
        if let Some(index) = DETAIL_TEXTS.iter().position(|text| *text == id) {
            return Some([self.name, self.state, self.author, self.about, self.terms][index]);
        }
        match id {
            PROMPT_TEXT => Some(self.prompt),
            WARNING_TEXT => {
                let banner = self.warning_banner_rect();
                let pad_x = self.scaled_px(6);
                let pad_y = self.scaled_px(2);
                Some(RectPx::new(
                    banner.x + pad_x,
                    banner.y + pad_y,
                    (banner.w - 2 * pad_x).max(0),
                    (banner.h - 2 * pad_y).max(0),
                ))
            }
            HINT_TEXT => {
                let metrics = ListMetrics::scaled(self.page.scale);
                let list = ShellListGeometry::new(list_box_rect(self.list), 0, 0, metrics);
                let (content, top) = (list.content, list.row(2).y);
                Some(RectPx::new(
                    content.x + 8,
                    top,
                    content.w - 16,
                    (content.y + content.h - top).max(0),
                ))
            }
            _ => self.page.button_rect(id),
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::geom::fit_window;
    use vera20k_gui::shell::list::{ListMetrics, list_box_geometry};

    /// The page's own parts stay left of the right panel and above the lower
    /// strip at both retail sizes, one under the other, and the list shows
    /// whole rows.
    #[test]
    fn the_list_and_the_details_fit_beside_the_panel_at_both_retail_sizes() {
        for (size, rows) in [((800, 600), 9), ((640, 480), 7)] {
            let layout = compute_layout(size.0, size.1);
            let right = layout.page.right_panel.top.x;
            let bottom = layout.page.lower_strip.y;
            let mut above = 0;
            for rect in [layout.prompt, layout.list, layout.details] {
                assert!(rect.x > 0 && rect.x + rect.w < right, "{size:?} {rect:?}");
                assert!(
                    rect.y >= above && rect.y + rect.h < bottom,
                    "{size:?} {rect:?}"
                );
                above = rect.y + rect.h;
            }
            let mut line = layout.details.y;
            for rect in [
                layout.name,
                layout.state,
                layout.author,
                layout.about,
                layout.terms,
            ] {
                assert!(rect.y >= line && rect.h >= LINE, "{size:?} {rect:?}");
                line = rect.y + rect.h;
            }
            assert!(line < layout.details.y + layout.details.h);
            assert_eq!(
                list_box_geometry(layout.list, 30, 0, ListMetrics::RETAIL).visible_rows,
                rows
            );
        }
        assert_eq!(
            compute_layout(800, 600).page.button_rect(OPEN_FOLDER),
            Some(RectPx::new(644, 409, 156, 42))
        );
    }

    /// No button covers another at either retail size.
    #[test]
    fn every_button_has_its_own_place_at_both_retail_sizes() {
        for (width, height) in [(800, 600), (640, 480)] {
            let layout = if retail_column_fits(width, height) {
                compute_layout(width as u32, height as u32)
            } else {
                fit_window(width as u32, height as u32, compute_layout)
            };
            let mut above = 0;
            for button in PAGE.stacked.iter().chain([&PAGE.back]) {
                let rect = layout.page.button_rect(button.id).unwrap();
                assert!(rect.y >= above, "{width}x{height} {:#x}", button.id);
                above = rect.y + rect.h;
            }
            assert!(above <= height, "{width}x{height}");
        }
    }

    /// A fitted window shows the nine rows 800x600 shows, at the sizes whose
    /// rounded row height once cost the list its last row.
    #[test]
    fn a_fitted_window_keeps_the_lists_rows() {
        for (width, height) in [(640, 480), (1280, 720), (1366, 768), (1920, 1080)] {
            let layout = fit_window(width, height, compute_layout);
            let metrics = ListMetrics::scaled(layout.page.scale);
            assert_eq!(
                list_box_geometry(layout.list, 30, 0, metrics).visible_rows,
                9,
                "{width}x{height}"
            );
        }
    }

    /// The wide page docks the family panel and keeps the rest, at its size,
    /// in the middle of the space beside it.
    #[test]
    fn the_wide_page_centres_its_boxes_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = compute_wide_layout(w, h).unwrap();
            let page = crate::ui::shell::geom::fit_window(w, h, compute_layout);
            assert!(wide.page.is_wide() && !page.page.is_wide(), "{w}x{h}");
            let step = wide.page.scale.factor().ceil() as i32 + 1;
            for (placed, centred) in [
                (wide.prompt, page.prompt),
                (wide.list, page.list),
                (wide.details, page.details),
                (wide.name, page.name),
                (wide.state, page.state),
                (wide.author, page.author),
                (wide.about, page.about),
                (wide.terms, page.terms),
            ] {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                assert!(placed.x + placed.w < wide.page.right_panel.top.x, "{w}x{h}");
            }
            assert_eq!(wide.rect_of(BACK), wide.page.button_rect(BACK), "{w}x{h}");
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(compute_wide_layout(w, h).is_none(), "{w}x{h}");
        }
    }

    #[test]
    fn multi_mod_page_fits_without_overlap_and_omits_add() {
        for layout in [
            compute_layout_for(800, 600, true),
            fit_window(640, 480, |w, h| compute_layout_for(w, h, true)),
            fit_window(1280, 720, |w, h| compute_layout_for(w, h, true)),
            fit_window(1920, 1080, |w, h| compute_layout_for(w, h, true)),
        ] {
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            assert!(layout.page.button_rect(ADD).is_none());
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            assert!(layout.page.button_rect(GET).is_some());
            let mut prev_bottom = 0;
            for spec in MULTI_ACTIONS {
                let rect = layout.page.button_rect(spec.id).unwrap();
                assert!(rect.y >= prev_bottom, "{rect:?} prev_bottom={prev_bottom}");
                prev_bottom = rect.y + rect.h;
            }
            let back = layout.page.button_rect(BACK).unwrap();
            assert!(
                prev_bottom <= back.y,
                "prev_bottom={prev_bottom} back={back:?} warning={:?}",
                layout.page.warning_monitor
            );
            let banner = layout.warning_banner_rect();
            let warning_text = layout.rect_of(WARNING_TEXT).unwrap();
            assert!(banner.w > 0 && banner.h > 0, "{banner:?}");
            assert!(
                banner.y + banner.h <= layout.prompt.y,
                "banner={banner:?} prompt={:?}",
                layout.prompt
            );
            assert!(
                banner.x >= 0 && banner.x + banner.w < layout.page.right_panel.top.x,
                "banner={banner:?} right_panel={:?}",
                layout.page.right_panel.top
            );
            assert!(
                warning_text.x >= banner.x
                    && warning_text.x + warning_text.w <= banner.x + banner.w
                    && warning_text.y >= banner.y
                    && warning_text.y + warning_text.h <= banner.y + banner.h
                    && warning_text.w > 0
                    && warning_text.h > 0,
                "warning_text={warning_text:?} banner={banner:?}"
            );
        }
        let wide = compute_wide_layout_for(1920, 1080, true).unwrap();
        let wide_banner = wide.warning_banner_rect();
        assert!(wide_banner.y + wide_banner.h <= wide.prompt.y);
        assert!(wide_banner.x + wide_banner.w < wide.page.right_panel.top.x);
    }
}
