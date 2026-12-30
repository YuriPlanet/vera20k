//! VERA's Mix Mods page, opened by Mix Mods on the Mods page
//! ([`crate::ui::mods_shell`]) and shaped like it: the installed mods, those in
//! the mix first in load order, Add to Mix (or Remove from Mix), Play Mix and
//! Back (docs/en/modding.md). A mod that is added goes last, so the order needs
//! no buttons of its own.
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
/// Play what is in the mix.
pub const PLAY: u16 = 0x7E4C;
pub const BACK: u16 = 0x7E4D;

/// The caption over the list, and the list's status help.
pub const PROMPT_KEY: &str = "VERA:MixModsPrompt";

pub const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: "VERA:MixMods",
    stacked: &[
        MenuPageButtonSpec::new(ADD, 122, "VERA:MixAdd", "VERA:MixAddHelp"),
        MenuPageButtonSpec::new(PLAY, 149, "VERA:MixPlay", "VERA:MixPlayHelp"),
    ],
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

pub fn nodes() -> NodeSpec {
    mods_shell::nodes_of(&PAGE, PROMPT_KEY).child(mods_shell::warning_node())
}

pub fn compute_layout(screen_w: u32, screen_h: u32) -> ModsLayout {
    mods_shell::layout_of(&PAGE, screen_w, screen_h)
}

pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<ModsLayout> {
    mods_shell::wide_layout_of(&PAGE, screen_w, screen_h)
}
