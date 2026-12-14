// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Save-game directory repository and transactional save-file migration.
//!
//! Owns every save-directory filesystem operation (named writes, autosave,
//! staged overwrites, browser metadata scans, quickload selection, and
//! backed-up layout conversion). Simulation ticks never touch this owner;
//! player save/load commands and frozen save-compatibility tests share it.

use std::io;
use std::path::{Path, PathBuf};

use crate::sim::snapshot::migration::{self, MigrationError};
use crate::sim::snapshot::{
    GameSnapshot, GameSnapshotHeader, SnapshotError, storage as save_storage,
};
use crate::util::file_system;
use crate::util::time::SystemTime;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
const DEFAULT_SAVES_DIRECTORY: &str = "saves";
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const DEFAULT_SAVES_DIRECTORY: &str = "/saves";

/// Filename for VERA's opt-in autosave slot (`[VERA] AutosaveMinutes=`).
pub const AUTOSAVE_FILE_NAME: &str = "autosave.sav";

/// One valid row in the save-game list.
pub struct SaveEntry {
    pub path: PathBuf,
    pub header: GameSnapshotHeader,
}

/// Filesystem stage that failed while writing a named save. Only the
/// `dev-overlays` save log reads it.
#[cfg(any(feature = "dev-overlays", test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveWriteStage {
    CreateDirectory,
    WriteFile,
}

/// Save write failure retaining the old caller-visible stage distinction.
#[derive(Debug)]
pub struct SaveWriteError {
    #[cfg(any(feature = "dev-overlays", test, feature = "test-support"))]
    stage: SaveWriteStage,
    source: io::Error,
}

impl SaveWriteError {
    fn write_file(source: io::Error) -> Self {
        Self {
            #[cfg(any(feature = "dev-overlays", test, feature = "test-support"))]
            stage: SaveWriteStage::WriteFile,
            source,
        }
    }

    pub fn io_error(&self) -> &io::Error {
        &self.source
    }

    #[cfg(any(feature = "dev-overlays", test, feature = "test-support"))]
    pub fn stage(&self) -> SaveWriteStage {
        self.stage
    }
}

impl std::fmt::Display for SaveWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.source.fmt(formatter)
    }
}

impl std::error::Error for SaveWriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SaveMigrationError {
    #[error("enter a description for the converted save")]
    InvalidName,
    #[error("the generated save filename is already in use")]
    NameExists,
    #[error("the selected slot is the original save")]
    SourceTarget,
    #[error("could not read the original save: {0}")]
    Read(#[source] io::Error),
    #[error("this save is outside the repository or has an unsupported layout")]
    Unsupported,
    #[error("could not read the original header: {0}")]
    Header(#[from] SnapshotError),
    #[error("could not write the save backup: {0}")]
    Backup(#[source] io::Error),
    #[error(transparent)]
    Convert(#[from] MigrationError),
    #[error("could not write the converted save: {0}")]
    Write(#[source] io::Error),
}

impl From<SaveWriteError> for SaveMigrationError {
    fn from(error: SaveWriteError) -> Self {
        error.source.into()
    }
}

impl From<io::Error> for SaveMigrationError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::AlreadyExists {
            Self::NameExists
        } else {
            Self::Write(error)
        }
    }
}

impl SaveMigrationError {
    pub fn message_key(&self) -> &'static str {
        match self {
            Self::InvalidName => "VERA:SaveConversionInvalidName",
            Self::NameExists => "VERA:SaveConversionNameExists",
            Self::SourceTarget => "VERA:SaveConversionSourceTarget",
            Self::Read(_) => "VERA:SaveConversionReadFailed",
            Self::Backup(_) => "VERA:SaveConversionBackupFailed",
            Self::Convert(MigrationError::InvalidTunnelTransit(_)) => "VERA:SaveConversionTunnel",
            Self::Write(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                ) =>
            {
                "VERA:SaveConversionSlotHelp"
            }
            Self::Write(_) => "VERA:SaveConversionWriteFailed",
            Self::Unsupported | Self::Header(_) | Self::Convert(_) => "VERA:SaveConversionFailed",
        }
    }
}

/// Concrete owner of the save directory and every operation performed in it.
pub struct SaveRepository {
    directory: PathBuf,
    storage: save_storage::StorageMode,
}

impl SaveRepository {
    pub fn new() -> Self {
        Self {
            directory: PathBuf::from(DEFAULT_SAVES_DIRECTORY),
            storage: save_storage::StorageMode::Plain,
        }
    }

    pub fn at(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            storage: save_storage::StorageMode::Plain,
        }
    }

    /// Choose how newly written saves are stored. Plain is the original
    /// byte-for-byte form; Zlib keeps the header clear and compresses the body.
    pub fn with_storage(mut self, storage: save_storage::StorageMode) -> Self {
        self.storage = storage;
        self
    }

    pub fn storage(&self) -> save_storage::StorageMode {
        self.storage
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Read a save as the bincode stream the loader expects, decoding a
    /// compressed body when present. Plain and older saves pass through.
    pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let bytes = file_system::read(path)?;
        save_storage::decode(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Encode bytes for the configured storage form before they reach disk.
    fn stored(&self, bytes: &[u8]) -> Result<Vec<u8>, SaveWriteError> {
        save_storage::encode(bytes, self.storage)
            .map_err(|error| SaveWriteError::write_file(io::Error::other(error)))
    }

    /// A slot's display description is stored verbatim. Only its generated
    /// filename trims whitespace, replaces reserved characters and caps length.
    pub fn filename_part(description: &str) -> Option<String> {
        let trimmed = description.trim();
        if trimmed.is_empty() {
            return None;
        }
        #[cfg(target_os = "horizon")]
        {
            Some(horizon_filename_part(trimmed))
        }
        #[cfg(not(target_os = "horizon"))]
        Some(
            trimmed
                .chars()
                .take(64)
                .map(|ch| match ch {
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                    ch if ch.is_control() => '_',
                    ch => ch,
                })
                .collect(),
        )
    }

    /// Shared destination policy for ordinary saves and converted saves.
    pub fn write_player_slot(
        &self,
        overwrite: Option<&Path>,
        filename_part: Option<&str>,
        tick: u64,
        timestamp: u64,
        bytes: &[u8],
    ) -> Result<PathBuf, SaveWriteError> {
        if let Some(path) = overwrite {
            self.overwrite_existing(path, bytes)?;
            return Ok(path.to_owned());
        }
        let filename = match filename_part {
            Some(name) => format!("save_{name}_tick{tick}_{timestamp}.bin"),
            None => format!("save_tick{tick}_{timestamp}.bin"),
        };
        self.write_named(&filename, bytes)
    }

    pub fn write_named(&self, file_name: &str, bytes: &[u8]) -> Result<PathBuf, SaveWriteError> {
        file_system::create_dir_all(&self.directory).map_err(|source| SaveWriteError {
            #[cfg(any(feature = "dev-overlays", test, feature = "test-support"))]
            stage: SaveWriteStage::CreateDirectory,
            source,
        })?;
        let path = self.directory.join(file_name);
        file_system::write_new(&path, &self.stored(bytes)?).map_err(SaveWriteError::write_file)?;
        commit_save_storage().map_err(SaveWriteError::write_file)?;
        Ok(path)
    }

    /// The autosave slot ([`AUTOSAVE_FILE_NAME`]): created on the first
    /// autosave, then replaced through [`Self::overwrite_existing`]'s staged
    /// rename, so a failed write leaves the previous autosave.
    pub fn write_autosave(&self, bytes: &[u8]) -> Result<PathBuf, SaveWriteError> {
        let path = self.directory.join(AUTOSAVE_FILE_NAME);
        if file_system::exists(&path) {
            self.overwrite_existing(&path, bytes)?;
            Ok(path)
        } else {
            self.write_named(AUTOSAVE_FILE_NAME, bytes)
        }
    }

    /// New saves may not silently replace a timestamp-name collision. Remove
    /// only our newly created partial file if writing fails.
    fn create_new_file(&self, path: &Path, bytes: &[u8]) -> Result<(), SaveWriteError> {
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            file_system::write_new(path, &self.stored(bytes)?).map_err(SaveWriteError::write_file)
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            use std::io::Write;
            let stored = self.stored(bytes)?;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(SaveWriteError::write_file)?;
            let result = file.write_all(&stored).and_then(|()| file.sync_all());
            drop(file);
            if let Err(source) = result {
                let _ = file_system::remove_file(path);
                return Err(SaveWriteError::write_file(source));
            }
            Ok(())
        }
    }

    /// Only an explicit existing repository row can be replaced. Stage the
    /// complete snapshot beside it, then publish with same-directory rename;
    /// failure leaves the previous save intact.
    pub fn overwrite_existing(&self, path: &Path, bytes: &[u8]) -> Result<(), SaveWriteError> {
        if !self.contains_save_path(path) {
            return Err(SaveWriteError::write_file(io::Error::new(
                io::ErrorKind::InvalidInput,
                "overwrite target is not a save in this repository",
            )));
        }
        self.replace_file(path, bytes, GameSnapshotHeader::is_compatible)
    }

    fn replace_file(
        &self,
        path: &Path,
        bytes: &[u8],
        eligible: impl FnOnce(&GameSnapshotHeader) -> bool,
    ) -> Result<(), SaveWriteError> {
        // Re-read the selected row immediately before publishing. It may
        // have changed while the dialog was open or the snapshot was staged.
        let validate = || {
            if eligible(&Self::file_header(path)?) {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the selected save is no longer compatible",
                ))
            }
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            validate().map_err(SaveWriteError::write_file)?;
            file_system::write(path, &self.stored(bytes)?).map_err(SaveWriteError::write_file)
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            let stored = self.stored(bytes)?;
            let directory = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            file_system::write_staged(directory, &stored, |stage| {
                validate().and_then(|()| std::fs::rename(stage, path))
            })
            .map_err(SaveWriteError::write_file)?;
            commit_save_storage().map_err(SaveWriteError::write_file)
        }
    }

    /// The game's one retained initial save per mission. Native67CF13..67CF42
    /// forwards the entire filename to StgCreateDocfile(CREATE), wherever it
    /// points. VERA: the name is the mission's map name, which a mod, a map or
    /// a saved game supplies, so only a logical name is written, under the save
    /// root; a name that would leave it (a drive, a root, `..`) is refused.
    /// Missing subdirectories fail, and an existing VERA automatic slot is replaced.
    /// The Rust-format boundary preserves foreign/native SAV files rather than
    /// replacing them with an incompatible snapshot. The attempt still consumes
    /// the native latch; this does not claim native SAV compatibility.
    /// User saves keep their separate create-new/explicit-overwrite policy.
    pub fn write_initial_campaign(
        &self,
        filename: &str,
        bytes: &[u8],
    ) -> Result<PathBuf, SaveWriteError> {
        let file = Path::new(filename);
        if !crate::map::source::is_logical_name(filename)
            || file.extension().and_then(|ext| ext.to_str()) != Some("sav")
        {
            return Err(SaveWriteError::write_file(io::Error::new(
                io::ErrorKind::InvalidInput,
                "initial campaign save must name a .sav file in the save folder",
            )));
        }
        file_system::create_dir_all(&self.directory).map_err(|source| SaveWriteError {
            #[cfg(any(feature = "dev-overlays", test, feature = "test-support"))]
            stage: SaveWriteStage::CreateDirectory,
            source,
        })?;
        let path = self.directory.join(file);
        if file_system::exists(&path) {
            // SaveGame67CF42 can replace this mission's own older VERA slot.
            self.replace_file(&path, bytes, |_| true)?;
        } else {
            self.create_new_file(&path, bytes)?;
            commit_save_storage().map_err(SaveWriteError::write_file)?;
        }
        Ok(path)
    }

    fn is_save_file(path: &Path) -> bool {
        matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("bin" | "sav")
        )
    }

    fn contains_save_path(&self, path: &Path) -> bool {
        path.parent() == Some(self.directory.as_path()) && Self::is_save_file(path)
    }

    pub fn delete(&self, path: &Path) -> io::Result<()> {
        file_system::remove_file(path)?;
        commit_save_storage()
    }

    pub fn exists(&self, path: &Path) -> bool {
        file_system::exists(path)
    }

    /// Native5596A0 browser metadata with each file's write time. The shared
    /// browser sorts these records with the established retail comparator after
    /// adding New.
    pub fn browser_entries(&self) -> Vec<(SaveEntry, u64)> {
        self.readable_entries().collect()
    }

    /// Whether any save reads: the scan stops at the first one, like
    /// `LoadOptionsClass__HasLoadableSave` `0x00559C20`. VERA-only: a save
    /// another build wrote counts too, because Load lists it (marked, not
    /// loadable) where gamemd hides it.
    pub fn has_browser_entry(&self) -> bool {
        self.readable_entries().next().is_some()
    }

    pub fn file_header(path: &Path) -> io::Result<GameSnapshotHeader> {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let reader = std::fs::File::open(path)?;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let reader = io::Cursor::new(file_system::read_shared(path)?);
        Self::read_browser_metadata(reader)
    }

    /// SaveInfo681840/559ED0 needs metadata, not the simulation body. Reuse
    /// the one snapshot parser with a growing prefix: strings can exceed a
    /// fixed page, but ordinary headers must not read a 200 MB saved world.
    pub fn read_browser_metadata(mut reader: impl io::Read) -> io::Result<GameSnapshotHeader> {
        use std::io::Read;
        let mut prefix = Vec::new();
        let mut next = 64;
        loop {
            let added = reader.by_ref().take(next).read_to_end(&mut prefix)?;
            match GameSnapshot::read_metadata(&prefix) {
                Ok(header) => return Ok(header),
                Err(SnapshotError::DeserializeFailed(
                    crate::util::save_codec::Error::UnexpectedEnd,
                )) if added != 0 => next = prefix.len() as u64,
                Err(error) => {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, error));
                }
            }
        }
    }

    /// Saves whose header reads, with their file time, in directory order.
    fn readable_entries(&self) -> impl Iterator<Item = (SaveEntry, u64)> + '_ {
        file_system::read_dir(&self.directory)
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let item = item.ok()?;
                let path = item.path();
                if !Self::is_save_file(&path) {
                    return None;
                }
                let metadata = item.metadata().ok()?;
                if !metadata.is_file() {
                    return None;
                }
                let header = Self::file_header(&path).ok()?;
                let ticks = crate::map::rmg::saved_seeds::system_time_to_file_time(
                    metadata.modified().ok()?,
                );
                Some((SaveEntry { path, header }, ticks))
            })
    }

    /// Quickload policy: select the `.bin` file with the newest filesystem
    /// modification time without reading or validating its snapshot header.
    #[cfg(any(feature = "dev-overlays", test, feature = "test-support"))]
    pub fn quickload_path_by_modified_time(&self) -> Option<PathBuf> {
        let directory = file_system::read_dir(&self.directory).ok()?;
        newest_modified_path(directory.filter_map(|item| {
            let item = item.ok()?;
            let path = item.path();
            if !Self::is_save_file(&path) {
                return None;
            }
            Some((path, item.metadata().ok()?.modified().ok()?))
        }))
    }

    pub fn can_migrate(header: &GameSnapshotHeader) -> bool {
        // The browser host's memory write does not confirm IndexedDB persistence.
        !cfg!(all(
            feature = "wasm",
            target_arch = "wasm32",
            target_os = "unknown"
        )) && migration::supports(header)
    }

    pub fn migrate_to_slot(
        &self,
        source: &Path,
        description: &str,
        overwrite: Option<&Path>,
    ) -> Result<PathBuf, SaveMigrationError> {
        if !self.contains_save_path(source)
            || overwrite.is_some_and(|target| !self.contains_save_path(target))
        {
            return Err(SaveMigrationError::Unsupported);
        }
        let filename_part =
            Self::filename_part(description).ok_or(SaveMigrationError::InvalidName)?;
        if overwrite == Some(source) {
            return Err(SaveMigrationError::SourceTarget);
        }
        let bytes = self.read(source).map_err(SaveMigrationError::Read)?;
        let header = GameSnapshot::read_metadata(&bytes)?;
        if !Self::can_migrate(&header) {
            return Err(SaveMigrationError::Unsupported);
        }
        // Explicit overwrite is still unavailable for aliases of the source.
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if let Some(target) = overwrite
            && same_file::is_same_file(source, target).map_err(SaveMigrationError::Write)?
        {
            return Err(SaveMigrationError::SourceTarget);
        }

        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let backups = self.directory.join("backups");
        let id = format!("migrated-{}-{}", std::process::id(), now.as_nanos());
        let backup = backups.join(format!("{id}.sav"));
        // Persist the exact bytes used by the converter before it mutates them.
        file_system::create_dir_all(&backups).map_err(SaveMigrationError::Backup)?;
        file_system::write_new(&backup, &bytes).map_err(SaveMigrationError::Backup)?;

        let converted = migration::migrate_named(bytes, description)?;
        let destination = match overwrite {
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            Some(target) => {
                let converted_stored = self.stored(&converted)?;
                file_system::write_staged(&self.directory, &converted_stored, |stage| {
                    Self::replace_converted_slot(target, &backups.join("replaced"), &id, || {
                        file_system::persist_noclobber(stage, target)
                    })
                })?;
                target.to_owned()
            }
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            Some(_) => return Err(SaveMigrationError::Unsupported),
            None => self.write_player_slot(
                None,
                Some(&filename_part),
                header.tick,
                now.as_secs(),
                &converted,
            )?,
        };
        log::info!(
            "Converted save {} to {}; original backup: {}",
            source.display(),
            destination.display(),
            backup.display(),
        );
        commit_save_storage().map_err(SaveMigrationError::Write)?;
        Ok(destination)
    }

    /// Claim the actual occupant by moving it to its own fresh backup directory.
    /// Both publication and rollback leave a competing writer's slot alone.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn replace_converted_slot(
        target: &Path,
        replaced: &Path,
        id: &str,
        publish: impl FnOnce() -> io::Result<()>,
    ) -> Result<(), SaveMigrationError> {
        let name = target.file_name().ok_or(SaveMigrationError::Unsupported)?;
        require_regular_slot(target)?;
        let directory = replaced.join(id);
        std::fs::create_dir_all(replaced).map_err(SaveMigrationError::Backup)?;
        std::fs::create_dir(&directory).map_err(SaveMigrationError::Backup)?;
        let backup = directory.join(name);
        if let Err(error) = std::fs::rename(target, &backup) {
            let _ = std::fs::remove_dir(&directory);
            return Err(if error.kind() == io::ErrorKind::NotFound {
                SaveMigrationError::Write(error)
            } else {
                SaveMigrationError::Backup(error)
            });
        }
        let result = (|| -> io::Result<()> {
            require_regular_slot(&backup)?;
            if !Self::file_header(&backup)?.is_compatible() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the selected save is no longer compatible",
                ));
            }
            publish()
        })();
        if result.is_err() {
            match file_system::persist_noclobber(&backup, target) {
                Ok(()) => {
                    let _ = std::fs::remove_dir(&directory);
                }
                Err(error) => log::warn!(
                    "Could not restore {}: {error}. Previous slot retained at {}",
                    target.display(),
                    backup.display()
                ),
            }
        }
        result.map_err(Into::into)
    }
}

impl Default for SaveRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(feature = "dev-overlays", test, feature = "test-support"))]
fn newest_modified_path(
    candidates: impl Iterator<Item = (PathBuf, SystemTime)>,
) -> Option<PathBuf> {
    candidates
        .max_by_key(|(_, modified)| *modified)
        .map(|(path, _)| path)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn require_regular_slot(path: &Path) -> io::Result<()> {
    // Moving a relative symlink into a backup directory changes its referent.
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the selected slot is not a regular file",
        ));
    }
    Ok(())
}

/// Horizon's `sdmc:/` `fsdev` rejects non-ASCII and special characters during
/// file creation with `ENOENT`. Keep the full UTF-8 description in the save
/// header and restrict only the generated filename on disk.
#[cfg(any(target_os = "horizon", test))]
fn horizon_filename_part(trimmed: &str) -> String {
    let ascii: String = trimmed
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
        .take(48)
        .collect();
    if ascii.is_empty() {
        "slot".to_owned()
    } else {
        ascii
    }
}

/// Flush SD-card metadata after a save write, overwrite, conversion, or delete
/// on Horizon (`fsdevCommitDevice("sdmc")` in `vera20k-shell/switch/runtime.c`).
#[cfg(target_os = "horizon")]
fn commit_save_storage() -> io::Result<()> {
    unsafe extern "C" {
        fn platform_commit_sdmc() -> u32;
    }
    let result = unsafe { platform_commit_sdmc() };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "commit SD storage failed: {result:#010x}"
        )))
    }
}

#[cfg(not(target_os = "horizon"))]
fn commit_save_storage() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
#[test]
fn horizon_filename_part_strips_non_ascii_and_falls_back_to_slot() {
    assert_eq!(horizon_filename_part("盟军第一关"), "slot");
    assert_eq!(horizon_filename_part("Mission_01-A!"), "Mission_01-A");
    assert_eq!(horizon_filename_part("第1关_save"), "1_save");
}
