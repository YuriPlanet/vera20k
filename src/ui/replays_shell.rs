use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::menu_page::{MenuPageButtonSpec, MenuPageSpec};

pub(crate) const DIALOG: DialogResourceId = DialogResourceId(0x7FA2);
pub(crate) const WATCH: u16 = 0x0745;
pub(crate) const BACK: u16 = 0x0686;

pub(crate) const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DIALOG,
    title_key: "VERA:Replays",
    stacked: &[MenuPageButtonSpec::new(
        WATCH,
        122,
        "VERA:WatchReplay",
        "VERA:WatchReplayHelp",
    )],
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:Back", "STT:MsnDltButtonBack"),
};

pub(crate) fn nodes() -> vera20k_gui::NodeSpec {
    crate::ui::movies_credits_shell::list_nodes(&PAGE, "VERA:NoRecentReplays")
}
