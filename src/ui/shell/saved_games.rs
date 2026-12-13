//! Active saved-game children B7/2B4/2B5, owned by original 0x00558DD0.
//! Resource bytes and original 60B7A0 comparisons are preserved in
//! tools/storage_oracle/saved_game_layout.{py,json}. See the pause-save-shells
//! evidence dated 2026-09-12 for callers, text keys and active paint policy.

use super::descriptor::DialogResourceId;
use super::geom::{self, RectPx};
use super::in_game_shell::{self, InGameShellLayout};
use super::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use crate::ui::skirmish_shell::saved_seed_browser::DELETE;
use crate::ui::skirmish_shell::{SavedSeedLayout, SavedSeedMode};

/// Template `id` of `mode`'s dialog (`shell_layout.ini`).
fn template(mode: SavedSeedMode, id: u16) -> RectPx {
    let (dialog, ..) = mode.template();
    super::layout_data::entry_of(dialog, id).map_or_else(RectPx::default, |entry| entry.rect)
}

const ACTION_DLU: RectPx = RectPx::new(425, 122, 108, 22);
const CONVERT_DLU_TOP: i32 = 152;

/// Original saved-game vtable getters 55A050/55A070/55A090. The common
/// SavedSeedMode action/prompt labels also apply to these retail resources.
pub const fn saved_game_title_label(mode: SavedSeedMode) -> (&'static str, &'static str) {
    match mode {
        SavedSeedMode::Load => ("GUI:LoadMissionMenu", "Load Mission"),
        SavedSeedMode::Save => ("GUI:SaveMissionMenu", "Save Mission"),
        SavedSeedMode::Delete => ("GUI:DeleteMissionMenu", "Delete Mission"),
    }
}

fn ordinary_rect(dlu: RectPx, width: i32, height: i32) -> RectPx {
    in_game_shell::ordinary_child_rect(geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h), width, height)
}

/// Physical active-session layout. Static40C remains visible: 558F8A hides
/// it only for the inactive pre-match browser. Caller supplies loaded SHP sizes.
pub fn saved_game_layout(
    mode: SavedSeedMode,
    width: i32,
    height: i32,
    shell: InGameShellLayout,
    button_size: [i32; 2],
) -> SavedSeedLayout {
    let (_, list, _) = mode.template();
    let screen = RectPx::new(0, 0, width, height);
    let column_button = |top| {
        let action = ACTION_DLU;
        shell.button_rect(
            geom::dlu_rect(action.x, top, action.w, action.h),
            button_size,
        )
    };
    SavedSeedLayout {
        screen,
        dialog: screen,
        // 608CD0 routes694 through active60B1D0; no launcher +7 adjustment.
        title: in_game_shell::right_panel_title_rect(width),
        prompt: ordinary_rect(template(mode, 0x40C), width, height),
        list: ordinary_rect(template(mode, list), width, height),
        name_edit: (mode == SavedSeedMode::Save)
            .then(|| ordinary_rect(template(mode, 0x526), width, height)),
        action: column_button(ACTION_DLU.y),
        convert: (mode == SavedSeedMode::Load).then(|| column_button(CONVERT_DLU_TOP)),
        load: None,
        delete: None,
        replays: None,
        // 609730 ->60B350: bottom button follows the SIDE3 upper edge.
        back: shell.lower_button_rect(width, button_size),
        // Active60B550 uses parent left+10 and bottom-existingheight-1.
        blank: in_game_shell::status_line_rect(height),
        // The active-session dialog is anchored by 0x0060B7A0, never stretched.
        scale: crate::ui::shell::geom::RETAIL_SCALE,
    }
}

/// Load `0x40F`: the only top button of `0xB7` (`0x006091A5`).
pub const LOAD_BUTTON: u16 = 0x040F;
pub const CONVERT_BUTTON: u16 = 0x7503;
pub const REPLAYS: u16 = 0x7FA1;
/// Back `0x686`, the bottom button (`0x00609844`).
pub const BACK_BUTTON: u16 = 0x0686;
/// The template's third stacked tile (`0x006091A5` places only the first).
const DELETE_DLU_TOP: i32 = 176;
/// Status help of the list `0x525` (`0x00604261..0x0060429A`).
pub const LOAD_LIST_HELP_KEY: &str = "STT:LoadList";

/// `0xB7` opened from Single Player (`Main__PrepareSession` state 9,
/// `0x0052E0BE`): a family page with the right panel, heading and status
/// line. Proc `0x00558A30` writes `0x40F` for Load and 2 for Back
/// (`0x00558AB0`).
pub const LOAD_SAVED_GAME_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0x00B7),
    title_key: "GUI:LoadMissionMenu",
    stacked: &[
        MenuPageButtonSpec::new(LOAD_BUTTON, ACTION_DLU.y, "GUI:Load", "STT:LoadButtonLoad")
            .returning(LOAD_BUTTON as i32),
        MenuPageButtonSpec::new(
            CONVERT_BUTTON,
            CONVERT_DLU_TOP,
            "VERA:ConvertSave",
            "VERA:ConvertSaveHelp",
        ),
        // VERA: the third tile deletes the selected save, after the shared
        // browser's confirmation box (`SavedSeedOutcome::Delete`).
        MenuPageButtonSpec::new(DELETE, DELETE_DLU_TOP, "GUI:Delete", "VERA:DeleteSaveHelp"),
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        MenuPageButtonSpec::new(REPLAYS, 203, "VERA:Replays", "VERA:ReplaysHelp"),
    ],
    back: MenuPageButtonSpec::new(BACK_BUTTON, 346, "GUI:Back", "STT:LoadButtonBack").returning(2),
};

/// The main-menu `0xB7`: the page and the browser geometry its list, Load
/// and Back share.
#[derive(Debug, Clone)]
pub struct MainMenuSavedGameLayout {
    pub page: MenuPageLayout,
    /// The list window `0x525`: the template rectangle, which `0x0060B7A0`
    /// leaves in place outside a suspended game (`0x0060B7BC`).
    pub list_window: RectPx,
    pub browser: SavedSeedLayout,
}

/// Both main-menu browsers use the family column. The destination list and
/// edit come from the ordinary Save template (0x2B4). The list's paint surface
/// is one pixel wider and taller than its window, like every family list.
pub fn main_menu_saved_game_layout(
    mode: SavedSeedMode,
    width: u32,
    height: u32,
) -> MainMenuSavedGameLayout {
    let page = menu_page::compute_layout(&LOAD_SAVED_GAME_PAGE, width, height);
    saved_game_layout_on(mode, page, |_, rect| rect)
}

/// VERA's wide page (`[VERA] WideMainMenu=`): the panel as
/// [`menu_page::compute_wide_layout`] docks it, the list and the name moved
/// to the middle of the space left of it. None in a window no wider than
/// 4:3.
pub fn wide_main_menu_saved_game_layout(
    mode: SavedSeedMode,
    width: u32,
    height: u32,
) -> Option<MainMenuSavedGameLayout> {
    let page = menu_page::compute_wide_layout(&LOAD_SAVED_GAME_PAGE, width, height)?;
    Some(saved_game_layout_on(
        mode,
        page,
        MenuPageLayout::wide_content,
    ))
}

/// `mode`'s browser on `page`, its template rectangles where `placed` has
/// them.
fn saved_game_layout_on(
    mode: SavedSeedMode,
    mut page: MenuPageLayout,
    placed: impl Fn(&MenuPageLayout, RectPx) -> RectPx,
) -> MainMenuSavedGameLayout {
    if mode != SavedSeedMode::Load {
        page.buttons
            .retain(|button| matches!(button.id, LOAD_BUTTON | BACK_BUTTON));
    }
    let rect = |id| {
        let dlu = template(mode, id);
        geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h)
    };
    let list_window = rect(mode.template().1);
    let placed = |rect| placed(&page, rect);
    let button = |id| page.button_rect(id).expect("saved-game page button");
    let browser = SavedSeedLayout {
        screen: page.screen,
        dialog: page.screen,
        title: page.title,
        prompt: placed(rect(0x40C)),
        list: placed(RectPx::new(
            list_window.x,
            list_window.y,
            list_window.w + 1,
            list_window.h + 1,
        )),
        name_edit: (mode == SavedSeedMode::Save).then(|| placed(rect(0x526))),
        action: button(LOAD_BUTTON),
        convert: page.button_rect(CONVERT_BUTTON),
        load: None,
        delete: page.button_rect(DELETE),
        replays: page.button_rect(REPLAYS),
        back: button(BACK_BUTTON),
        blank: page.status_help,
        scale: page.scale,
    };
    MainMenuSavedGameLayout {
        list_window: placed(list_window),
        page,
        browser,
    }
}

vera20k_gui::scaled_rects!(MainMenuSavedGameLayout {
    page,
    list_window,
    browser
});

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn rect(values: &serde_json::Value) -> RectPx {
        let n = |i: usize| values[i].as_i64().unwrap() as i32;
        RectPx::new(n(0), n(1), n(2), n(3))
    }

    fn mode(id: u64) -> SavedSeedMode {
        match id {
            0xb7 => SavedSeedMode::Load,
            0x2b4 => SavedSeedMode::Save,
            0x2b5 => SavedSeedMode::Delete,
            _ => panic!("unexpected native resource"),
        }
    }

    #[test]
    fn main_menu_load_page_takes_the_family_rects() {
        let layout = main_menu_saved_game_layout(SavedSeedMode::Load, 800, 600);
        // 0x0060B7A0 leaves the template list in place outside a suspended
        // game; the browser list is its paint surface.
        assert_eq!(layout.list_window, RectPx::new(119, 127, 399, 304));
        assert_eq!(layout.browser.list, RectPx::new(119, 127, 400, 305));
        assert_eq!(layout.browser.title, RectPx::new(635, 9, 163, 18));
        assert_eq!(layout.browser.blank, RectPx::new(10, 578, 456, 21));
        assert_eq!(layout.browser.action, RectPx::new(644, 199, 156, 42));
        assert_eq!(layout.browser.back, RectPx::new(644, 535, 156, 42));
        assert_eq!(layout.browser.name_edit, None);
        let save = main_menu_saved_game_layout(SavedSeedMode::Save, 800, 600);
        assert!(save.browser.list.y + save.browser.list.h <= save.browser.name_edit.unwrap().y);
        assert!(save.browser.list.h < layout.browser.list.h);
        assert_eq!(save.page.button_rect(CONVERT_BUTTON), None);
    }

    #[test]
    fn the_load_page_stacks_delete_under_convert() {
        let layout = main_menu_saved_game_layout(SavedSeedMode::Load, 800, 600);
        let convert = layout.browser.convert.expect("the convert row");
        let delete = layout.browser.delete.expect("the delete row");
        // One column above Back, under Convert: VERA's third tile.
        assert_eq!(delete.x, convert.x);
        assert_eq!(delete.w, convert.w);
        assert!(delete.y > convert.y);
        assert!(delete.y + delete.h <= layout.browser.back.y);
        // Only Load has it: the Save and Delete modes keep their own rows.
        for mode in [SavedSeedMode::Save, SavedSeedMode::Delete] {
            assert_eq!(
                main_menu_saved_game_layout(mode, 800, 600).browser.delete,
                None,
                "{mode:?}"
            );
        }
    }

    #[test]
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn replays_follows_delete_only_on_the_load_page() {
        for layout in [
            main_menu_saved_game_layout(SavedSeedMode::Load, 800, 600),
            geom::fit_window(640, 480, |w, h| {
                main_menu_saved_game_layout(SavedSeedMode::Load, w, h)
            }),
            wide_main_menu_saved_game_layout(SavedSeedMode::Load, 1600, 900).unwrap(),
        ] {
            let delete = layout.browser.delete.unwrap();
            let replays = layout.browser.replays.unwrap();
            assert_eq!(Some(replays), layout.page.button_rect(REPLAYS));
            assert_eq!((replays.x, replays.w), (delete.x, delete.w));
            assert!(delete.y + delete.h <= replays.y);
            assert!(replays.y + replays.h <= layout.browser.back.y);
        }
        for mode in [SavedSeedMode::Save, SavedSeedMode::Delete] {
            assert!(
                main_menu_saved_game_layout(mode, 800, 600)
                    .browser
                    .replays
                    .is_none()
            );
        }
    }

    #[test]
    fn ordinary_controls_match_original_resource_bytes_and_native_placement() {
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/saved_game_layout.json",
        ))
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let mode = mode(case["dialog_id"].as_u64().unwrap());
            let control = case["control_id"].as_u64().unwrap();
            let source = template(mode, control as u16);
            assert_eq!(source, rect(&case["dlu_rect"]));
            assert_eq!(
                ordinary_rect(
                    source,
                    case["width"].as_i64().unwrap() as i32,
                    case["height"].as_i64().unwrap() as i32,
                ),
                rect(&case["rect"]),
                "dialog {mode:?}, control {control:x}"
            );
        }
    }

    /// The wide page docks the family panel and keeps every browser's list
    /// and name, and their sizes, in the middle of the space beside it.
    #[test]
    fn the_wide_page_centres_its_list_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            for mode in [
                SavedSeedMode::Load,
                SavedSeedMode::Save,
                SavedSeedMode::Delete,
            ] {
                let wide = wide_main_menu_saved_game_layout(mode, w, h).unwrap();
                let page = geom::fit_window(w, h, |w, h| main_menu_saved_game_layout(mode, w, h));
                let docked = menu_page::compute_wide_layout(&LOAD_SAVED_GAME_PAGE, w, h).unwrap();
                assert!(wide.page.is_wide(), "{w}x{h}");
                assert_eq!(wide.page.right_panel, docked.right_panel, "{w}x{h}");
                assert_eq!(wide.browser.scale, wide.page.scale, "{w}x{h}");
                assert_eq!(wide.browser.blank, wide.page.status_help, "{w}x{h}");
                assert_eq!(wide.browser.back, docked.button_rect(BACK_BUTTON).unwrap());
                assert_eq!(wide.browser.action, docked.button_rect(LOAD_BUTTON).unwrap());
                assert_eq!(wide.browser.convert, wide.page.button_rect(CONVERT_BUTTON));
                assert_eq!(wide.browser.convert.is_some(), mode == SavedSeedMode::Load);

                let step = wide.page.scale.factor().ceil() as i32 + 1;
                let mut parts = vec![
                    (wide.list_window, page.list_window),
                    (wide.browser.list, page.browser.list),
                ];
                parts.extend(wide.browser.name_edit.zip(page.browser.name_edit));
                assert_eq!(parts.len() == 3, mode == SavedSeedMode::Save);
                for (placed, centred) in parts {
                    assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                    assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                    assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                    assert!(placed.x + placed.w < wide.page.right_panel.top.x, "{w}x{h}");
                }
            }
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(wide_main_menu_saved_game_layout(SavedSeedMode::Load, w, h).is_none());
        }
    }
}
