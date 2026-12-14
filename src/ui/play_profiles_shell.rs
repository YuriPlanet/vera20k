//! VERA's Play Profiles family page (`0x7E04`), reached from Options → Profiles
//! or Skirmish → Game Options → Profiles.
//!
//! Shares the family-page geometry of `ui::mods_shell` (list + detail box on
//! the left, action column + Back on the right) and adds an inline search /
//! rename input above the list for the Customize checklist and profile renaming.

use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ShellAlign};
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use vera20k_gui::shell::list::ROW_HEIGHT;
use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};

/// Unique non-retail dialog id for VERA's Play Profiles page.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7E04);

/// Right-hand column button ids (labels adapt dynamically to List vs Customize mode).
pub const BTN_PRIMARY: u16 = 0x7E71;
pub const BTN_CUSTOMIZE: u16 = 0x7E72;
pub const BTN_DUPLICATE: u16 = 0x7E73;
pub const BTN_RENAME: u16 = 0x7E74;
pub const BTN_PASTE_CODE: u16 = 0x7E75;
pub const BTN_COPY_CODE: u16 = 0x7E76;
pub const BTN_OPEN_FOLDER: u16 = 0x7E77;
pub const BTN_DELETE: u16 = 0x7E78;
pub const BACK: u16 = 0x7E79;

/// Family list host id (outside the 16-bit button id range).
pub const LIST_ID: i32 = 0x1_0002;

/// Search / Rename input box above the list, shown in Customize or Rename mode.
pub const EDIT_ID: u16 = 0x7E7A;
/// Caption above the list / edit box.
pub const PROMPT_TEXT: u16 = 0x7E7B;
/// Five lines in the detail box beneath the list.
pub const DETAIL_TEXTS: [u16; 5] = [0x7E7C, 0x7E7D, 0x7E7E, 0x7E7F, 0x7E80];

/// Horizontal inset for the search/rename edit text and hint.
pub const EDIT_INSET_X: i32 = 6;
/// Horizontal text inset inside list rows (shared by renderer and hit-testing).
pub const ROW_TEXT_INSET: i32 = 4;

/// Button caption and page heading keys.
pub const TITLE_KEY: &str = "VERA:Profiles";
pub const BUTTON_HELP_KEY: &str = "VERA:ProfilesHelp";
pub const LIST_PROMPT_KEY: &str = "VERA:ProfilesPrompt";
pub const CUSTOMIZE_PROMPT_KEY: &str = "VERA:ProfilesCustomizePrompt";

/// Right-column stacked actions (matching `mods_shell`'s 8-slot rhythm) plus Back.
pub const ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(BTN_PRIMARY, 122, "VERA:ProfileUse", "VERA:ProfileUseHelp"),
    MenuPageButtonSpec::new(
        BTN_CUSTOMIZE,
        149,
        "VERA:ProfileCustomize",
        "VERA:ProfileCustomizeHelp",
    ),
    MenuPageButtonSpec::new(
        BTN_DUPLICATE,
        176,
        "VERA:ProfileDuplicate",
        "VERA:ProfileDuplicateHelp",
    ),
    MenuPageButtonSpec::new(BTN_RENAME, 203, "VERA:ProfileRename", "VERA:ProfileRenameHelp"),
    MenuPageButtonSpec::new(
        BTN_PASTE_CODE,
        230,
        "VERA:ProfilePasteCode",
        "VERA:ProfilePasteCodeHelp",
    ),
    MenuPageButtonSpec::new(
        BTN_COPY_CODE,
        257,
        "VERA:ProfileCopyCode",
        "VERA:ProfileCopyCodeHelp",
    ),
    MenuPageButtonSpec::new(
        BTN_OPEN_FOLDER,
        284,
        "VERA:ProfileOpenFolder",
        "VERA:ProfileOpenFolderHelp",
    ),
    MenuPageButtonSpec::new(BTN_DELETE, 311, "VERA:ProfileDelete", "VERA:ProfileDeleteHelp"),
];

pub const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: TITLE_KEY,
    stacked: ACTIONS,
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

/// Build the Play Profiles page widget tree.
pub fn nodes() -> NodeSpec {
    let text = |id: u16, align: ShellAlign| {
        NodeSpec::new(NodeKind::Text)
            .id(id.into())
            .with(Prop::Align, Value::Int(align.0.into()))
    };
    let edit = NodeSpec::new(NodeKind::Edit)
        .id(EDIT_ID.into())
        .with(Prop::Visible, Value::Bool(false))
        .with(Prop::TextInset, Value::Int(EDIT_INSET_X));
    PAGE.nodes()
        .child(text(PROMPT_TEXT, ShellAlign::H_CENTER).label(LIST_PROMPT_KEY))
        .child(edit)
        .children(DETAIL_TEXTS.map(|id| text(id, ShellAlign::NONE)))
}

/// Screen-space geometry of the Play Profiles page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayProfilesLayout {
    pub page: MenuPageLayout,
    pub prompt: RectPx,
    /// Inline search (Customize) or profile-name (Rename) edit bar above the list.
    pub edit: RectPx,
    /// List area when the edit bar is hidden (List mode).
    pub list_full: RectPx,
    /// List area shifted below the edit bar (Customize / Rename mode).
    pub list_with_edit: RectPx,
    /// Detail card below the list.
    pub details: RectPx,
    /// Five detail lines inside `details`.
    pub lines: [RectPx; 5],
}

const LINE: i32 = ROW_HEIGHT;
const ROW_SLACK: i32 = 10;
const EDIT_H: i32 = 22;
const EDIT_GAP: i32 = 6;

pub fn compute_layout(screen_w: u32, screen_h: u32) -> PlayProfilesLayout {
    let page = menu_page::compute_layout(&PAGE, screen_w, screen_h);
    let width = page.right_panel.top.x;
    let height = page.lower_strip.y;
    let x = width / 10;
    let w = width - 2 * x;
    let prompt = RectPx::new(x, (height / 12).max(32), w, LINE + 1);
    let edit = RectPx::new(x, prompt.y + 22, w, EDIT_H);

    let full_rows = (height / 63).max(5);
    let list_full = RectPx::new(x, prompt.y + 22, w, full_rows * ROW_HEIGHT + ROW_SLACK);
    let list_with_edit_y = edit.y + edit.h + EDIT_GAP;
    let list_with_edit_h = (list_full.y + list_full.h - list_with_edit_y).max(ROW_HEIGHT * 4);
    let list_with_edit = RectPx::new(x, list_with_edit_y, w, list_with_edit_h);

    let details_y = list_full.y + list_full.h + 14;
    let details = RectPx::new(x, details_y, w, (height - 16 - details_y).max(LINE * 5 + 16));
    let inset = 8;
    let line_rect = |y: i32, h: i32| RectPx::new(x + inset, y, w - 2 * inset, h);
    let l0 = line_rect(details.y + inset, LINE);
    let l1 = line_rect(l0.y + LINE, LINE);
    let l2 = line_rect(l1.y + LINE, LINE);
    let rem_y = l2.y + LINE + 4;
    let rem_h = (details.y + details.h - inset - rem_y).max(LINE * 2);
    let l3_h = (rem_h - LINE - 2).max(LINE);
    let l3 = line_rect(rem_y, l3_h);
    let l4 = line_rect(l3.y + l3.h + 2, LINE);

    PlayProfilesLayout {
        page,
        prompt,
        edit,
        list_full,
        list_with_edit,
        details,
        lines: [l0, l1, l2, l3, l4],
    }
}

pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<PlayProfilesLayout> {
    let page = menu_page::compute_wide_layout(&PAGE, screen_w, screen_h)?;
    let authored = compute_layout(800, 600);
    let placed = |rect| page.wide_content(rect);
    Some(PlayProfilesLayout {
        prompt: placed(authored.prompt),
        edit: placed(authored.edit),
        list_full: placed(authored.list_full),
        list_with_edit: placed(authored.list_with_edit),
        details: placed(authored.details),
        lines: authored.lines.map(placed),
        page,
    })
}

impl PlayProfilesLayout {
    /// Active list rectangle for the current mode (`with_edit` shifts down for the search/rename box).
    pub fn list_rect(&self, with_edit: bool) -> RectPx {
        if with_edit {
            self.list_with_edit
        } else {
            self.list_full
        }
    }

    /// Control `id`'s rectangle for widget synchronization.
    ///
    /// Returns `None` for the inline edit bar when hidden and for unused right-rail
    /// slots in Customize mode so `page::sync_rects` keeps them invisible.
    pub fn rect_of(&self, id: u16, show_edit: bool, customize: bool) -> Option<RectPx> {
        if let Some(index) = DETAIL_TEXTS.iter().position(|each| *each == id) {
            return Some(self.lines[index]);
        }
        if customize && matches!(id, BTN_COPY_CODE | BTN_OPEN_FOLDER | BTN_DELETE) {
            return None;
        }
        match id {
            PROMPT_TEXT => Some(self.prompt),
            EDIT_ID => show_edit.then_some(self.edit),
            _ => self.page.button_rect(id),
        }
    }

    /// Column geometry `(name_w, val_w, pin_w, pin_start_x)` for one Customize
    /// list row, shared between rendering and click hit-testing so the
    /// `[Skirmish]` badge hitbox always matches the painted column.
    pub fn customize_columns(row: RectPx) -> (i32, i32, i32, i32) {
        let text_w = (row.w - 2 * ROW_TEXT_INSET).max(0);
        let name_w = (text_w * 56) / 100;
        let val_w = (text_w * 24) / 100;
        let pin_w = text_w - name_w - val_w;
        let pin_start_x = row.x + ROW_TEXT_INSET + name_w + val_w;
        (name_w, val_w, pin_w, pin_start_x)
    }
}

vera20k_gui::scaled_rects!(PlayProfilesLayout {
    page,
    prompt,
    edit,
    list_full,
    list_with_edit,
    details,
    lines
});

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn layout_fits_all_controls_cleanly_at_base_and_fitted_window_sizes() {
        let layouts = [
            ((800, 600), compute_layout(800, 600)),
            (
                (640, 480),
                crate::ui::shell::geom::fit_window(640, 480, compute_layout),
            ),
            (
                (1280, 720),
                crate::ui::shell::geom::fit_window(1280, 720, compute_layout),
            ),
            (
                (1920, 1080),
                crate::ui::shell::geom::fit_window(1920, 1080, compute_layout),
            ),
        ];
        for ((w, h), layout) in layouts {
            let right = layout.page.right_panel.top.x;
            let bottom = layout.page.lower_strip.y;
            assert!(
                layout.prompt.x > 0 && layout.prompt.x + layout.prompt.w < right,
                "{w}x{h}"
            );
            assert!(layout.edit.y >= layout.prompt.y + layout.prompt.h, "{w}x{h}");
            assert!(
                layout.list_with_edit.y >= layout.edit.y + layout.edit.h,
                "{w}x{h}"
            );
            assert!(
                layout.details.y > layout.list_full.y + layout.list_full.h,
                "{w}x{h}"
            );
            assert!(layout.details.y + layout.details.h < bottom, "{w}x{h}");
            assert!(layout.page.button_rect(BTN_PRIMARY).is_some(), "{w}x{h}");
            assert!(layout.page.button_rect(BTN_DELETE).is_some(), "{w}x{h}");
            assert!(layout.page.button_rect(BACK).is_some(), "{w}x{h}");
            let del = layout.page.button_rect(BTN_DELETE).unwrap();
            let back = layout.page.button_rect(BACK).unwrap();
            assert!(del.y + del.h <= back.y, "{w}x{h}");
        }
    }

    #[test]
    fn wide_layout_centers_content_beside_docked_panel() {
        for (w, h) in [(1280, 720), (1920, 1080)] {
            let wide = compute_wide_layout(w, h).unwrap();
            assert!(wide.page.is_wide());
            assert!(wide.list_full.x + wide.list_full.w < wide.page.right_panel.top.x);
            assert!(wide.details.y + wide.details.h < wide.page.lower_strip.y);
        }
        assert!(compute_wide_layout(800, 600).is_none());
    }

    #[test]
    fn edit_node_has_text_inset_and_customize_columns_fit_row_width() {
        let tree = nodes();
        let edit = tree
            .children
            .iter()
            .find(|child| {
                child
                    .props
                    .iter()
                    .any(|(prop, value)| *prop == Prop::Id && *value == Value::Int(i32::from(EDIT_ID)))
            })
            .expect("edit node");
        assert!(
            edit.props
                .iter()
                .any(|(prop, value)| *prop == Prop::TextInset && *value == Value::Int(EDIT_INSET_X))
        );

        let row = RectPx::new(64, 120, 400, 18);
        let (name_w, val_w, pin_w, pin_start_x) = PlayProfilesLayout::customize_columns(row);
        assert!(name_w > 0 && val_w > 0 && pin_w > 0);
        assert_eq!(name_w + val_w + pin_w, row.w - 2 * ROW_TEXT_INSET);
        assert_eq!(pin_start_x, row.x + ROW_TEXT_INSET + name_w + val_w);
        assert!(pin_start_x < row.x + row.w);

        let layout = compute_layout(800, 600);
        assert!(layout.rect_of(EDIT_ID, false, false).is_none());
        assert!(layout.rect_of(EDIT_ID, true, true).is_some());
        for hidden in [BTN_COPY_CODE, BTN_OPEN_FOLDER, BTN_DELETE] {
            assert!(layout.rect_of(hidden, false, false).is_some());
            assert!(layout.rect_of(hidden, true, true).is_none());
        }
    }
}
