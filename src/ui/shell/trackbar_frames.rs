//! The shell's trackbar windows and the frame each draws with, which the
//! renderer's shell chrome (`render::skirmish_shell_chrome`) paints and the
//! layouts size their sliders to.

/// The trackbar windows the shell paints, `(width, height, plaque reserve)`,
/// each with its own frame entry. Retail paints the main-menu shell's sliders
/// one pixel wider and taller than the template conversion
/// (`ui::shell::geom::child_window`): Skirmish `0x102` and the Options audio
/// sliders 129x22, Generate Map's Players 226x22, the Options plain sliders
/// 181x22, the shell's Sound Options `0xD6` volumes 261x22. The in-game B8
/// and BBB sliders keep their 263x21 and 192x21. The network setup dialogs
/// BC/BD/C2/C9 place their speed, credits and units sliders at 129x21 and the
/// co-op difficulty slider at 266x22, or 266x21 on WOL's host C2
/// (`0x0060B950` placement, `tools/storage_oracle/lan_lobby.json`).
pub const TRACKBAR_FRAMES: [(i32, i32, i32); 14] = [
    (129, 22, 50),
    (226, 22, 50),
    (263, 21, 50),
    (181, 22, 0),
    (181, 22, 50),
    (192, 21, 0),
    (261, 22, 50),
    (129, 21, 50),
    (266, 22, 0),
    (266, 21, 0),
    // The online pause menu FF's Connection and Game Speed (60B7A0).
    (210, 21, 50),
    // VERA's room's team bar: Teams and Room size, half again as wide as
    // the room's own 129x21 (`ui::multiplayer_setup`).
    (194, 21, 50),
    (crate::ui::shell::modal::ONLINE_CREATE_PLAYERS_WIDTH, 21, 50),
    // VERA's skirmish Game Options choice sliders (Super Weapon Set, Crate
    // Frequency), which name their choice beside the track instead of in
    // the plaque (`ui::skirmish_shell::game_options`).
    (129, 21, 0),
];

/// The [`TRACKBAR_FRAMES`] slot of a `width` x `height` trackbar window, with
/// or without the value plaque.
pub fn trackbar_frame_slot(plaque: bool, width: i32, height: i32) -> Option<usize> {
    TRACKBAR_FRAMES
        .iter()
        .position(|&(w, h, reserve)| (w, h, reserve > 0) == (width, height, plaque))
}

/// The [`TRACKBAR_FRAMES`] slot of a `width` x `height` trackbar window
/// drawn at `scale`. Below the shell's own size (VERA's team bar draws its
/// controls at 78%) the window's size rounds back from its authored one by
/// a pixel or two, so it takes the frame of the nearest window within two
/// pixels each way.
pub fn drawn_trackbar_frame_slot(
    plaque: bool,
    width: i32,
    height: i32,
    scale: crate::ui::shell::geom::ShellScale,
) -> Option<usize> {
    if scale.factor() >= 1.0 {
        return trackbar_frame_slot(plaque, width, height);
    }
    TRACKBAR_FRAMES
        .iter()
        .enumerate()
        .filter(|&(_, &(w, h, reserve))| {
            (reserve > 0) == plaque && (w - width).abs() <= 2 && (h - height).abs() <= 2
        })
        .min_by_key(|&(_, &(w, h, _))| (w - width).abs() + (h - height).abs())
        .map(|(slot, _)| slot)
}
