//! VERA's Mix Mods page, opened by Mix Mods on the Mods page
//! ([`crate::ui::mods_shell`]) and shaped like it: the installed mods, those in
//! the mix first in load order, Add to Mix (or Remove from Mix), Move Up, Move
//! Down, Create Mix and Back (docs/en/modding.md). A mod that is added goes
//! last; Move Up and Move Down change its place in the mix.
//!
//! The rows and the mix belong to `app::mods`; this is the page's shape.

use crate::ui::mods_shell::{self, ModsLayout};
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::menu_page::{MenuPageButtonSpec, MenuPageSpec};
use vera20k_gui::NodeSpec;

/// Not a retail dialog, like the Mods page's.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7E06);
/// Put the selected mod in the mix, last, or take it out.
pub const ADD: u16 = 0x7E4B;
/// Move the selected mod earlier in the mix's load order.
pub const MOVE_UP: u16 = 0x7E4E;
/// Move the selected mod later in the mix's load order.
pub const MOVE_DOWN: u16 = 0x7E4F;
/// Name what is in the mix and make it a row of the Mods page.
pub const CREATE: u16 = 0x7E4C;
pub const BACK: u16 = 0x7E4D;

/// The caption over the list, and the list's status help.
pub const PROMPT_KEY: &str = "VERA:MixModsPrompt";

pub const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: "VERA:MixMods",
    stacked: &[
        MenuPageButtonSpec::new(ADD, 122, "VERA:MixAdd", "VERA:MixAddHelp"),
        MenuPageButtonSpec::new(MOVE_UP, 149, "VERA:MixMoveUp", "VERA:MixMoveUpHelp"),
        MenuPageButtonSpec::new(MOVE_DOWN, 176, "VERA:MixMoveDown", "VERA:MixMoveDownHelp"),
        MenuPageButtonSpec::new(CREATE, 203, "VERA:MixCreate", "VERA:MixCreateHelp"),
    ],
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

pub fn nodes() -> NodeSpec {
    mods_shell::nodes_of(&PAGE, PROMPT_KEY)
        .child(mods_shell::warning_node())
        .children(mods_shell::name_dialog_nodes())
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
    fn the_buttons_and_the_warning_have_their_own_places_in_both_layouts() {
        for layout in [
            compute_layout(800, 600),
            compute_wide_layout(1920, 1080).unwrap(),
        ] {
            let [add, up, down, create, back] =
                [ADD, MOVE_UP, MOVE_DOWN, CREATE, BACK].map(|id| layout.rect_of(id).unwrap());
            assert_eq!(layout.page.button_rect(ADD), Some(add));
            assert!(
                add.y + add.h <= up.y
                    && up.y + up.h <= down.y
                    && down.y + down.h <= create.y
                    && create.y + create.h <= back.y
            );
            let warning = layout.rect_of(mods_shell::WARNING_TEXT).unwrap();
            assert!(warning.x + warning.w <= add.x && warning.y + warning.h <= layout.prompt.y);
        }
    }
}
