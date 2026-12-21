//! Game-speed bounds and presets shared by command records, the network
//! handshake and the simulation's `GameOptions`.
//!
//! The full `GameOptions` record, including its INI reader, stays in
//! `vera20k-sim-base`, which re-exports these pure values from here.

/// Highest stored value emitted by the retail in-game speed trackbar.
pub const IN_GAME_OPTIONS_MAX_SPEED: u8 = 6;

/// VERA's 90-tick preset. Keep 0..=7 available for their original meanings in
/// rules, saves and replays; 7 is still the native SpeedNormalize table column.
pub const GAME_SPEED_90_TPS: u8 = 8;

pub const fn is_selectable_game_speed(speed: u8) -> bool {
    speed <= IN_GAME_OPTIONS_MAX_SPEED || speed == GAME_SPEED_90_TPS
}

/// Whether a match can run at stored `speed`: SpeedNormalize
/// ([`GameOptions::speed_normalize`]) has a table column for it (0..=7), or it
/// is VERA's 90-tick preset. The menus offer fewer
/// ([`is_selectable_game_speed`]).
pub const fn is_stored_game_speed(speed: i32) -> bool {
    matches!(speed, 0..=7) || speed == GAME_SPEED_90_TPS as i32
}

/// Bound a raw setting for the dialog and wall-clock consumers, preserving
/// VERA's extra preset as well as every existing selectable stored value.
pub const fn clamp_game_speed(speed: i32) -> u8 {
    if speed == GAME_SPEED_90_TPS as i32 {
        GAME_SPEED_90_TPS
    } else if speed < 0 {
        0
    } else if speed > IN_GAME_OPTIONS_MAX_SPEED as i32 {
        IN_GAME_OPTIONS_MAX_SPEED
    } else {
        speed as u8
    }
}
