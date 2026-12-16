//! Play Profiles uses one searchable settings list. The profile dropdown
//! chooses whose settings the list shows, independently of the active game.

use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ShellAlign};
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use vera20k_gui::shell::list::{ListMetrics, ROW_HEIGHT, ShellListGeometry, list_box_rect};
use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};

pub const DIALOG: DialogResourceId = DialogResourceId(0x7E04);

pub const BTN_PRIMARY: u16 = 0x7E71;
pub const BTN_COPY: u16 = 0x7E73;
pub const BTN_SHARE: u16 = 0x7E74;
pub const BTN_IMPORT: u16 = 0x7E75;
pub const BTN_DELETE: u16 = 0x7E76;
pub const BTN_RENAME: u16 = 0x7E77;
pub const BACK: u16 = 0x7E79;

pub const LIST_ID: i32 = 0x1_0002;
pub const EDIT_ID: u16 = 0x7E7A;
pub const PICKER: u16 = 0x7E7B;
pub const DETAIL_TEXTS: [u16; 3] = [0x7E7C, 0x7E7D, 0x7E7E];
pub const HEADINGS: [u16; 3] = [0x7E7F, 0x7E80, 0x7E81];
pub const EDIT_INSET_X: i32 = 6;
pub const ROW_TEXT_INSET: i32 = 4;
pub const TITLE_KEY: &str = "VERA:Profiles";
pub const BUTTON_HELP_KEY: &str = "VERA:ProfilesHelp";

pub const ACTIONS: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(BTN_PRIMARY, 122, "VERA:ProfileUse", "VERA:ProfileUseHelp"),
    MenuPageButtonSpec::new(BTN_COPY, 149, "VERA:ProfileCopy", "VERA:ProfileCopyHelp"),
    MenuPageButtonSpec::new(
        BTN_RENAME,
        176,
        "VERA:ProfileRename",
        "VERA:ProfileRenameHelp",
    ),
    MenuPageButtonSpec::new(BTN_SHARE, 203, "VERA:ProfileShare", "VERA:ProfileShareHelp"),
    MenuPageButtonSpec::new(
        BTN_IMPORT,
        230,
        "VERA:ProfileImport",
        "VERA:ProfileImportHelp",
    ),
    MenuPageButtonSpec::new(
        BTN_DELETE,
        284,
        "VERA:ProfileDelete",
        "VERA:ProfileDeleteHelp",
    ),
];

pub const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: TITLE_KEY,
    stacked: ACTIONS,
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

pub fn nodes() -> NodeSpec {
    let text = |id: u16, align: ShellAlign| {
        NodeSpec::new(NodeKind::Text)
            .id(id.into())
            .with(Prop::Align, Value::Int(align.0.into()))
    };
    let edit = NodeSpec::new(NodeKind::Edit).id(EDIT_ID.into()).with(
        Prop::TextInset,
        Value::Rect(RectPx::new(EDIT_INSET_X, 0, EDIT_INSET_X, 0)),
    );
    let picker = NodeSpec::new(NodeKind::Combo)
        .id(PICKER.into())
        .with(Prop::OpenAnywhere, Value::Bool(true))
        .with(Prop::VisibleRows, Value::Int(8))
        .with(Prop::TextInset, Value::Rect(RectPx::new(4, 0, 20, 0)));
    PAGE.nodes()
        .child(edit)
        .child(text(HEADINGS[0], ShellAlign::NONE).label("VERA:ProfileSetting"))
        .child(text(HEADINGS[1], ShellAlign::H_CENTER).label("VERA:ProfileInMenus"))
        .child(text(HEADINGS[2], ShellAlign::H_CENTER).label("VERA:ProfileValue"))
        .children(DETAIL_TEXTS.map(|id| text(id, ShellAlign::NONE)))
        .child(picker)
}

/// The same three cell boundaries drive text, column labels and hit testing.
pub fn columns(rect: RectPx) -> [RectPx; 3] {
    let menu = rect.w * 54 / 100;
    let value = rect.w * 73 / 100;
    [
        RectPx::new(rect.x, rect.y, menu, rect.h),
        RectPx::new(rect.x + menu, rect.y, value - menu, rect.h),
        RectPx::new(rect.x + value, rect.y, rect.w - value, rect.h),
    ]
}

/// Previous, current and next action regions for numeric and choice values.
pub fn steps(cell: RectPx) -> [RectPx; 3] {
    let edge = (cell.w / 6).min(cell.h * 2);
    [
        RectPx::new(cell.x, cell.y, edge, cell.h),
        RectPx::new(cell.x + edge, cell.y, cell.w - 2 * edge, cell.h),
        RectPx::new(cell.x + cell.w - edge, cell.y, edge, cell.h),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayProfilesLayout {
    pub page: MenuPageLayout,
    pub picker: RectPx,
    pub edit: RectPx,
    pub heading: RectPx,
    pub list: RectPx,
    pub details: RectPx,
    pub lines: [RectPx; 3],
}

pub fn compute_layout(screen_w: u32, screen_h: u32) -> PlayProfilesLayout {
    let page = menu_page::compute_layout(&PAGE, screen_w, screen_h);
    let width = page.right_panel.top.x;
    let x = width / 20;
    let w = width - 2 * x;
    let picker = RectPx::new(x, 17, w * 54 / 100, 24);
    let search_x = picker.x + picker.w + 12;
    let edit = RectPx::new(search_x, picker.y, x + w - search_x, picker.h);
    let heading = RectPx::new(x, picker.y + picker.h + 9, w, ROW_HEIGHT);
    let list_y = heading.y + heading.h + 2;
    let details_h = 4 * ROW_HEIGHT + 22;
    let details_y = page.lower_strip.y - 12 - details_h;
    let details = RectPx::new(x, details_y, w, details_h);
    let list = RectPx::new(x, list_y, w, details.y - list_y - 10);
    let line = |y, h| RectPx::new(x + 8, y, w - 16, h);
    let title = line(details.y + 8, ROW_HEIGHT);
    let help = line(title.y + title.h + 2, ROW_HEIGHT * 2 + 2);
    let footer = line(help.y + help.h + 2, ROW_HEIGHT);
    PlayProfilesLayout {
        page,
        picker,
        edit,
        heading,
        list,
        details,
        lines: [title, help, footer],
    }
}

pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<PlayProfilesLayout> {
    let page = menu_page::compute_wide_layout(&PAGE, screen_w, screen_h)?;
    let authored = compute_layout(800, 600);
    let placed = |rect| page.wide_content(rect);
    Some(PlayProfilesLayout {
        picker: placed(authored.picker),
        edit: placed(authored.edit),
        heading: placed(authored.heading),
        list: placed(authored.list),
        details: placed(authored.details),
        lines: authored.lines.map(placed),
        page,
    })
}

impl PlayProfilesLayout {
    pub fn rect_of(
        &self,
        id: u16,
        count: usize,
        show_button: impl Fn(u16) -> bool,
    ) -> Option<RectPx> {
        if let Some(index) = DETAIL_TEXTS.iter().position(|each| *each == id) {
            return Some(self.lines[index]);
        }
        if let Some(index) = HEADINGS.iter().position(|each| *each == id) {
            let row = ShellListGeometry::new(
                list_box_rect(self.list),
                count,
                0,
                ListMetrics::scaled(self.page.scale),
            )
            .row(0);
            let mut column = columns(row)[index];
            column.y = self.heading.y;
            column.h = self.heading.h;
            if index == 0 {
                column.x += ROW_TEXT_INSET;
                column.w -= ROW_TEXT_INSET;
            }
            return Some(column);
        }
        match id {
            PICKER => Some(self.picker),
            EDIT_ID => Some(self.edit),
            BACK => self.page.button_rect(BACK),
            _ => show_button(id).then(|| self.page.button_rect(id)).flatten(),
        }
    }
}

vera20k_gui::scaled_rects!(PlayProfilesLayout {
    page,
    picker,
    edit,
    heading,
    list,
    details,
    lines
});

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn one_list_and_both_column_targets_fit_every_profile_layout() {
        for layout in [
            compute_layout(800, 600),
            crate::ui::shell::geom::fit_window(640, 480, compute_layout),
            crate::ui::shell::geom::fit_window(1024, 768, compute_layout),
            compute_wide_layout(1280, 720).unwrap(),
            compute_wide_layout(1920, 1080).unwrap(),
        ] {
            assert!(layout.picker.x + layout.picker.w < layout.edit.x);
            assert!(layout.edit.y + layout.edit.h < layout.heading.y);
            assert!(layout.heading.y + layout.heading.h <= layout.list.y);
            assert!(layout.list.y + layout.list.h < layout.details.y);
            assert!(layout.details.y + layout.details.h < layout.page.lower_strip.y);
            assert!(layout.list.x + layout.list.w < layout.page.right_panel.top.x);
            for count in [0, 1, 100] {
                let metrics = ListMetrics::scaled(layout.page.scale);
                let list = ShellListGeometry::new(list_box_rect(layout.list), count, 0, metrics);
                assert!(list.visible_rows >= 16);
                let row = columns(list.row(0));
                for (i, cell) in row.iter().enumerate().skip(1) {
                    let header = layout.rect_of(HEADINGS[i], count, |_| true).unwrap();
                    assert_eq!((header.x, header.w), (cell.x, cell.w));
                    assert!(cell.w >= 72);
                }
                assert_eq!(row[1].x + row[1].w, row[2].x);
            }
            assert!(layout.rect_of(BTN_RENAME, 1, |_| false).is_none());
            assert!(layout.rect_of(BACK, 1, |_| false).is_some());
        }
    }

    #[test]
    fn editor_tree_has_one_picker_and_a_permanent_search_box() {
        let mut gui = vera20k_gui::Gui::new(256);
        let root = gui.create_tree(&nodes(), None).expect("profile widgets");
        for id in [PICKER, EDIT_ID, HEADINGS[0], HEADINGS[1], HEADINGS[2]] {
            assert!(gui.find_id(root, id.into()).is_some());
        }
        assert_eq!(ACTIONS.len(), 6);
    }
}
