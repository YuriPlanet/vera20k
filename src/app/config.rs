//! VERA's `config.toml` as this launch read it (`AppState::config`): the
//! game and settings folders, the mod, the INI roots and the graphics,
//! gameplay and profile options (`util::config::GameConfig`).
//! `App::initialize` loads it once at start-up and nothing changes it
//! after.

use crate::render::locomotor_visual::HighTerrainLift;
use crate::util::config::GameConfig;

/// The loaded `config.toml`, read-only after start-up.
pub struct Config {
    /// Loaded GameConfig — missing config.toml falls back to the executable
    /// root; `None` only when config loading or executable-root discovery
    /// fails. Set once at process start from `GameConfig::load()`; not
    /// mutated afterwards.
    game_config: Option<GameConfig>,
    /// Keep external option writers out until this game session closes.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    profile_lock: Option<std::fs::File>,
}

impl Config {
    /// The config start-up loaded, or `None` when loading it failed.
    pub fn new(game_config: Option<GameConfig>) -> Self {
        Self {
            game_config,
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            profile_lock: None,
        }
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub fn with_profile_lock(mut self, lock: Option<std::fs::File>) -> Self {
        self.profile_lock = lock;
        self
    }

    /// The loaded GameConfig; `None` only when config loading or
    /// executable-root discovery failed.
    pub fn game_config(&self) -> Option<&GameConfig> {
        self.game_config.as_ref()
    }

    /// Client presentation preference; the simulation never reads this option.
    pub fn translucent_fog_enabled(&self) -> bool {
        self.game_config
            .as_ref()
            .is_some_and(|config| config.graphics.translucent_fog)
    }

    /// Where buildings on high terrain draw and are picked (`[graphics]
    /// high_terrain_building_lift`); as gamemd draws them without a config.
    /// Client presentation preference; the simulation never reads it.
    pub fn high_terrain_building_lift(&self) -> HighTerrainLift {
        if self
            .game_config
            .as_ref()
            .is_some_and(|config| config.graphics.high_terrain_building_lift)
        {
            HighTerrainLift::TileRow
        } else {
            HighTerrainLift::Native
        }
    }

    /// Whether a match freezes while the window is not in front
    /// (`[gameplay] pause_on_focus_loss`, `WindowFocus`); off without a
    /// config.
    pub fn pauses_on_focus_loss(&self) -> bool {
        self.game_config
            .as_ref()
            .is_some_and(|config| config.gameplay.pause_on_focus_loss)
    }
}

/// The game folder map lookups start from: the configured one, else the
/// asset manager's.
pub fn ra2_dir<'a>(
    config: &'a Config,
    process_assets: &'a crate::app::process_assets::ProcessAssets,
) -> Option<&'a std::path::Path> {
    config
        .game_config()
        .map(|config| config.paths.ra2_dir.as_path())
        .or_else(|| process_assets.manager().map(|assets| assets.ra2_dir()))
}
