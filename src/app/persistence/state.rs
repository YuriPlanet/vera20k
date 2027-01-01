//! Leaf persistence state: process-lifetime save repository, pending UI load,
//! autosave schedule, and load error enum.

use std::path::{Path, PathBuf};

use crate::app::persistence::autosave::Autosave;
use crate::sim::snapshot::repository::SaveRepository;
use crate::sim::snapshot::storage as save_storage;
use crate::sim::snapshot::{SnapshotError, SnapshotRestoreError};

/// Process-lifetime save-game state owned by the app persistence domain.
pub struct PersistenceState {
    /// MainTick55DBCD's process-global ABCE08. It is deliberately outside
    /// the saved Scenario and survives a same-mission restart.
    initial_campaign_save_attempted: bool,
    /// The one UI load awaiting its loading frame and subsequent redraw.
    pub pending_load: Option<PendingSavedGameLoad>,
    pub repository: SaveRepository,
    /// The opt-in autosave's schedule (`[VERA] AutosaveMinutes=`).
    pub autosave: Autosave,
}

impl PersistenceState {
    /// `save_compression` is the player's `[VERA] SaveCompression=`
    /// (`RetailOptionsProfile::save_compression`): retail saves stay
    /// byte-for-byte unless the player opts in. Horizon always compresses
    /// snapshots to keep SD-card writes small.
    pub fn new(save_compression: bool) -> Self {
        let storage = if save_compression || cfg!(target_os = "horizon") {
            save_storage::StorageMode::Zlib
        } else {
            save_storage::StorageMode::Plain
        };
        Self {
            initial_campaign_save_attempted: false,
            pending_load: None,
            repository: SaveRepository::new().with_storage(storage),
            autosave: Autosave::default(),
        }
    }

    /// CampaignDialog52F28B and successful MapSelect5AE126 arm one attempt.
    pub fn arm_initial_campaign_save(&mut self) {
        self.initial_campaign_save_attempted = false;
    }

    /// Successful campaign content load67F7C1 suppresses a new initial save.
    pub fn loaded_campaign(&mut self) {
        self.initial_campaign_save_attempted = true;
    }

    /// 55DBCD..55DC92 stores the latch before IO; failure must not retry each frame.
    pub fn take_initial_campaign_save(&mut self, campaign: bool) -> bool {
        if !campaign || self.initial_campaign_save_attempted {
            return false;
        }
        self.initial_campaign_save_attempted = true;
        true
    }

    pub fn initial_campaign_save_pending(&self, campaign: bool) -> bool {
        campaign && !self.initial_campaign_save_attempted
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_initial_campaign_save_attempted_for_test(&mut self, attempted: bool) {
        self.initial_campaign_save_attempted = attempted;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn initial_campaign_save_attempted_for_test(&self) -> bool {
        self.initial_campaign_save_attempted
    }

    /// A one-shot production capture uses its own new directory, so the
    /// ordinary save command cannot replace a player's existing saves.
    pub fn isolate_capture_saves(&mut self, directory: &Path) -> std::io::Result<()> {
        if self.repository.directory() == directory {
            return Ok(());
        }
        std::fs::create_dir(directory)?;
        // A capture keeps the player's chosen storage form, as it keeps the
        // rest of the retained profile.
        self.repository = SaveRepository::at(directory).with_storage(self.repository.storage());
        Ok(())
    }
}

pub struct PendingSavedGameLoad {
    path: PathBuf,
    presented: bool,
}

impl PendingSavedGameLoad {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            presented: false,
        }
    }

    pub fn is_presented(&self) -> bool {
        self.presented
    }

    pub fn advance(&mut self, present: impl FnOnce() -> bool) -> Option<&Path> {
        if !self.presented {
            self.presented = present();
            return None;
        }
        Some(self.path.as_path())
    }
}

#[cfg(feature = "dev-overlays")]
pub fn quickload(platform: &crate::app::PlatformState, persistence: &mut PersistenceState) {
    let path = match persistence.repository.quickload_path_by_modified_time() {
        Some(p) => p,
        None => {
            log::warn!(
                "Quickload: no save files found in {}/",
                persistence.repository.directory().display()
            );
            return;
        }
    };
    request_saved_game_load(platform, persistence, path);
}

/// LoadOptions559D60 shows F0 before LoadGame67E440. Returning after that
/// frame gives the browser a paint opportunity before synchronous restoration.
pub fn request_saved_game_load(
    platform: &crate::app::PlatformState,
    persistence: &mut PersistenceState,
    path: PathBuf,
) {
    if persistence.pending_load.is_none() {
        persistence.pending_load = Some(PendingSavedGameLoad::new(path));
        platform.window.request_redraw();
    }
}

/// Every failure that can prevent an in-scenario snapshot from being committed.
#[derive(Debug, thiserror::Error)]
pub enum PreparedLoadError {
    #[error("could not read save file: {0}")]
    ReadFile(#[source] std::io::Error),
    #[error("a network match cannot load a saved game")]
    NetworkMatch,
    // The three same-content fixture variants belong to the headless
    // fixture route; saved-resource preparation rebuilds those inputs.
    #[error("no active simulation to restore")]
    MissingCurrentSimulation,
    #[error("active world has no authoritative source-map digest")]
    MissingMapHash,
    #[error("active rules are unavailable")]
    MissingRules,
    #[error("no resolved_terrain available")]
    MissingTerrainTemplate,
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    #[error(transparent)]
    Migration(#[from] crate::sim::snapshot::migration::MigrationError),
    #[error(transparent)]
    Restore(SnapshotRestoreError),
    #[error(transparent)]
    FactoryState(#[from] crate::sim::production::FactoryRestoreError),
    #[error("invalid saved sidebar order: {0}")]
    SidebarOrder(String),
    #[error("invalid saved tactical view: {0}")]
    TacticalView(String),
    #[error("saved game resources are unavailable: {0}")]
    Resources(String),
    #[error(transparent)]
    Rules(#[from] crate::rules::error::RulesError),
    #[error(transparent)]
    Terrain(#[from] crate::map::resolved_terrain::SavedTerrainError),
    #[error(transparent)]
    LocalView(#[from] crate::sim::snapshot::saved_local_view::SavedLocalViewError),
    #[error(transparent)]
    RadarEvents(#[from] crate::render::radar::SavedRadarEventsError),
}

impl From<SnapshotRestoreError> for PreparedLoadError {
    fn from(error: SnapshotRestoreError) -> Self {
        match error {
            SnapshotRestoreError::Factory(source) => Self::FactoryState(source),
            other => Self::Restore(other),
        }
    }
}

impl From<crate::sim::snapshot::player_restore::PlayerSavePrepareError> for PreparedLoadError {
    fn from(error: crate::sim::snapshot::player_restore::PlayerSavePrepareError) -> Self {
        use crate::sim::snapshot::player_restore::PlayerSavePrepareError;
        match error {
            PlayerSavePrepareError::Snapshot(source) => Self::Snapshot(source),
            PlayerSavePrepareError::Migration(source) => Self::Migration(source),
            PlayerSavePrepareError::Restore(source) => Self::Restore(source),
            PlayerSavePrepareError::FactoryState(source) => Self::FactoryState(source),
            PlayerSavePrepareError::Resources(message) => Self::Resources(message),
            PlayerSavePrepareError::Rules(source) => Self::Rules(source),
            PlayerSavePrepareError::Terrain(source) => Self::Terrain(source),
        }
    }
}
