//! VERA's Play Profiles family page (`0x7E04`), reached from Options → Profiles.
//!
//! Shares the family-page geometry of `ui::mods_shell` (tall list + compact
//! description card on the left, streamlined action column + Back on the right)
//! and adds an inline search / rename input above the list when needed.

use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ShellAlign};
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use vera20k_gui::shell::list::ROW_HEIGHT;
use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};

/// Unique non-retail dialog id for VERA's Play Profiles page.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7E04);

/// Right-hand column button ids (labels and visibility adapt to List vs Customize mode).
pub const BTN_PRIMARY: u16 = 0x7E71;
pub const BTN_CUSTOMIZE: u16 = 0x7E72;
pub const BTN_COPY: u16 = 0x7E73;
pub const BTN_SHARE: u16 = 0x7E74;
pub const BTN_IMPORT: u16 = 0x7E75;
pub const BTN_DELETE: u16 = 0x7E76;
pub const BTN_RENAME: u16 = 0x7E77;
pub const BACK: u16 = 0x7E79;

/// Family list host id (outside the 16-bit button id range).
pub const LIST_ID: i32 = 0x1_0002;

/// Search / Rename input box above the list, shown on Settings tab or Rename mode.
pub const EDIT_ID: u16 = 0x7E7A;
/// Caption above the list / edit box.
pub const PROMPT_TEXT: u16 = 0x7E7B;
/// Three lines in the compact detail card beneath the list (title, description, status).
pub const DETAIL_TEXTS: [u16; 3] = [0x7E7C, 0x7E7D, 0x7E7E];

/// Horizontal inset for the search/rename edit text and hint.
pub const EDIT_INSET_X: i32 = 6;
/// Horizontal text inset inside list rows.
pub const ROW_TEXT_INSET: i32 = 4;

/// Button caption and page heading keys.
pub const TITLE_KEY: &str = "VERA:Profiles";
pub const BUTTON_HELP_KEY: &str = "VERA:ProfilesHelp";
pub const LIST_PROMPT_KEY: &str = "VERA:ProfilesPrompt";
pub const CUSTOMIZE_MENUS_PROMPT_KEY: &str = "VERA:ProfilesCustomizeMenusPrompt";
pub const CUSTOMIZE_SETTINGS_PROMPT_KEY: &str = "VERA:ProfilesCustomizeSettingsPrompt";

/// Right-column stacked actions (up to 7 slots) plus Back.
pub const ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(BTN_PRIMARY, 122, "VERA:ProfileUse", "VERA:ProfileUseHelp"),
    MenuPageButtonSpec::new(
        BTN_CUSTOMIZE,
        149,
        "VERA:ProfileCustomize",
        "VERA:ProfileCustomizeHelp",
    ),
    MenuPageButtonSpec::new(BTN_COPY, 176, "VERA:ProfileCopy", "VERA:ProfileCopyHelp"),
    MenuPageButtonSpec::new(BTN_SHARE, 203, "VERA:ProfileShare", "VERA:ProfileShareHelp"),
    MenuPageButtonSpec::new(BTN_IMPORT, 230, "VERA:ProfileImport", "VERA:ProfileImportHelp"),
    MenuPageButtonSpec::new(BTN_DELETE, 257, "VERA:ProfileDelete", "VERA:ProfileDeleteHelp"),
    MenuPageButtonSpec::new(BTN_RENAME, 284, "VERA:ProfileRename", "VERA:ProfileRenameHelp"),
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
        .with(Prop::TextInset, Value::Rect(RectPx::new(EDIT_INSET_X, 0, EDIT_INSET_X, 0)));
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
    /// Inline search (Settings tab) or profile-name (Rename) edit bar above the list.
    pub edit: RectPx,
    /// Tall list area when the edit bar is hidden (List mode & Skirmish Menu tab).
    pub list_full: RectPx,
    /// List area shifted below the edit bar (Settings tab & Rename mode).
    pub list_with_edit: RectPx,
    /// Compact detail card below the list.
    pub details: RectPx,
    /// Three detail lines inside `details`: `[title, description (2 lines), status]`.
    pub lines: [RectPx; 3],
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
    let prompt = RectPx::new(x, (height / 15).max(28), w, LINE + 1);
    let edit = RectPx::new(x, prompt.y + 22, w, EDIT_H);

    // Compact 3-line description card (title + 2-line description + status)
    // so the list above stays tall enough to show all 16 Skirmish options at once.
    let inset = 8;
    let l0_h = LINE;
    let l1_h = LINE * 2 + 2;
    let l2_h = LINE;
    let details_h = inset * 2 + l0_h + 2 + l1_h + 2 + l2_h;
    let details_y = (height - 12 - details_h).max(edit.y + edit.h + EDIT_GAP + ROW_HEIGHT * 4 + 10);
    let details = RectPx::new(x, details_y, w, (height - 12 - details_y).max(details_h));

    let list_full_y = prompt.y + 22;
    let list_full_h = (details.y - 10 - list_full_y).max(ROW_HEIGHT * 5 + ROW_SLACK);
    let list_full = RectPx::new(x, list_full_y, w, list_full_h);

    let list_with_edit_y = edit.y + edit.h + EDIT_GAP;
    let list_with_edit_h = (details.y - 10 - list_with_edit_y).max(ROW_HEIGHT * 4 + ROW_SLACK);
    let list_with_edit = RectPx::new(x, list_with_edit_y, w, list_with_edit_h);

    let line_rect = |y: i32, h: i32| RectPx::new(x + inset, y, w - 2 * inset, h);
    let l0 = line_rect(details.y + inset, l0_h);
    let l1 = line_rect(l0.y + l0.h + 2, l1_h);
    let l2 = line_rect(l1.y + l1.h + 2, l2_h);

    PlayProfilesLayout {
        page,
        prompt,
        edit,
        list_full,
        list_with_edit,
        details,
        lines: [l0, l1, l2],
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
    /// Returns `None` for the inline edit bar when hidden and for any right-rail
    /// button that is hidden in the active mode/selection so `page::sync_rects`
    /// keeps them truly invisible.
    pub fn rect_of(
        &self,
        id: u16,
        show_edit: bool,
        show_button: impl Fn(u16) -> bool,
    ) -> Option<RectPx> {
        if let Some(index) = DETAIL_TEXTS.iter().position(|each| *each == id) {
            return Some(self.lines[index]);
        }
        match id {
            PROMPT_TEXT => Some(self.prompt),
            EDIT_ID => show_edit.then_some(self.edit),
            BACK => self.page.button_rect(BACK),
            _ => show_button(id)
                .then(|| self.page.button_rect(id))
                .flatten(),
        }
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
    fn layout_fits_all_controls_and_16_skirmish_rows_cleanly() {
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
            assert!(layout.page.button_rect(BTN_RENAME).is_some(), "{w}x{h}");
            assert!(layout.page.button_rect(BACK).is_some(), "{w}x{h}");
            let last = layout.page.button_rect(BTN_RENAME).unwrap();
            let back = layout.page.button_rect(BACK).unwrap();
            assert!(last.y + last.h <= back.y, "{w}x{h}");
        }
        // At base 800x600, all 16 Skirmish Game Options fit in list_full with zero scrolling.
        let base = compute_layout(800, 600);
        let visible_full_rows = (base.list_full.h - ROW_SLACK) / ROW_HEIGHT;
        assert!(visible_full_rows >= 16, "got {visible_full_rows} rows");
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
    fn edit_node_has_text_inset_and_rect_of_hides_unused_buttons() {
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
        assert!(edit.props.iter().any(|(prop, value)| {
            *prop == Prop::TextInset
                && *value == Value::Rect(RectPx::new(EDIT_INSET_X, 0, EDIT_INSET_X, 0))
        }));

        // Creating the full page tree in a real Gui must accept every node
        // (regression for H1: wrong Value kind on Prop::TextInset caused
        // Gui::create_tree to roll back the entire Play Profiles edit node).
        let mut gui = vera20k_gui::Gui::new(256);
        let root = gui
            .create_tree(&tree, None)
            .expect("Play Profiles tree must pass Gui::create_tree validation");
        assert!(
            gui.find_id(root, i32::from(EDIT_ID)).is_some(),
            "Play Profiles edit control must exist in the created Gui tree"
        );

        let layout = compute_layout(800, 600);
        assert!(layout.rect_of(EDIT_ID, false, |_| true).is_none());
        assert!(layout.rect_of(EDIT_ID, true, |_| true).is_some());
        assert!(layout.rect_of(BACK, false, |_| false).is_some());
        assert!(layout.rect_of(BTN_RENAME, false, |id| id == BTN_PRIMARY).is_none());
        assert!(layout.rect_of(BTN_PRIMARY, false, |id| id == BTN_PRIMARY).is_some());
    }
}
