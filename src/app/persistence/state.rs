//! Leaf persistence state: process-lifetime save repository, pending UI load,
//! autosave schedule, and load error enum.

use std::path::{Path, PathBuf};

use crate::app::persistence::autosave::Autosave;
use crate::sim::snapshot::repository::SaveRepository;
use crate::sim::snapshot::storage as save_storage;
use crate::sim::snapshot::{SnapshotError, SnapshotRestoreError};

/// Process-lifetime save-game state owned by the app persistence domain.
pub(crate) struct PersistenceState {
    /// MainTick55DBCD's process-global ABCE08. It is deliberately outside
    /// the saved Scenario and survives a same-mission restart.
    initial_campaign_save_attempted: bool,
    /// The one UI load awaiting its loading frame and subsequent redraw.
    pub(crate) pending_load: Option<PendingSavedGameLoad>,
    pub(crate) repository: SaveRepository,
    /// The opt-in autosave's schedule (`[VERA] AutosaveMinutes=`).
    pub(crate) autosave: Autosave,
}

impl PersistenceState {
    /// `save_compression` is the player's `[VERA] SaveCompression=`
    /// (`RetailOptionsProfile::save_compression`): retail saves stay
    /// byte-for-byte unless the player opts in.
    pub(crate) fn new(save_compression: bool) -> Self {
        let storage = if save_compression {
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
    pub(crate) fn arm_initial_campaign_save(&mut self) {
        self.initial_campaign_save_attempted = false;
    }

    /// Successful campaign content load67F7C1 suppresses a new initial save.
    pub(crate) fn loaded_campaign(&mut self) {
        self.initial_campaign_save_attempted = true;
    }

    /// 55DBCD..55DC92 stores the latch before IO; failure must not retry each frame.
    pub(crate) fn take_initial_campaign_save(&mut self, campaign: bool) -> bool {
        if !campaign || self.initial_campaign_save_attempted {
            return false;
        }
        self.initial_campaign_save_attempted = true;
        true
    }

    pub(crate) fn initial_campaign_save_pending(&self, campaign: bool) -> bool {
        campaign && !self.initial_campaign_save_attempted
    }

    /// A one-shot production capture uses its own new directory, so the
    /// ordinary save command cannot replace a player's existing saves.
    pub(crate) fn isolate_capture_saves(&mut self, directory: &Path) -> std::io::Result<()> {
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

pub(crate) struct PendingSavedGameLoad {
    path: PathBuf,
    presented: bool,
}

impl PendingSavedGameLoad {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            presented: false,
        }
    }

    pub(crate) fn is_presented(&self) -> bool {
        self.presented
    }

    pub(crate) fn advance(&mut self, present: impl FnOnce() -> bool) -> Option<&Path> {
        if !self.presented {
            self.presented = present();
            return None;
        }
        Some(self.path.as_path())
    }
}

#[cfg(feature = "dev-overlays")]
pub(crate) fn quickload(
    platform: &crate::app::PlatformState,
    persistence: &mut PersistenceState,
) {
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
pub(crate) fn request_saved_game_load(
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
pub(crate) enum PreparedLoadError {
    #[error("could not read save file: {0}")]
    ReadFile(#[source] std::io::Error),
    #[error("a network match cannot load a saved game")]
    NetworkMatch,
    // The three `#[cfg(test)]` variants belong to the headless same-content
    // fixture route; saved-resource preparation rebuilds those inputs.
    #[cfg(test)]
    #[error("no active simulation to restore")]
    MissingCurrentSimulation,
    #[cfg(test)]
    #[error("active world has no authoritative source-map digest")]
    MissingMapHash,
    #[error("active rules are unavailable")]
    MissingRules,
    #[cfg(test)]
    #[error("no resolved_terrain available")]
    MissingTerrainTemplate,
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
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
            PlayerSavePrepareError::Restore(source) => Self::Restore(source),
            PlayerSavePrepareError::FactoryState(source) => Self::FactoryState(source),
            PlayerSavePrepareError::Resources(message) => Self::Resources(message),
            PlayerSavePrepareError::Rules(source) => Self::Rules(source),
            PlayerSavePrepareError::Terrain(source) => Self::Terrain(source),
        }
    }
}
