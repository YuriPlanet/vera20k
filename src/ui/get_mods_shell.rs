//! VERA's Get Mods page, opened by Get Mods on the Mods page
//! ([`crate::ui::mods_shell`]) and shaped like it: the mods of the library,
//! what the selected one says of itself, and Download (Update, or Uninstall
//! for what is installed) and Back
//! (docs/en/modding.md).
//!
//! The rows belong to `app::mod_library`; this is the page's shape.

use crate::ui::mods_shell::{self, ModsLayout};
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::menu_page::{MenuPageButtonSpec, MenuPageSpec};
use vera20k_gui::NodeSpec;

/// Not a retail dialog, like the Mods page's.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7E05);
pub const DOWNLOAD: u16 = 0x7E48;
pub const BACK: u16 = 0x7E49;

/// The caption over the list, and the list's status help.
pub const PROMPT_KEY: &str = "VERA:GetModsPrompt";

pub const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: "VERA:GetMods",
    stacked: &[MenuPageButtonSpec::new(
        DOWNLOAD,
        122,
        "VERA:Download",
        "VERA:GetModsDownloadHelp",
    )],
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

pub fn nodes() -> NodeSpec {
    mods_shell::nodes_of(&PAGE, PROMPT_KEY)
}

pub fn compute_layout(screen_w: u32, screen_h: u32) -> ModsLayout {
    mods_shell::layout_of(&PAGE, screen_w, screen_h)
}

pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<ModsLayout> {
    mods_shell::wide_layout_of(&PAGE, screen_w, screen_h)
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn download_hit_box_matches_the_button_in_both_layouts() {
        for layout in [
            compute_layout(800, 600),
            compute_wide_layout(1920, 1080).unwrap(),
        ] {
            let button = layout.page.button_rect(DOWNLOAD).unwrap();
            assert_eq!(layout.rect_of(DOWNLOAD), Some(button));
            assert_ne!(layout.rect_of(mods_shell::WARNING_TEXT), Some(button));
        }
    }
}
