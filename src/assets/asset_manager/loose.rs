//! Loose-file discovery, bounded snapshot reads, and memory-mapped access for
//! [`AssetStore`].

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::assets::error::AssetError;
use crate::assets::mix_archive::SharedBytes;
use crate::util::content_crypt;

use super::{AssetStore, RoomIniSources};

/// The size from which [`LooseAsset::shared`] maps a loose file rather than
/// reading it: pictures, not the small INIs profile and editor owners
/// rewrite while the game runs.
#[cfg(not(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "wasi"
)))]
pub(super) const MAPPED_LOOSE_BYTES: u64 = 1 << 20;

/// Whether [`LooseAsset::shared`] maps a loose file of `len` bytes at `path`:
/// one from [`MAPPED_LOOSE_BYTES`], and on a phone a picture (PNG or WebP) of
/// a memory page or more.
/// Pictures are art nothing rewrites while the game runs, and the sprite
/// atlas's picture budget keeps every one it drew to draw its frames again
/// (`render/sprite_atlas_budget.rs`): mapped, their pages are the file's,
/// which the system takes back when it needs them, not the app's memory.
#[cfg(not(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "wasi"
)))]
fn mapped_loose(path: &std::path::Path, len: u64) -> bool {
    const PAGE: u64 = 16 << 10;
    let picture = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("png") || extension.eq_ignore_ascii_case("webp")
    });
    len >= MAPPED_LOOSE_BYTES || (cfg!(target_os = "android") && picture && len >= PAGE)
}

#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub(super) struct LooseAsset {
    pub(super) path: PathBuf,
    pub(super) source_name: String,
    pub(super) bytes: OnceLock<Option<LooseSnapshot>>,
    pub(super) installation_copy: Option<Box<LooseAsset>>,
    pub(super) case_collision: bool,
}

// A room may use these bytes after the file on disk has changed. Keep its
// encryption status in the same snapshot used for the room's INIs.
#[derive(Clone)]
pub(super) struct LooseSnapshot {
    pub(super) bytes: Arc<[u8]>,
    pub(super) encrypted: bool,
}

impl LooseSnapshot {
    fn read_encrypted(
        file: content_crypt::EncryptedFile,
        maximum: usize,
    ) -> Result<Self, AssetError> {
        check_asset_read_limit(file.len(), maximum)?;
        Ok(Self {
            bytes: file.read_all()?.into(),
            encrypted: true,
        })
    }

    fn decode(raw: Vec<u8>, limit: Option<u64>) -> Result<Self, AssetError> {
        let encrypted = content_crypt::is_encrypted(&raw);
        let bytes = content_crypt::decode(raw, limit)?.into();
        Ok(Self { bytes, encrypted })
    }
}

impl LooseAsset {
    /// Borrowed asset APIs need stable storage, but loose files may be rewritten
    /// by profile/SED/preview owners. A retained mapping prevents Windows writes
    /// and cannot safely coexist with truncation on other platforms. Snapshot
    /// only requested payloads; root indexing must not copy entire MIX archives.
    /// This is Rust storage policy, not native raw-file cache equivalence.
    pub(super) fn snapshot(&self) -> Option<&Arc<[u8]>> {
        self.bytes
            .get_or_init(|| {
                self.read_snapshot(None)
                    .expect("unbounded asset snapshots cannot exceed a read limit")
            })
            .as_ref()
            .map(|snapshot| &snapshot.bytes)
    }

    /// The file's bytes, decrypted whole when they are an encrypted file's
    /// ([`content_crypt`]): loose files are a mod's small ones, and the
    /// plaintext stays in memory only. A plain file is read as it always was.
    pub(super) fn read(&self, maximum: Option<usize>) -> Result<LooseSnapshot, AssetError> {
        let Some(maximum) = maximum else {
            let bytes = crate::util::file_system::read(&self.path)?;
            return LooseSnapshot::decode(bytes, None);
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            if let Some(sealed) = content_crypt::EncryptedFile::open_path(&self.path)? {
                return LooseSnapshot::read_encrypted(sealed, maximum);
            }
            let bytes = crate::util::file_system::read_shared_admitted(&self.path, |len| {
                check_asset_read_limit(len, maximum)
            })?;
            if !content_crypt::is_encrypted(&bytes) {
                return Ok(LooseSnapshot {
                    bytes,
                    encrypted: false,
                });
            }
            LooseSnapshot::decode(bytes.to_vec(), Some(maximum as u64))
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            use std::io::Read;
            let file = std::fs::File::open(&self.path)?;
            let length = file.metadata()?.len();
            // An encrypted file's plaintext, a little shorter, may still fit.
            if length > maximum as u64 {
                #[cfg(all(any(unix, windows), not(target_os = "horizon")))]
                let sealed = content_crypt::EncryptedFile::open_file(&file)?;
                #[cfg(any(target_os = "wasi", target_os = "horizon"))]
                let sealed = content_crypt::EncryptedFile::open_path(&self.path)?;
                if let Some(sealed) = sealed {
                    return LooseSnapshot::read_encrypted(sealed, maximum);
                }
            }
            check_asset_read_limit(length, maximum)?;
            let mut bytes = Vec::new();
            // The file can grow after metadata inspection, so bound the read.
            file.take((maximum as u64).saturating_add(1))
                .read_to_end(&mut bytes)?;
            check_asset_read_limit(bytes.len() as u64, maximum)?;
            LooseSnapshot::decode(bytes, Some(maximum as u64))
        }
    }

    pub(super) fn read_snapshot(
        &self,
        maximum: Option<usize>,
    ) -> Result<Option<LooseSnapshot>, AssetError> {
        match self.read(maximum) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(AssetError::Io(err)) => {
                log::debug!("Skipping loose {}: {}", self.path.display(), err);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn bytes(&self) -> Option<&[u8]> {
        self.snapshot().map(|bytes| bytes.as_ref())
    }

    /// The file's bytes for a reader that keeps its own share: the snapshot
    /// when a borrowed lookup made one; else a file of
    /// [`MAPPED_LOOSE_BYTES`] or more mapped and not kept here, and a
    /// smaller one read once into the snapshot, as before. An HD art pack's
    /// pictures run to hundreds of MiB, read for a header and kept by the
    /// atlas to stream frames from, so a snapshot of each large one would
    /// hold them all in the process's own memory, which a phone counts
    /// against the app.
    pub(super) fn shared(&self) -> Option<SharedBytes> {
        if let Some(snapshot) = self.bytes.get() {
            return snapshot.as_ref().map(|file| file.bytes.clone().into());
        }
        #[cfg(not(any(
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
            target_os = "wasi"
        )))]
        // An encrypted file is read whole into the snapshot, decrypted.
        if std::fs::metadata(&self.path).is_ok_and(|meta| mapped_loose(&self.path, meta.len()))
            && let Ok(mapped) = SharedBytes::map_file(&self.path)
            && !content_crypt::is_encrypted(&mapped)
        {
            return Some(mapped);
        }
        self.snapshot().cloned().map(Into::into)
    }

    pub(super) fn bytes_bounded(&self, maximum: usize) -> Result<Option<&[u8]>, AssetError> {
        if self.bytes.get().is_none() {
            let snapshot = self.read_snapshot(Some(maximum))?;
            // A budget refusal never poisons the shared first-read snapshot.
            // Concurrent readers still use whichever snapshot was set first.
            let _ = self.bytes.set(snapshot);
        }
        let bytes = self.bytes();
        if let Some(bytes) = bytes {
            check_asset_read_limit(bytes.len() as u64, maximum)?;
        }
        Ok(bytes)
    }
}

pub(super) fn check_asset_read_limit(actual: u64, maximum: usize) -> Result<(), AssetError> {
    if actual > maximum as u64 {
        return Err(AssetError::ReadLimitExceeded { maximum, actual });
    }
    Ok(())
}

impl<Room: RoomIniSources> AssetStore<Room> {
    pub(super) fn open_loose_root(
        ra2_dir: &Path,
    ) -> Result<HashMap<String, LooseAsset>, AssetError> {
        let mut files: HashMap<String, LooseAsset> = HashMap::new();

        for entry in crate::util::file_system::read_dir(ra2_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !crate::util::file_system::is_file(&path) {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            let key = file_name.to_ascii_lowercase();
            // Two spellings of one name exist only on a case-sensitive file
            // system: keep the first in byte order, not in directory order.
            let case_collision = if let Some(kept) = files.get_mut(&key) {
                if kept.path.file_name() <= path.file_name() {
                    kept.case_collision = true;
                    continue;
                }
                true
            } else {
                false
            };

            files.insert(
                key,
                LooseAsset {
                    path: path.clone(),
                    source_name: format!("loose:{}", path.display()),
                    bytes: OnceLock::new(),
                    installation_copy: None,
                    case_collision,
                },
            );
        }

        Ok(files)
    }

    pub(super) fn loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        if self.pinned(name).is_some() {
            return None;
        }
        self.installed_loose_asset(name)
    }

    pub(super) fn installed_loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        let key = loose_lookup_key(name)?;
        self.loose_files.get(&key)
    }

    pub(super) fn mod_loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        let directory = self.mod_dir()?;
        self.installed_loose_asset(name)
            .filter(|asset| asset.path.parent() == Some(directory))
    }

    /// Unreadable catalogued files must not hide a readable MIX fallback.
    pub(super) fn loose_bytes(&self, name: &str) -> Option<(&LooseAsset, &[u8])> {
        let asset = self.loose_asset(name)?;
        Some((asset, asset.bytes()?))
    }

    pub(super) fn loose_path(&self, name: &str) -> Option<&Path> {
        self.loose_asset(name).map(|asset| asset.path.as_path())
    }
}

pub(super) fn loose_lookup_key(name: &str) -> Option<String> {
    let path = Path::new(name);
    if path
        .parent()
        .is_some_and(|parent| !parent.as_os_str().is_empty())
    {
        return None;
    }
    path.file_name()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
}

/// Whether a retail directory listing keeps `path`: a regular file without the
/// hidden, system, directory or temporary attribute (`0x116`). The asset search
/// and the scenario listings share it.
pub fn retail_enumerated_file(path: &Path) -> bool {
    let Ok(metadata) = crate::util::file_system::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x116 == 0
    }
    #[cfg(not(windows))]
    {
        true
    }
}
