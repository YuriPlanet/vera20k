//! VERA's `VERA.INI` as this launch read it (`AppState::config`): the
//! game and settings folders, the mod, the INI roots and the graphics,
//! gameplay and profile options (`util::config::GameConfig`).
//! `App::initialize` loads it once at start-up and nothing changes it
//! after.

use crate::render::locomotor_visual::HighTerrainLift;
use crate::sim::scenario_session::ScenarioSession;
use crate::util::config::GameConfig;
use crate::util::play_profiles::ActiveModProfile;

/// The loaded `VERA.INI`, read-only after start-up.
pub struct Config {
    /// Loaded GameConfig — missing VERA.INI falls back to the executable
    /// root; `None` only when config loading or executable-root discovery
    /// fails. Set once at process start from `GameConfig::load()`; not
    /// mutated afterwards.
    game_config: Option<GameConfig>,
    /// Active mod context (and optional mod-shipped `veraprofile.json`) for
    /// Play Profiles, read once at start-up and immutable for the launch.
    active_mod_profile: Option<ActiveModProfile>,
    /// Keep external option writers out until this game session closes.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    profile_lock: Option<std::fs::File>,
}

impl Config {
    /// The config start-up loaded, or `None` when loading it failed.
    pub fn new(game_config: Option<GameConfig>) -> Self {
        Self {
            game_config,
            active_mod_profile: None,
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            profile_lock: None,
        }
    }

    pub fn with_active_mod_profile(mut self, active_mod_profile: Option<ActiveModProfile>) -> Self {
        self.active_mod_profile = active_mod_profile;
        self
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

    /// Active mod context and optional shipped Play Profile for this launch.
    pub fn active_mod_profile(&self) -> Option<&ActiveModProfile> {
        self.active_mod_profile.as_ref()
    }

    /// The room or skirmish sets the default for every player. The local
    /// preference can still enable translucent rendering in other games.
    pub fn translucent_fog_enabled(&self, session: &ScenarioSession) -> bool {
        let match_fog = session.uses_match_fog();
        self.game_config.as_ref().map_or(match_fog, |config| {
            config.graphics.translucent_shroud(match_fog)
        })
    }

    /// Share the visibility decision across selection, objects, effects and radar.
    pub fn fog_conceals_objects(&self, session: &ScenarioSession) -> bool {
        let match_fog = session.uses_match_fog();
        self.game_config.as_ref().map_or(match_fog, |config| {
            config.graphics.conceals_objects(match_fog, session.game_options().fog_of_war)
        })
    }

    /// The local skirmish radar overlay is a presentation setting.
    pub fn radar_coverage_enabled(&self) -> bool {
        self.game_config
            .as_ref()
            .is_some_and(|config| config.graphics.radar_coverage == Some(true))
    }

    pub fn unit_command_panel_enabled(&self) -> bool {
        self.game_config
            .as_ref()
            .is_some_and(|config| config.graphics.unit_command_panel == Some(true))
    }

    /// Where buildings on high terrain draw and are picked (`[VERA]
    /// HighTerrainBuildingLift`); as gamemd draws them without a config.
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
    /// (`[VERA] PauseOnFocusLoss`, `WindowFocus`); off without a
    /// config.
    pub fn pauses_on_focus_loss(&self) -> bool {
        self.game_config
            .as_ref()
            .is_some_and(|config| config.gameplay.pause_on_focus_loss)
    }

    /// Replay segment retention policy (`[VERA] CompressReplays`,
    /// `ReplayKeepSegments`, `ReplayKeepPlain`). Without a config the
    /// compatibility default applies (compress on, 20/5).
    pub fn replay_config(&self) -> crate::util::config::ReplayConfig {
        self.game_config
            .as_ref()
            .map(|config| config.replay)
            .unwrap_or_default()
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
