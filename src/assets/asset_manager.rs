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
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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

use crate::assets::client_install::ClientInstall;
#[cfg(all(test, tests_assets))]
use crate::assets::error::AssetError;
use crate::assets::mix_archive::MixArchive;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
use crate::assets::mix_archive::SharedBytes;
use crate::assets::mix_hash::mix_hash;
use crate::util::archive_names::ArchiveNames;

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_ares_sidebar_tests.rs"]
mod ares_sidebar_tests;

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_audio_bags_tests.rs"]
mod audio_bags_tests;

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_install_tests.rs"]
mod install_inspection_tests;

mod audio;
mod install_policy;
mod lookup;
mod loose;
mod mounting;

pub use audio::{AudioIndexSources, AudioSourceIdentity, LoadedAudioIndex, load_audio_index_pair};
pub use install_policy::{
    ArchiveIssue, holds_master_archives, is_md_startup_archive, mod_resources,
    mod_resources_for_media,
};
pub use loose::retail_enumerated_file;
pub use mounting::MASTER_ARCHIVES;

use audio::SelectedAudioPair;
#[cfg(all(test, tests_assets))]
use lookup::archive_name_matches;
use loose::LooseAsset;
#[cfg(all(test, tests_assets))]
use loose::MAPPED_LOOSE_BYTES;
#[cfg(all(test, tests_assets))]
use mounting::KNOWN_NESTED_MIX_NAMES;

/// A MIX archive with a human-readable name for logging and diagnostics.
#[derive(Clone)]
struct NamedArchive {
    /// Name for logs and tools, for example `ra2.mix` or `ra2.mix -> local.mix`.
    name: String,
    /// Parsed archive data.
    archive: MixArchive,
}

/// The archives a CnCNet client adds to a player's own game.
pub struct ClientArchives {
    /// Only for a match with the client's Red Alert 2 rules.
    pub ra2mode: Option<MixArchive>,
    pub cncnet: MixArchive,
    pub ares: MixArchive,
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
    /// The CnCNet client's Red Alert 2 mode: the YR program with its MD
    /// archives in their own places, not deferred.
    keeps_md_order: bool,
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
            keeps_md_order: self.keeps_md_order,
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
    fn a_clients_archives_come_before_the_players_own() {
        let dir = audio_test_install("client-archives");
        let install = |name: &str, body: &[u8]| {
            let mix = make_new_format_mix_bytes("shared.ini", body);
            std::fs::write(dir.path().join(name), mix).unwrap();
        };
        install("expandmd01.mix", b"expansion");
        let archive = |entry, body: &[u8]| {
            MixArchive::from_bytes(make_new_format_mix_bytes(entry, body)).unwrap()
        };
        let open = |ra2mode: Option<MixArchive>, ares| {
            AssetManager::with_client_archives(
                dir.path(),
                MediaArchiveMode::STOCK_DIGITAL,
                ClientArchives {
                    ra2mode,
                    cncnet: archive("shared.ini", b"cncnet"),
                    ares,
                },
            )
            .unwrap()
        };
        let assets = open(None, archive("shared.ini", b"ares"));
        assert_eq!(assets.get("shared.ini").as_deref(), Some(&b"cncnet"[..]));
        assert!(assets.ships_ares());
        let ares = assets
            .archives
            .iter()
            .position(|archive| archive.name == "ares.mix");
        let expansion = assets
            .archives
            .iter()
            .position(|archive| archive.name.eq_ignore_ascii_case("expandmd01.mix"));
        assert!(expansion.is_some() && expansion < ares);
        let ra2 = open(
            Some(archive("shared.ini", b"ra2mode")),
            archive("only.ini", b"ares"),
        );
        assert_eq!(ra2.get("shared.ini").as_deref(), Some(&b"ra2mode"[..]));
        assert_eq!(ra2.get("only.ini").as_deref(), Some(&b"ares"[..]));
    }

    /// The client's Red Alert 2 mode keeps YR's order but for the two local
    /// archives, and leaves out the expansions and the MD cameos.
    #[test]
    fn a_clients_ra2_match_keeps_the_yr_archive_order() {
        struct Ra2;
        impl Drop for Ra2 {
            fn drop(&mut self) {
                crate::util::ra2_launch::clear_override();
            }
        }
        let dir = audio_test_install("client-ra2-order");
        for name in [
            "expand01.mix",
            "expandmd01.mix",
            "generic.mix",
            "genermd.mix",
        ] {
            dir.write_mix(name, "unrelated.bin", b"fixture");
        }
        crate::util::ra2_launch::set_override(true);
        let _ra2 = Ra2;
        let archive =
            || MixArchive::from_bytes(make_new_format_mix_bytes("only.ini", b"client")).unwrap();
        let client = AssetManager::with_client_archives(
            dir.path(),
            MediaArchiveMode::STOCK_DIGITAL,
            ClientArchives {
                ra2mode: Some(archive()),
                cncnet: archive(),
                ares: archive(),
            },
        )
        .unwrap();
        let names = |assets: &AssetManager| -> Vec<_> {
            assets.archives.iter().map(|a| a.name.clone()).collect()
        };
        assert_eq!(
            names(&client),
            [
                "ra2mode.mix",
                "cncnet.mix",
                "ares.mix",
                "ra2md.mix",
                "ra2.mix",
                "cachemd.mix",
                "cache.mix",
                "local.mix",
                "localmd.mix",
                "conqmd.mix",
                "genermd.mix",
                "generic.mix",
                "conquer.mix",
                "cameo.mix",
            ]
        );
        // VERA's own RA2 Mode still puts every MD archive last.
        let own = names(&AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap());
        let at = |name: &str| own.iter().position(|own| own == name).unwrap();
        assert!(at("expand01.mix") < at("ra2.mix") && at("cameo.mix") < at("ra2md.mix"));
        assert!(at("conquer.mix") < at("conqmd.mix") && at("local.mix") < at("cameomd.mix"));
    }

    #[test]
    fn an_encrypted_loose_file_reads_decrypted() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let dir = test_support::TestDirectory::new("encrypted-loose");
        let big = vec![3u8; (MAPPED_LOOSE_BYTES as usize) + 10];
        std::fs::write(
            dir.path().join("rulesmd.ini"),
            seal(b"[General]\nName=x\n", 8, 0x11),
        )
        .unwrap();
        std::fs::write(dir.path().join("big.png"), seal(&big, 1 << 16, 0x22)).unwrap();
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        assert_eq!(
            assets.get("rulesmd.ini").as_deref(),
            Some(&b"[General]\nName=x\n"[..])
        );
        assert_eq!(assets.get_shared("big.png").as_deref(), Some(&big[..]));
        assert!(assets.from_encrypted_file("rulesmd.ini"));
        std::fs::write(dir.path().join("rulesmd.ini"), b"[Replacement]\n").unwrap();
        let cached = assets
            .local_ref_bounded("rulesmd.ini", 64)
            .unwrap()
            .unwrap();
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
            Err(AssetError::ReadLimitExceeded {
                maximum: 4,
                actual: 8
            })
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
        std::fs::write(
            dir.path().join("plain.ini"),
            [&plain[..], &[5; 30]].concat(),
        )
        .unwrap();
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let sealed = assets
            .local_ref_bounded("sealed.ini", 120)
            .unwrap()
            .unwrap();
        assert_eq!(sealed.bytes, &plain[..]);
        assert!(matches!(
            assets.local_ref_bounded("plain.ini", 120),
            Err(AssetError::ReadLimitExceeded {
                maximum: 120,
                actual: 130
            })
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
            keeps_md_order: false,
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
            keeps_md_order: false,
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
