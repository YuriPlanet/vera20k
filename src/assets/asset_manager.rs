//! High-level asset loading API for the RA2 engine.
//!
//! The AssetManager registers top-level and explicitly named nested MIX
//! archives in the same construction order as active retail `gamemd.exe`.
//! Registration appends to the search list and the first matching archive
//! wins. Other known nested archives are catalogued for direct access and
//! on-demand registration, but do not silently enter the global search path.
//! VERA's Mix Edition Playlists option additionally registers `theme.mix`
//! behind `thememd.mix`; native YR otherwise selects only the latter when
//! present.
//! Audio selection and lifetime: [process audio owner](../../tools/audio_catalog_owner.md).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(target_os = "horizon")]
static HORIZON_STARTUP_ARCHIVES: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

#[cfg(target_os = "horizon")]
pub fn reset_horizon_archive_progress() {
    HORIZON_STARTUP_ARCHIVES.store(0, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(target_os = "horizon")]
pub fn horizon_archive_progress() -> u32 {
    HORIZON_STARTUP_ARCHIVES.load(std::sync::atomic::Ordering::Relaxed)
}

use crate::assets::audio_bag::AudioIndex;
use crate::assets::client_install::ClientInstall;
use crate::assets::error::AssetError;
use crate::assets::mix_archive::{MixArchive, SharedBytes};
use crate::assets::mix_hash::mix_hash;
use crate::assets::mod_definition::{ModDefinition, ResourceConfig};
use crate::util::content_crypt;
use crate::util::archive_names::ArchiveNames;
use crate::util::ini_roots::{IniProfile, IniRootConfig};

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_ares_sidebar_tests.rs"]
mod ares_sidebar_tests;

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_audio_bags_tests.rs"]
mod audio_bags_tests;

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_install_tests.rs"]
mod install_inspection_tests;

/// A MIX archive with a human-readable name for logging and diagnostics.
#[derive(Clone)]
struct NamedArchive {
    /// Name for logs and tools, for example `ra2.mix` or `ra2.mix -> local.mix`.
    name: String,
    /// Parsed archive data.
    archive: MixArchive,
}

/// The size from which [`LooseAsset::shared`] maps a loose file rather than
/// reading it: pictures, not the small INIs profile and editor owners
/// rewrite while the game runs.
#[cfg(not(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "wasi"
)))]
const MAPPED_LOOSE_BYTES: u64 = 1 << 20;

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
struct LooseAsset {
    path: PathBuf,
    source_name: String,
    bytes: OnceLock<Option<LooseSnapshot>>,
    installation_copy: Option<Box<LooseAsset>>,
    case_collision: bool,
}

// A room may use these bytes after the file on disk has changed. Keep its
// encryption status in the same snapshot used for the room's INIs.
#[derive(Clone)]
struct LooseSnapshot {
    bytes: Arc<[u8]>,
    encrypted: bool,
}

impl LooseSnapshot {
    fn read_encrypted(file: content_crypt::EncryptedFile, maximum: usize) -> Result<Self, AssetError> {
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
    fn snapshot(&self) -> Option<&Arc<[u8]>> {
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
    fn read(&self, maximum: Option<usize>) -> Result<LooseSnapshot, AssetError> {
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
                return Ok(LooseSnapshot { bytes, encrypted: false });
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

    fn read_snapshot(&self, maximum: Option<usize>) -> Result<Option<LooseSnapshot>, AssetError> {
        match self.read(maximum) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(AssetError::Io(err)) => {
                log::debug!("Skipping loose {}: {}", self.path.display(), err);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn bytes(&self) -> Option<&[u8]> {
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
    fn shared(&self) -> Option<SharedBytes> {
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

    fn bytes_bounded(&self, maximum: usize) -> Result<Option<&[u8]>, AssetError> {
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

fn check_asset_read_limit(actual: u64, maximum: usize) -> Result<(), AssetError> {
    if actual > maximum as u64 {
        return Err(AssetError::ReadLimitExceeded { maximum, actual });
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct AssetLocation {
    archive_index: usize,
    entry_id: i32,
}

/// The game composes this store with its bound room INIs. Archive lookup only
/// needs their physical bytes and optional replacement root names.
pub trait RoomIniSources {
    fn raw(&self, name: &str) -> Option<Option<&[u8]>>;
    fn gameplay_roots(&self) -> Option<&crate::util::ini_roots::IniRoots>;
}

/// Room INIs a store has none of: the stores the asset readers open for
/// themselves, which never bind a room. The game's store binds the rules'
/// room INIs, a layer above this crate; vera20k-core names it
/// `assets::asset_manager::AssetManager`.
#[derive(Debug, Clone, Copy)]
pub enum NoRoomInis {}

impl RoomIniSources for NoRoomInis {
    fn raw(&self, _name: &str) -> Option<Option<&[u8]>> {
        match *self {}
    }

    fn gameplay_roots(&self) -> Option<&crate::util::ini_roots::IniRoots> {
        match *self {}
    }
}

/// The store this crate opens for itself and its tests.
pub(crate) type AssetManager = AssetStore<NoRoomInis>;

/// Where a named archive comes from (`AssetManager::locate_named_archive`).
enum NamedArchiveLocation {
    Registered,
    Loose(PathBuf),
    /// Index into `archive_catalog`.
    Catalogued(usize),
    /// An entry of a registered archive.
    Nested {
        parent_index: usize,
        entry_id: i32,
    },
}

/// VERA: names read from fixed archives alone ([`AssetStore::pin_names`]).
#[derive(Clone)]
pub struct PinnedNames {
    /// Every pinned name, by its lookup id.
    names: HashSet<i32>,
    /// The archives that hold one, in search order.
    archives: Vec<NamedArchive>,
    /// The first of `archives` whose index lists each name.
    found: HashMap<i32, usize>,
}

impl PinnedNames {
    /// Pins `names` to `archives`, each with the name its files report as
    /// their source, searched in order as registered archives are. Only an
    /// archive that holds a name is kept.
    pub fn new<'a>(
        names: impl IntoIterator<Item = &'a str>,
        archives: impl IntoIterator<Item = (String, Cow<'a, MixArchive>)>,
    ) -> Self {
        let names: HashSet<i32> = names.into_iter().map(mix_hash).collect();
        let mut kept = Vec::new();
        let mut found = HashMap::new();
        for (name, archive) in archives {
            let position = kept.len();
            let mut first = false;
            for &id in &names {
                if !found.contains_key(&id) && archive.contains_id(id) {
                    found.insert(id, position);
                    first = true;
                }
            }
            if first {
                kept.push(NamedArchive {
                    name,
                    archive: archive.into_owned(),
                });
            }
        }
        Self {
            names,
            archives: kept,
            found,
        }
    }
}

/// One archive [`AssetStore::theater_archives_unmounted`] finds.
pub struct UnmountedArchive<'a> {
    /// The name mounting would register it under (`ra2md.mix -> isosnomd.mix`).
    pub source: String,
    /// `None` when it does not open, so mounting skips it; a loose one still
    /// takes the place of the copy it is named after.
    pub archive: Option<Cow<'a, MixArchive>>,
}

/// A copy of the archive `parent` holds as `id`, owned, so it outlives `parent`.
fn nested_archive<'a>(parent: &MixArchive, id: i32) -> Option<Cow<'a, MixArchive>> {
    parent
        .nested_archive_by_id(id)
        .ok()
        .flatten()
        .map(Cow::Owned)
}

#[derive(Default)]
struct WildcardMount {
    matched: bool,
    first_registered: bool,
}

/// Borrowed first-match resolution from the production archive stack.
///
/// This is observational only: callers receive the same bytes that `get_ref`
/// would return plus the archive-chain identity and hashed entry ID that
/// selected them. It must not be used to bypass normal lookup precedence.
#[derive(Clone, Copy, Debug)]
pub struct AssetResolutionRef<'a> {
    pub bytes: &'a [u8],
    pub source_archive: &'a str,
    pub entry_id: i32,
}

/// The current lookup winner. A loose file retains its physical path alongside
/// the bytes borrowed from its snapshot. A MIX member is identified by its
/// archive and entry ID.
#[derive(Clone, Copy)]
pub enum ResolvedAssetFile<'a> {
    Loose {
        path: &'a Path,
        entry: AssetResolutionRef<'a>,
    },
    Mix(AssetResolutionRef<'a>),
}

impl<'a> ResolvedAssetFile<'a> {
    fn entry(self) -> AssetResolutionRef<'a> {
        match self {
            Self::Loose { entry, .. } | Self::Mix(entry) => entry,
        }
    }
}

/// The browser build's [`ResolvedAssetFile`] for a one-shot reader (a map
/// read for its metadata): a MIX member read for this caller alone, so its
/// archive does not keep it in wasm memory, which never shrinks
/// ([`AssetStore::resolve_file_unkept_with_limit`]).
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub enum UnkeptAssetFile<'a> {
    /// A loose winner, as borrowed: the manager's snapshot holds it anyway.
    Loose(ResolvedAssetFile<'a>),
    Mix {
        bytes: SharedBytes,
        source_archive: &'a str,
        entry_id: i32,
    },
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
impl<'a> UnkeptAssetFile<'a> {
    /// The archive or loose source that holds the file.
    pub fn source_archive(&self) -> &'a str {
        match *self {
            Self::Loose(file) => file.entry().source_archive,
            Self::Mix { source_archive, .. } => source_archive,
        }
    }
}

/// Identity of the bytes actually consumed by one side of the audio pair.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AudioSourceIdentity {
    pub source_archive: String,
    pub entry_id: i32,
    pub payload_len: usize,
    pub source_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AudioIndexSources {
    pub idx: AudioSourceIdentity,
    pub bag: AudioSourceIdentity,
}

pub struct LoadedAudioIndex {
    pub index: AudioIndex,
    pub sources: AudioIndexSources,
    /// Further admitted pairs in append order. The first remains `sources`.
    pub additional_sources: Vec<AudioIndexSources>,
}

/// Parse a selected pair without making another source-selection decision.
/// Production and explicit diagnostic overrides share this boundary.
pub fn load_audio_index_pair(
    idx: AssetResolutionRef<'_>,
    bag: AssetResolutionRef<'_>,
) -> Result<LoadedAudioIndex, AssetError> {
    let sources = audio_index_sources(idx, bag);
    let index = AudioIndex::from_idx_bag(idx.bytes, bag.bytes.to_vec()).ok_or_else(|| {
        AssetError::ParseError {
            format: "audio.idx".to_owned(),
            detail: format!("unsupported or truncated index from {}", idx.source_archive),
        }
    })?;
    Ok(LoadedAudioIndex {
        index,
        sources,
        additional_sources: Vec::new(),
    })
}

fn audio_index_sources(
    idx: AssetResolutionRef<'_>,
    bag: AssetResolutionRef<'_>,
) -> AudioIndexSources {
    let identity = |source: AssetResolutionRef<'_>| AudioSourceIdentity {
        source_archive: source.source_archive.to_owned(),
        entry_id: source.entry_id,
        payload_len: source.bytes.len(),
        source_sha256: crate::util::sha256::sha256_hex(source.bytes),
    };
    AudioIndexSources {
        idx: identity(idx),
        bag: identity(bag),
    }
}

/// A frozen resolver winner, not another archive search list. Archive storage
/// stays on the manager; loose bytes stay in its existing OnceLock snapshot.
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
struct SelectedAudioFile {
    source_archive: String,
    entry_id: i32,
    loose_name: Option<String>,
}

#[derive(Default)]
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
struct SelectedAudioPair {
    idx: Option<SelectedAudioFile>,
    bag: Option<SelectedAudioFile>,
}

/// The media-pack branch selected by active `Init_Mix_Files @ 0x00530460`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaArchiveMode {
    /// Normal startup uses the current media index plus one in `%02d` names.
    Numbered { media_index: i32 },
    /// Retail's `-CD` switch selects the wildcard-enumeration branch.
    CdWildcard,
}

impl MediaArchiveMode {
    /// Stock digital YR uses media index 2, selecting the `03` archive family.
    /// Tools and capture callers select this explicitly; asset loading never
    /// examines process arguments.
    pub const STOCK_DIGITAL: Self = Self::Numbered { media_index: 2 };
}

/// An owned result from retail's cache-first `LoadFileFromMIX` path.
///
/// The payload is owned by the cache rather than an archive borrow, so the
/// first winner remains valid after theater archives are destroyed/remounted.
#[derive(Clone, Debug)]
pub struct MixFileLoad {
    pub bytes: Arc<[u8]>,
    pub source_archive: Arc<str>,
    #[cfg(test)]
    pub entry_id: i32,
}

/// Manages loaded MIX archives and provides name-based lookups.
///
/// Archives are searched in priority order. Earlier archives win.
///
/// ## Two lookup families (F11)
///
/// - **Current-resolution** — `get`, `get_ref`, `get_with_source`,
///   `get_with_source_ref`, `resolve_ref`, `contains`, `archive`: re-resolve
///   through the live archive list and `lookup_index`, so their answers CHANGE
///   when a theater activates or archives are (de)registered.
/// - **Process-sticky** — `load_file_from_mix`: the native
///   `LoadFileFromMIX @ 0x005B40B0` normalized-CRC first-winner cache. The
///   first resolution wins for the life of the process, deliberately
///   surviving theater swaps. Native UI palette reloads explicitly retire
///   their CRC entries; ordinary archive changes do not invalidate it.
///
/// Pick by invalidation semantics, not convenience: provenance/evidence reads
/// and theater-dependent assets want current-resolution; anything mirroring
/// the native `LoadFileFromMIX` contract wants the sticky path.
pub struct AssetStore<Room> {
    pub room_inis: Option<Arc<Room>>,
    /// Loaded MIX archives in search priority order.
    archives: Vec<NamedArchive>,
    /// `-ra2`: MD archives deferred until after the base stack is mounted, so
    /// original RA2 resources win first-match while the MD members stay
    /// available as fallback for shell art the YR install only ships there.
    deferred_md_archives: Vec<String>,
    /// Parsed, named nested MIX archives that retail has not registered yet.
    archive_catalog: Vec<NamedArchive>,
    /// Precomputed first-match lookup across all archives.
    lookup_index: HashMap<i32, AssetLocation>,
    /// `LoadFileFromMIX`'s process-lifetime, normalized-CRC first-winner cache.
    ///
    /// Filled through `&self` because its readers (the Rules effect and alpha
    /// image catalogs, the shell, sidebar, cursor and loading-screen chrome)
    /// are handed the manager by `&` beside their other reads of it. A lock,
    /// not a `RefCell`, because the manager must stay `Sync`: the test
    /// fixture (`rules::retail_ini_fixture::retail_assets`) keeps one opened
    /// install for every test thread and copies it from there. In the game
    /// one thread at a time asks, so the lock is never contended.
    mix_file_cache: Mutex<HashMap<i32, MixFileLoad>>,
    /// Case-insensitive, non-recursive view of the retail executable directory.
    /// Payloads are owned snapshots at first lookup (including failed reads).
    /// Mutable profile/seed/preview consumers read the filesystem directly.
    loose_files: HashMap<String, LooseAsset>,
    /// Selected at AudioSystem::Init, before later bulk/theater mounts.
    audio_pairs: Vec<SelectedAudioPair>,
    /// Frozen root-file policy shared by Rules, Art, AI and tooling.
    ini_roots: crate::util::ini_roots::IniRoots,
    /// Frozen names for the native startup archive slots.
    archive_names: ArchiveNames,
    /// Currently registered theater identity and its archive names.
    active_theater: Option<String>,
    active_theater_archives: Vec<String>,
    active_sidebar_archives: Vec<String>,
    /// Path to the RA2 installation directory.
    ra2_dir: PathBuf,
    /// VERA: the mod folder in use (docs/en/modding.md), read as if its files
    /// had been copied on top of the installation directory: a file here
    /// takes the place of the installation's file of the same name. `None`
    /// is the original game.
    mod_dir: Option<crate::util::mod_package::ModFolder>,
    client_install: Option<Arc<ClientInstall>>,
    /// VERA: the player's Ares setting this game opened with
    /// (`util::ares_launch::AresSetting`).
    ares_setting: crate::util::ares_launch::AresSetting,
    /// VERA: the player's Kratos setting this game opened with
    /// (`util::kratos_launch::KratosSetting`). It decides `RuleSet::kratos`
    /// in every game whose rules this manager selects.
    kratos_setting: crate::util::kratos_launch::KratosSetting,
    /// VERA: the player's NPatch setting this game opened with
    /// (`util::npatch_launch::NpatchSetting`). It decides `RuleSet::npatch`
    /// and `RuleSet::npatch_fixes` in every game whose rules this manager
    /// selects.
    npatch_setting: crate::util::npatch_launch::NpatchSetting,
    /// VERA: the player's Phobos setting this game opened with
    /// (`util::phobos_launch::PhobosSetting`). It decides `RuleSet::phobos` in
    /// every game whose rules this manager selects.
    phobos_setting: crate::util::phobos_launch::PhobosSetting,
    /// VERA: names every lookup reads from fixed archives alone
    /// ([`Self::pin_names`]); `None` reads all names as found.
    pinned_names: Option<PinnedNames>,
}

/// Test fixtures open the retail install once per test process and hand each
/// test its own copy (`rules::retail_ini_fixture`). A copy shares the archive
/// bytes and starts with the same registrations, lookups, caches and loose
/// snapshots as the original. Production code holds one manager and never
/// copies it.
#[cfg(any(test, feature = "test-support"))]
impl<Room> Clone for AssetStore<Room> {
    fn clone(&self) -> Self {
        Self {
            archives: self.archives.clone(),
            deferred_md_archives: self.deferred_md_archives.clone(),
            archive_catalog: self.archive_catalog.clone(),
            lookup_index: self.lookup_index.clone(),
            mix_file_cache: Mutex::new(
                self.mix_file_cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone(),
            ),
            room_inis: self.room_inis.clone(),
            loose_files: self.loose_files.clone(),
            audio_pairs: self.audio_pairs.clone(),
            ini_roots: self.ini_roots.clone(),
            archive_names: self.archive_names.clone(),
            active_theater: self.active_theater.clone(),
            active_theater_archives: self.active_theater_archives.clone(),
            active_sidebar_archives: self.active_sidebar_archives.clone(),
            ra2_dir: self.ra2_dir.clone(),
            mod_dir: self.mod_dir.clone(),
            client_install: self.client_install.clone(),
            ares_setting: self.ares_setting,
            kratos_setting: self.kratos_setting,
            npatch_setting: self.npatch_setting,
            phobos_setting: self.phobos_setting,
            pinned_names: self.pinned_names.clone(),
        }
    }
}

/// Reversible current-resolution authority for a fallible VERA save candidate.
/// Archive bytes remain shared through MixArchive's retained backing storage.
struct SavedLoadLookupAuthority {
    pinned_names: Option<PinnedNames>,
    archives: Vec<NamedArchive>,
    active_theater: Option<String>,
    active_theater_archives: Vec<String>,
    active_sidebar_archives: Vec<String>,
}

const SIDEBAR_RETIRED_PALETTES: [&str; 5] = [
    "YRII.PAL",
    "OBSERVER.PAL",
    "SIDEBAR.PAL",
    "SIDEBAR.PAL",
    "UIBKGD.PAL",
];

/// Named nested archives shipped by the active retail RA2/YR install.
///
/// Retail constructs archives by name. It does not scan arbitrary payloads
/// looking for plausible MIX headers; doing so misclassifies SHP and CSF data.
const KNOWN_NESTED_MIX_NAMES: &[&str] = &[
    "audio.mix",
    "audiomd.mix",
    "cache.mix",
    "cachemd.mix",
    "cameo.mix",
    "cameomd.mix",
    "cameos.mix",
    "conquer.mix",
    "conqmd.mix",
    "des.mix",
    "desert.mix",
    "generic.mix",
    "genermd.mix",
    "isodes.mix",
    "isodesmd.mix",
    "isogen.mix",
    "isogenmd.mix",
    "isolun.mix",
    "isolunmd.mix",
    "isosnomd.mix",
    "isosnow.mix",
    "isotemp.mix",
    "isotem.mix",
    "isotemmd.mix",
    "isourb.mix",
    "isourbmd.mix",
    "isoubn.mix",
    "isoubnmd.mix",
    "load.mix",
    "loadmd.mix",
    "local.mix",
    "localmd.mix",
    "lun.mix",
    "lunar.mix",
    "neutral.mix",
    "ntrlmd.mix",
    "sidec01.mix",
    "sidec01md.mix",
    "sidec02.mix",
    "sidec02md.mix",
    "sidenc01.mix",
    "sidenc02.mix",
    "sno.mix",
    "snow.mix",
    "snowmd.mix",
    "tem.mix",
    "temperat.mix",
    "ubn.mix",
    "urb.mix",
    "urban.mix",
    "urbann.mix",
];

/// Active Yuri's Revenge requires both masters, in this order.
pub const MASTER_ARCHIVES: [&str; 2] = ["ra2md.mix", "ra2.mix"];

/// Original Red Alert 2 mode (`-ra2`) mounts only the base, non-md member of
/// each retail archive pair. Active YR registers both members with the md one
/// first, so its data wins; RA2 never shipped the md members and reads the base
/// names instead. This predicate decides which of the two a startup mount is
/// allowed to register. It does not touch on-demand lookups: an explicitly
/// requested name is still resolvable, this only shapes the startup stack.
///
/// A name is "md" when its stem ends in `md` before an optional numeric suffix
/// (e.g. `ra2md`, `expandmd01`, `sidec02md`, `isogenmd`). Base counterparts are
/// `ra2`, `expand01`, `sidec02`, `isogen`. `langmd` maps to `language`, handled
/// separately below because it is not a simple suffix trim.
pub fn is_md_startup_archive(name: &str) -> bool {
    let stem = name
        .rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_ascii_lowercase();
    // Strip a trailing numeric slot so expandmd01/sidec02md are recognised.
    let core = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    core.ends_with("md") && core.len() > 2
}

/// One startup archive that an install inspection could not mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveIssue {
    pub name: String,
    pub required: bool,
    pub detail: String,
}

enum StartupArchivePolicy<'a> {
    OptionalWarnings,
    Inspect(&'a mut Vec<ArchiveIssue>),
    #[cfg(test)]
    FailFast,
}

/// Whether `dir` is a Yuri's Revenge install folder: it holds both master
/// archives, however the install spells their case. A folder chooser checks
/// this before any archive is opened.
pub fn holds_master_archives(dir: &Path) -> bool {
    MASTER_ARCHIVES
        .iter()
        .all(|name| crate::util::case_insensitive_path::find(dir, name).is_some())
}

/// Use the selected folder's authored loader settings when it has them.
/// Otherwise recognize a classic RA2 folder by its files, or a launcher
/// folder by its client catalog, then apply its static YR filename declarations.
pub fn mod_resources(
    dir: &crate::util::mod_package::ModFolder,
    definition: &ModDefinition,
    base: &IniRootConfig,
) -> Result<ResourceConfig, String> {
    mod_resources_for_media(dir, definition, base, MediaArchiveMode::STOCK_DIGITAL)
}

/// Resolve the selected mod for the same numbered or CD media branch that
/// will mount its map and movie archives.
pub fn mod_resources_for_media(
    dir: &crate::util::mod_package::ModFolder,
    definition: &ModDefinition,
    base: &IniRootConfig,
    media_mode: MediaArchiveMode,
) -> Result<ResourceConfig, String> {
    let mut resources = definition.resources(base);
    resources.mod_folder = Some(dir.clone());
    if definition.declares_loading() {
        return Ok(resources);
    }
    let (client, dlls) = ClientInstall::read_with_resource_dlls(dir)?;
    if let Some(client) = client {
        let has_file = |name| {
            crate::util::case_insensitive_path::find(dir, name)
                .is_some_and(crate::util::file_system::is_file)
        };
        // The Windows launcher uses this pair to inject the extension. Its
        // presence selects VERA's own Ares reader, with no executable load.
        resources.requires_ares = has_file("ares.dll") && has_file("ares.dll.inj");
        resources.client_install = Some(Arc::new(client));
    } else if base.profile != IniProfile::Custom
        && super::numbered_mod_resources::uses_classic_ra2(dir)?
    {
        // This mod uses the original game's file family. Missing members
        // come from the same RA2 family in the normal installation VFS.
        let ini = &mut resources.ini;
        ini.profile = IniProfile::Custom;
        ini.rules = Some("rules.ini".into());
        ini.art = Some("art.ini".into());
        ini.ai = Some("ai.ini".into());
        ini.modes.get_or_insert_with(|| "mpmodes.ini".into());
        ini.map_catalog.get_or_insert_with(|| "missions.pkt".into());
        resources.archives.expansion_prefix = "expand".into();
        resources.archives.multiplayer = "multi.mix".into();
    }
    if base.profile != IniProfile::Ra2 && !crate::util::ra2_launch::enabled() {
        super::mod_filenames::apply(dir, &dlls, &mut resources, media_mode)?;
    }
    Ok(resources)
}

impl<Room: RoomIniSources> AssetStore<Room> {
    pub fn client_install(&self) -> Option<&ClientInstall> {
        self.client_install.as_deref()
    }

    /// Keep the selected package's files and catalog for the manager's lifetime.
    pub fn with_mod_sources(mut self, config: &ResourceConfig) -> Self {
        if let Some(folder) = &config.mod_folder {
            self.mod_dir = Some(folder.clone());
        }
        self.client_install = config.client_install.clone();
        self
    }

    /// Bind the same resolved mod inputs in startup, probes and asset tools.
    pub fn with_resource_config(self, config: &ResourceConfig) -> Result<Self, AssetError> {
        self.with_mod_sources(config).with_ini_roots(&config.ini)
    }

    /// Consume a newly assembled provider, then freeze one root choice before
    /// consumers receive it. This never mounts an archive or changes a winner.
    pub fn with_ini_roots(
        mut self,
        config: &crate::util::ini_roots::IniRootConfig,
    ) -> Result<Self, AssetError> {
        self.ini_roots = config
            .resolve(|name| {
                self.resolve_ref(name)
                    .is_some_and(|source| !source.bytes.is_empty())
            })
            .map_err(|detail| AssetError::ParseError {
                format: "INI root selection".into(),
                detail,
            })?;
        log::info!("Selected INI roots: {:?}", self.ini_roots);
        Ok(self)
    }

    /// Recovery preserves the already resolved names, not a fresh Auto probe.
    pub fn with_selected_ini_roots(mut self, roots: crate::util::ini_roots::IniRoots) -> Self {
        self.ini_roots = roots;
        self
    }

    pub fn ini_roots(&self) -> &crate::util::ini_roots::IniRoots {
        self.room_inis
            .as_ref()
            .and_then(|room| room.gameplay_roots())
            .unwrap_or(&self.ini_roots)
    }

    /// The configured installation, including while a network match is using an official release.
    pub fn installed_ini_roots(&self) -> &crate::util::ini_roots::IniRoots {
        &self.ini_roots
    }

    pub fn archive_names(&self) -> &ArchiveNames {
        &self.archive_names
    }

    /// Whether this game overlays a selected mod on the installation.
    pub fn mod_selected(&self) -> bool {
        self.mod_dir.is_some()
    }

    /// VERA: whether `file`, a file in the game folder by name (a loose file
    /// or an archive, `retail_sources::game_folder_file`), is read from the
    /// selected mod's folder rather than the installation's.
    pub fn from_mod_folder(&self, file: &str) -> bool {
        self.mod_loose_asset(file).is_some()
    }

    /// VERA: whether the copy of `name` the game reads ([`Self::resolve_ref`])
    /// is the selected mod's: a loose file in its folder, or a file inside an
    /// archive read from there.
    pub fn mod_supplies(&self, name: &str) -> bool {
        let Some(folder) = self.mod_dir() else {
            return false;
        };
        match self.resolve_file(name) {
            Some(ResolvedAssetFile::Loose { path, .. }) => path.starts_with(folder),
            Some(ResolvedAssetFile::Mix(_)) => self
                .lookup_asset_entry(name)
                .and_then(|(named, _)| named.archive.container_path())
                .is_some_and(|path| path.starts_with(folder)),
            None => false,
        }
    }

    /// Whether any loaded archive or loose asset in this manager is encrypted
    /// (`content_crypt`). Checks mounted/nested archives and already-snapshotted
    /// loose files in memory, plus unread loose files owned by the active mod.
    pub fn has_encrypted_content(&self) -> bool {
        if self
            .archives
            .iter()
            .chain(&self.archive_catalog)
            .any(|named| named.archive.is_decrypted())
        {
            return true;
        }
        let mod_root = self.mod_dir.as_deref();
        self.loose_files.values().any(|asset| match asset.bytes.get() {
            Some(Some(snapshot)) => snapshot.encrypted,
            Some(None) => false,
            None => {
                mod_root.is_some_and(|root| asset.path.starts_with(root))
                    && content_crypt::file_is_encrypted(&asset.path)
            }
        })
    }

    /// Whether `name` resolves to a file the game decrypted (an encrypted
    /// mod's, [`content_crypt`]): its plaintext must not leave this machine.
    pub fn from_encrypted_file(&self, name: &str) -> bool {
        if let Some(asset) = self.loose_asset(name) {
            match asset.bytes.get() {
                Some(Some(snapshot)) => return snapshot.encrypted,
                // An unreadable loose file fell through to the archive.
                Some(None) => {}
                None => return content_crypt::file_is_encrypted(&asset.path),
            }
        }
        self.lookup_asset_entry(name)
            .is_some_and(|(named, _)| named.archive.is_decrypted())
    }

    /// Read a loose file from the selected mod using the asset catalogue's
    /// case-insensitive lookup. Ambiguous spellings, unreadable files and
    /// oversized files are errors.
    pub fn read_mod_file_bounded(
        &self,
        name: &str,
        maximum: usize,
    ) -> Result<Option<Arc<[u8]>>, AssetError> {
        let Some(asset) = self.mod_loose_asset(name) else {
            return Ok(None);
        };
        // Room agreement ignores ASCII case. If two spellings exist, the
        // same digest can cover different bytes at the winning spelling.
        if asset.case_collision {
            return Err(AssetError::AmbiguousLooseName {
                name: name.to_owned(),
            });
        }
        asset.read(Some(maximum)).map(|snapshot| Some(snapshot.bytes))
    }

    /// The selected overlay for this provider, including asset tools that do
    /// not install the desktop process's global mod choice.
    pub fn mod_dir(&self) -> Option<&Path> {
        self.mod_dir.as_deref()
    }

    /// Whether this game is an Ares game (`rules::ares_switch`): the player's
    /// Ares setting is On, or, set to Auto, the selected mod mounted Ares's
    /// `ares.mix`, its own copy or the installation's. With no mod selected,
    /// Auto ignores it; Off never mounts it. Such a game's files take the
    /// forms an Ares launch gives them: the appended audio bags and the
    /// supplemental string tables.
    pub fn ships_ares(&self) -> bool {
        use crate::util::ares_launch::AresSetting;
        match self.ares_setting {
            AresSetting::On => true,
            AresSetting::Off => false,
            AresSetting::Auto => self.ares_mix_mounted(),
        }
    }

    /// Whether `ares.mix` is mounted: the file itself, whatever the setting.
    pub fn ares_mix_mounted(&self) -> bool {
        self.archives
            .iter()
            .any(|archive| archive_name_matches(&archive.name, "ares.mix"))
    }

    /// The player's Ares setting this game opened with.
    pub fn ares_setting(&self) -> crate::util::ares_launch::AresSetting {
        self.ares_setting
    }

    /// The player's Kratos setting this game opened with.
    pub fn kratos_setting(&self) -> crate::util::kratos_launch::KratosSetting {
        self.kratos_setting
    }

    /// The player's NPatch setting this game opened with.
    pub fn npatch_setting(&self) -> crate::util::npatch_launch::NpatchSetting {
        self.npatch_setting
    }

    /// The player's Phobos setting this game opened with.
    pub fn phobos_setting(&self) -> crate::util::phobos_launch::PhobosSetting {
        self.phobos_setting
    }

    /// Read the launch's Kratos setting before the game's rules are selected.
    /// A launch does this once, from the Options profile, as it sets the Ares
    /// setting when it opens its archives.
    pub fn set_kratos_setting(&mut self, setting: crate::util::kratos_launch::KratosSetting) {
        self.kratos_setting = setting;
    }

    /// Read the launch's NPatch setting before the game's rules are selected.
    pub fn set_npatch_setting(&mut self, setting: crate::util::npatch_launch::NpatchSetting) {
        self.npatch_setting = setting;
    }

    /// Read the launch's Phobos setting before the game's rules are selected.
    pub fn set_phobos_setting(&mut self, setting: crate::util::phobos_launch::PhobosSetting) {
        self.phobos_setting = setting;
    }

    /// Whether the Ares setting Auto mounts `ares.mix` for this game: a mod
    /// is selected and has one in reach, its own or the installation's. With
    /// it On opens the game Auto opens, and Off another
    /// (`AresSetting::where_it_decides`).
    pub fn auto_mounts_ares(&self) -> bool {
        self.mod_selected() && self.loose_path("ares.mix").is_some()
    }

    /// Make this the game the launch plays: its [`Self::ships_ares`] answer
    /// becomes the launch's (`util::ares_launch`), which a thread outside
    /// every reading scope loads its INIs by, as Ares.dll patches a whole
    /// launch. A launch's entry point calls it once the game's archives are
    /// open (the game, the probe and random-map commands, the asset tool),
    /// and so does the rebuild of the game's manager; a manager opened for a
    /// test or a read-only INI probe stays out of it.
    pub fn open_for_play(&self) {
        crate::util::ares_launch::open_for_play(self.ships_ares());
    }

    /// Read-only INI tooling without a complete retail installation. No game
    /// archives are implicitly registered; the probe may explicitly use the
    /// existing load_all_disk_mixes widening. Not a gameplay constructor.
    pub fn from_ini_probe_root(ra2_dir: &Path) -> Result<Self, AssetError> {
        Self::from_roots(ra2_dir, None)
    }

    fn from_roots(ra2_dir: &Path, mod_dir: Option<&Path>) -> Result<Self, AssetError> {
        let mut loose_files = Self::open_loose_root(ra2_dir)?;
        if let Some(mod_dir) = mod_dir {
            // Archives are found through this catalogue too
            // (`mount_named_archive`), so a mod's `expandmd50.mix` mounts where
            // the installation's would.
            for (name, mut asset) in Self::open_loose_root(mod_dir)? {
                asset.installation_copy = loose_files.remove(&name).map(Box::new);
                loose_files.insert(name, asset);
            }
        }
        Ok(Self {
            archives: Vec::new(),
            deferred_md_archives: Vec::new(),
            archive_catalog: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            room_inis: None,
            loose_files,
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: ra2_dir.to_path_buf(),
            mod_dir: mod_dir
                .map(|dir| crate::util::mod_package::ModFolder::loose(dir.to_path_buf())),
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            phobos_setting: Default::default(),
            pinned_names: None,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_loose_root_for_test(ra2_dir: &Path) -> Self {
        let mut manager = Self::from_ini_probe_root(ra2_dir).expect("open loose test root");
        manager.select_audio_pair();
        manager
    }

    /// [`Self::from_loose_root_for_test`] with a selected mod's loose folder
    /// read on top, as [`Self::with_mod`] reads one ([`Self::mod_selected`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_loose_roots_with_mod_for_test(ra2_dir: &Path, mod_dir: &Path) -> Self {
        let mut manager = Self::from_roots(ra2_dir, Some(mod_dir)).expect("open loose test roots");
        manager.select_audio_pair();
        manager
    }

    /// [`Self::from_loose_root_for_test`], opened with the player's Ares
    /// setting On, so it is an Ares game ([`Self::ships_ares`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_loose_root_with_ares_for_test(ra2_dir: &Path) -> Self {
        let mut manager = Self::from_loose_root_for_test(ra2_dir);
        manager.ares_setting = crate::util::ares_launch::AresSetting::On;
        manager
    }

    /// Load the core runtime archive stack for one native media-selection mode.
    pub fn new(ra2_dir: &Path, media_mode: MediaArchiveMode) -> Result<Self, AssetError> {
        Self::with_mod(ra2_dir, None, media_mode)
    }

    /// VERA: [`AssetStore::new`] with a mod folder's files read as if they
    /// had been copied on top of `ra2_dir`. gamemd has one folder; a mod made
    /// to be copied into it resolves the same from its own folder. Only a
    /// selected mod mounts `ares.mix`; with no mod selected it stays unused.
    pub fn with_mod(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
    ) -> Result<Self, AssetError> {
        Self::open_startup_archives(
            ra2_dir,
            mod_dir,
            media_mode,
            Default::default(),
            &ArchiveNames::default(),
            StartupArchivePolicy::OptionalWarnings,
        )
    }

    /// VERA: [`AssetStore::with_mod`] under the player's Ares setting
    /// (`util::ares_launch::AresSetting`), which can make the game an Ares
    /// game, or not, whatever its mod ships. `archive_names` selects names
    /// for the existing native archive slots without changing their order.
    /// Opening a manager does not make it the launch's game: a launch says so
    /// with [`Self::open_for_play`].
    pub fn with_mod_and_ares(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
        ares_setting: crate::util::ares_launch::AresSetting,
        archive_names: &ArchiveNames,
    ) -> Result<Self, AssetError> {
        let manager = Self::open_startup_archives(
            ra2_dir,
            mod_dir,
            media_mode,
            ares_setting,
            archive_names,
            StartupArchivePolicy::OptionalWarnings,
        )?;
        if ares_setting == crate::util::ares_launch::AresSetting::On && !manager.ares_mix_mounted()
        {
            log::warn!(
                "The Ares setting is On, but no ares.mix was found: the game reads the Ares way \
                 without Ares' own archive"
            );
        }
        Ok(manager)
    }

    /// Inspect the ordinary startup stack while retaining readable archives for
    /// resource diagnostics. Missing optional probes stay silent, except the
    /// map and movie media reported as optional issues. The partial
    /// manager is diagnostic only: ordinary startup still stops on required
    /// failures, while unreadable optional archives are logged and skipped.
    pub fn inspect_install(
        ra2_dir: &Path,
        media_mode: MediaArchiveMode,
    ) -> Result<(Self, Vec<ArchiveIssue>), AssetError> {
        let mut issues = Vec::new();
        let manager = Self::open_startup_archives(
            ra2_dir,
            None,
            media_mode,
            Default::default(),
            &ArchiveNames::default(),
            StartupArchivePolicy::Inspect(&mut issues),
        )?;
        Ok((manager, issues))
    }

    /// Init_Base_Mix_Files (0x005301A0) and Init_Mix_Files (0x00530460)
    /// retain their native slots and order. A mod may replace the stock
    /// EXPANDMD, MAPSMD, MULTIMD, THEMEMD and MOVMD names through data;
    /// the masters, other fixed names and native fallbacks stay the same.
    fn open_startup_archives(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
        ares_setting: crate::util::ares_launch::AresSetting,
        archive_names: &ArchiveNames,
        mut policy: StartupArchivePolicy<'_>,
    ) -> Result<Self, AssetError> {
        // `-ra2` selects the original RA2 archive family for every data slot:
        // maps, multiplayer, theme and movies all switch to the non-md names.
        // Mod-provided archive names are intentionally overridden in this mode
        // — a ra2 launch plays the base game, not a mod's md expansion stack.
        let ra2_names = ArchiveNames::ra2();
        let ra2_mode = crate::util::ra2_launch::enabled();
        let archive_names = if ra2_mode { &ra2_names } else { archive_names };
        // RA2 shipped movies/maps as a numbered family from the discs
        // (MOVIES01.., MAPS01..), not YR's single index-3 slot. The wildcard
        // mode mounts the whole family, so use it for a ra2 launch unless the
        // player explicitly asked for CD mode already (both are wildcards).
        let media_mode = if ra2_mode {
            MediaArchiveMode::CdWildcard
        } else {
            media_mode
        };
        archive_names
            .validate()
            .map_err(|detail| AssetError::ParseError {
                format: "archive names".into(),
                detail,
            })?;
        let mut manager = Self::from_roots(ra2_dir, mod_dir)?;
        manager.ares_setting = ares_setting;
        manager.archive_names = archive_names.clone();

        // WinMain registers the YR language archive before the RA2 fallback,
        // and Init_Game later runs Init_Base_Mix_Files (0x0052BB64). Ares's
        // Expand_MIX_Reorg (hook 0x006BD7E3, before the LANGMD.MIX constructor
        // call at 0x006BD7EF) runs Init_Base_Mix_Files there instead, and
        // Expand_MIX_Deorg (0x0052BB64) skips Init_Game's call, so expansions
        // and the masters resolve ahead of LANGMD.MIX and LANGUAGE.MIX.
        // VERA's No mod choice ignores an installed ares.mix, so an Ares
        // installation can also play the original game. A selected mod may
        // supply it or inherit the installation's copy. Decide before any
        // mount: Ares changes source priority as well as INI parsing.
        // VERA: the player's Ares setting On mounts the installation's copy
        // with no mod selected too, and Off mounts none.
        let ares = match ares_setting {
            crate::util::ares_launch::AresSetting::Auto => manager.auto_mounts_ares(),
            crate::util::ares_launch::AresSetting::On => true,
            crate::util::ares_launch::AresSetting::Off => false,
        };
        if !ares {
            manager.mount_language_archives(&mut policy)?;
        }
        manager.mount_base_mix_files(ares, archive_names, &mut policy)?;
        if ares {
            manager.mount_language_archives(&mut policy)?;
        }

        // AudioSystem__Init uses exactly one archive: the MD archive when
        // present, otherwise the base archive.
        if !manager.mount_startup_archive("audiomd.mix", false, &mut policy)? {
            manager.mount_startup_archive("audio.mix", false, &mut policy)?;
        }

        manager.select_audio_pair();

        // Init_External_Cache_Local_Mixes @ 0x00530000 (Init_Game call at
        // 0x0052C307, after Init_Base_Mix_Files at 0x0052BB64 and before
        // Init_Mix_Files at 0x0052C59C): every `ECACHE*.MIX`, then every
        // `ELOCAL*.MIX`, registered as listed. A missing or unreadable one is
        // skipped (MixFileClass__Constructor @ 0x005B3C20 leaves it unlinked).
        manager.mount_wildcard_archives(None, "ecache")?;
        manager.mount_wildcard_archives(None, "elocal")?;

        // Init_Mix_Files constructs only these named core archives. Optional
        // constructors are allowed to fail exactly where retail does not gate
        // startup on their result.
        manager.mount_startup_archive("conqmd.mix", true, &mut policy)?;
        manager.mount_startup_archive("genermd.mix", false, &mut policy)?;
        manager.mount_startup_archive("generic.mix", false, &mut policy)?;
        manager.mount_startup_archive("isogenmd.mix", false, &mut policy)?;
        manager.mount_startup_archive("isogen.mix", false, &mut policy)?;
        manager.mount_startup_archive("conquer.mix", true, &mut policy)?;
        manager.mount_startup_archive("cameomd.mix", true, &mut policy)?;
        manager.mount_startup_archive("cameo.mix", true, &mut policy)?;

        manager.mount_startup_map_media(media_mode, archive_names, &mut policy)?;
        manager.mount_reported_archive(&archive_names.multiplayer, &mut policy)?;
        manager.mount_startup_archive(&archive_names.theme, false, &mut policy)?;
        // VERA presentation extension: native YR mounts THEME.MIX only when
        // THEMEMD.MIX is absent, and native RA2 never mounts THEMEMD.MIX. Keep
        // the active edition's theme archive first, then make the other
        // edition's music archive available behind it without displacing active
        // files (`thememd.mix` defers under `-ra2` via `skip_md_for_ra2`). Its
        // songs play only with Mix Edition Playlists
        // (`[VERA] MixEditionPlaylists=`, off by default).
        let other_theme = if ra2_mode { "thememd.mix" } else { "theme.mix" };
        manager.mount_startup_archive(other_theme, false, &mut policy)?;
        manager.mount_startup_movie_media(media_mode, archive_names, &mut policy)?;

        // `-ra2`: mount the deferred MD members only after the whole RA2 base
        // stack owns the first-match slots. Shell art absent from the base
        // archives is then filled from these, while the non-md INI roots keep
        // all game data on the original RA2 side.
        manager.mount_deferred_md_archives();

        // Loose YRO archives are deliberately absent here. Retail registers
        // each one during SessionClass scenario enumeration, immediately
        // before opening its embedded PKT, and retains that registered object.
        manager.catalog_named_nested_archives();
        log::info!(
            "Retail archive search order ({} registered archives, first match wins):",
            manager.archives.len()
        );
        for (i, named) in manager.archives.iter().enumerate() {
            log::info!(
                "  [{:2}] {} ({} entries)",
                i,
                named.name,
                named.archive.entry_count()
            );
        }

        Ok(manager)
    }

    /// Freeze the independent CCFile winners at native AudioIndex construction.
    /// `Init_Game @ 0x0052BBC7 -> AudioInit @ 0x00406B10 -> AudioIndex @ 0x004011C0` precedes bulk
    /// mounts at 0x0052C59C. `CCFile::Open @ 0x00473D10` chooses loose before registered
    /// MIXes; missing pair members must not become available from later mounts.
    fn select_audio_pair(&mut self) {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let select = |name: &str| {
            let file = self.resolve_file(name)?;
            let entry = file.entry();
            Some(SelectedAudioFile {
                source_archive: entry.source_archive.to_owned(),
                entry_id: entry.entry_id,
                loose_name: matches!(file, ResolvedAssetFile::Loose { .. })
                    .then(|| name.to_owned()),
            })
        };
        // The browser build picks the same winner without reading a MIX
        // member: a read only to learn where the bag lies grew wasm memory,
        // which never shrinks, by the whole bag. An entry that cannot be
        // read is told when the pair loads (`load_reread_audio_pair`).
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let select = |name: &str| {
            if let Some(loose) = self.loose_asset(name)
                && loose.bytes().is_some()
            {
                return Some(SelectedAudioFile {
                    source_archive: loose.source_name.clone(),
                    entry_id: mix_hash(name),
                    loose_name: Some(name.to_owned()),
                });
            }
            let (named, entry_id) = self.lookup_asset_entry(name)?;
            named.archive.get_reread_by_id(entry_id)?;
            Some(SelectedAudioFile {
                source_archive: named.name.clone(),
                entry_id,
                loose_name: None,
            })
        };
        // Installed hook4011C0 -> Audio_Load1005ADD0: audio, ares, audio01..99.
        // Selection stays before bulk mounts. Executed native loop and merge:
        // tools/rules_oracle/ares_audio_bags.{py,json,md}.
        let stems = if self.ships_ares() {
            ["audio".to_owned(), "ares".to_owned()]
                .into_iter()
                .chain((1..100).map(|i| format!("audio{i:02}")))
                .collect::<Vec<_>>()
        } else {
            vec!["audio".to_owned()]
        };
        self.audio_pairs = stems
            .into_iter()
            .map(|stem| SelectedAudioPair {
                idx: select(&format!("{stem}.idx")),
                bag: select(&format!("{stem}.bag")),
            })
            .collect();
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn selected_audio_ref<'a>(
        &'a self,
        selected: &'a SelectedAudioFile,
    ) -> Option<AssetResolutionRef<'a>> {
        let bytes = if let Some(name) = selected.loose_name.as_deref() {
            self.loose_asset(name)?.bytes()?
        } else {
            self.archives
                .iter()
                .chain(self.archive_catalog.iter())
                .find(|archive| archive.name == selected.source_archive)?
                .archive
                .get_by_id(selected.entry_id)?
        };
        Some(AssetResolutionRef {
            bytes,
            source_archive: &selected.source_archive,
            entry_id: selected.entry_id,
        })
    }

    /// The browser build's [`Self::selected_audio_ref`]: the same file where
    /// it lies, read nothing now and kept by no archive, so an audio bag
    /// (100 MiB and more in the retail archives) never stays in wasm memory,
    /// which never shrinks, whole.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn selected_audio_reread(
        &self,
        selected: &SelectedAudioFile,
    ) -> Option<crate::assets::mix_archive::Reread> {
        if let Some(name) = selected.loose_name.as_deref() {
            return self.loose_asset(name)?.snapshot().cloned().map(Into::into);
        }
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .find(|archive| archive.name == selected.source_archive)?
            .archive
            .get_reread_by_id(selected.entry_id)
    }

    /// The browser build's [`load_audio_index_pair`] of a selected pair, with
    /// the same sources and the same outcomes: the index read once and
    /// parsed, the bag read a piece at a time for its length and SHA-256 (the
    /// identity the desktop hashes from the whole bag), then a sample at a
    /// time as sounds decode. An error names a file that cannot be read, as
    /// `missing` does in [`Self::load_audio_index`], or is that pair's
    /// `ParseError` for an index that does not parse.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn load_reread_audio_pair(
        &self,
        idx: &SelectedAudioFile,
        bag: &SelectedAudioFile,
        layout_ares: bool,
        missing: impl Fn(&SelectedAudioFile) -> AssetError,
    ) -> Result<LoadedAudioIndex, AssetError> {
        let idx_bytes = self
            .selected_audio_reread(idx)
            .and_then(|file| file.read())
            .ok_or_else(|| missing(idx))?;
        let bag_file = self
            .selected_audio_reread(bag)
            .ok_or_else(|| missing(bag))?;
        let mut digest = crate::util::sha256::Sha256::new();
        if !bag_file.read_chunks(|piece| digest.update(piece)) {
            return Err(missing(bag));
        }
        let sources = AudioIndexSources {
            idx: AudioSourceIdentity {
                source_archive: idx.source_archive.clone(),
                entry_id: idx.entry_id,
                payload_len: idx_bytes.len(),
                source_sha256: crate::util::sha256::sha256_hex(&idx_bytes),
            },
            bag: AudioSourceIdentity {
                source_archive: bag.source_archive.clone(),
                entry_id: bag.entry_id,
                payload_len: bag_file.len(),
                source_sha256: crate::util::sha256::digest_hex(digest.finalize()),
            },
        };
        let index = if layout_ares {
            AudioIndex::from_ares_idx_reread(&idx_bytes, bag_file)
        } else {
            AudioIndex::from_idx_reread(&idx_bytes, bag_file)
        };
        let index = index.ok_or_else(|| AssetError::ParseError {
            format: "audio.idx".to_owned(),
            detail: format!("unsupported or truncated index from {}", idx.source_archive),
        })?;
        Ok(LoadedAudioIndex {
            index,
            sources,
            additional_sources: Vec::new(),
        })
    }

    /// Load the startup-selected catalog. Call only when launch policy
    /// enables the index: selection retains MIX handles without copying BAG
    /// data, and this method performs parsing and the index's owned BAG copy.
    /// Loose overrides already use the manager's existing byte snapshot.
    /// Stock has one strict pair; Ares skips invalid pairs in its frozen append
    /// list. Neither mode retries another archive or backtracks per sample.
    pub fn load_audio_index(&self) -> Result<Option<LoadedAudioIndex>, AssetError> {
        let missing = |source: &SelectedAudioFile| AssetError::AssetNotFound {
            name: format!(
                "retained audio entry {:08X} in {}",
                source.entry_id, source.source_archive
            ),
        };
        if !self.ships_ares() {
            let Some(pair) = self.audio_pairs.first() else {
                return Ok(None);
            };
            let (Some(idx), Some(bag)) = (&pair.idx, &pair.bag) else {
                return Ok(None);
            };
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            {
                let idx_bytes = self.selected_audio_ref(idx).ok_or_else(|| missing(idx))?;
                let bag_bytes = self.selected_audio_ref(bag).ok_or_else(|| missing(bag))?;
                return load_audio_index_pair(idx_bytes, bag_bytes).map(Some);
            }
            // The browser build's: as `load_audio_index_pair`, the bag not held.
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            return self
                .load_reread_audio_pair(idx, bag, false, &missing)
                .map(Some);
        }
        {
            let mut indexes = Vec::new();
            let mut sources = Vec::new();
            for pair in &self.audio_pairs {
                let (Some(idx), Some(bag)) = (&pair.idx, &pair.bag) else {
                    continue;
                };
                // The browser build's: the same pair and outcomes, the bag
                // not held (`load_reread_audio_pair`).
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                match self.load_reread_audio_pair(idx, bag, true, &missing) {
                    Ok(loaded) => {
                        sources.push(loaded.sources);
                        indexes.push(loaded.index);
                    }
                    Err(AssetError::ParseError { .. }) => log::warn!(
                        "Ares audio pair skipped: malformed index from {}",
                        idx.source_archive
                    ),
                    Err(error) => log::warn!("Ares audio pair skipped: {error}"),
                }
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                {
                    let Some(idx_bytes) = self.selected_audio_ref(idx) else {
                        log::warn!("Ares audio pair skipped: {}", missing(idx));
                        continue;
                    };
                    let Some(bag_bytes) = self.selected_audio_ref(bag) else {
                        log::warn!("Ares audio pair skipped: {}", missing(bag));
                        continue;
                    };
                    // Open1005AA00 rejects only this pair on short reads. The outer
                    // append loop continues, including when audio itself is absent.
                    let Some(index) =
                        AudioIndex::from_ares_idx_bag(idx_bytes.bytes, bag_bytes.bytes.to_vec())
                    else {
                        log::warn!(
                            "Ares audio pair skipped: malformed index from {}",
                            idx_bytes.source_archive
                        );
                        continue;
                    };
                    sources.push(audio_index_sources(idx_bytes, bag_bytes));
                    indexes.push(index);
                }
            }
            let mut sources = sources.into_iter();
            let Some(first) = sources.next() else {
                return Ok(None);
            };
            Ok(Some(LoadedAudioIndex {
                index: AudioIndex::merge_ares(indexes),
                sources: first,
                additional_sources: sources.collect(),
            }))
        }
    }

    /// Look up a file by name across all loaded archives.
    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        if let Some(file) = self.room_inis.as_ref().and_then(|room| room.raw(name)) {
            return file.map(<[u8]>::to_vec);
        }
        if let Some((loose, bytes)) = self.loose_bytes(name) {
            log::trace!("Found loose '{}' at {}", name, loose.path.display());
            return Some(bytes.to_vec());
        }
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        log::trace!("Found '{}' in {}", name, named.name);
        // The browser build copies from a share: an entry of an archive read
        // on demand is then not kept beside the caller's own copy (a theater
        // load reads every TMP of the theater this way). A failed read is
        // remembered, so the lookup below reads nothing again.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if let Some(data) = named.archive.get_shared_by_id(entry_id) {
            return Some(data.to_vec());
        }
        named.archive.get_by_id(entry_id).map(|data| data.to_vec())
    }

    /// Look up a file by name without copying the asset bytes.
    pub fn get_ref(&self, name: &str) -> Option<&[u8]> {
        if let Some(file) = self.room_inis.as_ref().and_then(|room| room.raw(name)) {
            return file;
        }
        if let Some((loose, bytes)) = self.loose_bytes(name) {
            log::trace!("Found loose '{}' at {}", name, loose.path.display());
            return Some(bytes);
        }
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        log::trace!("Found '{}' in {}", name, named.name);
        named.archive.get_by_id(entry_id)
    }

    /// [`Self::get_ref`]'s file as a share of its storage, for a reader that
    /// outlives the borrow (a theme song the audio device streams).
    pub fn get_shared(&self, name: &str) -> Option<SharedBytes> {
        if let Some(bytes) = self.loose_asset(name).and_then(LooseAsset::shared) {
            return Some(bytes);
        }
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        named.archive.get_shared_by_id(entry_id)
    }

    /// The browser build's: [`Self::get_shared`]'s file as a
    /// [`crate::assets::mix_archive::Reread`], for a reader that reads it
    /// again later without keeping it in wasm memory, which never shrinks,
    /// meanwhile (a declared model decoded when first drawn).
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn get_reread(&self, name: &str) -> Option<crate::assets::mix_archive::Reread> {
        if let Some(bytes) = self
            .loose_asset(name)
            .and_then(|loose| loose.snapshot().cloned())
        {
            return Some(bytes.into());
        }
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        named.archive.get_reread_by_id(entry_id)
    }

    /// Registered archive fallback for mutable loose-file owners. These callers
    /// read current disk bytes themselves; cached startup loose snapshots must
    /// not resurrect a file they just deleted (e.g. Keyboard Reset All5FBA05).
    pub fn get_archive_ref(&self, name: &str) -> Option<&[u8]> {
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        named.archive.get_by_id(entry_id)
    }

    /// Look up a file by name and return both the bytes and source archive name.
    pub fn get_with_source(&self, name: &str) -> Option<(Vec<u8>, String)> {
        let (bytes, source) = self.get_with_source_ref(name)?;
        Some((bytes.to_vec(), source.to_owned()))
    }

    /// Look up a file by name and return both the borrowed bytes and source archive name.
    pub fn get_with_source_ref(&self, name: &str) -> Option<(&[u8], &str)> {
        let resolved = self.resolve_ref(name)?;
        Some((resolved.bytes, resolved.source_archive))
    }

    /// Resolve one file through the normal first-match archive lookup.
    pub fn resolve_ref(&self, name: &str) -> Option<AssetResolutionRef<'_>> {
        if let Some(file) = self.room_inis.as_ref().and_then(|room| room.raw(name)) {
            return file.map(|bytes| AssetResolutionRef {
                bytes,
                source_archive: "room",
                entry_id: mix_hash(name),
            });
        }
        self.resolve_file(name).map(ResolvedAssetFile::entry)
    }

    fn resolve_file(&self, name: &str) -> Option<ResolvedAssetFile<'_>> {
        self.resolve_file_with_limit(name, None)
            .expect("unbounded asset resolution cannot exceed a read limit")
    }

    /// Resolve the same VFS winner while bounding a first loose-file read.
    /// An oversized winner is an error, never permission to select a smaller
    /// archive fallback. Existing snapshots and mapped MIX entries stay borrowed.
    pub fn resolve_ref_bounded(
        &self,
        name: &str,
        maximum: usize,
    ) -> Result<Option<AssetResolutionRef<'_>>, AssetError> {
        if let Some(file) = self.room_inis.as_ref().and_then(|room| room.raw(name)) {
            if let Some(bytes) = file
                && bytes.len() > maximum
            {
                return Err(AssetError::ReadLimitExceeded {
                    maximum,
                    actual: bytes.len() as u64,
                });
            }
            return Ok(file.map(|bytes| AssetResolutionRef {
                bytes,
                source_archive: "room",
                entry_id: mix_hash(name),
            }));
        }
        self.local_ref_bounded(name, maximum)
    }

    pub fn local_ref_bounded(
        &self,
        name: &str,
        maximum: usize,
    ) -> Result<Option<AssetResolutionRef<'_>>, AssetError> {
        Ok(self
            .resolve_file_with_limit(name, Some(maximum))?
            .map(ResolvedAssetFile::entry))
    }

    /// Copies supplied by the active mod, loose first then in registration
    /// order. A presentation slot can try the next copy when one cannot fit.
    pub fn mod_asset_candidates<'a>(
        &'a self,
        name: &str,
        maximum: usize,
    ) -> impl Iterator<Item = (&'a [u8], &'a str)> + use<'a, Room> {
        self.presentation_asset_candidates(name, maximum, true)
    }

    /// Installation copies a presentation slot can use when no mod copy fits.
    pub fn base_asset_candidates<'a>(
        &'a self,
        name: &str,
        maximum: usize,
    ) -> impl Iterator<Item = (&'a [u8], &'a str)> + use<'a, Room> {
        self.presentation_asset_candidates(name, maximum, false)
    }

    fn presentation_asset_candidates<'a>(
        &'a self,
        name: &str,
        maximum: usize,
        from_selected_mod: bool,
    ) -> impl Iterator<Item = (&'a [u8], &'a str)> + use<'a, Room> {
        let from_mod = |path: &Path| self.mod_dir().is_some_and(|root| path.starts_with(root));
        let loose = self
            .loose_asset(name)
            .and_then(|loose| match (from_mod(&loose.path), from_selected_mod) {
                (true, true) | (false, false) => Some(loose),
                (true, false) => loose.installation_copy.as_deref(),
                (false, true) => None,
            })
            .into_iter()
            .filter_map(move |loose| {
                let bytes = loose.bytes_bounded(maximum).ok()??;
                Some((bytes, loose.source_name.as_str()))
            });
        let entry_id = mix_hash(name);
        let archives = self
            .archives
            .iter()
            .filter(move |named| {
                named.archive.container_path().is_some_and(from_mod) == from_selected_mod
            })
            .filter_map(move |named| {
                let bytes = named.archive.get_by_id(entry_id)?;
                (bytes.len() <= maximum).then_some((bytes, named.name.as_str()))
            });
        loose.chain(archives)
    }

    /// Select the bytes and their physical source together, within the caller's
    /// optional read limit. An unreadable loose file can fall back to MIX.
    pub fn resolve_file_with_limit(
        &self,
        name: &str,
        maximum: Option<usize>,
    ) -> Result<Option<ResolvedAssetFile<'_>>, AssetError> {
        if let Some(loose) = self.loose_asset(name) {
            let bytes = match maximum {
                Some(maximum) => loose.bytes_bounded(maximum)?,
                None => loose.bytes(),
            };
            if let Some(bytes) = bytes {
                return Ok(Some(ResolvedAssetFile::Loose {
                    path: &loose.path,
                    entry: AssetResolutionRef {
                        bytes,
                        source_archive: &loose.source_name,
                        entry_id: mix_hash(name),
                    },
                }));
            }
        }
        let Some((named, entry_id)) = self.lookup_bounded_entry(name, maximum)? else {
            return Ok(None);
        };
        let Some(bytes) = named.archive.get_by_id(entry_id) else {
            return Ok(None);
        };
        if let Some(maximum) = maximum {
            check_asset_read_limit(bytes.len() as u64, maximum)?;
        }
        Ok(Some(ResolvedAssetFile::Mix(AssetResolutionRef {
            bytes,
            source_archive: &named.name,
            entry_id,
        })))
    }

    /// The browser build's [`Self::resolve_file_with_limit`]: the same winner
    /// and the same bytes, a MIX member's read as a share its archive does
    /// not keep (an entry kept already is that share).
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn resolve_file_unkept_with_limit(
        &self,
        name: &str,
        maximum: Option<usize>,
    ) -> Result<Option<UnkeptAssetFile<'_>>, AssetError> {
        if let Some(loose) = self.loose_asset(name) {
            let bytes = match maximum {
                Some(maximum) => loose.bytes_bounded(maximum)?,
                None => loose.bytes(),
            };
            if let Some(bytes) = bytes {
                return Ok(Some(UnkeptAssetFile::Loose(ResolvedAssetFile::Loose {
                    path: &loose.path,
                    entry: AssetResolutionRef {
                        bytes,
                        source_archive: &loose.source_name,
                        entry_id: mix_hash(name),
                    },
                })));
            }
        }
        let Some((named, entry_id)) = self.lookup_bounded_entry(name, maximum)? else {
            return Ok(None);
        };
        let Some(bytes) = named.archive.get_shared_by_id(entry_id) else {
            return Ok(None);
        };
        if let Some(maximum) = maximum {
            check_asset_read_limit(bytes.len() as u64, maximum)?;
        }
        Ok(Some(UnkeptAssetFile::Mix {
            bytes,
            source_archive: &named.name,
            entry_id,
        }))
    }

    /// Load through retail's `LoadFileFromMIX @ 0x005B40B0` boundary.
    /// Retail provenance: Sticky CRC file cache — `LoadFileFromMIX` @ `0x005B40B0`.
    /// Retail provenance: Availability probing — `CCFileClass__IsAvailable_MixThenRaw` @ `0x00473C50`.
    /// Retail provenance: Raw-before-MIX size selection — `CCFileClass__GetSize_RawThenMix` @ `0x00473C00`.
    /// Retail provenance: Raw-before-MIX byte selection — `CCFileClass__Open_RawThenMix` @ `0x00473D10`.
    /// A cache miss takes loose bytes before registered MIX bytes; that first CRC winner is sticky.
    pub fn load_file_from_mix(&self, name: &str) -> Option<MixFileLoad> {
        let cache_key = mix_hash(name);
        if let Some(cached) = self
            .mix_file_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&cache_key)
            .cloned()
        {
            return Some(cached);
        }

        let candidate = if let Some((loose, bytes)) = self.loose_bytes(name) {
            MixFileLoad {
                bytes: Arc::from(bytes),
                source_archive: Arc::from(loose.source_name.as_str()),
                #[cfg(test)]
                entry_id: cache_key,
            }
        } else {
            let (named, entry_id) = self.lookup_asset_entry(name)?;
            MixFileLoad {
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                bytes: Arc::from(named.archive.get_by_id(entry_id)?),
                // The browser build caches the share itself: an entry of an
                // archive read on demand is then held once, here, not also
                // kept by the archive for borrowed lookups.
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                bytes: named.archive.get_shared_by_id(entry_id)?.into_arc(),
                source_archive: Arc::from(named.name.as_str()),
                #[cfg(test)]
                entry_id,
            }
        };

        // A concurrent first load wins exactly once for this CRC. Returning
        // the occupied value preserves the native cache's CRC-only identity.
        let mut cache = self
            .mix_file_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Some(cache.entry(cache_key).or_insert(candidate).clone())
    }

    /// Register the loading-screen archive pair at the scenario-load boundary.
    ///
    /// Retail constructs the MD archive first and returns immediately when
    /// either archive is unavailable.
    ///
    /// Register the loading-screen archive pair at the scenario-load boundary.
    ///
    /// Native mounts `LOADMD.MIX` then `LOAD.MIX`, so MD duplicates win the
    /// first-match scan. `-ra2` keeps that pair: the RA2 INI roots make the
    /// *data* come from ra2.mix, while the MD archives remain the fallback for
    /// shell artwork (pointers, buttons, PALs, rank insignia) that the retail
    /// YR install keeps only inside its MD masters. Dropping them left those
    /// resources unresolvable.
    pub fn register_loading_archives(&mut self) -> Result<bool, AssetError> {
        // Native order is MD first, but in `-ra2` the first-match scan would
        // then resolve campaign background/title/bar SHPs (LS800BkgdName from
        // MISSION.INI, TTLBR*/SPLDBR*) to the YR copies in `loadmd.mix`. Mount
        // the base archive first so original RA2 loading art wins the lookup,
        // then add `loadmd.mix` as a fallback for art only shipped in YR.
        if crate::util::ra2_launch::enabled() {
            if !self.mount_named_archive("load.mix", false)? {
                return Ok(false);
            }
            self.mount_named_archive("loadmd.mix", false)?;
            return Ok(true);
        }
        if !self.mount_named_archive("loadmd.mix", false)? {
            return Ok(false);
        }
        if !self.mount_named_archive("load.mix", false)? {
            return Ok(false);
        }
        Ok(true)
    }

    /// Register the neutral shell archive pair at the shell-init boundary.
    ///
    /// `Shell_LoadNeutralMixArchives @ 0x00534E50` constructs `NTRLMD.MIX`
    /// first and returns immediately when it is unavailable, then constructs
    /// `NEUTRAL.MIX`. Their registration order makes MD duplicates win retail's
    /// first-match archive scan.
    pub fn register_neutral_archives(&mut self) -> Result<bool, AssetError> {
        // Native order is MD first, so MD duplicates would win the first-match
        // scan. Mount the base archive first in `-ra2` so original RA2 shell
        // art wins, then add the MD member purely as a fallback for artwork
        // only shipped inside the YR master. Both paths still require the
        // base `neutral.mix` (it holds the required SDBTNANM.SHP button art).
        if crate::util::ra2_launch::enabled() {
            if !self.mount_named_archive("neutral.mix", false)? {
                return Ok(false);
            }
            self.mount_named_archive("ntrlmd.mix", false)?;
            return Ok(true);
        }
        if !self.mount_named_archive("ntrlmd.mix", false)? {
            return Ok(false);
        }
        if !self.mount_named_archive("neutral.mix", false)? {
            return Ok(false);
        }
        Ok(true)
    }

    /// Register an additional named archive at the tail of the search list.
    ///
    /// This matches `MixFileClass__Constructor_Registered @ 0x005B3C20`.
    /// Existing archives retain priority and an already registered name is a
    /// no-op.
    pub fn load_nested(&mut self, name: &str) -> Result<(), AssetError> {
        self.mount_named_archive(name, true).map(|_| ())
    }

    /// InitSideMixFiles534FA0 and Ares1002FA00 retain the actual Side
    /// separately from this signed MIX selector. See ares_side_sidebar corpus.
    /// On failure the native caller aborts loading; partial MD registration is
    /// retained until the next attempt. VERA's saved-load transaction may roll
    /// registrations back, but this method does not invent a native rollback.
    pub fn activate_sidebar_archives(&mut self, mix_index: i32) -> Result<bool, AssetError> {
        let adjusted = mix_index.wrapping_sub(1);
        if adjusted < 0 {
            // Current enrolled retail4A80D0 returns2;534FC6 accepts only0/1.
            // This failure precedes destruction of the old archive slots.
            return Ok(false);
        }
        let index = adjusted.wrapping_add(1);
        let old = std::mem::take(&mut self.active_sidebar_archives);
        self.retire_registered_archives(&old);
        for (name, required) in [
            (format!("sidec{index:02}md.mix"), false),
            (format!("sidec{index:02}.mix"), true),
            (format!("sidenc{index:02}.mix"), false),
        ] {
            let mounted = self.mount_named_archive(&name, false)?;
            if mounted {
                self.active_sidebar_archives.push(name);
            } else if required {
                return Ok(false);
            }
        }
        //5352E3 ->72F350 ->730400 ->5B4270. The duplicate SIDEBAR
        // removal is native order, not a second independent cache owner.
        let mut cache = self
            .mix_file_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        for name in SIDEBAR_RETIRED_PALETTES {
            cache.remove(&mix_hash(name));
        }
        Ok(true)
    }

    fn retire_registered_archives(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let mut retained = Vec::with_capacity(self.archives.len());
        for archive in self.archives.drain(..) {
            if names
                .iter()
                .any(|name| archive_name_matches(&archive.name, name))
            {
                self.archive_catalog.push(archive);
            } else {
                retained.push(archive);
            }
        }
        self.archives = retained;
        self.rebuild_indexes();
    }

    /// Retail provenance: theater archive-group lifecycle — `Init_Theater` @ `0x005349C0`.
    ///
    /// The previous group is destroyed, every optional slot is attempted in
    /// caller order, successful slots are retained, and an unchanged theater
    /// identity is a no-op.
    pub fn activate_theater_archives(
        &mut self,
        theater_name: &str,
        archive_names: &[&str],
    ) -> Result<(), AssetError> {
        if self
            .active_theater
            .as_deref()
            .is_some_and(|active| active.eq_ignore_ascii_case(theater_name))
        {
            return Ok(());
        }

        if !self.active_theater_archives.is_empty() {
            let old_names = std::mem::take(&mut self.active_theater_archives);
            self.retire_registered_archives(&old_names);
        }

        for &name in archive_names {
            match self.mount_named_archive(name, false) {
                Ok(true) => self.active_theater_archives.push(name.to_string()),
                Ok(false) => {}
                Err(err) => {
                    log::warn!("Theater {theater_name}: skipping optional archive {name}: {err}");
                }
            }
        }
        self.active_theater = Some(theater_name.to_string());
        Ok(())
    }

    /// Prepare a replacement world without leaving the outgoing world's
    /// current-resolution search list pointed at another theater on error.
    /// Native Load67E440 is not globally atomic; this is VERA's candidate
    /// admission policy. Resident archive bytes and the explicitly process-
    /// sticky LoadFileFromMIX cache survive both outcomes.
    pub fn prepare_saved_load<T, E>(
        &mut self,
        prepare: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let previous = SavedLoadLookupAuthority {
            pinned_names: self.pinned_names.clone(),
            archives: self.archives.clone(),
            active_theater: self.active_theater.clone(),
            active_theater_archives: self.active_theater_archives.clone(),
            active_sidebar_archives: self.active_sidebar_archives.clone(),
        };
        let previous_sidebar_cache: Vec<_> = {
            let cache = self
                .mix_file_cache
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            SIDEBAR_RETIRED_PALETTES
                .iter()
                .map(|name| {
                    let key = mix_hash(name);
                    (key, cache.get(&key).cloned())
                })
                .collect()
        };
        let result = prepare(self);
        if result.is_err() {
            // Keep newly opened files resident but remove their registration.
            // Restored registrations use the exact prior bytes, even if an
            // attempted remount selected another backing file of the same name.
            for archive in std::mem::take(&mut self.archives) {
                if !previous.archives.iter().any(|old| old.name == archive.name)
                    && !self
                        .archive_catalog
                        .iter()
                        .any(|cached| cached.name == archive.name)
                {
                    self.archive_catalog.push(archive);
                }
            }
            self.archive_catalog
                .retain(|cached| !previous.archives.iter().any(|old| old.name == cached.name));
            self.pinned_names = previous.pinned_names;
            self.archives = previous.archives;
            self.active_theater = previous.active_theater;
            self.active_theater_archives = previous.active_theater_archives;
            {
                self.active_sidebar_archives = previous.active_sidebar_archives;
                let mut cache = self
                    .mix_file_cache
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                for (key, value) in previous_sidebar_cache {
                    if let Some(value) = value {
                        cache.insert(key, value);
                    } else {
                        cache.remove(&key);
                    }
                }
            }
            self.rebuild_indexes();
        }
        result
    }

    /// Load every additional top-level `.mix` file present in the RA2 directory.
    ///
    /// This is meant for tooling. Runtime code does not call it.
    pub fn load_all_disk_mixes(&mut self) -> Result<usize, AssetError> {
        let mut paths: Vec<PathBuf> = crate::util::file_system::read_dir(&self.ra2_dir)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                crate::util::file_system::is_file(&path)
                    && path
                        .extension()
                        .and_then(OsStr::to_str)
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("mix"))
            })
            .collect();
        paths.sort_by(|a, b| {
            a.file_name()
                .unwrap_or_default()
                .cmp(b.file_name().unwrap_or_default())
        });

        let mut loaded_count = 0usize;
        for path in paths {
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if self.archive_is_known(file_name) {
                continue;
            }

            let archive = match MixArchive::load(&path) {
                Ok(archive) => archive,
                Err(err) => {
                    log::debug!("Skipping {}: {}", path.display(), err);
                    continue;
                }
            };
            log::info!(
                "Loaded extra disk archive {} ({} entries)",
                file_name,
                archive.entry_count()
            );
            self.append_registered_archive(NamedArchive {
                name: file_name.to_string(),
                archive,
            });
            loaded_count += 1;
        }
        if loaded_count > 0 {
            self.catalog_named_nested_archives();
        }

        Ok(loaded_count)
    }

    /// Check the registered MIX and startup loose-file catalogs without loading
    /// payloads. Catalog presence does not guarantee a subsequent disk read.
    /// Retail provenance: MIX-then-raw availability — `CCFileClass__IsAvailable_MixThenRaw` @ `0x00473C50`.
    pub fn contains(&self, name: &str) -> bool {
        self.lookup_asset_entry(name).is_some() || self.loose_asset(name).is_some()
    }

    /// Look up a loaded archive by its display/debug name.
    pub fn archive(&self, name: &str) -> Option<&MixArchive> {
        self.archive_with_source(name).map(|(_, archive)| archive)
    }

    /// Explicit archive lookup with its full consumed source identity.
    pub fn archive_with_source(&self, name: &str) -> Option<(&str, &MixArchive)> {
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .find(|archive| archive_name_matches(&archive.name, name))
            .map(|archive| (archive.name.as_str(), &archive.archive))
    }

    /// Visit all loaded archives in search order.
    pub fn visit_archives<F>(&self, mut visitor: F)
    where
        F: FnMut(&str, &MixArchive),
    {
        for archive in &self.archives {
            visitor(&archive.name, &archive.archive);
        }
        for archive in &self.archive_catalog {
            visitor(&archive.name, &archive.archive);
        }
    }

    /// Return the names of all loaded archives.
    pub fn loaded_archive_names(&self) -> Vec<String> {
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .map(|archive| archive.name.clone())
            .collect()
    }

    /// Return only the archives that participate in name lookup.
    ///
    /// [`Self::loaded_archive_names`] also reports the catalogued nested
    /// archives, whose contents are parsed and in memory but absent from the
    /// lookup index — `get`/`resolve_ref` cannot reach them. Tools that report
    /// where an asset lives need to tell the two apart, or they present
    /// unreachable bytes as if normal lookup would find them.
    pub fn registered_archive_names(&self) -> Vec<String> {
        self.archives
            .iter()
            .map(|archive| archive.name.clone())
            .collect()
    }

    /// The active theater name last installed by [`Self::activate_theater_archives`].
    pub fn active_theater(&self) -> Option<&str> {
        self.active_theater.as_deref()
    }

    /// Build an isolated read-only store searching only `archives` in order,
    /// with no loose files, mod folder, or room INI overrides.
    pub fn from_archives_only(archives: Vec<(String, MixArchive)>) -> Self {
        let mut manager = Self {
            archives: archives
                .into_iter()
                .map(|(name, archive)| NamedArchive { name, archive })
                .collect(),
            deferred_md_archives: Vec::new(),
            archive_catalog: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            room_inis: None,
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            phobos_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();
        manager
    }

    /// The archives name lookups search, in search order, with their names.
    pub fn registered_archives(&self) -> impl Iterator<Item = (&str, &MixArchive)> {
        self.archives
            .iter()
            .map(|archive| (archive.name.as_str(), &archive.archive))
    }

    /// VERA: the archives [`Self::activate_theater_archives`] would add for
    /// `archive_names`, without adding them: in its order, each found as
    /// mounting finds it once the ones before it are added. One already
    /// registered searches where it is and is left out. Lets a theater's files
    /// be compared with no theater active ([`Self::resolve_ref_with_unmounted`]).
    pub fn theater_archives_unmounted(&self, archive_names: &[&str]) -> Vec<UnmountedArchive<'_>> {
        let mut found: Vec<UnmountedArchive<'_>> = Vec::new();
        for &name in archive_names {
            let (source, archive) = match self.locate_named_archive(name) {
                Some(NamedArchiveLocation::Registered) => continue,
                Some(NamedArchiveLocation::Loose(path)) => (
                    name.to_string(),
                    MixArchive::load(&path).ok().map(Cow::Owned),
                ),
                Some(NamedArchiveLocation::Catalogued(position)) => {
                    let archive = &self.archive_catalog[position];
                    (archive.name.clone(), Some(Cow::Borrowed(&archive.archive)))
                }
                Some(NamedArchiveLocation::Nested {
                    parent_index,
                    entry_id,
                }) => {
                    let parent = &self.archives[parent_index];
                    (
                        format!("{} -> {name}", parent.name),
                        nested_archive(&parent.archive, entry_id),
                    )
                }
                // Mounted, the first earlier one holding it would hold it.
                None => {
                    let id = mix_hash(name);
                    let Some((parent, archive)) = found.iter().find_map(|earlier| {
                        let archive = earlier.archive.as_deref()?;
                        archive
                            .contains_id(id)
                            .then_some((&earlier.source, archive))
                    }) else {
                        continue;
                    };
                    (format!("{parent} -> {name}"), nested_archive(archive, id))
                }
            };
            found.push(UnmountedArchive { source, archive });
        }
        found
    }

    /// The installed file (mod folders included), independent of the active
    /// map's terrain pins. Lobby agreement compares this same installation
    /// before and after a map preview or match.
    pub fn installed_file(&self, name: &str) -> Option<(&str, &[u8])> {
        self.resolve_ref_with_unmounted(name, &[])
    }

    /// VERA: compare installed files with this theater's archives searched
    /// after the registered archives. A loose file wins, else the first MIX
    /// whose index lists the name, even one that cannot read it.
    pub fn resolve_ref_with_unmounted<'a>(
        &'a self,
        name: &str,
        unmounted: &'a [UnmountedArchive<'a>],
    ) -> Option<(&'a str, &'a [u8])> {
        if let Some(loose) = self.installed_loose_asset(name)
            && let Some(bytes) = loose.bytes()
        {
            return Some((loose.source_name.as_str(), bytes));
        }
        if let Some((named, entry_id)) = self.lookup_registered_entry(name) {
            return named
                .archive
                .get_by_id(entry_id)
                .map(|bytes| (named.name.as_str(), bytes));
        }
        let id = mix_hash(name);
        unmounted.iter().find_map(|unmounted| {
            let archive = unmounted.archive.as_deref()?;
            archive.contains_id(id).then(|| {
                archive
                    .get_by_id(id)
                    .map(|bytes| (unmounted.source.as_str(), bytes))
            })
        })?
    }

    /// Return the RA2 installation directory.
    pub fn ra2_dir(&self) -> &Path {
        &self.ra2_dir
    }

    /// `RawFile` on a relative path under the install directory, such as
    /// `taunts\tauam01.wav`: Windows opens it whatever the case of each
    /// component, so each one is matched exactly first, then without regard
    /// to ASCII case. Read from disk at each call; not part of the startup
    /// loose catalog, which holds top-level files only.
    pub fn read_install_file(&self, relative: &str) -> Option<Vec<u8>> {
        self.install_roots().find_map(|root| {
            let mut path = root.to_path_buf();
            for component in relative.split(['\\', '/']).filter(|part| !part.is_empty()) {
                let exact = path.join(component);
                path = if crate::util::file_system::exists(&exact) {
                    exact
                } else {
                    crate::util::case_insensitive_path::find(&path, component)?
                };
            }
            crate::util::file_system::read(&path).ok()
        })
    }

    /// Where a file of the installation is looked for: the mod folder first.
    fn install_roots(&self) -> impl Iterator<Item = &Path> {
        self.mod_dir
            .as_deref()
            .into_iter()
            .chain(std::iter::once(self.ra2_dir.as_path()))
    }

    /// VERA: read `pinned`'s names from its archives alone, until the next
    /// call: a loose file or another registered archive of such a name is
    /// passed over, and a name none of its archives hold is absent. `None`
    /// ends it. Every lookup by name follows it, which keeps one answer for
    /// a file across the loaders that read it; `load_file_from_mix` still
    /// returns what it cached, so pin only names it never loads. Returns the
    /// names pinned until now, for a caller that puts them back.
    pub fn pin_names(&mut self, pinned: Option<PinnedNames>) -> Option<PinnedNames> {
        std::mem::replace(&mut self.pinned_names, pinned)
    }

    /// Whether [`Self::pin_names`] is in effect.
    pub fn names_pinned(&self) -> bool {
        self.pinned_names.is_some()
    }

    /// The pinned names when `name` is one of them.
    fn pinned(&self, name: &str) -> Option<(&PinnedNames, i32)> {
        let pinned = self.pinned_names.as_ref()?;
        let id = mix_hash(name);
        pinned.names.contains(&id).then_some((pinned, id))
    }

    // Encrypted entries allocate on first read. Check the index before that allocation.
    fn lookup_bounded_entry(
        &self,
        name: &str,
        maximum: Option<usize>,
    ) -> Result<Option<(&NamedArchive, i32)>, AssetError> {
        let found = self.lookup_asset_entry(name);
        if let (Some((named, id)), Some(maximum)) = (found, maximum)
            && named.archive.is_decrypted()
            && let Some(entry) = named.archive.entry_by_id(id)
        {
            check_asset_read_limit(u64::from(entry.size), maximum)?;
        }
        Ok(found)
    }

    fn lookup_asset_entry(&self, name: &str) -> Option<(&NamedArchive, i32)> {
        if let Some((pinned, id)) = self.pinned(name) {
            return Some((&pinned.archives[*pinned.found.get(&id)?], id));
        }
        self.lookup_registered_entry(name)
    }

    fn lookup_registered_entry(&self, name: &str) -> Option<(&NamedArchive, i32)> {
        let location = self.lookup_location_for_name(name)?;
        let archive = self.archives.get(location.archive_index)?;
        Some((archive, location.entry_id))
    }

    /// Retail provenance: First-match MIX filename resolution — `MixFileSystem__Resolve_First` @ `0x005B4430`.
    /// Retail provenance: Padded filename CRC — `CRCEngine__AddData` @ `0x004A1DE0`.
    fn lookup_location_for_name(&self, name: &str) -> Option<AssetLocation> {
        self.lookup_index.get(&mix_hash(name)).copied()
    }

    /// Retail provenance: Append-before-tail registration — `MixFileClass` registered constructor @ `0x005B3C20`.
    fn append_registered_archive(&mut self, named: NamedArchive) {
        let archive_index = self.archives.len();
        index_first_matches(&mut self.lookup_index, archive_index, &named.archive);
        log::info!(
            "Registered {} at priority {} ({} entries)",
            named.name,
            archive_index,
            named.archive.entry_count()
        );
        self.archives.push(named);
        #[cfg(target_os = "horizon")]
        HORIZON_STARTUP_ARCHIVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(test)]
    fn mount_native_map_media(&mut self, mode: MediaArchiveMode) -> Result<(), AssetError> {
        self.mount_startup_map_media(
            mode,
            &ArchiveNames::default(),
            &mut StartupArchivePolicy::FailFast,
        )
    }

    fn mount_startup_map_media(
        &mut self,
        mode: MediaArchiveMode,
        archives: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        let maps = &archives.map_prefix;
        match mode {
            MediaArchiveMode::Numbered { media_index } => {
                let number = media_index.wrapping_add(1);
                self.mount_reported_archive(&format!("{maps}{number:02}.mix"), policy)?;
                self.mount_startup_archive(&format!("maps{number:02}.mix"), false, policy)?;
            }
            MediaArchiveMode::CdWildcard => {
                let wildcard = format!("{}*.MIX", maps.to_ascii_uppercase());
                let result = (|| {
                    let md = self.mount_wildcard_archives(None, maps)?;
                    if !md.matched {
                        // This is the native fallback branch. Active YR then
                        // fails its required-MD global check; see
                        // `mount_reported_archive` for why VERA continues.
                        self.mount_wildcard_archives(None, "maps")?;
                    }
                    if !md.first_registered {
                        return Err(AssetError::AssetNotFound {
                            name: wildcard.clone(),
                        });
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    Self::record_archive_issue(&wildcard, false, error, policy)?;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn mount_native_movie_media(&mut self, mode: MediaArchiveMode) -> Result<(), AssetError> {
        self.mount_startup_movie_media(
            mode,
            &ArchiveNames::default(),
            &mut StartupArchivePolicy::FailFast,
        )
    }

    fn mount_startup_movie_media(
        &mut self,
        mode: MediaArchiveMode,
        archives: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        let movmd = &archives.movie_prefix;
        match mode {
            MediaArchiveMode::Numbered { media_index } => {
                let number = media_index.wrapping_add(1);
                if !self.mount_startup_archive(&format!("{movmd}{number:02}.mix"), false, policy)? {
                    self.mount_reported_archive(&format!("movies{number:02}.mix"), policy)?;
                }
            }
            MediaArchiveMode::CdWildcard => {
                // Retail starts with root MOVMD, then each successful raw-file
                // probe overwrites the selected wildcard in this exact order.
                let upper = movmd.to_ascii_uppercase();
                let (md01, md03) = (format!("{upper}01.MIX"), format!("{upper}03.MIX"));
                let (sub01, sub03) = (format!("MIXFILES/{md01}"), format!("MIXFILES/{md03}"));
                let mut directory = None;
                let mut family = movmd.as_str();
                for (probe, selected_directory, selected_family) in [
                    ("MOVIES01.MIX", None, "movies"),
                    ("MIXFILES/MOVIES01.MIX", Some("MIXFILES"), "movies"),
                    (md01.as_str(), None, movmd.as_str()),
                    (sub01.as_str(), Some("MIXFILES"), movmd.as_str()),
                    (md03.as_str(), None, movmd.as_str()),
                    (sub03.as_str(), Some("MIXFILES"), movmd.as_str()),
                ] {
                    if self.raw_relative_file_available(probe) {
                        directory = selected_directory;
                        family = selected_family;
                    }
                }

                let name = if family == movmd.as_str() {
                    format!("{upper}*.MIX")
                } else {
                    "MOVIES*.MIX".to_string()
                };
                let result = (|| {
                    let mut mounted = self.mount_wildcard_archives(directory, family)?;
                    if !mounted.matched {
                        mounted = self.mount_wildcard_archives(None, "movies")?;
                    }
                    if !mounted.first_registered {
                        return Err(AssetError::AssetNotFound {
                            name: name.to_string(),
                        });
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    Self::record_archive_issue(&name, false, error, policy)?;
                }
            }
        }
        Ok(())
    }

    fn mount_wildcard_archives(
        &mut self,
        relative_directory: Option<&str>,
        family_prefix: &str,
    ) -> Result<WildcardMount, AssetError> {
        // Init_Mix_Files' CD search (`0x0047AF70`, FindFirstFileA at
        // `0x0047AFCF`/`0x0047B08A`) registers each match as it is listed.
        // VERA: with a mod, the listing is the one the installation's folder
        // would give with the mod's files copied on top.
        let directories: Vec<PathBuf> = [Some(self.ra2_dir.as_path()), self.mod_dir.as_deref()]
            .into_iter()
            .flatten()
            .map(|root| {
                relative_directory
                    .map_or_else(|| root.to_path_buf(), |relative| root.join(relative))
            })
            .collect();
        let entries = match crate::util::case_insensitive_path::native_listing_over(&directories) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(WildcardMount::default());
            }
            Err(err) => return Err(err.into()),
        };

        let mut result = WildcardMount::default();
        for path in entries {
            if !retail_enumerated_file(&path) {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if !mix_wildcard_family_matches(file_name, family_prefix) {
                continue;
            }
            // `-ra2` reads only the base archive family. A broad prefix such
            // as `maps` also matches YR members (`mapsmd03`, `mapsmo03`); skip
            // those so they cannot enter the search path ahead of RA2 data.
            if crate::util::ra2_launch::enabled() && is_md_startup_archive(file_name) {
                log::debug!("-ra2: skipping md wildcard archive {file_name}");
                continue;
            }

            let first_match = !result.matched;
            result.matched = true;
            let display_name = relative_directory
                .map(|relative| format!("{relative}\\{file_name}"))
                .unwrap_or_else(|| file_name.to_string());
            let registered = self.try_register_disk_archive(&path, &display_name);
            if first_match {
                result.first_registered = registered;
            }
        }
        Ok(result)
    }

    fn try_register_disk_archive(&mut self, path: &Path, display_name: &str) -> bool {
        if self.archive_is_known(display_name) {
            return true;
        }
        let archive = match MixArchive::load(path) {
            Ok(archive) => archive,
            Err(err) => {
                log::debug!("Skipping media archive {}: {}", path.display(), err);
                return false;
            }
        };
        self.append_registered_archive(NamedArchive {
            name: display_name.to_string(),
            archive,
        });
        true
    }

    fn raw_relative_file_available(&self, relative: &str) -> bool {
        self.install_roots()
            .any(|root| retail_enumerated_file(&root.join(relative)))
    }

    fn record_archive_issue(
        name: &str,
        required: bool,
        error: AssetError,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        match policy {
            StartupArchivePolicy::Inspect(issues) => {
                issues.push(ArchiveIssue {
                    name: name.to_owned(),
                    required,
                    detail: error.to_string(),
                });
                Ok(())
            }
            StartupArchivePolicy::OptionalWarnings if !required => {
                // Install warnings must remain optional when the game starts.
                // The test-only FailFast policy keeps the strict media gate.
                log::warn!("Skipping unavailable optional archive {name}: {error}");
                Ok(())
            }
            _ => Err(error),
        }
    }

    /// WinMain's LANGMD.MIX, then the RA2 LANGUAGE.MIX fallback.
    fn mount_language_archives(
        &mut self,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        self.mount_startup_archive("langmd.mix", false, policy)?;
        self.mount_startup_archive("language.mix", false, policy)?;
        Ok(())
    }

    /// Init_Base_Mix_Files 0x005301A0: every expansion slot in descending
    /// order, then the masters and their cache and local archives, with
    /// `ares.mix` between them for an Ares game (`ares`).
    fn mount_base_mix_files(
        &mut self,
        ares: bool,
        archive_names: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        for index in (0..=99).rev() {
            self.mount_startup_archive(
                &format!("{}{index:02}.mix", archive_names.expansion_prefix),
                false,
                policy,
            )?;
        }
        // Ares Load_Bootstrap_AresMIX (hook 0x0053029E, Ares::InitOwnResources)
        // constructs ares.mix once the expansion probe ends, before the
        // RA2MD.MIX constructor call at 0x005302AA, so it resolves after every
        // expansion and ahead of the masters. A missing file is skipped.
        if ares {
            self.mount_startup_archive("ares.mix", false, policy)?;
        }
        for name in MASTER_ARCHIVES {
            self.mount_startup_archive(name, true, policy)?;
        }
        for name in ["cachemd.mix", "cache.mix", "localmd.mix", "local.mix"] {
            self.mount_startup_archive(name, true, policy)?;
        }
        Ok(())
    }

    /// `-ra2` mounts the base member of each retail archive pair first so its
    /// resources win first-match, then mounts the MD members as a fallback
    /// layer. This is startup-only: direct/on-demand lookups of an md name
    /// still resolve, so explicit diagnostics are unaffected.
    fn skip_md_for_ra2(name: &str) -> bool {
        crate::util::ra2_launch::enabled() && is_md_startup_archive(name)
    }

    /// Append the deferred MD archives after the whole base stack is mounted.
    /// `lookup_index` uses `or_insert`, so a base entry already seen keeps its
    /// slot and an MD archive only fills names the RA2 side could not supply —
    /// shell art (pointers, buttons, PALs, rank insignia) the YR install keeps
    /// exclusively in its MD masters. Data still comes from the non-md INI
    /// roots (rules.ini/ra2.csf/BATTLE.INI), independent of this order.
    fn mount_deferred_md_archives(&mut self) {
        if self.deferred_md_archives.is_empty() {
            return;
        }
        let deferred = std::mem::take(&mut self.deferred_md_archives);
        for name in deferred {
            match self.mount_named_archive(&name, false) {
                Ok(mounted) => log::debug!("-ra2: mounted md fallback archive {name}: {mounted}"),
                Err(error) => log::debug!("-ra2: could not mount md fallback {name}: {error}"),
            }
        }
    }

    fn mount_startup_archive(
        &mut self,
        name: &str,
        required: bool,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<bool, AssetError> {
        if Self::skip_md_for_ra2(name) {
            // Keep the MD member for the deferred fallback pass instead of
            // dropping it. De-duplicate: the same name can be probed twice.
            if !self.deferred_md_archives.iter().any(|n| n == name) {
                self.deferred_md_archives.push(name.to_string());
            }
            return Ok(false);
        }
        match self.mount_named_archive(name, required) {
            Ok(mounted) => Ok(mounted),
            Err(error) => {
                Self::record_archive_issue(name, required, error, policy)?;
                Ok(false)
            }
        }
    }

    /// VERA extension: retail's Init_Mix_Files refuses to start without its map
    /// and movie media. Retail copies hold only scenarios and movies: the lists
    /// skip a missing map, a movie is skipped, and choosing a campaign mission
    /// without its map returns to the menu. So VERA starts without them. Unlike
    /// a silent optional probe, absence reaches the install check and log.
    fn mount_reported_archive(
        &mut self,
        name: &str,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<bool, AssetError> {
        match self.mount_named_archive(name, true) {
            Ok(mounted) => Ok(mounted),
            Err(error) => {
                Self::record_archive_issue(name, false, error, policy)?;
                Ok(false)
            }
        }
    }

    /// Where [`Self::mount_named_archive`] finds `name`, in its order: already
    /// registered, a loose file, the catalogued nested copy, else the first
    /// registered archive whose entry of that name it parses as a MIX.
    fn locate_named_archive(&self, name: &str) -> Option<NamedArchiveLocation> {
        if self
            .archives
            .iter()
            .any(|archive| archive_name_matches(&archive.name, name))
        {
            return Some(NamedArchiveLocation::Registered);
        }
        if let Some(path) = self.loose_path(name) {
            return Some(NamedArchiveLocation::Loose(path.to_path_buf()));
        }
        if let Some(position) = self
            .archive_catalog
            .iter()
            .position(|archive| archive_name_matches(&archive.name, name))
        {
            return Some(NamedArchiveLocation::Catalogued(position));
        }
        self.lookup_location_for_name(name)
            .map(|location| NamedArchiveLocation::Nested {
                parent_index: location.archive_index,
                entry_id: location.entry_id,
            })
    }

    fn mount_named_archive(&mut self, name: &str, required: bool) -> Result<bool, AssetError> {
        match self.locate_named_archive(name) {
            Some(NamedArchiveLocation::Registered) => Ok(true),
            Some(NamedArchiveLocation::Loose(disk_path)) => {
                let archive = MixArchive::load(&disk_path)?;
                if let Some(position) = self
                    .archive_catalog
                    .iter()
                    .position(|catalogued| archive_name_matches(&catalogued.name, name))
                {
                    self.archive_catalog.remove(position);
                }
                self.append_registered_archive(NamedArchive {
                    name: name.to_string(),
                    archive,
                });
                Ok(true)
            }
            Some(NamedArchiveLocation::Catalogued(position)) => {
                let archive = self.archive_catalog.remove(position);
                self.append_registered_archive(archive);
                Ok(true)
            }
            Some(NamedArchiveLocation::Nested {
                parent_index,
                entry_id,
            }) => {
                let parent_name = self.archives[parent_index].name.clone();
                let archive = self.archives[parent_index]
                    .archive
                    .nested_archive_by_id(entry_id)?
                    .ok_or_else(|| AssetError::AssetNotFound {
                        name: name.to_string(),
                    })?;
                self.append_registered_archive(NamedArchive {
                    name: format!("{parent_name} -> {name}"),
                    archive,
                });
                Ok(true)
            }
            None if required => Err(AssetError::AssetNotFound {
                name: name.to_string(),
            }),
            None => {
                log::debug!("{name} not found (optional, skipping)");
                Ok(false)
            }
        }
    }

    fn catalog_named_nested_archives(&mut self) {
        let mut discovered = Vec::new();

        for parent in &self.archives {
            for &nested_name in KNOWN_NESTED_MIX_NAMES {
                if self.archive_is_known(nested_name)
                    || discovered.iter().any(|archive: &NamedArchive| {
                        archive_name_matches(&archive.name, nested_name)
                    })
                {
                    continue;
                }

                let entry_id = mix_hash(nested_name);
                let Ok(Some(archive)) = parent.archive.nested_archive_by_id(entry_id) else {
                    continue;
                };
                if archive.entry_count() == 0 {
                    continue;
                }
                discovered.push(NamedArchive {
                    name: format!("{} -> {nested_name}", parent.name),
                    archive,
                });
            }
        }

        if !discovered.is_empty() {
            log::info!(
                "Catalogued {} unregistered named nested archives",
                discovered.len()
            );
            self.archive_catalog.extend(discovered);
        }
    }

    /// Register one loose YRO at its native scenario-enumeration point.
    ///
    /// `SessionClass__ScanMultiplayerMapFiles @ 0x00699980` performs this
    /// registration before deriving and opening the archive's embedded PKT.
    pub fn register_loose_yro_archive(&mut self, path: &Path) -> Result<bool, AssetError> {
        if !retail_enumerated_file(path)
            || !path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("yro"))
        {
            return Ok(false);
        }
        let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
            return Ok(false);
        };
        if self.archive_is_known(file_name) {
            return Ok(true);
        }

        let archive = MixArchive::load(path)?;
        self.append_registered_archive(NamedArchive {
            name: file_name.to_string(),
            archive,
        });
        Ok(true)
    }

    fn archive_is_known(&self, name: &str) -> bool {
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .any(|archive| archive_name_matches(&archive.name, name))
    }

    fn open_loose_root(ra2_dir: &Path) -> Result<HashMap<String, LooseAsset>, AssetError> {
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

    fn loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        if self.pinned(name).is_some() {
            return None;
        }
        self.installed_loose_asset(name)
    }

    fn installed_loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        let key = loose_lookup_key(name)?;
        self.loose_files.get(&key)
    }

    fn mod_loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        let directory = self.mod_dir()?;
        self.installed_loose_asset(name)
            .filter(|asset| asset.path.parent() == Some(directory))
    }

    /// Unreadable catalogued files must not hide a readable MIX fallback.
    fn loose_bytes(&self, name: &str) -> Option<(&LooseAsset, &[u8])> {
        let asset = self.loose_asset(name)?;
        Some((asset, asset.bytes()?))
    }

    fn loose_path(&self, name: &str) -> Option<&Path> {
        self.loose_asset(name).map(|asset| asset.path.as_path())
    }

    fn rebuild_indexes(&mut self) {
        self.lookup_index.clear();

        for (archive_index, named) in self.archives.iter().enumerate() {
            index_first_matches(&mut self.lookup_index, archive_index, &named.archive);
        }
    }
}

/// Index `archive`, mounted at `archive_index`, behind the archives `index`
/// already holds: an entry id an earlier archive holds keeps that archive, as
/// first-match resolution (`MixFileSystem__Resolve_First @ 0x005B4430`) finds.
fn index_first_matches(
    index: &mut HashMap<i32, AssetLocation>,
    archive_index: usize,
    archive: &MixArchive,
) {
    for entry in archive.entries() {
        index.entry(entry.id).or_insert(AssetLocation {
            archive_index,
            entry_id: entry.id,
        });
    }
}

fn archive_name_matches(stored_name: &str, requested_name: &str) -> bool {
    archive_lookup_keys(stored_name)
        .iter()
        .any(|key| key.eq_ignore_ascii_case(requested_name))
}

fn loose_lookup_key(name: &str) -> Option<String> {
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

fn mix_wildcard_family_matches(file_name: &str, family_prefix: &str) -> bool {
    let path = Path::new(file_name);
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mix"))
        && path
            .file_stem()
            .and_then(OsStr::to_str)
            .is_some_and(|stem| {
                stem.get(..family_prefix.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(family_prefix))
            })
}

fn archive_lookup_keys(name: &str) -> Vec<String> {
    let mut keys = Vec::with_capacity(3);
    keys.push(name.to_ascii_lowercase());

    if let Some(rest) = name.strip_prefix("nested:") {
        keys.push(rest.trim().to_ascii_lowercase());
    }
    if let Some((_, leaf)) = name.rsplit_once("->") {
        keys.push(leaf.trim().to_ascii_lowercase());
    }

    keys.sort();
    keys.dedup();
    keys
}

/// Install-directory fixtures, shared with client tests through `test-support`.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::assets::mix_hash::mix_hash;

    static TEST_SEQUENCE: AtomicU64 = AtomicU64::new(1);

    pub struct TestDirectory(PathBuf);

    impl TestDirectory {
        pub fn new(label: &str) -> Self {
            let sequence = TEST_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "vera20k-asset-manager-{label}-{}-{sequence}",
                std::process::id()
            ));
            std::fs::create_dir(&path).expect("create test directory");
            Self(path)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        pub fn write_mix(&self, archive_name: &str, entry_name: &str, body: &[u8]) {
            let path = self.0.join(archive_name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create archive parent");
            }
            std::fs::write(path, make_new_format_mix_bytes(entry_name, body))
                .expect("write test MIX");
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn make_new_format_mix_bytes(name: &str, body: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        let entry_id = mix_hash(name);

        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&(body.len() as u32).to_le_bytes());
        data.extend_from_slice(&entry_id.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&(body.len() as u32).to_le_bytes());
        data.extend_from_slice(body);
        data
    }

    pub fn audio_test_install(label: &str) -> TestDirectory {
        let dir = TestDirectory::new(label);
        for name in [
            "ra2md.mix",
            "ra2.mix",
            "cachemd.mix",
            "cache.mix",
            "localmd.mix",
            "local.mix",
            "conqmd.mix",
            "conquer.mix",
            "cameomd.mix",
            "cameo.mix",
            "mapsmd03.mix",
            "multimd.mix",
            "movmd03.mix",
        ] {
            dir.write_mix(name, "unrelated.bin", b"fixture");
        }
        dir
    }

    pub fn write_audio_archive(dir: &TestDirectory, name: &str, idx: &[u8], bag: &[u8]) {
        std::fs::write(
            dir.path().join(name),
            crate::assets::mix_archive::test_support::make_new_format_mix_bytes(&[
                ("audio.idx", idx),
                ("audio.bag", bag),
            ]),
        )
        .expect("write audio archive");
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::test_support::{TestDirectory, audio_test_install, make_new_format_mix_bytes};
    use super::*;

    #[test]
    fn an_encrypted_loose_file_reads_decrypted() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let dir = test_support::TestDirectory::new("encrypted-loose");
        let big = vec![3u8; (MAPPED_LOOSE_BYTES as usize) + 10];
        std::fs::write(dir.path().join("rulesmd.ini"), seal(b"[General]\nName=x\n", 8, 0x11)).unwrap();
        std::fs::write(dir.path().join("big.png"), seal(&big, 1 << 16, 0x22)).unwrap();
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        assert_eq!(assets.get("rulesmd.ini").as_deref(), Some(&b"[General]\nName=x\n"[..]));
        assert_eq!(assets.get_shared("big.png").as_deref(), Some(&big[..]));
        assert!(assets.from_encrypted_file("rulesmd.ini"));
        std::fs::write(dir.path().join("rulesmd.ini"), b"[Replacement]\n").unwrap();
        let cached = assets.local_ref_bounded("rulesmd.ini", 64).unwrap().unwrap();
        assert_eq!(cached.bytes, b"[General]\nName=x\n");
        assert!(assets.from_encrypted_file("rulesmd.ini"));
    }

    #[test]
    fn encrypted_archive_fallback_keeps_its_status_when_a_loose_file_disappears() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let dir = TestDirectory::new("encrypted-fallback");
        let loose = dir.path().join("child.ini");
        std::fs::write(&loose, b"loose").unwrap();
        let mut manager = empty_manager(dir.path());
        let path = dir.path().join("other.mix");
        let mix = make_new_format_mix_bytes("child.ini", b"archived");
        std::fs::write(&path, seal(&mix, 16, 7)).unwrap();
        manager.archives.push(NamedArchive {
            name: "other.mix".into(),
            archive: MixArchive::load(&path).unwrap(),
        });
        manager.rebuild_indexes();
        std::fs::remove_file(loose).unwrap();
        assert!(matches!(
            manager.local_ref_bounded("child.ini", 4),
            Err(AssetError::ReadLimitExceeded { maximum: 4, actual: 8 })
        ));
        let cached = manager.local_ref_bounded("child.ini", 8).unwrap().unwrap();
        assert_eq!(cached.bytes, b"archived");
        assert!(manager.from_encrypted_file("child.ini"));
        assert!(manager.has_encrypted_content());
    }

    #[test]
    fn has_encrypted_content_detects_unread_encrypted_loose_mod_files() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let dir = TestDirectory::new("encrypted-loose-mod");
        std::fs::write(dir.path().join("custom.shp"), seal(b"shpdata", 16, 0x12)).unwrap();
        let mut manager = AssetManager::from_loose_root_for_test(dir.path());
        manager.mod_dir = Some(crate::util::mod_package::ModFolder::loose(
            dir.path().to_path_buf(),
        ));
        assert!(manager.has_encrypted_content());
    }

    #[test]
    fn a_bounded_read_counts_an_encrypted_files_plaintext() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let dir = test_support::TestDirectory::new("encrypted-bounded");
        let plain = vec![5u8; 100];
        // 33 header bytes and 13 blocks of 8 bytes and a 2-byte tag: 163.
        std::fs::write(dir.path().join("sealed.ini"), seal(&plain, 8, 0x13)).unwrap();
        std::fs::write(dir.path().join("plain.ini"), [&plain[..], &[5; 30]].concat()).unwrap();
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let sealed = assets.local_ref_bounded("sealed.ini", 120).unwrap().unwrap();
        assert_eq!(sealed.bytes, &plain[..]);
        assert!(matches!(
            assets.local_ref_bounded("plain.ini", 120),
            Err(AssetError::ReadLimitExceeded { maximum: 120, actual: 130 })
        ));
    }

    fn empty_manager(ra2_dir: &Path) -> AssetManager {
        AssetManager::from_roots(ra2_dir, None).expect("open loose test root")
    }

    fn make_new_format_mix(name: &str, body: &[u8]) -> MixArchive {
        MixArchive::from_bytes(make_new_format_mix_bytes(name, body))
            .expect("new-format test mix should parse")
    }

    #[test]
    fn install_files_resolve_each_component_without_regard_to_case() {
        let dir = TestDirectory::new("install-subdirectory");
        std::fs::create_dir(dir.path().join("Taunts")).expect("subdirectory");
        std::fs::write(dir.path().join("Taunts").join("TAUAM01.WAV"), b"am").expect("file");
        std::fs::write(dir.path().join("Taunts").join("tauyu01.wav"), b"yu").expect("file");
        let manager = empty_manager(dir.path());
        assert_eq!(
            manager.read_install_file("taunts\\tauam01.wav").as_deref(),
            Some(&b"am"[..])
        );
        assert_eq!(
            manager.read_install_file("TAUNTS/TAUYU01.WAV").as_deref(),
            Some(&b"yu"[..])
        );
        assert_eq!(manager.read_install_file("taunts\\tauam02.wav"), None);
        assert!(
            !manager.contains("taunts\\tauam01.wav"),
            "the startup loose catalog stays top-level"
        );
    }

    /// A share of a loose file of 1 MiB or more maps it and the store keeps
    /// nothing; a smaller one is read once into the snapshot, so a second
    /// share or an existence check does not read the disk again.
    #[test]
    fn large_loose_files_are_shared_mapped_and_small_ones_from_the_snapshot() {
        let dir = TestDirectory::new("shared-loose");
        let big = vec![7u8; 1 << 20];
        std::fs::write(dir.path().join("big.png"), &big).unwrap();
        std::fs::write(dir.path().join("small.png"), b"small").unwrap();
        let manager = empty_manager(dir.path());
        assert_eq!(manager.get_shared("BIG.PNG").as_deref(), Some(&big[..]));
        assert_eq!(
            manager.get_shared("small.png").as_deref(),
            Some(&b"small"[..])
        );
        let kept = |name| manager.loose_asset(name).unwrap().bytes.get().is_some();
        #[cfg(not(any(
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
            target_os = "wasi"
        )))]
        assert!(!kept("big.png"));
        assert!(kept("small.png"));
        std::fs::write(dir.path().join("small.png"), b"other").unwrap();
        assert_eq!(
            manager.get_shared("small.png").as_deref(),
            Some(&b"small"[..])
        );
    }

    #[test]
    fn bounded_loose_resolution_refuses_sparse_winner_without_snapshot_or_mix_fallback() {
        let dir = TestDirectory::new("bounded-sparse-loose");
        let path = dir.path().join("child.ini");
        let sparse = std::fs::File::create(&path).unwrap();
        sparse.set_len(64 * 1024 * 1024).unwrap();
        drop(sparse);
        let mut manager = empty_manager(dir.path());
        manager.archives.push(NamedArchive {
            name: "fallback.mix".into(),
            archive: make_new_format_mix("child.ini", b"small"),
        });
        manager.rebuild_indexes();
        assert!(matches!(
            manager.resolve_ref_bounded("CHILD.INI", 32 * 1024 * 1024),
            Err(AssetError::ReadLimitExceeded {
                actual: 67_108_864,
                ..
            })
        ));
        assert!(
            manager
                .loose_asset("child.ini")
                .unwrap()
                .bytes
                .get()
                .is_none()
        );

        std::fs::write(&path, b"loose").unwrap();
        let selected = manager
            .resolve_ref_bounded("child.ini", 5)
            .unwrap()
            .unwrap();
        assert_eq!(selected.bytes, b"loose");
        assert!(selected.source_archive.starts_with("loose:"));
        std::fs::write(&path, b"replacement").unwrap();
        assert!(matches!(
            manager.resolve_ref_bounded("child.ini", 4),
            Err(AssetError::ReadLimitExceeded { actual: 5, .. })
        ));
        assert_eq!(manager.resolve_ref("child.ini").unwrap().bytes, b"loose");
    }

    #[test]
    fn unreadable_loose_snapshot_falls_through_all_byte_apis_to_mix() {
        let dir = TestDirectory::new("unreadable-loose");
        let path = dir.path().join("duplicate.shp");
        std::fs::write(&path, b"loose").expect("initial loose file");
        let mut manager = empty_manager(dir.path());
        manager.archives.push(NamedArchive {
            name: "first.mix".to_string(),
            archive: make_new_format_mix("duplicate.shp", b"archived"),
        });
        manager.rebuild_indexes();
        std::fs::remove_file(&path).expect("remove before first payload read");
        assert_eq!(
            manager.get("duplicate.shp").as_deref(),
            Some(&b"archived"[..])
        );
        assert_eq!(manager.get_ref("duplicate.shp"), Some(&b"archived"[..]));
        assert_eq!(
            manager.get_with_source("duplicate.shp"),
            Some((b"archived".to_vec(), "first.mix".to_string()))
        );
        assert_eq!(
            manager.get_with_source_ref("duplicate.shp"),
            Some((&b"archived"[..], "first.mix"))
        );
        let resolved = manager.resolve_ref("duplicate.shp").expect("MIX fallback");
        assert_eq!(resolved.bytes, b"archived");
        assert_eq!(resolved.source_archive, "first.mix");
        let cached = manager
            .load_file_from_mix("duplicate.shp")
            .expect("sticky fallback");
        assert_eq!(&*cached.bytes, b"archived");
        assert_eq!(&*cached.source_archive, "first.mix");
    }

    /// VERA's Ares setting: Auto ignores the installation's `ares.mix` with
    /// no mod selected, On mounts it and makes an Ares game, and Off mounts
    /// no copy, not even a selected mod's own.
    #[test]
    fn the_ares_setting_decides_the_ares_game_and_its_archive() {
        use crate::util::ares_launch::AresSetting;
        let install = audio_test_install("ares-setting");
        install.write_mix("ares.mix", "ares.txt", b"installed Ares");
        let mod_dir = TestDirectory::new("ares-setting-mod");
        mod_dir.write_mix("ares.mix", "ares.txt", b"mod Ares");
        let open = |mod_dir: Option<&Path>, setting| {
            AssetManager::with_mod_and_ares(
                install.path(),
                mod_dir,
                MediaArchiveMode::STOCK_DIGITAL,
                setting,
                &ArchiveNames::default(),
            )
            .unwrap()
        };

        let auto = open(None, AresSetting::Auto);
        assert!(!auto.ships_ares() && !auto.ares_mix_mounted());
        let on = open(None, AresSetting::On);
        assert!(on.ships_ares());
        assert_eq!(on.get_ref("ares.txt"), Some(&b"installed Ares"[..]));
        // Opening an Ares game is not playing it: the launch's answer, which a
        // thread outside every reading scope reads by, waits for a launch to
        // publish its game (`open_for_play`).
        assert!(!crate::util::ares_launch::game_ships_ares());
        let off = open(Some(mod_dir.path()), AresSetting::Off);
        assert!(!off.ships_ares() && !off.ares_mix_mounted());
        assert_eq!(off.get_ref("ares.txt"), None);
        // Auto mounts `ares.mix` only for a selected mod with one in reach,
        // whatever the setting is: there On opens the game Auto opens, and
        // without one Off does.
        assert!(!auto.auto_mounts_ares() && !on.auto_mounts_ares());
        assert!(off.auto_mounts_ares());
        let auto_with_mod = open(Some(mod_dir.path()), AresSetting::Auto);
        let on_with_mod = open(Some(mod_dir.path()), AresSetting::On);
        assert!(auto_with_mod.ships_ares() && on_with_mod.ships_ares());
        assert_eq!(auto_with_mod.get_ref("ares.txt"), Some(&b"mod Ares"[..]));
        assert_eq!(on_with_mod.get_ref("ares.txt"), Some(&b"mod Ares"[..]));
    }

    #[test]
    fn rejected_saved_load_restores_lookup_authority_and_keeps_resident_bytes() {
        let directory = TestDirectory::new("saved-theater-rollback");
        directory.write_mix("temperat.mix", "tile.bin", b"temperate");
        directory.write_mix("snow.mix", "tile.bin", b"snow");
        let mut manager = empty_manager(directory.path());
        manager
            .activate_theater_archives("TEMPERATE", &["temperat.mix"])
            .unwrap();
        let before = manager.registered_archive_names();
        let result: Result<(), &'static str> = manager.prepare_saved_load(|candidate| {
            candidate
                .activate_theater_archives("SNOW", &["snow.mix"])
                .unwrap();
            assert_eq!(candidate.get_ref("tile.bin"), Some(&b"snow"[..]));
            Err("invalid restored object reference after theater binding")
        });
        assert!(result.is_err());
        assert_eq!(manager.registered_archive_names(), before);
        assert_eq!(manager.get_ref("tile.bin"), Some(&b"temperate"[..]));
        assert_eq!(manager.active_theater.as_deref(), Some("TEMPERATE"));
        assert!(
            manager
                .archive_catalog
                .iter()
                .any(|entry| archive_name_matches(&entry.name, "snow.mix"))
        );

        manager
            .prepare_saved_load(|candidate| {
                candidate.activate_theater_archives("SNOW", &["snow.mix"])
            })
            .unwrap();
        assert_eq!(manager.get_ref("tile.bin"), Some(&b"snow"[..]));
        assert_eq!(manager.active_theater.as_deref(), Some("SNOW"));
    }

    #[test]
    fn archive_lookup_matches_nested_leaf_aliases() {
        let mut manager = AssetManager {
            archives: vec![NamedArchive {
                name: "language.mix -> audio.mix".to_string(),
                archive: make_new_format_mix("audio.idx", b"test"),
            }],
            archive_catalog: Vec::new(),
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            room_inis: None,
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            phobos_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();

        assert!(manager.archive("audio.mix").is_some());
        assert!(manager.archive("language.mix -> audio.mix").is_some());
    }

    #[test]
    fn neutral_sidebar_mix_names_match_retail_hashes_and_catalog() {
        let expected = [("sidenc01.mix", 0x330A_4ADF), ("sidenc02.mix", 0x74AA_300F)];

        for (name, entry_id) in expected {
            assert_eq!(mix_hash(name), entry_id);
            assert!(KNOWN_NESTED_MIX_NAMES.contains(&name));
        }
    }

    #[test]
    fn neutral_archive_registration_stops_when_md_archive_is_missing() {
        let mut manager = AssetManager {
            archives: Vec::new(),
            archive_catalog: vec![NamedArchive {
                name: "ra2.mix -> neutral.mix".to_string(),
                archive: make_new_format_mix("base-only.shp", b"base"),
            }],
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            room_inis: None,
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            phobos_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();

        assert!(
            !manager
                .register_neutral_archives()
                .expect("missing MD archive is the native optional path")
        );
        assert!(manager.load_file_from_mix("BASE-ONLY.SHP").is_none());
    }
}

#[cfg(all(test, tests_assets))]
mod ra2_archive_name_tests {
    use super::is_md_startup_archive;

    #[test]
    fn md_startup_archives_are_recognised_with_and_without_numeric_slots() {
        for name in [
            "ra2md.mix",
            "langmd.mix",
            "audiomd.mix",
            "conqmd.mix",
            "genermd.mix",
            "isogenmd.mix",
            "cameomd.mix",
            "cachemd.mix",
            "localmd.mix",
            "loadmd.mix",
            "sidec01md.mix",
            "sidec02md.mix",
            "expandmd01.mix",
            "expandmd96.mix",
            "mapsmd03.mix",
            "multimd.mix",
            "thememd.mix",
            "movmd03.mix",
            "isourbmd.mix",
            "isotemmd.mix",
        ] {
            assert!(is_md_startup_archive(name), "expected md: {name}");
        }
    }

    #[test]
    fn base_archives_are_never_treated_as_md() {
        for name in [
            "ra2.mix",
            "language.mix",
            "audio.mix",
            "conquer.mix",
            "generic.mix",
            "isogen.mix",
            "cameo.mix",
            "cache.mix",
            "local.mix",
            "load.mix",
            "sidec01.mix",
            "sidec02.mix",
            "expand01.mix",
            "maps01.mix",
            "multi.mix",
            "theme.mix",
            "movies01.mix",
            "isourb.mix",
            "isotemp.mix",
        ] {
            assert!(!is_md_startup_archive(name), "unexpected md: {name}");
        }
    }
}
