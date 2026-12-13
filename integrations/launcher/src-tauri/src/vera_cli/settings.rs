//! Scope launcher choices to the child. The game owns VERA.INI, including
//! edits made in Options while a match is running.
use crate::config::{EngineSettings, clamp_input_delay_ticks, vera_config_root};
use std::process::Command;

pub(crate) fn game_directory(cmd: &mut Command, exe: &str, game: &str) {
    cmd.env("VERA20K_SETTINGS_DIR", vera_config_root(Some(exe)));
    cmd.env("VERA20K_GAME_DIR", game);
}

pub(crate) fn launch_settings(cmd: &mut Command, name: &str, settings: &EngineSettings) {
    if !name.trim().is_empty() {
        cmd.env("VERA20K_PLAYER_NAME", name.trim());
    }
    cmd.env(
        "VERA20K_INPUT_DELAY_TICKS",
        clamp_input_delay_ticks(settings.input_delay_ticks).to_string(),
    );
    for (key, value) in [
        ("VERA20K_EXTRA_ANIMATIONS", settings.extra_animations),
        ("VERA20K_TRANSLUCENT_FOG", settings.translucent_fog),
        (
            "VERA20K_HIGH_TERRAIN_BUILDING_LIFT",
            settings.high_terrain_building_lift,
        ),
        ("VERA20K_PAUSE_ON_FOCUS_LOSS", settings.pause_on_focus_loss),
    ] {
        cmd.env(key, value.to_string());
    }
}
